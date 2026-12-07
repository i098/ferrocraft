//! Structures, ported from vanilla 1.8.9 `MapGenStructure` and its kinds: `MapGenMineshaft`,
//! `MapGenVillage`, `MapGenStronghold`, `MapGenScatteredFeature` and `StructureOceanMonument`.
//!
//! Vanilla finds the structure starts while it provides chunks and places their blocks while
//! it populates them. [`Structures::generated`] is the first step; [`Structures::populate`]
//! runs it for the chunks a populate needs when the caller has not.

mod loot;
mod mineshaft;
mod monument;
mod piece;
mod stronghold;
mod temple;
#[cfg(test)]
mod tests;
mod village;

use std::collections::HashSet;

use ferrocraft_protocol::nbt::Compound;

use super::{layer, WorldType};
use crate::server::JavaRandom;
use piece::BBox;

/// World block access for population: states are `id << 4 | meta` at world coordinates. For y
/// outside `0..256`, `get` returns air and `set` and `set_tile` do nothing.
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

    /// `MapGenBase.generate`'s chunk random: the world seed mixed with chunk (`x`, `z`).
    pub fn chunk_random(&self, x: i32, z: i32) -> JavaRandom {
        let mut r = JavaRandom::new(self.seed as u64);
        let (a, b) = (r.next_long(), r.next_long());
        JavaRandom::new(
            (i64::from(x).wrapping_mul(a) ^ i64::from(z).wrapping_mul(b) ^ self.seed) as u64,
        )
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

const KINDS: [Kind; 5] = [
    Kind::Mineshaft,
    Kind::Village,
    Kind::Stronghold,
    Kind::Temple,
    Kind::Monument,
];

/// One kind's `MapGenStructure.structureMap`: the starts in the order vanilla put them in.
#[derive(Default)]
struct StartMap {
    starts: Vec<((i32, i32), Box<dyn Start>)>,
}

impl StartMap {
    /// The indices of the starts that pass `keep`, in the iteration order of vanilla's
    /// `HashMap<Long, StructureStart>`.
    fn walk(&self, keep: impl Fn(&dyn Start) -> bool) -> Vec<usize> {
        let mask = hash_map_capacity(self.starts.len()) - 1;
        let mut hits: Vec<usize> = (0..self.starts.len())
            .filter(|&i| keep(&*self.starts[i].1))
            .collect();
        // shortcut: a bucket of 8 or more keys becomes a tree when the table has 64 or more
        // buckets, which walks in a different order; add that if dense starts must match.
        hits.sort_by_key(|&i| {
            let (x, z) = self.starts[i].0;
            java_long_hash(x, z) & mask
        });
        hits
    }
}

/// The structure starts of one world, found when chunks are generated.
#[allow(dead_code, reason = "the populate hook of #1082 calls `Structures`")]
pub struct Structures {
    ctx: Ctx,
    /// `MapGenStronghold.structureCoords`, found on first use.
    strongholds: Option<Vec<(i32, i32)>>,
    /// The chunks every kind has looked at for a start.
    seen: HashSet<(i32, i32)>,
    /// Indexed by `Kind as usize`.
    starts: [StartMap; 5],
    /// The chunks [`Self::generated`] ran for.
    chunks: HashSet<(i32, i32)>,
}

#[allow(dead_code, reason = "the populate hook of #1082 calls `Structures`")]
impl Structures {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        Self {
            ctx: Ctx { seed, world_type },
            strongholds: None,
            seen: HashSet::new(),
            starts: Default::default(),
            chunks: HashSet::new(),
        }
    }

    /// `ChunkProviderGenerate.provideChunk`'s structure part for chunk (`cx`, `cz`): each kind's
    /// `MapGenStructure.recursiveGenerate` for every chunk within `RANGE`, in
    /// `MapGenBase.generate` order. Call it in chunk generation order: vanilla walks its starts
    /// in map order, which depends on the insertion order.
    pub(in crate::server) fn generated(&mut self, cx: i32, cz: i32) {
        if !self.chunks.insert((cx, cz)) {
            return;
        }
        let strongholds = self
            .strongholds
            .get_or_insert_with(|| stronghold::positions(&self.ctx));
        for x in cx - RANGE..=cx + RANGE {
            for z in cz - RANGE..=cz + RANGE {
                if !self.seen.insert((x, z)) {
                    continue;
                }
                let seed = self.ctx.chunk_random(x, z).0;
                for kind in KINDS {
                    // Each kind has its own `MapGenBase.rand`, seeded the same.
                    let mut r = JavaRandom(seed);
                    r.next_int_unbounded();
                    if let Some(start) = start_at(&self.ctx, strongholds, kind, &mut r, x, z) {
                        self.starts[kind as usize].starts.push(((x, z), start));
                    }
                }
            }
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
        // Vanilla populates a chunk once it and its +x, +z and +xz neighbours exist.
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.generated(cx + dx, cz + dz);
        }
        let mut village = false;
        for kind in KINDS {
            village |= self.populate_kind(kind, w, rand, cx, cz) && kind == Kind::Village;
        }
        village
    }

    /// One kind's `MapGenStructure.generateStructure`: every start that reaches the chunk, in
    /// the iteration order of vanilla's `HashMap<Long, StructureStart>`.
    fn populate_kind(
        &mut self,
        kind: Kind,
        w: &mut dyn Blocks,
        rand: &mut JavaRandom,
        cx: i32,
        cz: i32,
    ) -> bool {
        let (x, z) = (cx * 16 + 8, cz * 16 + 8);
        let clip = BBox::xz(x, z, x + 15, z + 15);
        let map = &mut self.starts[kind as usize];
        let hits = map.walk(|s| s.valid() && s.bb().intersects_xz(x, z, x + 15, z + 15));
        let mut any = false;
        for i in hits {
            any |= map.starts[i].1.generate(w, rand, &clip, (cx, cz));
        }
        any
    }
}

