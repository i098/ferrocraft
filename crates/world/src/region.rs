//! Anvil region files (`.mca`), ported from vanilla 1.8.9 `RegionFile`.
//!
//! A region holds 32x32 chunks. The file starts with two 4096-byte tables: the chunk locations
//! (3-byte sector offset, 1-byte sector count) and the chunk timestamps. Each chunk is a 4-byte
//! big-endian length, a 1-byte compression type (1 gzip, 2 zlib) and the compressed NBT, padded to
//! whole 4096-byte sectors. Chunks are kept as uncompressed NBT bytes; parsing them is not done here.

use std::io::{self, Read, Write};

use flate2::{read::GzDecoder, read::ZlibDecoder, write::ZlibEncoder, Compression};

const SECTOR: usize = 4096;
const CHUNKS: usize = 1024;
/// The sector count is one byte, so one chunk fills at most 255 sectors.
const MAX_SECTORS: usize = 255;

/// One chunk: the `RegionFile` timestamp (seconds) and the uncompressed NBT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub timestamp: u32,
    pub nbt: Vec<u8>,
}

/// The chunks of one region, indexed by `x + z * 32` with region-local `x`, `z` in `0..32`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    chunks: Vec<Option<Chunk>>,
}

impl Default for Region {
    fn default() -> Self {
        Self {
            chunks: vec![None; CHUNKS],
        }
    }
}

fn bad(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn be_u32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn index(x: usize, z: usize) -> usize {
    assert!(
        x < 32 && z < 32,
        "region-local chunk ({x}, {z}) out of 0..32"
    );
    x + z * 32
}

impl Region {
    pub fn chunk(&self, x: usize, z: usize) -> Option<&Chunk> {
        self.chunks[index(x, z)].as_ref()
    }

    pub fn set_chunk(&mut self, x: usize, z: usize, chunk: Option<Chunk>) {
        self.chunks[index(x, z)] = chunk;
    }

    /// Parses a region file. An empty file is an empty region, as vanilla treats a new file.
    /// A chunk that `RegionFile.getChunkDataInputStream` rejects (bad sectors, bad length, unknown
    /// compression) or that does not decompress is missing, as in vanilla; it is not an error.
    pub fn read(file: &[u8]) -> io::Result<Self> {
        let mut region = Self::default();
        if file.is_empty() {
            return Ok(region);
        }
        if file.len() < 2 * SECTOR {
            return Err(bad(format!(
                "region header truncated: {} bytes",
                file.len()
            )));
        }
        // Vanilla pads the file to whole sectors, so a short last sector is valid.
        let file_sectors = file.len().div_ceil(SECTOR);
        for (i, slot) in region.chunks.iter_mut().enumerate() {
            let loc = be_u32(file, i * 4);
            let (first, count) = ((loc >> 8) as usize, (loc & 0xFF) as usize);
            if first < 2 || first + count > file_sectors {
                continue;
            }
            let start = first * SECTOR;
            let Some(len) = file
                .get(start..start + 4)
                .map(|_| be_u32(file, start) as usize)
            else {
                continue;
            };
            if len == 0 || len > count * SECTOR {
                continue;
            }
            let Some(data) = file.get(start + 5..start + 4 + len) else {
                continue;
            };
            let mut nbt = Vec::new();
            let ok = match file[start + 4] {
                1 => GzDecoder::new(data).read_to_end(&mut nbt).is_ok(),
                2 => ZlibDecoder::new(data).read_to_end(&mut nbt).is_ok(),
                _ => false,
            };
            if ok {
                *slot = Some(Chunk {
                    timestamp: be_u32(file, SECTOR + i * 4),
                    nbt,
                });
            }
        }
        Ok(region)
    }

    /// Writes the region as vanilla does: zlib chunks, packed in index order from sector 2.
    pub fn write(&self) -> io::Result<Vec<u8>> {
        let mut out = vec![0u8; 2 * SECTOR];
        for (i, chunk) in self.chunks.iter().enumerate() {
            let Some(chunk) = chunk else { continue };
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(&chunk.nbt)?;
            let data = enc.finish()?;
            let sectors = (data.len() + 5).div_ceil(SECTOR);
            if sectors > MAX_SECTORS {
                return Err(bad(format!(
                    "chunk {i}: {sectors} sectors, max {MAX_SECTORS}"
                )));
            }
            let loc = ((out.len() / SECTOR) as u32) << 8 | sectors as u32;
            out[i * 4..i * 4 + 4].copy_from_slice(&loc.to_be_bytes());
            out[SECTOR + i * 4..SECTOR + i * 4 + 4].copy_from_slice(&chunk.timestamp.to_be_bytes());
            out.extend_from_slice(&(data.len() as u32 + 1).to_be_bytes());
            out.push(2);
            out.extend_from_slice(&data);
            out.resize(out.len().next_multiple_of(SECTOR), 0);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `r.-3.0.mca` of a flat world that the vanilla 1.8.9 server made (`harness/testserver/run.sh`).
    const VANILLA: &[u8] = include_bytes!("../tests/data/r.-3.0.mca");

    #[test]
    fn vanilla_region_round_trips() {
        let region = Region::read(VANILLA).expect("read vanilla region");
        let count = region.chunks.iter().flatten().count();
        assert!(count > 0, "vanilla region has no chunks");
        for c in region.chunks.iter().flatten() {
            assert_eq!(c.nbt[0], 10, "chunk NBT root is not a compound tag");
            assert!(c.timestamp > 0);
        }
        let written = region.write().expect("write region");
        assert_eq!(written.len() % SECTOR, 0);
        assert_eq!(Region::read(&written).expect("read written region"), region);
    }

    #[test]
    fn gzip_chunk_and_empty_file_read() {
        assert_eq!(Region::read(&[]).expect("empty"), Region::default());
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&[10, 0, 0, 0]).expect("gzip");
        let data = gz.finish().expect("gzip");
        let mut file = vec![0u8; 3 * SECTOR];
        file[4 * 33..4 * 34].copy_from_slice(&(2u32 << 8 | 1).to_be_bytes());
        file[SECTOR + 4 * 33..SECTOR + 4 * 34].copy_from_slice(&7u32.to_be_bytes());
        file[2 * SECTOR..2 * SECTOR + 4].copy_from_slice(&(data.len() as u32 + 1).to_be_bytes());
        file[2 * SECTOR + 4] = 1;
        file[2 * SECTOR + 5..2 * SECTOR + 5 + data.len()].copy_from_slice(&data);
        let region = Region::read(&file).expect("read gzip region");
        assert_eq!(
            region.chunk(1, 1),
            Some(&Chunk {
                timestamp: 7,
                nbt: vec![10, 0, 0, 0]
            })
        );
    }

    #[test]
    fn chunks_past_a_truncated_end_are_missing() {
        let full = Region::read(VANILLA).expect("read vanilla region");
        let cut = Region::read(&VANILLA[..VANILLA.len() / 2]).expect("read truncated region");
        let kept = cut.chunks.iter().flatten().count();
        assert!(kept > 0 && kept < full.chunks.iter().flatten().count());
        for (c, f) in cut.chunks.iter().zip(&full.chunks) {
            assert!(c.is_none() || c == f, "a kept chunk changed");
        }
        assert!(
            Region::read(&VANILLA[..SECTOR]).is_err(),
            "a short header is an error"
        );
    }
}
