//! WASAPI capture of an output device (loopback, "what you hear") or a microphone.

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IAudioRenderClient,
    IMMDevice, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_core::{GUID, HSTRING};

use crate::AudioError;
use crate::com::Com;
use crate::mixer::{CHANNELS, SAMPLE_RATE};

/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT`.
const STEREO_MASK: u32 = 0x3;
/// Shared-mode buffer: 200 ms leaves room for a late poll.
const BUFFER_100NS: i64 = 2_000_000;

/// The clock audio and video share: `QueryPerformanceCounter` in 100 ns units.
pub fn now_100ns() -> i64 {
    let mut count = 0i64;
    let mut freq = 0i64;
    // SAFETY: both are valid out-pointers; these calls cannot fail on Windows XP and later.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    (i128::from(count) * 10_000_000 / i128::from(freq.max(1))) as i64
}

/// Which sound to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Everything played on an output device.
    Loopback,
    Microphone,
}

/// The stream format we ask Windows for: 48 kHz float stereo (Windows converts for us).
fn format() -> WAVEFORMATEXTENSIBLE {
    let block = (CHANNELS * 4) as u16;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: STEREO_MASK,
        SubFormat: SUBTYPE_FLOAT,
    }
}

pub(crate) fn device(com: &Com, id: Option<&str>, render: bool) -> Result<IMMDevice, AudioError> {
    let enumerator = com.enumerator()?;
    // SAFETY: valid enumerator; the id string lives through the call.
    let device = unsafe {
        match id {
            Some(id) => enumerator.GetDevice(&HSTRING::from(id)),
            None => enumerator
                .GetDefaultAudioEndpoint(if render { eRender } else { eCapture }, eConsole),
        }
    }?;
    Ok(device)
}

pub(crate) fn client(device: &IMMDevice, flags: u32) -> Result<IAudioClient, AudioError> {
    // SAFETY: activating a standard interface on a valid device.
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    let format = format();
    // SAFETY: `format` is a complete WAVEFORMATEXTENSIBLE that outlives the call.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER_100NS,
            0,
            &format.Format,
            None,
        )
    }?;
    Ok(client)
}

/// A running capture stream. Poll [`AudioCapture::read`] every ~10 ms.
pub struct AudioCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    source: Source,
    /// Where the next packet would start, from the last one: stands in for a time stamp the
    /// driver could not give.
    next_qpc: Option<i64>,
    /// Last on purpose: fields drop in order, and the COM objects above must be released
    /// before COM is shut down on this thread.
    _com: Com,
}

impl AudioCapture {
    /// Opens `device` (`None` = the Windows default) and starts it.
    pub fn open(device_id: Option<&str>, source: Source) -> Result<Self, AudioError> {
        let com = Com::init();
        let loopback = source == Source::Loopback;
        let device = device(&com, device_id, loopback)?;
        let flags = if loopback {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        let client = client(&device, flags)?;
        // SAFETY: the client is initialized.
        let capture: IAudioCaptureClient = unsafe { client.GetService() }?;
        // SAFETY: the client is initialized.
        unsafe { client.Start() }?;
        tracing::info!(
            ?source,
            device = device_id.unwrap_or("default"),
            "audio capture started"
        );
        Ok(Self {
            client,
            capture,
            source,
            next_qpc: None,
            _com: com,
        })
    }

    /// Hands every waiting packet to `sink` as interleaved stereo with its time
    /// (100 ns QPC units, see [`now_100ns`]).
    pub fn read(&mut self, sink: &mut impl FnMut(&[f32], i64)) -> Result<(), AudioError> {
        loop {
            // SAFETY: the capture client is running.
            let size = unsafe { self.capture.GetNextPacketSize() }?;
            if size == 0 {
                return Ok(());
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            let mut qpc = 0u64;
            // SAFETY: valid out-pointers; the buffer is released below before the next call.
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))
            }?;
            let len = frames as usize * CHANNELS;
            let stamped = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 && qpc != 0;
            let qpc = packet_time(stamped.then_some(qpc as i64), self.next_qpc);
            self.next_qpc = Some(qpc + i64::from(frames) * 10_000_000 / i64::from(SAMPLE_RATE));
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
            if silent {
                let zeros = [0.0f32; 1024];
                let mut left = len;
                let mut offset = 0i64;
                while left > 0 {
                    let n = left.min(zeros.len());
                    sink(&zeros[..n], qpc + offset);
                    offset += (n / CHANNELS) as i64 * 10_000_000 / i64::from(SAMPLE_RATE);
                    left -= n;
                }
            } else {
                // SAFETY: WASAPI gives `frames` frames in the float stereo format we asked for.
                let samples = unsafe { std::slice::from_raw_parts(data as *const f32, len) };
                sink(samples, qpc);
            }
            // SAFETY: releases exactly what GetBuffer returned.
            unsafe { self.capture.ReleaseBuffer(frames) }?;
        }
    }

    pub fn source(&self) -> Source {
        self.source
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        // SAFETY: stopping a started client; errors only mean it is already gone.
        let _ = unsafe { self.client.Stop() };
    }
}

/// A packet's time: its own time stamp when the driver gave one, otherwise right after the
/// previous packet, otherwise now. A packet without a time stamp (some virtual and Bluetooth
/// drivers flag `TIMESTAMP_ERROR` and leave 0) used to land hours in the past and be dropped.
fn packet_time(stamp: Option<i64>, next: Option<i64>) -> i64 {
    stamp.or(next).unwrap_or_else(now_100ns)
}

/// Plays 48 kHz float stereo on an output device (the "listen to yourself" check).
pub struct AudioPlayer {
    client: IAudioClient,
    render: IAudioRenderClient,
    size: u32,
    /// Last on purpose: the COM objects above go before COM is shut down on this thread.
    _com: Com,
}

impl AudioPlayer {
    pub fn open(device_id: Option<&str>) -> Result<Self, AudioError> {
        let com = Com::init();
        let device = device(&com, device_id, true)?;
        let client = client(&device, 0)?;
        // SAFETY: the client is initialized.
        let render: IAudioRenderClient = unsafe { client.GetService() }?;
        // SAFETY: the client is initialized.
        let size = unsafe { client.GetBufferSize() }?;
        // SAFETY: the client is initialized.
        unsafe { client.Start() }?;
        Ok(Self {
            client,
            render,
            size,
            _com: com,
        })
    }

    /// Queues interleaved stereo samples; what does not fit is dropped (and `false` returned).
    pub fn write(&mut self, samples: &[f32]) -> Result<bool, AudioError> {
        // SAFETY: the client is running.
        let padding = unsafe { self.client.GetCurrentPadding() }?;
        let room = self.size.saturating_sub(padding) as usize;
        let frames = (samples.len() / CHANNELS).min(room);
        if frames == 0 {
            return Ok(samples.is_empty());
        }
        // SAFETY: `frames` fits in the free part of the buffer; released right after the copy.
        unsafe {
            let data = self.render.GetBuffer(frames as u32)? as *mut f32;
            std::ptr::copy_nonoverlapping(samples.as_ptr(), data, frames * CHANNELS);
            self.render.ReleaseBuffer(frames as u32, 0)?;
        }
        Ok(frames * CHANNELS == samples.len())
    }

    /// Drops everything queued (pause, seek) and keeps the stream ready.
    pub fn reset(&mut self) -> Result<(), AudioError> {
        // SAFETY: Stop, Reset and Start on our own initialized client, in the order WASAPI needs.
        unsafe {
            self.client.Stop()?;
            self.client.Reset()?;
            self.client.Start()?;
        }
        Ok(())
    }

    /// Samples still waiting to be played, per channel.
    pub fn queued(&self) -> Result<u32, AudioError> {
        // SAFETY: the client is running.
        Ok(unsafe { self.client.GetCurrentPadding() }?)
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        // SAFETY: stopping a started client.
        let _ = unsafe { self.client.Stop() };
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn clock_moves_forward() {
        let a = now_100ns();
        std::thread::sleep(Duration::from_millis(20));
        let b = now_100ns();
        assert!(b - a >= 150_000, "{a} {b}");
    }

    #[test]
    fn packets_without_a_time_stamp_follow_the_previous_one() {
        assert_eq!(packet_time(Some(500), Some(400)), 500);
        assert_eq!(packet_time(None, Some(400)), 400);
        let before = now_100ns();
        let now = packet_time(None, None);
        assert!(now >= before && now - before < 10_000_000);
    }

    #[test]
    fn loopback_opens_and_reads() {
        // Machines without an output device cannot run this.
        let Ok(mut capture) = AudioCapture::open(None, Source::Loopback) else {
            return;
        };
        std::thread::sleep(Duration::from_millis(50));
        let now = now_100ns();
        capture
            .read(&mut |samples, qpc| {
                assert_eq!(samples.len() % CHANNELS, 0);
                // Packet times come from the same clock, within the last second.
                assert!((now - qpc).abs() < 10_000_000);
            })
            .unwrap();
    }
}
