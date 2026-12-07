//! The tree and huge mushroom features of vanilla 1.8.9 (`WorldGenAbstractTree` and its
//! subclasses, `WorldGenBigMushroom`) and `BiomeGenBase.genBigTreeChance`, the biome tree pick.

mod big;
mod conifer;
mod giant;
mod mushroom;
mod small;
#[cfg(test)]
mod tests;
mod wide;

use std::sync::atomic::{AtomicI32, AtomicU16, Ordering};

use super::{
    area::Area,
    biome::{self, Kind},
    block::{self, Mat},
};
use crate::server::JavaRandom;

const GRASS: u16 = 2;
const DIRT: u16 = 3;
const FARMLAND: u16 = 60;
const LOG: u16 = 17 << 4;
const LEAVES: u16 = 18 << 4;
const VINE: u16 = 106 << 4;
/// Vine metadata of the side it hangs on (`BlockVine.SOUTH`, `WEST`, `NORTH`, `EAST`).
const SOUTH: u16 = 1;
const WEST: u16 = 2;
const NORTH: u16 = 4;
const EAST: u16 = 8;

/// A tree feature that `BiomeGenBase.genBigTreeChance` can return.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tree {
    /// `WorldGenTrees(false)`: the small oak.
    Oak,
    /// `WorldGenTrees(false, base, jungle log, jungle leaves, true)`, with vines and cocoa.
    Jungle(i32),
    /// `WorldGenBigTree` of the biome instance `owner` (its height is kept in that instance).
    Big(u8),
    /// `WorldGenForest(false, tall)`: birch.
    Birch { tall: bool },
    /// `WorldGenCanopyTree`: dark oak.
    DarkOak,
    /// `WorldGenTaiga2`: spruce.
    Spruce,
    /// `WorldGenTaiga1`: pine.
    Pine,
    /// `WorldGenSavannaTree`: acacia.
    Acacia,
    /// `WorldGenSwamp`.
    Swamp,
    /// `WorldGenMegaJungle(false, 10, 20, jungle log, jungle leaves)`.
    MegaJungle,
    /// `WorldGenMegaPineTree(false, spruce)`: a mega pine, or a mega spruce if `spruce`.
    MegaPine { spruce: bool },
    /// `WorldGenShrub(jungle log, oak leaves)`: the jungle bush.
    Bush,
}

/// `WorldGenBigTree.heightLimit` of each biome instance. Vanilla biomes are static per JVM, so
/// the first big tree of a biome fixes the height of all later ones; a tree that hits an
/// obstacle lowers it for good. 0 is not set yet.
static BIG_HEIGHT: [AtomicI32; 256] = [const { AtomicI32::new(0) }; 256];
/// `WorldGenBigMushroom.mushroomType` of each biome's `BiomeDecorator`: the first mushroom
/// picks the block id, later ones keep it. 0 is not set yet.
static MUSHROOM: [AtomicU16; 256] = [const { AtomicU16::new(0) }; 256];

/// `BiomeGenBase.genBigTreeChance(rand)` of biome `biome`, with every subclass override.
pub(super) fn random_tree(biome: u8, r: &mut JavaRandom) -> Tree {
    let info = biome::info(biome);
    match info.kind {
        Kind::Mutated | Kind::ShatteredSavanna | Kind::Forest2 => random_tree(info.orig, r),
        Kind::ExtremeHills if r.next_int(3) > 0 => Tree::Spruce,
        Kind::Forest => forest(info.id, r),
        Kind::Forest1 => Tree::Birch {
            tall: r.next_boolean(),
        },
        Kind::Ice => Tree::Spruce,
        Kind::Jungle => jungle(info.id, r),
        Kind::Mesa => Tree::Oak,
        Kind::Savanna if r.next_int(5) > 0 => Tree::Acacia,
        Kind::Savanna => Tree::Oak,
        Kind::Swamp => Tree::Swamp,
        Kind::Taiga => taiga(info.id, r),
        _ if r.next_int(10) == 0 => Tree::Big(info.id),
        _ => Tree::Oak,
    }
}

/// `BiomeGenForest.genBigTreeChance`; the forest type comes from the biome id.
fn forest(id: u8, r: &mut JavaRandom) -> Tree {
    let birch = matches!(id, 27 | 28);
    if id == 29 && r.next_int(3) > 0 {
        Tree::DarkOak
    } else if !birch && r.next_int(5) != 0 {
        Tree::Oak
    } else {
        Tree::Birch { tall: false }
    }
}

/// `BiomeGenJungle.genBigTreeChance`; 23 is the jungle edge.
fn jungle(id: u8, r: &mut JavaRandom) -> Tree {
    if r.next_int(10) == 0 {
        Tree::Big(id)
    } else if r.next_int(2) == 0 {
        Tree::Bush
    } else if id != 23 && r.next_int(3) == 0 {
        Tree::MegaJungle
    } else {
        Tree::Jungle(4 + r.next_int(7))
    }
}

/// `BiomeGenTaiga.genBigTreeChance`: type 1 is mega taiga, type 2 mega spruce taiga.
fn taiga(id: u8, r: &mut JavaRandom) -> Tree {
    let kind = match id {
        32 | 33 => 1,
        160 | 161 => 2,
        _ => 0,
    };
    if kind != 0 && r.next_int(3) == 0 {
        Tree::MegaPine {
            spruce: kind == 2 || r.next_int(13) == 0,
        }
    } else if r.next_int(3) == 0 {
        Tree::Pine
    } else {
        Tree::Spruce
    }
}

