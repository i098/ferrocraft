//! Anvil chunk columns of the integrated server: reading `AnvilChunkLoader.readChunkFromNBT` data
//! and writing the `S21PacketChunkData` payload.

use std::io;

use ferrocraft_protocol::{
    nbt::{Compound, Nbt, Tag},
    Reader, Wire,
};

use super::{bad, LevelInfo, World};

pub(super) fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.iter().find(|(k, _)| k == key).map(|(_, t)| t)
}

/// One section of an Anvil chunk, as `ExtendedBlockStorage` holds it.
struct Section {
    y: u8,
    /// `id << 4 | meta`, indexed `y << 8 | z << 4 | x`.
    blocks: Vec<u16>,
    block_light: Vec<u8>,
    sky_light: Vec<u8>,
}

/// The block part of an Anvil chunk (`AnvilChunkLoader.readChunkFromNBT`).
pub(super) struct Column {
    sections: Vec<Section>,
    biomes: Vec<u8>,
}

fn bytes(c: &Compound, key: &str, len: usize) -> io::Result<Vec<u8>> {
    match get(c, key) {
        Some(Tag::ByteArray(b)) if b.len() == len => Ok(b.iter().map(|&v| v as u8).collect()),
        _ => Err(bad(format!("chunk section: bad {key}"))),
    }
}

fn nibble(a: &[u8], i: usize) -> u16 {
    u16::from(a[i >> 1] >> ((i & 1) * 4) & 0xf)
}

impl Column {
    pub(super) fn parse(nbt: &[u8]) -> io::Result<Self> {
        let nbt = Nbt::read(&mut Reader::new(nbt)).map_err(|e| bad(format!("chunk: {e:?}")))?;
        let Some(Tag::Compound(level)) = get(&nbt.root, "Level") else {
            return Err(bad("chunk: no Level compound".into()));
        };
        let mut sections = Vec::new();
        if let Some(Tag::List(list)) = get(level, "Sections") {
            for s in list {
                let Tag::Compound(s) = s else { continue };
                let Some(Tag::Byte(y)) = get(s, "Y") else {
                    return Err(bad("chunk section: no Y".into()));
                };
                let ids = bytes(s, "Blocks", 4096)?;
                let data = bytes(s, "Data", 2048)?;
                let add = bytes(s, "Add", 2048).ok();
                let blocks = (0..4096)
                    .map(|i| {
                        let high = add.as_deref().map_or(0, |a| nibble(a, i));
                        (u16::from(ids[i]) | high << 8) << 4 | nibble(&data, i)
                    })
                    .collect();
                sections.push(Section {
                    y: *y as u8,
                    blocks,
                    block_light: bytes(s, "BlockLight", 2048)?,
                    sky_light: bytes(s, "SkyLight", 2048)?,
                });
            }
        }
        sections.retain(|s| s.y < 16);
        sections.sort_by_key(|s| s.y);
        let biomes = bytes(level, "Biomes", 256).unwrap_or_else(|_| vec![0; 256]);
        Ok(Self { sections, biomes })
    }

    /// `S21PacketChunkData.func_179756_a` for a full overworld chunk: the bitmask of the sections
    /// that hold a block, then their blocks, block light, sky light and the biomes.
    pub(super) fn packet_data(&self) -> (u16, Vec<u8>) {
        let used: Vec<&Section> = self
            .sections
            .iter()
            .filter(|s| s.blocks.iter().any(|&b| b >> 4 != 0))
            .collect();
        let mask = used.iter().fold(0u16, |m, s| m | 1 << s.y);
        let mut out = Vec::with_capacity(used.len() * (8192 + 4096) + 256);
        for s in &used {
            out.extend(s.blocks.iter().flat_map(|b| b.to_le_bytes()));
        }
        for s in &used {
            out.extend_from_slice(&s.block_light);
        }
        for s in &used {
            out.extend_from_slice(&s.sky_light);
        }
        out.extend_from_slice(&self.biomes);
        (mask, out)
    }

    /// The highest non-air block in column `x`, `z` (chunk-local).
    pub(super) fn top_block(&self, x: usize, z: usize) -> Option<i32> {
        self.sections.iter().rev().find_map(|s| {
            (0..16)
                .rev()
                .find(|y| s.blocks[y << 8 | z << 4 | x] >> 4 != 0)
                .map(|y| i32::from(s.y) * 16 + y as i32)
        })
    }

    /// `ChunkProviderFlat.provideChunk` for the default `FlatGeneratorInfo`
    /// (`3;7,2*3,2;1;village`): bedrock, two dirt, grass, plains biome, sky light above.
    /// shortcut: ignores `generatorOptions` and the village; parse them with Customize (#1064).
    fn flat() -> Self {
        let mut blocks = vec![0u16; 4096];
        for (y, id) in [7u16, 3, 3, 2].into_iter().enumerate() {
            blocks[y << 8..(y + 1) << 8].fill(id << 4);
        }
        let mut sky_light = vec![0xffu8; 2048];
        sky_light[..4 << 7].fill(0);
        Self {
            sections: vec![Section {
                y: 0,
                blocks,
                block_light: vec![0; 2048],
                sky_light,
            }],
            biomes: vec![1; 256],
        }
    }
}

