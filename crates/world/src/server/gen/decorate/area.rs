//! The world view of population: the raw generated chunks around the populated one, with the
//! `World` queries that vanilla 1.8.9 features read.

use std::collections::HashMap;

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::{
    super::{noise::Generator, structure::Blocks},
    biome,
    block::{self, Mat},
};
use crate::server::gen::noise::simplex::Perlin;

/// One generated chunk before it is lit: the primer blocks (`x << 12 | z << 8 | y`, `NULL` as
/// air already replaced), its biomes (`z << 4 | x`), its tile entities and whether
/// `populate` ran for it.
pub(crate) struct Raw {
    pub(crate) blocks: Box<[u16; 65536]>,
    pub(crate) biomes: [u8; 256],
    pub(crate) tiles: Vec<Compound>,
    /// Entities that structures add (villagers, the witch, guardians).
    pub(crate) entities: Vec<Compound>,
    pub(crate) populated: bool,
}

/// The raw chunks of the world. A read or write in a chunk that is not there generates it, as
/// `World.getChunkFromChunkCoords` does (vanilla can then also populate it; this does not).
pub(crate) struct Area<'a> {
    pub(crate) chunks: &'a mut HashMap<(i32, i32), Raw>,
    pub(crate) generator: &'a Generator,
    /// `BiomeGenBase.temperatureNoise`.
    pub(crate) temperature: &'a Perlin,
}

impl Raw {
    pub(crate) fn new(generator: &Generator, cx: i32, cz: i32) -> Self {
        let (mut blocks, biomes) = generator.chunk(cx, cz);
        for b in blocks.iter_mut() {
            if *b == super::super::noise::NULL {
                *b = 0;
            }
        }
        Self {
            blocks,
            biomes,
            tiles: Vec::new(),
            entities: Vec::new(),
            populated: false,
        }
    }
}

fn index([x, y, z]: [i32; 3]) -> usize {
    ((x & 15) << 12 | (z & 15) << 8 | y) as usize
}

