//! The short "clip saved" sound, made in memory so the app ships no sound files.

use std::sync::OnceLock;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows_core::PCWSTR;

const RATE: u32 = 44_100;

static CHIME: OnceLock<Vec<u8>> = OnceLock::new();

/// Plays two soft rising notes without waiting for them.
pub fn play_chime() {
    let wav = CHIME.get_or_init(chime_wav);
    // SAFETY: with SND_MEMORY the pointer is a complete WAV file; it lives in a static, so it
    // stays valid while Windows plays it asynchronously.
    let ok = unsafe {
        PlaySoundW(
            PCWSTR(wav.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !ok.as_bool() {
        tracing::debug!("the clip sound did not play");
    }
}

/// A 16-bit mono WAV: 660 Hz then 990 Hz, each with a soft attack and decay.
fn chime_wav() -> Vec<u8> {
    let mut samples = Vec::new();
    for (freq, ms) in [(660.0f32, 90u32), (990.0, 160)] {
        let n = RATE * ms / 1000;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let attack = (i as f32 / (RATE as f32 * 0.005)).min(1.0);
            let decay = 1.0 - i as f32 / n as f32;
            let v = (t * freq * std::f32::consts::TAU).sin() * attack * decay * decay * 0.22;
            samples.push((v * f32::from(i16::MAX)) as i16);
        }
    }
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_is_a_complete_wav() {
        let wav = chime_wav();
        assert_eq!(&wav[..4], b"RIFF");
        let riff = u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]) as usize;
        assert_eq!(riff + 8, wav.len());
        // 250 ms of 16-bit mono.
        assert_eq!(
            wav.len() - 44,
            (RATE as usize * 90 / 1000 + RATE as usize * 160 / 1000) * 2
        );
    }
}