impl LevelInfo {
    pub(super) fn game_rule(&self, rule: &str) -> Option<&str> {
        match self.get("GameRules") {
            Some(Tag::Compound(rules)) => match get(rules, rule) {
                Some(Tag::String(v)) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }
}

impl World {
    /// The chunk at chunk coordinates `x`, `z`: from its region, else generated.
    /// shortcut: only `flat` worlds generate; other types send no chunk until their
    /// `ChunkProviderGenerate` port lands. Generated chunks are not saved (deterministic).
    pub(super) fn column(&self, x: i32, z: i32) -> io::Result<Option<Column>> {
        let name = format!("r.{}.{}.mca", x >> 5, z >> 5);
        let stored = self
            .regions
            .iter()
            .find(|(p, _)| p.file_name().is_some_and(|n| n == name.as_str()))
            .and_then(|(_, region)| region.chunk((x & 31) as usize, (z & 31) as usize))
            .map(|c| Column::parse(&c.nbt))
            .transpose()?;
        let flat = matches!(self.info.get("generatorName"), Some(Tag::String(s)) if s == "flat");
        Ok(stored.or_else(|| flat.then(Column::flat)))
    }

    pub(super) fn top_block(&self, x: i32, z: i32) -> Option<i32> {
        self.column(x >> 4, z >> 4)
            .ok()
            .flatten()?
            .top_block((x & 15) as usize, (z & 15) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;

    fn section(y: i8) -> Tag {
        let mut blocks = vec![0i8; 4096];
        let mut data = vec![0i8; 2048];
        let mut add = vec![0i8; 2048];
        // (1, 2, 3): id 0x1A5 meta 7 (odd index: high nibbles); (0, 15, 0): stone.
        let i = 2 << 8 | 3 << 4 | 1;
        blocks[i] = 0xA5u8 as i8;
        data[i >> 1] = 0x70;
        add[i >> 1] = 0x10;
        blocks[15 << 8] = 1;
        let light = |v: u8| Tag::ByteArray(vec![v as i8; 2048]);
        Tag::Compound(vec![
            ("Y".into(), Tag::Byte(y)),
            ("Blocks".into(), Tag::ByteArray(blocks)),
            ("Data".into(), Tag::ByteArray(data)),
            ("Add".into(), Tag::ByteArray(add)),
            ("BlockLight".into(), light(0x21)),
            ("SkyLight".into(), light(0xf3)),
        ])
    }

    #[test]
    fn anvil_chunk_decodes_on_the_client_path() {
        let empty = Tag::Compound(vec![
            ("Y".into(), Tag::Byte(0)),
            ("Blocks".into(), Tag::ByteArray(vec![0; 4096])),
            ("Data".into(), Tag::ByteArray(vec![0; 2048])),
            ("BlockLight".into(), Tag::ByteArray(vec![0; 2048])),
            ("SkyLight".into(), Tag::ByteArray(vec![0; 2048])),
        ]);
        let level = vec![
            ("Sections".into(), Tag::List(vec![section(4), empty])),
            ("Biomes".into(), Tag::ByteArray(vec![6; 256])),
        ];
        let nbt = Nbt {
            name: String::new(),
            root: vec![("Level".into(), Tag::Compound(level))],
        };
        let mut raw = Vec::new();
        nbt.write(&mut raw);
        let column = Column::parse(&raw).unwrap();
        let (mask, data) = column.packet_data();
        assert_eq!(mask, 1 << 4, "the all-air section 0 is left out");
        let (chunk, used) = Chunk::decode(0, 0, mask, &data, true, true).unwrap();
        assert_eq!(used, data.len());
        assert_eq!(chunk.block(1, 64 + 2, 3), 0x1A5 << 4 | 7);
        assert_eq!(chunk.block(0, 64 + 15, 0), 1 << 4);
        assert_eq!(chunk.block(1, 2, 3), 0);
        assert_eq!(column.top_block(0, 0), Some(79));
        assert_eq!(column.top_block(5, 5), None);
    }

    #[test]
    fn flat_column_is_bedrock_dirt_grass() {
        let (mask, data) = Column::flat().packet_data();
        let (chunk, _) = Chunk::decode(0, 0, mask, &data, true, true).unwrap();
        let ids: Vec<u16> = (0..5).map(|y| chunk.block(7, y, 9) >> 4).collect();
        assert_eq!(ids, [7, 3, 3, 2, 0]);
        assert_eq!(Column::flat().top_block(15, 15), Some(3));
    }
}