/// `canSpawnStructureAtCoords`, then `getStructureStart`, with the `MapGenBase` random.
fn start_at(
    ctx: &Ctx,
    strongholds: &[(i32, i32)],
    kind: Kind,
    r: &mut JavaRandom,
    x: i32,
    z: i32,
) -> Option<Box<dyn Start>> {
    match kind {
        Kind::Mineshaft => mineshaft::can_spawn(r, x, z)
            .then(|| Box::new(mineshaft::Start::new(r, x, z)) as Box<dyn Start>),
        Kind::Village => village::can_spawn(ctx, x, z)
            .then(|| Box::new(village::Start::new(ctx, r, x, z)) as Box<dyn Start>),
        Kind::Stronghold => strongholds
            .contains(&(x, z))
            .then(|| Box::new(stronghold::Start::new(r, x, z)) as Box<dyn Start>),
        Kind::Temple => temple::can_spawn(ctx, x, z)
            .then(|| Box::new(temple::Start::new(ctx, r, x, z)) as Box<dyn Start>),
        Kind::Monument => monument::can_spawn(ctx, x, z)
            .then(|| Box::new(monument::Start::new(ctx, x, z)) as Box<dyn Start>),
    }
}

/// The table size of a `java.util.HashMap` that got `n` keys: 16, doubled each time the size
/// passes 3/4 of it. A resize keeps the order inside each bucket, so the map walks its keys by
/// bucket (`hash & (capacity - 1)`), then in insertion order.
fn hash_map_capacity(n: usize) -> u32 {
    let mut cap = 16;
    while n > cap * 3 / 4 {
        cap *= 2;
    }
    cap as u32
}

/// `HashMap.hash` of `Long.hashCode` of `ChunkCoordIntPair.chunkXZ2Int`.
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

#[cfg(test)]
mod order_tests {
    use ferrocraft_protocol::nbt::Tag;

    use super::{tests::FakeWorld, *};

