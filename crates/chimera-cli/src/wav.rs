//! Mono and stereo WAV output, as `tools/lib/wav.ts` wrote it: 16-bit PCM, non-finite samples as 0, clamped
//! to [−1, 1], `Math.round(v · 32767)`. `--float` writes 32-bit IEEE float instead (the engine's
//! samples exactly, for comparisons).

use chimera::math::js_round;
use std::io::{Error, ErrorKind};
use std::path::Path;

pub fn write(path: &str, x: &[f32], sample_rate: u32, float: bool) -> std::io::Result<()> {
    write_channels(path, [x], sample_rate, float)
}

/// Interleave the channel planes directly into the file buffer.
pub fn write_channels<const N: usize>(path: &str, channels: [&[f32]; N], sample_rate: u32, float: bool) -> std::io::Result<()> {
    if !(1..=2).contains(&N) || channels.iter().any(|x| x.len() != channels[0].len()) {
        return Err(Error::new(ErrorKind::InvalidInput, "expected one or two channels of equal length"));
    }
    let (format, bytes_per_sample): (u16, u32) = if float { (3, 4) } else { (1, 2) };
    let stride = N as u32 * bytes_per_sample;
    let data_bytes = u32::try_from(channels[0].len())
        .ok()
        .and_then(|frames| frames.checked_mul(stride))
        .filter(|bytes| *bytes <= u32::MAX - 44)
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "audio exceeds WAV size limit"))?;
    let mut b = Vec::with_capacity(44 + data_bytes as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&format.to_le_bytes());
    b.extend_from_slice(&(N as u16).to_le_bytes());
    b.extend_from_slice(&sample_rate.to_le_bytes());
    b.extend_from_slice(&(sample_rate * stride).to_le_bytes());
    b.extend_from_slice(&(stride as u16).to_le_bytes());
    b.extend_from_slice(&(bytes_per_sample as u16 * 8).to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..channels[0].len() {
        for channel in channels {
            let s = channel[i];
            if float {
                b.extend_from_slice(&s.to_le_bytes());
            } else {
                let v = if s.is_finite() { (s as f64).clamp(-1.0, 1.0) } else { 0.0 };
                b.extend_from_slice(&(js_round(v * 32767.0) as i16).to_le_bytes());
            }
        }
    }
    if let Some(dir) = Path::new(path).parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, b)
}
