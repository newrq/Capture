//! Shows player pictures: YUV planes uploaded as textures, turned into colour on the GPU.

use std::collections::HashMap;
use std::sync::Arc;

use iced::wgpu;
use iced::widget::shader::{self, Viewport};
use iced::{Element, Length, Rectangle, mouse};
use player::VideoFrame;

/// How the picture fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Whole picture, bars around it (player).
    Contain,
    /// Box filled, edges cut (library cards).
    Cover,
}

/// A video picture in the layout. `id` keeps one GPU texture set per place on screen.
pub fn view<'a, Message: 'a>(
    id: u64,
    frame: Option<(Arc<VideoFrame>, u64)>,
    fit: Fit,
    radius: f32,
    width: impl Into<Length>,
    height: impl Into<Length>,
) -> Element<'a, Message> {
    shader::Shader::new(Program {
        id,
        frame,
        fit,
        radius,
    })
    .width(width)
    .height(height)
    .into()
}

struct Program {
    id: u64,
    frame: Option<(Arc<VideoFrame>, u64)>,
    fit: Fit,
    radius: f32,
}

impl<Message> shader::Program<Message> for Program {
    type State = ();
    type Primitive = Primitive;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Primitive {
        Primitive {
            id: self.id,
            frame: self.frame.clone(),
            fit: self.fit,
            radius: self.radius,
        }
    }
}

#[derive(Debug)]
pub struct Primitive {
    id: u64,
    frame: Option<(Arc<VideoFrame>, u64)>,
    fit: Fit,
    radius: f32,
}

struct Instance {
    size: (u32, u32),
    seq: u64,
    planes: [wgpu::Texture; 3],
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    used: bool,
}

pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    srgb_target: bool,
    instances: HashMap<u64, Instance>,
}

const SHADER: &str = r"
struct U { rect: vec4<f32>, uv: vec4<f32>, px: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var ty: texture_2d<f32>;
@group(0) @binding(2) var tu: texture_2d<f32>;
@group(0) @binding(3) var tv: texture_2d<f32>;
@group(0) @binding(4) var s: sampler;

struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> V {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    );
    let c = corners[i];
    var out: V;
    out.pos = vec4(mix(u.rect.x, u.rect.z, c.x), mix(u.rect.y, u.rect.w, c.y), 0.0, 1.0);
    out.uv = vec2(mix(u.uv.x, u.uv.z, c.x), mix(u.uv.y, u.uv.w, c.y));
    out.local = c * u.px.xy;
    return out;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

@fragment
fn fs_main(v: V) -> @location(0) vec4<f32> {
    let flags = u32(u.px.w);
    var y = textureSample(ty, s, v.uv).r;
    var cb = textureSample(tu, s, v.uv).r - 0.5;
    var cr = textureSample(tv, s, v.uv).r - 0.5;
    if ((flags & 2u) == 0u) {
        y = (y - 16.0 / 255.0) * (255.0 / 219.0);
        cb = cb * (255.0 / 224.0);
        cr = cr * (255.0 / 224.0);
    }
    var rgb: vec3<f32>;
    if ((flags & 1u) != 0u) {
        rgb = vec3(y + 1.5748 * cr, y - 0.1873 * cb - 0.4681 * cr, y + 1.8556 * cb);
    } else {
        rgb = vec3(y + 1.402 * cr, y - 0.344136 * cb - 0.714136 * cr, y + 1.772 * cb);
    }
    rgb = clamp(rgb, vec3(0.0), vec3(1.0));
    if ((flags & 4u) != 0u) {
        rgb = to_linear(rgb);
    }
    let r = u.px.z;
    let half = u.px.xy * 0.5;
    let q = abs(v.local - half) - (half - vec2(r));
    let d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
    let a = clamp(0.5 - d, 0.0, 1.0);
    return vec4(rgb * a, a);
}
";

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("video"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
            srgb_target: format.is_srgb(),
            instances: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        // Places that were not drawn this frame (a closed player, a card scrolled away).
        self.instances
            .retain(|_, inst| std::mem::take(&mut inst.used));
    }
}