    /// A real `MapGenMineshaft` (seed 0) gets `generate` for chunks `generate` (x0, x1, z0, z1;
    /// x outer), then `populate` for chunks `populate`. Vanilla 1.8.9 values printed by
    /// `/tmp/fc-w1081/mineshaft/P.java`.
    struct Case {
        generate: (i32, i32, i32, i32),
        populate: (i32, i32, i32, i32),
        /// The map's start order.
        order: &'static [(i32, i32)],
        longs: &'static [i64],
        hash: i64,
        tiles: &'static str,
        spawned: &'static [&'static str],
    }

    const CASES: [Case; 2] = [
        // 60 starts in 128 buckets; (6, 12) and (2, 22) overlap.
        // 9 starts in 16 buckets; (-154, 0) walks before (-156, -7), which it overlaps,
        // although its full hash is larger.
        // `P 0 -70 70 -70 70 2 8 15 18`
        Case {
            generate: (-70, 70, -70, 70),
            populate: (2, 8, 15, 18),
            order: &[
                (-19, 18),
                (52, -53),
                (61, -62),
                (39, -39),
                (-38, 32),
                (6, 12),
                (-39, -56),
                (50, -34),
                (2, 22),
                (30, -10),
                (-56, -48),
                (43, 50),
                (-54, 41),
                (-29, 1),
                (60, 33),
                (-64, 31),
                (-16, -47),
                (56, 26),
                (4, -33),
                (25, -62),
                (8, -47),
                (-62, 22),
                (16, 61),
                (-25, 54),
                (38, -24),
                (40, 26),
                (-37, 17),
                (-11, -61),
                (13, 52),
                (51, -11),
                (-38, 24),
                (-13, -52),
                (-3, 66),
                (5, -71),
                (-8, 66),
                (-70, 13),
                (-10, -65),
                (66, 11),
                (1, 78),
                (25, -74),
                (66, 17),
                (68, -17),
                (-73, 31),
                (74, 16),
                (-74, 20),
                (25, 70),
                (-73, -42),
                (-66, 37),
                (-66, 38),
                (-78, 36),
                (-45, 69),
                (65, 40),
                (-47, 69),
                (77, 33),
                (72, 37),
                (40, 70),
                (-54, -65),
                (-75, -55),
                (65, -62),
                (-60, -71),
            ],
            longs: &[
                7036534719944039866,
                -7035903681832309263,
                6841360732542204366,
                -6279765786517079535,
                7764354776858102492,
                7694817817291928992,
                -5878412000431480655,
                -6737133074076827236,
                -2483740785931412036,
                -8439495201509837940,
                -8606230427552028292,
                -4940558857970782422,
                -5318512787680492243,
                5828490591721822550,
                7459164134380477083,
                -5453514364513428010,
                -7915345451562966464,
                5293170793070169660,
                2554358975564932895,
                -4601770975161605966,
                -373592535728870985,
                5480142043967107472,
                -405960939916282586,
                6549233937718546064,
                -2211259105162427074,
                4191448991594359960,
                -4828042036730959655,
                -5415566932374495953,
            ],
            hash: -4022158426517662083,
            tiles: "41,18,290:;",
            spawned: &[],
        },
        // `P 0 -164 -146 -14 8 -158 -152 -6 -2`
        Case {
            generate: (-164, -146, -14, 8),
            populate: (-158, -152, -6, -2),
            order: &[
                (-156, -12),
                (-161, 3),
                (-168, 1),
                (-169, 16),
                (-154, 0),
                (-146, -9),
                (-139, -20),
                (-156, -7),
                (-157, -2),
            ],
            longs: &[
                -387220817095602640,
                7670488027956051434,
                -5814394934988269602,
                6963488331673425129,
                -7746477323824434073,
                4638842664576044804,
                4055563973836251557,
                7340772942813503715,
                899500042729951891,
                339124193564131278,
                -419269694080197971,
                4731712801945566498,
                5779839726284243674,
                1512078297647971817,
                -8126092724265204651,
                5372598140014343458,
                -6020018847559600310,
                2329674289932552282,
                4583430328394124099,
                7663820751530072701,
                7047313956193541410,
                8753754664569715778,
                -8011998662399439287,
                5436560415803235413,
                4755626690218972427,
                -486848057590013390,
                2747010795021364519,
                5128883122474573813,
                2793933394770713371,
                -8256319093724741616,
                -6544229947197588584,
                -4393544057723400070,
                1984343765214259754,
                -7861804206144978731,
                5842216545888279927,
            ],
            hash: -5088414790532291893,
            tiles: "",
            spawned: &[
                "ChestMinecartEntity -2519.5 13.5 -74.5",
                "ChestMinecartEntity -2485.5 42.5 -33.5",
                "ChestMinecartEntity -2420.5 32.5 -30.5",
            ],
        },
    ];

    #[test]
    fn overlapping_starts_follow_vanilla_map_order() {
        for c in &CASES {
            let mut s = Structures::new(0, WorldType::Default);
            let (gx0, gx1, gz0, gz1) = c.generate;
            for x in gx0..=gx1 {
                for z in gz0..=gz1 {
                    s.generated(x, z);
                }
            }
            let map = &s.starts[Kind::Mineshaft as usize];
            let keys: Vec<(i32, i32)> = map
                .walk(|_| true)
                .into_iter()
                .map(|i| map.starts[i].0)
                .collect();
            assert_eq!(keys, c.order);
            let mut w = FakeWorld::default();
            let mut longs = Vec::new();
            let (px0, px1, pz0, pz1) = c.populate;
            for x in px0..=px1 {
                for z in pz0..=pz1 {
                    let mut r = JavaRandom::new(0);
                    let k = r.next_long() / 2 * 2 + 1;
                    let l = r.next_long() / 2 * 2 + 1;
                    let mut r = JavaRandom::new(
                        i64::from(x)
                            .wrapping_mul(k)
                            .wrapping_add(i64::from(z).wrapping_mul(l))
                            as u64,
                    );
                    s.populate_kind(Kind::Mineshaft, &mut w, &mut r, x, z);
                    longs.push(r.next_long());
                }
            }
            assert_eq!(longs, c.longs);
            assert_eq!(w.block_hash() as i64, c.hash);
            assert_eq!(w.tile_dump(), c.tiles);
            let spawned: Vec<String> = w
                .spawned
                .iter()
                .map(|e| {
                    let Some((_, Tag::List(pos))) = e.iter().find(|(k, _)| k == "Pos") else {
                        panic!("no Pos")
                    };
                    let pos: Vec<String> = pos
                        .iter()
                        .map(|t| match t {
                            Tag::Double(v) => v.to_string(),
                            _ => String::new(),
                        })
                        .collect();
                    format!("ChestMinecartEntity {}", pos.join(" "))
                })
                .collect();
            assert_eq!(spawned, c.spawned);
        }
    }
}
