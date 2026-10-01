//! Opening an audio file as a Symphonia media source (tolerates stray trailing bytes).

use anyhow::{anyhow, Result};
use std::path::Path;

/// Open an audio file as a Symphonia media source.
///
/// Some MP4/M4A files carry a few stray bytes after the last top-level atom.
/// Symphonia reads them as the start of another atom, hits EOF mid-header and
/// fails the whole probe with "end of stream". For ISO-BMFF files we walk the
/// top-level atoms and, when fewer than 8 bytes trail the last complete one,
/// hide them from the demuxer.
pub fn open_media_source(path: &Path) -> Result<Box<dyn symphonia::core::io::MediaSource>> {
    use std::io::{Read, Seek, SeekFrom};

    struct Limited {
        file: std::fs::File,
        len: u64,
    }
    impl Read for Limited {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let pos = self.file.stream_position()?;
            let remaining = self.len.saturating_sub(pos) as usize;
            let n = buf.len().min(remaining);
            if n == 0 {
                return Ok(0);
            }
            self.file.read(&mut buf[..n])
        }
    }
    impl Seek for Limited {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            match pos {
                SeekFrom::End(off) => {
                    let target = (self.len as i64 + off).max(0) as u64;
                    self.file.seek(SeekFrom::Start(target))
                }
                other => self.file.seek(other),
            }
        }
    }
    impl symphonia::core::io::MediaSource for Limited {
        fn is_seekable(&self) -> bool {
            true
        }
        fn byte_len(&self) -> Option<u64> {
            Some(self.len)
        }
    }

    let mut file = std::fs::File::open(path)
        .map_err(|e| anyhow!("Failed to open audio file '{}': {}", path.display(), e))?;
    let file_len = file.metadata()?.len();

    // Walk top-level atoms; any failure here just means "use the file as is".
    let mut pos = 0u64;
    let mut is_isobmff = false;
    let mut header = [0u8; 16];
    while pos + 8 <= file_len {
        if file.seek(SeekFrom::Start(pos)).is_err() || file.read_exact(&mut header[..8]).is_err() {
            break;
        }
        let mut size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
        if pos == 0 {
            is_isobmff = &header[4..8] == b"ftyp";
            if !is_isobmff {
                break;
            }
        }
        if size == 1 {
            if file.read_exact(&mut header[8..16]).is_err() {
                break;
            }
            size = u64::from_be_bytes(header[8..16].try_into().unwrap());
        } else if size == 0 {
            // Atom extends to end of file.
            pos = file_len;
            break;
        }
        if size < 8 || pos + size > file_len {
            // Malformed or truncated atom: leave it to Symphonia.
            pos = file_len;
            break;
        }
        pos += size;
    }

    let trailing = file_len.saturating_sub(pos);
    file.seek(SeekFrom::Start(0))?;
    if is_isobmff && trailing > 0 && trailing < 8 {
        return Ok(Box::new(Limited { file, len: pos }));
    }
    Ok(Box::new(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal M4A-shaped file: ftyp + empty mdat + 3 stray bytes must probe
    /// past the atoms instead of failing with "end of stream".
    #[test]
    fn stray_trailing_bytes_are_ignored_for_isobmff() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 0x14, b'f', b't', b'y', b'p', b'M', b'4', b'A', b' ', 0, 0, 0, 0, b'M', b'4', b'A', b' ']);
        bytes.extend_from_slice(&[0, 0, 0, 8, b'm', b'd', b'a', b't']);
        let clean_len = bytes.len() as u64;
        bytes.extend_from_slice(&[0, 0, 0]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.m4a");
        std::fs::write(&path, &bytes).unwrap();

        use std::io::Read;
        let mut src = open_media_source(&path).unwrap();
        assert_eq!(src.byte_len(), Some(clean_len));
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();
        assert_eq!(out.len() as u64, clean_len);
    }
}