impl Tree {
    /// `setDecorationDefaults()`, `generate(world, rand, pos)` and, if that placed the tree,
    /// `genDecorations(world, rand, pos)`, as `BiomeDecorator` and the roofed forest call them.
    pub(super) fn generate(&self, a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) -> bool {
        match *self {
            Self::Oak => small::trees(a, r, p, 4, None),
            Self::Jungle(base) => small::trees(a, r, p, base, Some((LOG | 3, LEAVES | 3))),
            Self::Big(owner) => {
                let state = &BIG_HEIGHT[usize::from(owner)];
                let mut height = state.load(Ordering::Relaxed);
                let placed = big::generate(a, r, p, &mut height);
                state.store(height, Ordering::Relaxed);
                placed
            }
            Self::Birch { tall } => small::birch(a, r, p, tall),
            Self::DarkOak => wide::dark_oak(a, r, p),
            Self::Spruce => conifer::spruce(a, r, p),
            Self::Pine => conifer::pine(a, r, p),
            Self::Acacia => wide::acacia(a, r, p),
            Self::Swamp => small::swamp(a, r, p),
            Self::MegaJungle => giant::jungle(a, r, p),
            Self::MegaPine { spruce } => giant::pine(a, r, p, spruce),
            Self::Bush => small::bush(a, r, p),
        }
    }
}

/// `new WorldGenBigMushroom().generate(world, rand, pos)`: a fresh feature, so a random type.
pub(super) fn huge_mushroom(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) -> bool {
    let id = mushroom::pick(r);
    mushroom::generate(a, r, p, id)
}

/// `BiomeDecorator.bigMushroomGen.generate` of the decorator of biome `biome`: the type is
/// picked by the first call for that biome and kept (see [`MUSHROOM`]).
pub(super) fn decorator_huge_mushroom(
    a: &mut Area,
    r: &mut JavaRandom,
    biome: u8,
    p: [i32; 3],
) -> bool {
    let state = &MUSHROOM[usize::from(biome)];
    let mut id = state.load(Ordering::Relaxed);
    if id == 0 {
        id = mushroom::pick(r);
        state.store(id, Ordering::Relaxed);
    }
    mushroom::generate(a, r, p, id)
}

/// Air or leaves, the blocks most trees grow through.
fn soft(s: u16) -> bool {
    matches!(block::material(s), Mat::Air | Mat::Foliage)
}

/// `WorldGenAbstractTree.func_150523_a` (`canGrowInto`).
fn replaceable(s: u16) -> bool {
    soft(s) || matches!(block::id(s), GRASS | DIRT | 17 | 162 | 6 | 106)
}

/// Whether the block under `p` is grass or dirt, or farmland if `farmland`.
fn on_soil(a: &Area, [x, y, z]: [i32; 3], farmland: bool) -> bool {
    match block::id(a.block([x, y - 1, z])) {
        GRASS | DIRT => true,
        FARMLAND => farmland,
        _ => false,
    }
}

/// `WorldGenAbstractTree.func_175921_a` (`setDirtAt`).
fn set_dirt(a: &mut Area, p: [i32; 3]) {
    if block::id(a.block(p)) != DIRT {
        a.put(p, DIRT << 4);
    }
}

/// The space check before a tree: every block within `radius(dy)` of the trunk, `dy` in
/// `0..=h + 1`, is inside the world and passes `ok(state, dy)`.
fn clear(
    a: &Area,
    [x, y, z]: [i32; 3],
    h: i32,
    radius: impl Fn(i32) -> i32,
    ok: impl Fn(u16, i32) -> bool,
) -> bool {
    (0..=h + 1).all(|dy| {
        let r = radius(dy);
        (-r..=r).all(|dx| {
            (-r..=r)
                .all(|dz| (0..256).contains(&(y + dy)) && ok(a.block([x + dx, y + dy, z + dz]), dy))
        })
    })
}

/// The corner rule of the square leaf layers: a corner gets a leaf at random, never on top.
/// The rand call happens for every corner, as in vanilla.
fn keep(r: &mut JavaRandom, dx: i32, dz: i32, radius: i32, top: bool) -> bool {
    dx.abs() != radius || dz.abs() != radius || r.next_int(2) != 0 && !top
}

/// `WorldGenTrees.func_181647_a` / `WorldGenSwamp.func_181647_a`: a vine and up to four more
/// below it while there is air.
fn hang(a: &mut Area, [x, y, z]: [i32; 3], side: u16) {
    a.put([x, y, z], VINE | side);
    let mut q = [x, y - 1, z];
    for _ in 0..4 {
        if !a.air(q) {
            break;
        }
        a.put(q, VINE | side);
        q[1] -= 1;
    }
}

/// The vines on the leaves of `WorldGenTrees` (jungle) and `WorldGenSwamp`: each leaf block
/// of the top four layers may get a hanging vine on each side.
fn leaf_vines(a: &mut Area, r: &mut JavaRandom, [x, y, z]: [i32; 3], h: i32) {
    for ly in y - 3 + h..=y + h {
        let radius = 2 - (ly - (y + h)) / 2;
        for lx in x - radius..=x + radius {
            for lz in z - radius..=z + radius {
                if block::material(a.block([lx, ly, lz])) != Mat::Foliage {
                    continue;
                }
                for (q, side) in [
                    ([lx - 1, ly, lz], EAST),
                    ([lx + 1, ly, lz], WEST),
                    ([lx, ly, lz - 1], SOUTH),
                    ([lx, ly, lz + 1], NORTH),
                ] {
                    if r.next_int(4) == 0 && a.air(q) {
                        hang(a, q, side);
                    }
                }
            }
        }
    }
}