impl Pipeline {
    fn instance(&mut self, device: &wgpu::Device, id: u64, size: (u32, u32)) -> &mut Instance {
        let stale = self.instances.get(&id).is_some_and(|i| i.size != size);
        if stale {
            self.instances.remove(&id);
        }
        let (layout, sampler) = (&self.layout, &self.sampler);
        self.instances.entry(id).or_insert_with(|| {
            let plane = |w: u32, h: u32| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("video plane"),
                    size: wgpu::Extent3d {
                        width: w.max(1),
                        height: h.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::R8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let planes = [
                plane(size.0, size.1),
                plane(size.0 / 2, size.1 / 2),
                plane(size.0 / 2, size.1 / 2),
            ];
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("video uniforms"),
                size: 48,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let views: Vec<wgpu::TextureView> = planes
                .iter()
                .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
                .collect();
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&views[1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&views[2]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
            Instance {
                size,
                seq: u64::MAX,
                planes,
                uniforms,
                bind_group,
                used: true,
            }
        })
    }
}

impl shader::Primitive for Primitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let Some((frame, seq)) = &self.frame else {
            return;
        };
        let srgb = pipeline.srgb_target;
        let inst = pipeline.instance(device, self.id, (frame.width, frame.height));
        inst.used = true;
        if inst.seq != *seq {
            inst.seq = *seq;
            let sizes = [
                (frame.width, frame.height),
                (frame.width / 2, frame.height / 2),
                (frame.width / 2, frame.height / 2),
            ];
            for ((texture, data), (w, h)) in inst
                .planes
                .iter()
                .zip([&frame.y, &frame.u, &frame.v])
                .zip(sizes)
            {
                if data.len() < (w * h) as usize {
                    continue;
                }
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w),
                        rows_per_image: Some(h),
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        let scale = viewport.scale_factor();
        let layout = placement(
            self.fit,
            (bounds.width, bounds.height),
            (frame.width as f32, frame.height as f32),
        );
        let flags =
            u32::from(frame.bt709) | (u32::from(frame.full_range) << 1) | (u32::from(srgb) << 2);
        let values: [f32; 12] = [
            layout.rect[0],
            layout.rect[1],
            layout.rect[2],
            layout.rect[3],
            layout.uv[0],
            layout.uv[1],
            layout.uv[2],
            layout.uv[3],
            layout.size.0 * scale,
            layout.size.1 * scale,
            self.radius * scale,
            flags as f32,
        ];
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&inst.uniforms, 0, &bytes);
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if self.frame.is_none() {
            return true;
        }
        let Some(inst) = pipeline.instances.get(&self.id) else {
            return true;
        };
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &inst.bind_group, &[]);
        pass.draw(0..6, 0..1);
        true
    }
}

/// Where the picture goes inside its box, in the box's clip space.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    /// Left, top, right, bottom in −1..1 (top is +1).
    rect: [f32; 4],
    /// Texture corners: left, top, right, bottom in 0..1.
    uv: [f32; 4],
    /// Drawn size in logical pixels (for the rounded corners).
    size: (f32, f32),
}

fn placement(fit: Fit, bounds: (f32, f32), picture: (f32, f32)) -> Placement {
    let (bw, bh) = (bounds.0.max(1.0), bounds.1.max(1.0));
    let (pw, ph) = (picture.0.max(1.0), picture.1.max(1.0));
    let (box_aspect, pic_aspect) = (bw / bh, pw / ph);
    match fit {
        Fit::Contain => {
            let (fx, fy) = if pic_aspect > box_aspect {
                (1.0, box_aspect / pic_aspect)
            } else {
                (pic_aspect / box_aspect, 1.0)
            };
            Placement {
                rect: [-fx, fy, fx, -fy],
                uv: [0.0, 0.0, 1.0, 1.0],
                size: (bw * fx, bh * fy),
            }
        }
        Fit::Cover => {
            let (cu, cv) = if pic_aspect > box_aspect {
                (box_aspect / pic_aspect, 1.0)
            } else {
                (1.0, pic_aspect / box_aspect)
            };
            Placement {
                rect: [-1.0, 1.0, 1.0, -1.0],
                uv: [
                    0.5 - cu / 2.0,
                    0.5 - cv / 2.0,
                    0.5 + cu / 2.0,
                    0.5 + cv / 2.0,
                ],
                size: (bw, bh),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_picture_in_square_box_gets_bars() {
        let p = placement(Fit::Contain, (100.0, 100.0), (1920.0, 1080.0));
        assert_eq!(p.rect[0], -1.0);
        assert!((p.rect[1] - 0.5625).abs() < 1e-4);
        assert!((p.size.1 - 56.25).abs() < 1e-3);
    }

    #[test]
    fn cover_crops_the_sides() {
        let p = placement(Fit::Cover, (100.0, 100.0), (200.0, 100.0));
        assert_eq!(p.rect, [-1.0, 1.0, 1.0, -1.0]);
        assert!((p.uv[0] - 0.25).abs() < 1e-6 && (p.uv[2] - 0.75).abs() < 1e-6);
        assert_eq!((p.uv[1], p.uv[3]), (0.0, 1.0));
    }
}
