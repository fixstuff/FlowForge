//! Zero-dependency RIFF/WAVE 16-bit PCM stereo encoder & decoder.
//! Lets the studio save recorded live synth audio to standard `.wav` files
//! and load `.wav` files back for playback.

use std::io::{Read, Write};
use std::path::Path;

/// Save interleaved or split L/R f32 buffers (-1..1) as a standard 16-bit stereo WAV file.
pub fn write_wav_stereo(path: &Path, sample_rate: u32, left: &[f32], right: &[f32]) -> Result<(), String> {
    let frames = left.len().min(right.len());
    let num_channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let byte_rate: u32 = sample_rate * num_channels as u32 * (bits_per_sample as u32 / 8);
    let block_align: u16 = num_channels * (bits_per_sample / 8);
    let data_bytes: u32 = (frames * block_align as usize) as u32;
    let riff_size: u32 = 36 + data_bytes;

    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut hdr = Vec::with_capacity(44);
    hdr.extend_from_slice(b"RIFF");
    hdr.extend_from_slice(&riff_size.to_le_bytes());
    hdr.extend_from_slice(b"WAVE");
    hdr.extend_from_slice(b"fmt ");
    hdr.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    hdr.extend_from_slice(&1u16.to_le_bytes()); // PCM format = 1
    hdr.extend_from_slice(&num_channels.to_le_bytes());
    hdr.extend_from_slice(&sample_rate.to_le_bytes());
    hdr.extend_from_slice(&byte_rate.to_le_bytes());
    hdr.extend_from_slice(&block_align.to_le_bytes());
    hdr.extend_from_slice(&bits_per_sample.to_le_bytes());
    hdr.extend_from_slice(b"data");
    hdr.extend_from_slice(&data_bytes.to_le_bytes());
    f.write_all(&hdr).map_err(|e| e.to_string())?;

    let mut pcm = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        let l = (left[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let r = (right[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm.extend_from_slice(&l.to_le_bytes());
        pcm.extend_from_slice(&r.to_le_bytes());
    }
    f.write_all(&pcm).map_err(|e| e.to_string())?;
    Ok(())
}

/// Load a 16-bit PCM mono or stereo WAV file into `(sample_rate, left, right)`.
pub fn read_wav_stereo(path: &Path) -> Result<(u32, Vec<f32>, Vec<f32>), String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".into());
    }

    let mut pos = 12usize;
    let mut channels: u16 = 2;
    let mut sample_rate: u32 = 44_100;
    let mut bits_per_sample: u16 = 16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = (body_start + sz).min(bytes.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            let fmt_tag = u16::from_le_bytes([bytes[body_start], bytes[body_start + 1]]);
            if fmt_tag != 1 {
                return Err(format!("Unsupported WAV format tag {} (expected PCM=1)", fmt_tag));
            }
            channels = u16::from_le_bytes([bytes[body_start + 2], bytes[body_start + 3]]);
            sample_rate = u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes([bytes[body_start + 14], bytes[body_start + 15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[body_start..body_end]);
        }
        pos = body_start + sz + (sz % 2);
    }

    let data = data_slice.ok_or_else(|| "Missing WAV data chunk".to_string())?;
    if bits_per_sample != 16 {
        return Err(format!("Only 16-bit PCM WAV supported (got {}-bit)", bits_per_sample));
    }

    let ch = channels.max(1) as usize;
    let frames = data.len() / (2 * ch);
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let base = i * 2 * ch;
        let l = i16::from_le_bytes([data[base], data[base + 1]]) as f32 / 32768.0;
        let r = if ch >= 2 {
            i16::from_le_bytes([data[base + 2], data[base + 3]]) as f32 / 32768.0
        } else {
            l
        };
        left.push(l);
        right.push(r);
    }
    Ok((sample_rate, left, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_stereo_roundtrip() {
        let path = std::env::temp_dir().join("ff_wav_roundtrip_test.wav");
        let left: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.1).sin() * 0.7).collect();
        let right: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.1).cos() * 0.7).collect();
        write_wav_stereo(&path, 48_000, &left, &right).unwrap();
        let (sr, rl, rr) = read_wav_stereo(&path).unwrap();
        assert_eq!(sr, 48_000);
        assert_eq!(rl.len(), 256);
        assert!((rl[10] - left[10]).abs() < 0.002);
        assert!((rr[10] - right[10]).abs() < 0.002);
        let _ = std::fs::remove_file(&path);
    }
}