impl Area<'_> {
    pub(crate) fn chunk(&mut self, cx: i32, cz: i32) -> &mut Raw {
        let generator = self.generator;
        self.chunks
            .entry((cx, cz))
            .or_insert_with(|| Raw::new(generator, cx, cz))
    }

    fn peek(&self, cx: i32, cz: i32) -> Option<&Raw> {
        self.chunks.get(&(cx, cz))
    }

    /// `World.getBlockState`: air outside `0..256` and in a chunk that is not made yet.
    /// shortcut: a read does not generate the chunk (it needs `&mut`); only a write does.
    pub(crate) fn block(&self, p: [i32; 3]) -> u16 {
        if !(0..256).contains(&p[1]) {
            return 0;
        }
        self.peek(p[0] >> 4, p[2] >> 4)
            .map_or(0, |c| c.blocks[index(p)])
    }

    /// `World.setBlockState`; a write outside `0..256` does nothing.
    /// When the block id changes, the old block's tile entity goes, `Block.breakBlock` of
    /// leaves and logs marks the leaves around for a decay check (`Chunk.setBlockState`) and
    /// the new block's `onBlockAdded` runs.
    pub(crate) fn put(&mut self, p: [i32; 3], state: u16) {
        if !(0..256).contains(&p[1]) {
            return;
        }
        let c = self.chunk(p[0] >> 4, p[2] >> 4);
        let old = std::mem::replace(&mut c.blocks[index(p)], state);
        if old >> 4 == state >> 4 {
            return;
        }
        if !c.tiles.is_empty() {
            c.tiles.retain(|t| !at(t, p));
        }
        match old >> 4 {
            18 | 161 => self.check_decay(p, 1),
            17 | 162 => self.check_decay(p, 4),
            _ => {}
        }
        super::added::added(self, p, state);
    }

    /// `BlockLeaves.breakBlock` (`i` 1) and `BlockLog.breakBlock` (`i` 4): the leaves within `i`
    /// get `CHECK_DECAY` (meta bit 8) when the chunks within `i + 1` are there.
    fn check_decay(&mut self, [x, y, z]: [i32; 3], i: i32) {
        if !self.loaded([x, y, z], i + 1) {
            return;
        }
        for dx in -i..=i {
            for dy in -i..=i {
                for dz in -i..=i {
                    let q = [x + dx, y + dy, z + dz];
                    let s = self.block(q);
                    if block::material(s) == Mat::Foliage && s & 8 == 0 {
                        self.put(q, s | 8);
                    }
                }
            }
        }
    }

    /// `World.isAreaLoaded(p, r)`: the chunks within `r` blocks of `p` are there.
    pub(crate) fn loaded(&self, [x, y, z]: [i32; 3], r: i32) -> bool {
        y + r >= 0
            && y - r < 256
            && ((x - r) >> 4..=(x + r) >> 4)
                .all(|cx| ((z - r) >> 4..=(z + r) >> 4).all(|cz| self.peek(cx, cz).is_some()))
    }

    /// `World.isAirBlock`.
    pub(crate) fn air(&self, p: [i32; 3]) -> bool {
        block::material(self.block(p)) == Mat::Air
    }

    /// `World.getBiomeGenForCoords`.
    pub(crate) fn biome(&self, x: i32, z: i32) -> u8 {
        self.peek(x >> 4, z >> 4)
            .map_or(1, |c| c.biomes[((z & 15) << 4 | (x & 15)) as usize])
    }

    /// `World.getHeight(pos).getY()`: one above the top block with a light opacity.
    pub(crate) fn height(&self, x: i32, z: i32) -> i32 {
        (0..256)
            .rev()
            .find(|&y| block::opacity(self.block([x, y, z])) != 0)
            .map_or(0, |y| y + 1)
    }

    /// `World.getPrecipitationHeight(pos).getY()`: one above the top block that blocks movement
    /// or is a liquid.
    pub(crate) fn precipitation_height(&self, x: i32, z: i32) -> i32 {
        (0..256)
            .rev()
            .find(|&y| {
                let m = block::material(self.block([x, y, z]));
                m.blocks_movement() || m.is_liquid()
            })
            .map_or(-1, |y| y + 1)
    }

    /// `World.getTopSolidOrLiquidBlock(pos).getY()`: one above the top block that blocks
    /// movement and is not leaves.
    pub(crate) fn top_solid(&self, x: i32, z: i32) -> i32 {
        (0..256)
            .rev()
            .find(|&y| {
                let m = block::material(self.block([x, y, z]));
                m.blocks_movement() && m != Mat::Foliage
            })
            .map_or(0, |y| y + 1)
    }

    /// `World.canSeeSky`: at or above the height map.
    pub(crate) fn sees_sky(&self, [x, y, z]: [i32; 3]) -> bool {
        y >= self.height(x, z)
    }

    /// `World.getLight(pos)`: the stored sky and block light, as plants check it.
    /// The sky light is 15 where the column is open. Below, it is the column value
    /// (`Chunk.relightBlock`), and sideways light only where `World.checkLight` could run (the
    /// chunks within 17 blocks are there).
    /// shortcut: sky light falls one per block sideways from the nearest open column and block
    /// light one per block from the nearest emitter, both through walls; port the vanilla light
    /// engine if a plant or freeze test needs walls.
    pub(crate) fn light(&self, p: [i32; 3]) -> i32 {
        if self.sees_sky(p) {
            return 15;
        }
        let column = self.column_light(p);
        let sky = if self.loaded(p, 17) {
            self.sky_light(p).max(column)
        } else {
            column
        };
        sky.max(self.block_light(p))
    }

    /// `Chunk.relightBlock`: the sky light down the column, less each block's opacity and one
    /// per block below the first that has one.
    fn column_light(&self, [x, y, z]: [i32; 3]) -> i32 {
        let mut l = 15;
        for b in (y..self.height(x, z)).rev() {
            let k = block::opacity(self.block([x, b, z]));
            l -= if k == 0 && l != 15 { 1 } else { k };
            if l <= 0 {
                return 0;
            }
        }
        l
    }

    /// `World.getLightFor(SKY, pos)`: 15 where the column is open (the `dx = dz = 0` case).
    pub(crate) fn sky_light(&self, [x, y, z]: [i32; 3]) -> i32 {
        let mut best = 0;
        for dx in -14i32..=14 {
            for dz in -14i32..=14 {
                let d = dx.abs() + dz.abs();
                if 15 - d > best && y >= self.height(x + dx, z + dz) {
                    best = 15 - d;
                }
            }
        }
        best
    }

    /// The block light at `p` (`EnumSkyBlock.BLOCK`).
    pub(crate) fn block_light(&self, [x, y, z]: [i32; 3]) -> i32 {
        let mut best = 0;
        for dx in -14i32..=14 {
            for dy in -14i32..=14 {
                for dz in -14i32..=14 {
                    let d = dx.abs() + dy.abs() + dz.abs();
                    if d > 14 || 15 - d <= best {
                        continue;
                    }
                    let l = block::light(self.block([x + dx, y + dy, z + dz]));
                    best = best.max(l - d);
                }
            }
        }
        best
    }

    /// `BiomeGenBase.getFloatTemperature(pos)` of the biome at `p`.
    pub(crate) fn temperature(&self, [x, y, z]: [i32; 3]) -> f32 {
        let t = biome::info(self.biome(x, z)).temperature;
        if y > 64 {
            let f = (self.temperature.at(f64::from(x) / 8.0, f64::from(z) / 8.0) * 4.0) as f32;
            t - (f + y as f32 - 64.0) * 0.05 / 30.0
        } else {
            t
        }
    }

    /// Adds a tile entity compound (with its `x`, `y`, `z` and `id`) to the chunk at `p`.
    pub(crate) fn tile(&mut self, p: [i32; 3], nbt: Compound) {
        let c = self.chunk(p[0] >> 4, p[2] >> 4);
        c.tiles.retain(|t| !at(t, p));
        c.tiles.push(nbt);
    }
}

/// Whether tile entity `t` is at `p`.
fn at(t: &Compound, p: [i32; 3]) -> bool {
    ["x", "y", "z"]
        .iter()
        .zip(p)
        .all(|(k, v)| t.iter().any(|(n, tag)| n == k && *tag == Tag::Int(v)))
}

impl Blocks for Area<'_> {
    fn get(&self, p: [i32; 3]) -> u16 {
        self.block(p)
    }

    fn set(&mut self, p: [i32; 3], state: u16) {
        self.put(p, state);
    }

    fn set_tile(&mut self, p: [i32; 3], tile: Compound) {
        self.tile(p, tile);
    }

    fn spawn(&mut self, entity: Compound) {
        let pos = entity.iter().find_map(|(k, t)| match t {
            Tag::List(l) if k == "Pos" => Some(l),
            _ => None,
        });
        let coord = |i: usize| match pos.and_then(|l| l.get(i)) {
            Some(Tag::Double(v)) => v.floor() as i32 >> 4,
            _ => 0,
        };
        let (cx, cz) = (coord(0), coord(2));
        self.chunk(cx, cz).entities.push(entity);
    }
}
