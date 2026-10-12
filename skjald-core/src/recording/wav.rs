//! A growing mono 16-bit PCM WAV file.
//!
//! The native app writes the take as `audio.wav` in the meeting folder (`find_audio_file` already
//! knows that name, and Symphonia reads it back for the duration probe and retranscription). The
//! header is rewritten on every `flush`, so a crash leaves a file that plays up to the last flush.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const AUDIO_FILE: &str = "audio.wav";
const HEADER_LEN: u64 = 44;

pub struct WavWriter {
    file: File,
    path: PathBuf,
    sample_rate: u32,
    data_bytes: u64,
}

impl WavWriter {
    pub fn create(path: &Path, sample_rate: u32) -> std::io::Result<Self> {
        let mut writer = WavWriter { file: File::create(path)?, path: path.to_path_buf(), sample_rate, data_bytes: 0 };
        writer.write_header()?;
        Ok(writer)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn seconds_written(&self) -> f64 {
        self.data_bytes as f64 / 2.0 / self.sample_rate as f64
    }

    pub fn write_samples(&mut self, samples: &[f32]) -> std::io::Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.file.seek(SeekFrom::Start(HEADER_LEN + self.data_bytes))?;
        self.file.write_all(&bytes)?;
        self.data_bytes += bytes.len() as u64;
        Ok(())
    }

    /// Makes the header describe what has been written so far.
    pub fn flush(&mut self) -> std::io::Result<()> {
        self.write_header()?;
        self.file.flush()
    }

    pub fn finish(mut self) -> std::io::Result<PathBuf> {
        self.flush()?;
        self.file.sync_all()?;
        Ok(self.path)
    }

    fn write_header(&mut self) -> std::io::Result<()> {
        let data = self.data_bytes.min(u32::MAX as u64 - 36) as u32;
        let mut h = Vec::with_capacity(HEADER_LEN as usize);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + data).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
        h.extend_from_slice(&1u16.to_le_bytes()); // PCM
        h.extend_from_slice(&1u16.to_le_bytes()); // mono
        h.extend_from_slice(&self.sample_rate.to_le_bytes());
        h.extend_from_slice(&(self.sample_rate * 2).to_le_bytes()); // byte rate
        h.extend_from_slice(&2u16.to_le_bytes()); // block align
        h.extend_from_slice(&16u16.to_le_bytes()); // bits
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::probe_audio_duration;

    #[test]
    fn what_is_written_reads_back_with_its_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(AUDIO_FILE);
        let mut w = WavWriter::create(&path, 16_000).unwrap();
        w.write_samples(&vec![0.25; 16_000]).unwrap();
        w.write_samples(&vec![-0.25; 8_000]).unwrap();
        assert!((w.seconds_written() - 1.5).abs() < 1e-9);
        let path = w.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(bytes.len() as u64, HEADER_LEN + 24_000 * 2);
        let seconds = probe_audio_duration(&path).expect("the container header is readable");
        assert!((seconds - 1.5).abs() < 0.01, "got {seconds}");
    }

    #[test]
    fn a_flushed_file_is_valid_before_it_is_finished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(AUDIO_FILE);
        let mut w = WavWriter::create(&path, 16_000).unwrap();
        w.write_samples(&vec![0.1; 16_000]).unwrap();
        w.flush().unwrap();
        let seconds = probe_audio_duration(&path).expect("readable mid-recording");
        assert!((seconds - 1.0).abs() < 0.01, "got {seconds}");
    }
}
