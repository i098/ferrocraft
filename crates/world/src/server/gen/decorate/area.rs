//! The world view of population: the raw generated chunks around the populated one, with the
//! `World` queries that vanilla 1.8.9 features read.

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::{
    super::{noise::Generator, structure::Blocks},
    biome,
    block::{self, Mat},
    light::Kind,
};
use crate::server::gen::noise::simplex::Perlin;

/// A map keyed by chunk coordinates. Population and light read it for each block, so it uses
/// [`ChunkHash`] and not SipHash.
pub(crate) type ChunkMap<V> = HashMap<(i32, i32), V, BuildHasherDefault<ChunkHash>>;

/// The FxHash step (rotate, xor, multiply) for chunk keys: they come from the game, not from a
/// peer, so they need no protection against chosen collisions.
#[derive(Default)]
pub(crate) struct ChunkHash(u64);

impl Hasher for ChunkHash {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_i32(&mut self, v: i32) {
        self.write_u64(u64::from(v as u32));
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// One generated chunk: the primer blocks (`x << 12 | z << 8 | y`, `NULL` as air already
/// replaced), its biomes (`z << 4 | x`), its tile entities, whether `populate` ran for it, and
/// its vanilla light state (`Chunk.storageArrays`, `heightMap`, sky and block light).
pub(crate) struct Raw {
    pub(crate) blocks: Box<[u16; 65536]>,
    pub(crate) biomes: [u8; 256],
    pub(crate) tiles: Vec<Compound>,
    /// Entities that structures add (villagers, the witch, guardians).
    pub(crate) entities: Vec<Compound>,
    pub(crate) populated: bool,
    /// Bit `i` set when section `i` exists.
    pub(super) sections: u16,
    /// `Chunk.heightMap` (`z << 4 | x`).
    pub(super) height: [i32; 256],
    /// `Chunk.heightMapMinimum`: the lowest height map value; a raise does not lift it.
    pub(super) lowest: i32,
    /// Sand and gravel with a scheduled tick (`onBlockAdded`): `NextTickListEntry.tickEntryID`,
    /// the position and the block id.
    pub(super) falls: Vec<(u64, [i32; 3], u16)>,
    pub(super) sky: Box<[u8; 65536]>,
    pub(super) glow: Box<[u8; 65536]>,
}

/// The raw chunks of the world. A read or write in a chunk that is not there generates it, as
/// `World.getChunkFromChunkCoords` does (vanilla can then also populate it; this does not).
pub(crate) struct Area<'a> {
    pub(crate) chunks: &'a mut ChunkMap<Raw>,
    pub(crate) generator: &'a Generator,
    /// `BiomeGenBase.temperatureNoise`.
    pub(crate) temperature: &'a Perlin,
    /// `World.scheduledUpdatesAreImmediate`: a spring's `forceBlockUpdateTick` runs.
    pub(crate) immediate: bool,
}

impl Raw {
    pub(crate) fn new(generator: &Generator, cx: i32, cz: i32) -> Self {
        let (mut blocks, biomes) = generator.chunk(cx, cz);
        for b in blocks.iter_mut() {
            if *b == super::super::noise::NULL {
                *b = 0;
            }
        }
        Self::from_blocks(blocks, biomes)
    }

    /// A chunk of `blocks` as `ChunkProviderGenerate.provideChunk` makes it: not populated,
    /// lit down each column only.
    pub(crate) fn from_blocks(blocks: Box<[u16; 65536]>, biomes: [u8; 256]) -> Self {
        let mut raw = Self {
            blocks,
            biomes,
            tiles: Vec::new(),
            entities: Vec::new(),
            populated: false,
            sections: 0,
            height: [0; 256],
            lowest: i32::MAX,
            falls: Vec::new(),
            sky: Box::new([0; 65536]),
            glow: Box::new([0; 65536]),
        };
        raw.fill_sections();
        raw.sky_map();
        raw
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

    pub(super) fn peek(&self, cx: i32, cz: i32) -> Option<&Raw> {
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
    /// leaves and logs marks the leaves around for a decay check, the chunk height map and
    /// column light update (`Chunk.setBlockState`), the new block's `onBlockAdded` runs and
    /// `World.checkLight` runs when the light opacity or emission changed.
    pub(crate) fn put(&mut self, p: [i32; 3], state: u16) {
        if !(0..256).contains(&p[1]) {
            return;
        }
        let c = self.chunk(p[0] >> 4, p[2] >> 4);
        let old = std::mem::replace(&mut c.blocks[index(p)], state);
        if old >> 4 == state >> 4 {
            return;
        }
        let fresh = !c.has_section(p[1]);
        if fresh {
            c.sections |= 1 << (p[1] >> 4);
        }
        let fresh = fresh && p[1] >= c.height[((p[2] & 15) << 4 | (p[0] & 15)) as usize];
        if !c.tiles.is_empty() {
            c.tiles.retain(|t| !at(t, p));
        }
        match old >> 4 {
            18 | 161 => self.check_decay(p, 1),
            17 | 162 => self.check_decay(p, 4),
            _ => {}
        }
        self.chunk_light(p, state, fresh);
        super::added::added(self, p, state);
        if block::opacity(old) != block::opacity(state) || block::light(old) != block::light(state)
        {
            self.check_light(p);
        }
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

    /// `WorldServer.tickUpdates` on the world ticks after the loads: `BlockFalling.updateTick`
    /// of the first `cap` sand and gravel ticks that population scheduled, in schedule order
    /// (vanilla runs 1000 a tick). A block over an open cell drops at once to the floor when
    /// the chunks within 32 blocks are not all there; else it becomes a falling entity and
    /// leaves air.
    /// shortcut: ticks past `cap` are dropped (vanilla keeps them for later ticks), the falling
    /// entity is not saved and the neighbour updates of the removal are not sent.
    pub(crate) fn tick_falls(&mut self, cap: usize) {
        let mut falls: Vec<_> = self
            .chunks
            .values_mut()
            .flat_map(|c| std::mem::take(&mut c.falls))
            .collect();
        falls.sort_unstable_by_key(|&(tick, ..)| tick);
        falls.truncate(cap);
        let open = |a: &Self, q| {
            let s = a.block(q);
            block::id(s) == 51 || matches!(block::material(s), Mat::Air | Mat::Water | Mat::Lava)
        };
        for (_, p @ [x, y, z], id) in falls {
            if block::id(self.block(p)) != id || !open(self, [x, y - 1, z]) {
                continue;
            }
            let instant = !self.loaded(p, 32);
            self.put(p, 0);
            if instant {
                let mut b = y - 1;
                while open(self, [x, b, z]) && b > 0 {
                    b -= 1;
                }
                if b > 0 {
                    self.put([x, b + 1, z], id << 4);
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

    /// `World.getHeight(pos).getY()`: the height map, 0 in a chunk that is not there.
    pub(crate) fn height(&self, x: i32, z: i32) -> i32 {
        self.peek(x >> 4, z >> 4)
            .map_or(0, |c| c.height[((z & 15) << 4 | (x & 15)) as usize])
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

    /// `World.getLightFor(BLOCK, p)`.
    pub(crate) fn block_light(&self, p: [i32; 3]) -> i32 {
        self.light_for(Kind::Block, p)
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
