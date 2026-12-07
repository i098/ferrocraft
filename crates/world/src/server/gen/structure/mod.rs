//! Structures, ported from vanilla 1.8.9 `MapGenStructure` and its kinds: `MapGenMineshaft`,
//! `MapGenVillage`, `MapGenStronghold`, `MapGenScatteredFeature` and `StructureOceanMonument`.
//!
//! Vanilla finds the structure starts while it provides chunks and places their blocks while
//! it populates them. The starts depend only on the seed and the biomes, so [`Structures`]
//! finds them on demand when a chunk is populated.

mod loot;
mod mineshaft;
mod monument;
mod piece;
mod stronghold;
mod temple;
#[cfg(test)]
mod tests;
mod village;

use std::{cell::RefCell, collections::HashMap};

use ferrocraft_protocol::nbt::Compound;

use super::{layer, WorldType};
use crate::server::JavaRandom;
use piece::BBox;

/// World block access for population: states are `id << 4 | meta` at world coordinates.
pub trait Blocks {
    fn get(&self, p: [i32; 3]) -> u16;
    fn set(&mut self, p: [i32; 3], state: u16);
    /// Stores the tile entity `tile` (with its `id`, `x`, `y` and `z`) at `p`.
    fn set_tile(&mut self, p: [i32; 3], tile: Compound);
    /// Adds the entity `entity` (Anvil entity NBT with `id` and `Pos`) to the world.
    fn spawn(&mut self, entity: Compound);
}

/// `MapGenBase.range` for structures: starts are found this many chunks around a chunk.
const RANGE: i32 = 8;

/// The seed and biomes the structure starts read.
struct Ctx {
    pub seed: i64,
    pub world_type: WorldType,
}

impl Ctx {
    /// `World.getStructureRandom` (`setRandomSeed`).
    pub fn structure_random(&self, a: i32, b: i32, salt: i32) -> JavaRandom {
        let s = i64::from(a)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(b).wrapping_mul(132_897_987_541))
            .wrapping_add(self.seed)
            .wrapping_add(i64::from(salt));
        JavaRandom::new(s as u64)
    }

    /// The 1:1 biome id at block (`x`, `z`): `WorldChunkManager.getBiomeGenerator`.
    pub fn biome_at(&self, x: i32, z: i32) -> u8 {
        layer::biomes_for_chunk(self.seed, self.world_type, x >> 4, z >> 4)
            [((z & 15) << 4 | (x & 15)) as usize]
    }

    /// The 1:4 biome ids of the cells `x0..=x1`, `z0..=z1` of block area (`x` ± `r`, `z` ± `r`).
    fn cells(&self, x: i32, z: i32, r: i32) -> (i32, i32, i32, i32, Vec<u8>) {
        let (x0, z0) = ((x - r) >> 2, (z - r) >> 2);
        let (w, h) = (((x + r) >> 2) - x0 + 1, ((z + r) >> 2) - z0 + 1);
        (
            x0,
            z0,
            w,
            h,
            layer::biomes_for_area(self.seed, self.world_type, x0, z0, w, h),
        )
    }

    /// `WorldChunkManager.areBiomesViable`.
    pub fn biomes_viable(&self, x: i32, z: i32, r: i32, allowed: &[u8]) -> bool {
        self.cells(x, z, r).4.iter().all(|b| allowed.contains(b))
    }

    /// `WorldChunkManager.findBiomePosition`: a random cell of an `allowed` biome, as a block
    /// position.
    pub fn find_biome(
        &self,
        x: i32,
        z: i32,
        r: i32,
        allowed: &[u8],
        rand: &mut JavaRandom,
    ) -> Option<[i32; 2]> {
        let (x0, z0, w, _, ids) = self.cells(x, z, r);
        let mut found = None;
        let mut n = 0;
        for (i, b) in ids.iter().enumerate() {
            let i = i as i32;
            if allowed.contains(b) && (found.is_none() || rand.next_int(n + 1) == 0) {
                found = Some([(x0 + i % w) << 2, (z0 + i / w) << 2]);
                n += 1;
            }
        }
        found
    }
}

/// A `StructureStart` of one kind.
trait Start {
    fn bb(&self) -> BBox;
    /// `isSizeableStructure`.
    fn valid(&self) -> bool {
        true
    }
    /// `generateStructure` for chunk (`cx`, `cz`) whose populate area is `clip`; pieces that
    /// report failure are dropped. False when the start skips the chunk (a monument does each
    /// chunk once).
    fn generate(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        chunk: (i32, i32),
    ) -> bool;
}

/// The structure kinds in vanilla's populate order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Mineshaft,
    Village,
    Stronghold,
    Temple,
    Monument,
}

type StartMap = HashMap<(i32, i32), Option<Box<dyn Start>>>;

/// The structure starts of one world, found when a chunk near them is populated.
pub struct Structures {
    ctx: Ctx,
    /// `MapGenStronghold.structureCoords`, found on first use.
    strongholds: Option<Vec<(i32, i32)>>,
    starts: RefCell<HashMap<Kind, StartMap>>,
}

