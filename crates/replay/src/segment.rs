//! Segment files: encoded packets of all streams, as they come from the encoders.
//!
//! Layout: the magic `CAPSEG1\0`, then records of
//! `stream u8 | flags u8 | pts i64 | dts i64 | duration i64 | size u32 | data`, little endian.
//! A record cut short at the end (the file is still being written) is ignored by the reader.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use ffmpeg_next::Packet;

const MAGIC: &[u8; 8] = b"CAPSEG1\0";
const HEADER: usize = 1 + 1 + 8 + 8 + 8 + 4;
const FLAG_KEY: u8 = 1;
/// Larger packets would mean a broken file; real ones stay far below.
const MAX_PACKET: u32 = 64 * 1024 * 1024;

/// One stored packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub stream: u8,
    pub key: bool,
    pub pts: i64,
    pub dts: i64,
    pub duration: i64,
    pub data: Vec<u8>,
}

impl Record {
    pub fn to_packet(&self) -> Packet {
        let mut packet = Packet::copy(&self.data);
        packet.set_pts(Some(self.pts));
        packet.set_dts(Some(self.dts));
        packet.set_duration(self.duration);
        if self.key {
            packet.set_flags(ffmpeg_next::packet::Flags::KEY);
        }
        packet
    }
}

/// Appends packets to a segment file.
pub struct SegmentWriter {
    path: PathBuf,
    out: BufWriter<File>,
}

impl SegmentWriter {
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
        out.write_all(MAGIC)?;
        Ok(Self {
            path: path.to_path_buf(),
            out,
        })
    }

    pub fn write(&mut self, stream: u8, packet: &Packet) -> io::Result<()> {
        let data = packet.data().unwrap_or(&[]);
        let pts = packet.pts().or(packet.dts()).unwrap_or(0);
        let mut header = [0u8; HEADER];
        header[0] = stream;
        header[1] = if packet.is_key() { FLAG_KEY } else { 0 };
        header[2..10].copy_from_slice(&pts.to_le_bytes());
        header[10..18].copy_from_slice(&packet.dts().unwrap_or(pts).to_le_bytes());
        header[18..26].copy_from_slice(&packet.duration().to_le_bytes());
        header[26..30].copy_from_slice(&(data.len() as u32).to_le_bytes());
        self.out.write_all(&header)?;
        self.out.write_all(data)
    }

    /// Pushes buffered bytes to the file so readers see them.
    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Reads every complete record of a segment file.
pub fn read_segment(path: &Path) -> io::Result<Vec<Record>> {
    let mut input = BufReader::new(File::open(path)?);
    let mut magic = [0u8; 8];
    input.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a segment file",
        ));
    }
    let mut records = Vec::new();
    loop {
        let mut header = [0u8; HEADER];
        if !read_full(&mut input, &mut header)? {
            break;
        }
        let num = |range: std::ops::Range<usize>| {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&header[range]);
            i64::from_le_bytes(bytes)
        };
        let mut size = [0u8; 4];
        size.copy_from_slice(&header[26..30]);
        let size = u32::from_le_bytes(size);
        if size > MAX_PACKET {
            break;
        }
        let mut data = vec![0u8; size as usize];
        if !read_full(&mut input, &mut data)? {
            break;
        }
        records.push(Record {
            stream: header[0],
            key: header[1] & FLAG_KEY != 0,
            pts: num(2..10),
            dts: num(10..18),
            duration: num(18..26),
            data,
        });
    }
    Ok(records)
}

/// Fills `buf`; `false` when the file ends first.
fn read_full(input: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match input.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(n) => filled += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(data: &[u8], pts: i64, key: bool) -> Packet {
        let mut p = Packet::copy(data);
        p.set_pts(Some(pts));
        p.set_dts(Some(pts - 1));
        p.set_duration(3);
        if key {
            p.set_flags(ffmpeg_next::packet::Flags::KEY);
        }
        p
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seg-00000001.bin");
        let mut w = SegmentWriter::create(&path).unwrap();
        w.write(0, &packet(&[1, 2, 3], 10, true)).unwrap();
        w.write(2, &packet(&[], 11, false)).unwrap();
        w.flush().unwrap();
        let records = read_segment(&path).unwrap();
        assert_eq!(
            records,
            vec![
                Record {
                    stream: 0,
                    key: true,
                    pts: 10,
                    dts: 9,
                    duration: 3,
                    data: vec![1, 2, 3]
                },
                Record {
                    stream: 2,
                    key: false,
                    pts: 11,
                    dts: 10,
                    duration: 3,
                    data: vec![]
                },
            ]
        );
        let p = records[0].to_packet();
        assert_eq!((p.pts(), p.dts(), p.is_key()), (Some(10), Some(9), true));
    }

    #[test]
    fn a_cut_record_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seg.bin");
        let mut w = SegmentWriter::create(&path).unwrap();
        w.write(0, &packet(&[7; 100], 1, true)).unwrap();
        w.write(0, &packet(&[8; 100], 2, false)).unwrap();
        w.flush().unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(len - 50).unwrap();
        assert_eq!(read_segment(&path).unwrap().len(), 1);
    }

    #[test]
    fn foreign_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.bin");
        std::fs::write(&path, b"hello world").unwrap();
        assert!(read_segment(&path).is_err());
    }
}
