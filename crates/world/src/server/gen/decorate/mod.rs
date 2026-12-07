//! Chunk population, ported from vanilla 1.8.9 `ChunkProviderGenerate.populate`, `BiomeDecorator`,
//! the `BiomeGenBase.decorate` overrides and the `WorldGen*` features.

mod added;
pub(crate) mod area;
mod biome;
mod block;
mod decorator;
mod dungeon;
mod lakes;
mod trees;

pub(crate) use self::block::{light as emission, opacity};
use self::{area::Area, block::Mat};
use super::structure::Structures;
use crate::server::JavaRandom;

const WATER: u16 = 9 << 4;
const LAVA: u16 = 11 << 4;
const ICE: u16 = 79 << 4;
const SNOW_LAYER: u16 = 78 << 4;

/// `ChunkProviderGenerate.populate(cx, cz)`: structures, lakes, dungeons, the biome decoration
/// and the freeze pass, over the 2x2 chunks from (`cx`, `cz`). shortcut: no animal spawning
/// (`SpawnerAnimals.performWorldGenSpawning`); it is last, so the blocks do not change.
/// `structures` is `None` when the world has `MapFeatures` off.
pub(crate) fn populate(
    a: &mut Area,
    structures: Option<&mut Structures>,
    seed: i64,
    cx: i32,
    cz: i32,
) {
    let (x0, z0) = (cx * 16, cz * 16);
    let biome = a.biome(x0 + 16, z0 + 16);
    let mut r = JavaRandom::new(seed as u64);
    let k = r.next_long() / 2 * 2 + 1;
    let l = r.next_long() / 2 * 2 + 1;
    let mut r = JavaRandom::new(
        (i64::from(cx)
            .wrapping_mul(k)
            .wrapping_add(i64::from(cz).wrapping_mul(l))
            ^ seed) as u64,
    );
    let village = structures.is_some_and(|s| s.populate(a, &mut r, cx, cz));
    if biome != 2 && biome != 17 && !village && r.next_int(4) == 0 {
        let p = [
            x0 + r.next_int(16) + 8,
            r.next_int(256),
            z0 + r.next_int(16) + 8,
        ];
        lakes::lake(a, &mut r, p, WATER);
    }
    if !village && r.next_int(8) == 0 {
        let x = x0 + r.next_int(16) + 8;
        let bound = r.next_int(248) + 8;
        let y = r.next_int(bound);
        let z = z0 + r.next_int(16) + 8;
        if y < 63 || r.next_int(10) == 0 {
            lakes::lake(a, &mut r, [x, y, z], LAVA);
        }
    }
    for _ in 0..8 {
        let p = [
            x0 + r.next_int(16) + 8,
            r.next_int(256),
            z0 + r.next_int(16) + 8,
        ];
        dungeon::dungeon(a, &mut r, p);
    }
    decorator::decorate(a, &mut r, biome, [x0, z0]);
    for x in x0 + 8..x0 + 24 {
        for z in z0 + 8..z0 + 24 {
            let y = a.precipitation_height(x, z);
            if freezes(a, [x, y - 1, z]) {
                a.put([x, y - 1, z], ICE);
            }
            if snows(a, [x, y, z]) {
                a.put([x, y, z], SNOW_LAYER);
            }
        }
    }
}

/// `World.canBlockFreezeNoWater`: still water under 0.15 degrees, dark, at a shore.
fn freezes(a: &Area, p @ [x, y, z]: [i32; 3]) -> bool {
    let s = a.block(p);
    a.temperature(p) <= 0.15
        && (0..256).contains(&y)
        && (s == WATER || s == 8 << 4)
        && a.block_light(p) < 10
        && ![[x - 1, y, z], [x + 1, y, z], [x, y, z - 1], [x, y, z + 1]]
            .iter()
            .all(|&q| block::material(a.block(q)) == Mat::Water)
}

/// `World.canSnowAt(pos, true)` with `BlockSnow.canPlaceBlockAt`.
fn snows(a: &Area, p @ [x, y, z]: [i32; 3]) -> bool {
    if a.temperature(p) > 0.15 || !(0..256).contains(&y) || !a.air(p) || a.block_light(p) >= 10 {
        return false;
    }
    let below = a.block([x, y - 1, z]);
    match block::id(below) {
        79 | 174 => false,
        _ if block::material(below) == Mat::Foliage => true,
        78 if block::meta(below) == 7 => true,
        _ => block::opaque_cube(below) && block::material(below).blocks_movement(),
    }
}