impl Structures {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        Self {
            ctx: Ctx { seed, world_type },
            strongholds: None,
            starts: RefCell::default(),
        }
    }

    /// `ChunkProviderGenerate.populate`'s structure part for chunk (`cx`, `cz`): each kind's
    /// `generateStructure` in vanilla order, with the populate `rand` (vanilla seeds it before
    /// this, and lakes use it after). Returns whether a village was generated: vanilla then
    /// skips lakes.
    pub(in crate::server) fn populate(
        &mut self,
        w: &mut dyn Blocks,
        rand: &mut JavaRandom,
        cx: i32,
        cz: i32,
    ) -> bool {
        let (x, z) = (cx * 16 + 8, cz * 16 + 8);
        let clip = BBox::xz(x, z, x + 15, z + 15);
        let mut village = false;
        for kind in [
            Kind::Mineshaft,
            Kind::Village,
            Kind::Stronghold,
            Kind::Temple,
            Kind::Monument,
        ] {
            self.find_starts(kind, cx, cz);
            let mut all = self.starts.borrow_mut();
            let starts = all.entry(kind).or_default();
            let mut keys: Vec<(i32, i32)> = starts
                .iter()
                .filter(|(_, s)| {
                    s.as_ref()
                        .is_some_and(|s| s.valid() && s.bb().intersects_xz(x, z, x + 15, z + 15))
                })
                .map(|(&k, _)| k)
                .collect();
            // shortcut: vanilla walks its `HashMap<Long, StructureStart>` in bucket order, which
            // depends on every start it has seen; this order is exact when one start reaches the
            // chunk, the usual case. Upgrade if overlapping starts must match too.
            keys.sort_by_key(|&(a, b)| java_long_hash(a, b));
            let mut any = false;
            for k in keys {
                if let Some(Some(s)) = starts.get_mut(&k) {
                    any |= s.generate(w, rand, &clip, (cx, cz));
                }
            }
            village |= kind == Kind::Village && any;
        }
        village
    }

    /// `MapGenStructure.recursiveGenerate` for every chunk within `RANGE` of the populated
    /// chunks (`cx`..=`cx + 1`, `cz`..=`cz + 1`).
    fn find_starts(&mut self, kind: Kind, cx: i32, cz: i32) {
        if kind == Kind::Stronghold && self.strongholds.is_none() {
            self.strongholds = Some(stronghold::positions(&self.ctx));
        }
        let mut rng = JavaRandom::new(self.ctx.seed as u64);
        let (a, b) = (rng.next_long(), rng.next_long());
        let mut all = self.starts.borrow_mut();
        let starts = all.entry(kind).or_default();
        for x in cx - RANGE..=cx + 1 + RANGE {
            for z in cz - RANGE..=cz + 1 + RANGE {
                if starts.contains_key(&(x, z)) {
                    continue;
                }
                let s = i64::from(x).wrapping_mul(a) ^ i64::from(z).wrapping_mul(b) ^ self.ctx.seed;
                let mut r = JavaRandom::new(s as u64);
                r.next_int_unbounded();
                let start = self.start_at(kind, &mut r, x, z);
                starts.insert((x, z), start);
            }
        }
    }

    /// `canSpawnStructureAtCoords`, then `getStructureStart`, with the `MapGenBase` random.
    fn start_at(&self, kind: Kind, r: &mut JavaRandom, x: i32, z: i32) -> Option<Box<dyn Start>> {
        let ctx = &self.ctx;
        match kind {
            Kind::Mineshaft => mineshaft::can_spawn(r, x, z)
                .then(|| Box::new(mineshaft::Start::new(r, x, z)) as Box<dyn Start>),
            Kind::Village => village::can_spawn(ctx, x, z)
                .then(|| Box::new(village::Start::new(ctx, r, x, z)) as Box<dyn Start>),
            Kind::Stronghold => self
                .strongholds
                .as_ref()
                .is_some_and(|s| s.contains(&(x, z)))
                .then(|| Box::new(stronghold::Start::new(r, x, z)) as Box<dyn Start>),
            Kind::Temple => temple::can_spawn(ctx, x, z)
                .then(|| Box::new(temple::Start::new(ctx, r, x, z)) as Box<dyn Start>),
            Kind::Monument => monument::can_spawn(ctx, x, z)
                .then(|| Box::new(monument::Start::new(ctx, x, z)) as Box<dyn Start>),
        }
    }
}

/// `Long.hashCode` of `ChunkCoordIntPair.chunkXZ2Int`, the key order of vanilla's start map.
fn java_long_hash(x: i32, z: i32) -> u32 {
    let k = (x as u32 as u64) | (z as u32 as u64) << 32;
    let h = (k ^ (k >> 32)) as u32;
    h ^ (h >> 16)
}

/// `MapGenStructure`'s `generateStructure` loop body shared by every kind: draws the pieces
/// that reach `clip` and drops those that fail.
fn generate_pieces<P>(
    pieces: &mut Vec<P>,
    bb: impl Fn(&P) -> BBox,
    mut add: impl FnMut(&mut P, &mut dyn Blocks, &mut JavaRandom, &BBox) -> bool,
    w: &mut dyn Blocks,
    r: &mut JavaRandom,
    clip: &BBox,
) {
    pieces.retain_mut(|p| !bb(p).intersects(clip) || add(p, w, r, clip));
}

/// `MapGenStructure.func_175790_a` (`markAvailableHeight`): moves `bb` and `pieces` down below
/// sea level minus `offset`.
fn below_sea<P>(
    bb: &mut BBox,
    pieces: &mut [P],
    r: &mut JavaRandom,
    offset: i32,
    shift: impl Fn(&mut P, i32),
) {
    let max = 63 - offset;
    let mut top = bb.len_y() + 1;
    if top < max {
        top += r.next_int(max - top);
    }
    let dy = top - bb.max_y;
    bb.shift(0, dy, 0);
    for p in pieces {
        shift(p, dy);
    }
}
