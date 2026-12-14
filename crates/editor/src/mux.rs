//! Writing output files: streams copied from the source or fed by our encoders.

use std::path::Path;

use ffmpeg_next::format::stream::Stream;
use ffmpeg_next::{Dictionary, Packet, Rational, codec, ffi, format};

use crate::EditError;

pub(crate) struct Muxer {
    out: format::context::Output,
    mp4: bool,
    /// Time bases after the header (the muxer may change them).
    bases: Vec<Rational>,
}

impl Muxer {
    pub fn create(path: &Path, muxer: &str) -> Result<Self, EditError> {
        Ok(Self {
            out: format::output_as(path, muxer)?,
            mp4: muxer == "mp4" || muxer == "mov",
            bases: Vec::new(),
        })
    }

    /// A stream copied as is from the source: same codec data, name and default flag.
    pub fn add_copy(&mut self, source: &Stream<'_>) -> Result<usize, EditError> {
        let mut stream = self.out.add_stream(source.parameters().id())?;
        stream.set_parameters(source.parameters());
        stream.set_time_base(source.time_base());
        stream.set_metadata(source.metadata().to_owned());
        let disposition = source.disposition().bits();
        // SAFETY: plain fields of a stream of `self.out`, set before the header.
        unsafe {
            let raw = stream.as_mut_ptr();
            (*(*raw).codecpar).codec_tag = 0;
            (*raw).disposition = disposition;
        }
        Ok(stream.index())
    }

    /// A stream our encoder fills.
    pub fn add_encoded(
        &mut self,
        parameters: codec::Parameters,
        time_base: Rational,
    ) -> Result<usize, EditError> {
        let mut stream = self.out.add_stream(parameters.id())?;
        stream.set_parameters(parameters);
        stream.set_time_base(time_base);
        // SAFETY: plain fields of a stream of `self.out`, set before the header.
        unsafe {
            let raw = stream.as_mut_ptr();
            (*(*raw).codecpar).codec_tag = 0;
            (*raw).disposition = ffi::AV_DISPOSITION_DEFAULT;
        }
        Ok(stream.index())
    }

    pub fn start(&mut self) -> Result<(), EditError> {
        let mut options = Dictionary::new();
        if self.mp4 {
            // The index at the front: messengers start playing before the download ends.
            options.set("movflags", "+faststart");
        }
        // Copied streams may start with a timestamp a little below zero.
        options.set("avoid_negative_ts", "make_zero");
        self.out.write_header_with(options)?;
        self.bases = self.out.streams().map(|s| s.time_base()).collect();
        Ok(())
    }

    /// Writes `packet` (timestamps in `from`) to output stream `index`.
    pub fn write(
        &mut self,
        index: usize,
        mut packet: Packet,
        from: Rational,
    ) -> Result<(), EditError> {
        let to = self.bases.get(index).copied().unwrap_or(from);
        packet.set_stream(index);
        packet.set_position(-1);
        packet.rescale_ts(from, to);
        packet.write_interleaved(&mut self.out)?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), EditError> {
        self.out.write_trailer()?;
        Ok(())
    }
}
