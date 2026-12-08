//! `BiomeDecorator` and the `BiomeGenBase.decorate` overrides.

#[path = "feature/mod.rs"]
pub(super) mod feature;

use self::feature::{
    boulder, cactus, clay, dead_bush, desert_well, disk, double_plant, flower_patch, foliage_noise,
    ice_disk, ice_spike, lily_pad, melon, mushroom, ore, ores, pick_flower, pumpkin, reeds, spring,
    tall_grass, Flowers,
};
use super::{
    area::Area,
    biome::{self, Info, Kind},
    block, trees,
};
use crate::server::JavaRandom;

/// `BiomeGenBase.decorate(world, rand, new BlockPos(x0, 0, z0))` of biome `biome`, with every
/// subclass override.
pub(super) fn decorate(a: &mut Area, r: &mut JavaRandom, biome: u8, o: [i32; 2]) {
    let info = biome::info(biome);
    match info.kind {
        // `BiomeGenForest$2` (roofed forest M): `baseBiome.decorate`.
        Kind::Forest2 => decorate(a, r, info.orig, o),
        // `BiomeGenMutated` and `BiomeGenForest$1`: the base biome's decorator for this biome.
        Kind::Mutated | Kind::Forest1 => generate(a, r, biome, biome::info(info.orig), o),
        Kind::Desert => desert(a, r, biome, o),
        Kind::ExtremeHills => {
            generate(a, r, biome, info, o);
            extreme_hills(a, r, o);
        }
        Kind::Forest => forest(a, r, biome, o),
        Kind::Ice => {
            if biome == 140 {
                ice_spikes(a, r, o);
            }
            generate(a, r, biome, info, o);
        }
        Kind::Jungle => {
            generate(a, r, biome, info, o);
            jungle(a, r, o);
        }
        Kind::Plains => plains(a, r, biome, o),
        Kind::Savanna => {
            double_plants(a, r, o, 7, 2);
            generate(a, r, biome, info, o);
        }
        Kind::Taiga => taiga(a, r, biome, o),
        _ => generate(a, r, biome, info, o),
    }
}

/// `BiomeGenDesert.decorate`: the decorator, then a desert well in 1 of 1000 chunks.
fn desert(a: &mut Area, r: &mut JavaRandom, biome: u8, o: [i32; 2]) {
    generate(a, r, biome, biome::info(biome), o);
    if r.next_int(1000) == 0 {
        let [x, y, z] = highest(a, r, o);
        desert_well(a, [x, y + 1, z]);
    }
}

/// `BiomeGenTaiga.decorate`: mega taiga boulders, ferns, then the decorator.
fn taiga(a: &mut Area, r: &mut JavaRandom, biome: u8, o: [i32; 2]) {
    if matches!(biome, 32 | 33 | 160 | 161) {
        for _ in 0..r.next_int(3) {
            let p = highest(a, r, o);
            boulder(a, r, p);
        }
    }
    double_plants(a, r, o, 7, 3);
    generate(a, r, biome, biome::info(biome), o);
}

/// `BiomeGenHills.decorate` after the decorator: emerald ore and silverfish stone veins.
fn extreme_hills(a: &mut Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) {
    for _ in 0..3 + r.next_int(6) {
        let x = x0 + r.next_int(16);
        let y = r.next_int(28) + 4;
        let z = z0 + r.next_int(16);
        if block::id(a.block([x, y, z])) == 1 {
            a.put([x, y, z], 129 << 4);
        }
    }
    for _ in 0..7 {
        let x = x0 + r.next_int(16);
        let y = r.next_int(64);
        let z = z0 + r.next_int(16);
        ore(a, r, [x, y, z], 97 << 4, 9);
    }
}

/// `BiomeGenSnow.decorate` of the ice plains spikes: 3 spikes and 2 packed ice disks.
fn ice_spikes(a: &mut Area, r: &mut JavaRandom, o: [i32; 2]) {
    for _ in 0..3 {
        let p = highest(a, r, o);
        ice_spike(a, r, p);
    }
    for _ in 0..2 {
        let p = highest(a, r, o);
        ice_disk(a, r, p);
    }
}

/// `BiomeGenJungle.decorate` after the decorator: a melon patch and 50 vine columns. A vine
/// column starts at y 128 and grows while below 128, so it places nothing.
fn jungle(a: &mut Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) {
    let x = x0 + r.next_int(16) + 8;
    let z = z0 + r.next_int(16) + 8;
    // shortcut: vanilla throws on an empty column (bound 0); this uses bound 1.
    let y = r.next_int((a.height(x, z) * 2).max(1));
    melon(a, r, [x, y, z]);
    for _ in 0..50 {
        r.next_int(16);
        r.next_int(16);
    }
}

/// `BiomeGenPlains.decorate`: the decorator counts from the noise, double tall grass or not,
/// and sunflowers in the sunflower plains.
fn plains(a: &mut Area, r: &mut JavaRandom, biome: u8, o @ [x0, z0]: [i32; 2]) {
    let mut d = *biome::info(biome);
    if foliage_noise(f64::from(x0 + 8) / 200.0, f64::from(z0 + 8) / 200.0) < -0.8 {
        d.flowers = 15;
        d.grass = 5;
    } else {
        d.flowers = 4;
        d.grass = 10;
        double_plants(a, r, o, 7, 2);
    }
    if biome == 129 {
        double_plants(a, r, o, 10, 0);
    }
    generate(a, r, biome, &d, o);
}

/// `BiomeGenForest.decorate`: the roofed forest grid, the double flowers, then the decorator.
fn forest(a: &mut Area, r: &mut JavaRandom, biome: u8, o @ [x0, z0]: [i32; 2]) {
    if biome == 29 {
        for i in 0..4 {
            for j in 0..4 {
                let x = x0 + i * 4 + 9 + r.next_int(3);
                let z = z0 + j * 4 + 9 + r.next_int(3);
                let p = [x, a.height(x, z), z];
                if r.next_int(20) == 0 {
                    trees::huge_mushroom(a, r, p);
                } else {
                    trees::random_tree(biome, r).generate(a, r, p);
                }
            }
        }
    }
    let n = r.next_int(5) - 3 + if biome == 132 { 2 } else { 0 };
    for _ in 0..n {
        // Lilac, rose bush, peony.
        let kind = [1, 4, 5][r.next_int(3) as usize];
        for _ in 0..5 {
            let p = column(a, r, o);
            if double_plant(a, r, p, kind) {
                break;
            }
        }
    }
    generate(a, r, biome, biome::info(biome), o);
}

/// `n` tries of `DOUBLE_PLANT_GENERATOR` of `kind`, each at a `column`.
fn double_plants(a: &mut Area, r: &mut JavaRandom, o: [i32; 2], n: i32, kind: u16) {
    for _ in 0..n {
        let p = column(a, r, o);
        double_plant(a, r, p, kind);
    }
}

/// A random column of the decorated area at `nextInt(height + 32)`.
fn column(a: &Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) -> [i32; 3] {
    let x = x0 + r.next_int(16) + 8;
    let z = z0 + r.next_int(16) + 8;
    [x, r.next_int(a.height(x, z) + 32), z]
}

/// `World.getHeight` of a random column of the decorated area.
fn highest(a: &Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) -> [i32; 3] {
    let x = x0 + r.next_int(16) + 8;
    let z = z0 + r.next_int(16) + 8;
    [x, a.height(x, z), z]
}

/// `World.getTopSolidOrLiquidBlock` of a random column of the decorated area.
fn top(a: &Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) -> [i32; 3] {
    let x = x0 + r.next_int(16) + 8;
    let z = z0 + r.next_int(16) + 8;
    [x, a.top_solid(x, z), z]
}

/// A random column at `nextInt(height * 2)`, or `None` (no `y` read) when that bound is 0.
fn below_twice(a: &Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) -> Option<[i32; 3]> {
    let x = x0 + r.next_int(16) + 8;
    let z = z0 + r.next_int(16) + 8;
    let h = a.height(x, z) * 2;
    (h > 0).then(|| [x, r.next_int(h), z])
}

/// `BiomeDecorator.genDecorations(biome)` with the counts `d` of the decorator that runs;
/// `biome` picks the trees, flowers and grass.
fn generate(a: &mut Area, r: &mut JavaRandom, biome: u8, d: &Info, o: [i32; 2]) {
    ores(a, r, o);
    for _ in 0..d.sand_disks {
        let p = top(a, r, o);
        disk(a, r, p, 12 << 4, 7);
    }
    for _ in 0..d.clay {
        let p = top(a, r, o);
        clay(a, r, p);
    }
    for _ in 0..d.gravel_disks {
        let p = top(a, r, o);
        disk(a, r, p, 13 << 4, 6);
    }
    let n = d.trees + i32::from(r.next_int(10) == 0);
    for _ in 0..n {
        let [x0, z0] = o;
        let x = x0 + r.next_int(16) + 8;
        let z = z0 + r.next_int(16) + 8;
        let tree = trees::random_tree(biome, r);
        tree.generate(a, r, [x, a.height(x, z), z]);
    }
    for _ in 0..d.huge_mushrooms {
        let p = highest(a, r, o);
        trees::decorator_huge_mushroom(a, r, d.id, p);
    }
    plants(a, r, biome, d, o);
    mushrooms(a, r, d, o);
    rest(a, r, d, o);
}

/// The flower, grass, dead bush and lily pad passes of `genDecorations`.
fn plants(a: &mut Area, r: &mut JavaRandom, biome: u8, d: &Info, o @ [x0, z0]: [i32; 2]) {
    let flowers = match biome::info(biome).kind {
        Kind::Plains => Flowers::Plains,
        _ if biome == 132 => Flowers::FlowerForest,
        _ => Flowers::Default,
    };
    for _ in 0..d.flowers {
        let x = x0 + r.next_int(16) + 8;
        let z = z0 + r.next_int(16) + 8;
        let h = a.height(x, z) + 32;
        if h > 0 {
            let p = [x, r.next_int(h), z];
            let state = pick_flower(flowers, r, [x, z]);
            flower_patch(a, r, p, state);
        }
    }
    for _ in 0..d.grass {
        if let Some(p) = below_twice(a, r, o) {
            let state = grass(biome, r);
            tall_grass(a, r, p, state);
        }
    }
    for _ in 0..d.dead_bushes {
        if let Some(p) = below_twice(a, r, o) {
            dead_bush(a, r, p);
        }
    }
    for _ in 0..d.lily_pads {
        if let Some(mut p) = below_twice(a, r, o) {
            while p[1] > 0 && a.air([p[0], p[1] - 1, p[2]]) {
                p[1] -= 1;
            }
            lily_pad(a, r, p);
        }
    }
}

/// `BiomeGenBase.getRandomWorldGenForGrass` of `biome`: the tall grass or fern state.
fn grass(biome: u8, r: &mut JavaRandom) -> u16 {
    let fern = match biome::info(biome).kind {
        Kind::Jungle => r.next_int(4) == 0,
        Kind::Taiga => r.next_int(5) > 0,
        _ => false,
    };
    31 << 4 | if fern { 2 } else { 1 }
}

/// The mushroom passes of `genDecorations`.
fn mushrooms(a: &mut Area, r: &mut JavaRandom, d: &Info, o: [i32; 2]) {
    const BROWN: u16 = 39 << 4;
    const RED: u16 = 40 << 4;
    for _ in 0..d.mushrooms {
        if r.next_int(4) == 0 {
            let p = highest(a, r, o);
            mushroom(a, r, p, BROWN);
        }
        if r.next_int(8) == 0 {
            if let Some(p) = below_twice(a, r, o) {
                mushroom(a, r, p, RED);
            }
        }
    }
    if r.next_int(4) == 0 {
        if let Some(p) = below_twice(a, r, o) {
            mushroom(a, r, p, BROWN);
        }
    }
    if r.next_int(8) == 0 {
        if let Some(p) = below_twice(a, r, o) {
            mushroom(a, r, p, RED);
        }
    }
}

/// The reed, pumpkin, cactus and spring passes of `genDecorations`.
fn rest(a: &mut Area, r: &mut JavaRandom, d: &Info, o @ [x0, z0]: [i32; 2]) {
    for _ in 0..d.sugarcane + 10 {
        if let Some(p) = below_twice(a, r, o) {
            reeds(a, r, p);
        }
    }
    if r.next_int(32) == 0 {
        if let Some(p) = below_twice(a, r, o) {
            pumpkin(a, r, p);
        }
    }
    for _ in 0..d.cactus {
        if let Some(p) = below_twice(a, r, o) {
            cactus(a, r, p);
        }
    }
    if !d.lakes {
        return;
    }
    for _ in 0..50 {
        let x = x0 + r.next_int(16) + 8;
        let z = z0 + r.next_int(16) + 8;
        let bound = r.next_int(248) + 8;
        spring(a, [x, r.next_int(bound), z], 8);
    }
    for _ in 0..20 {
        let x = x0 + r.next_int(16) + 8;
        let z = z0 + r.next_int(16) + 8;
        let b = r.next_int(240) + 8;
        let b = r.next_int(b) + 8;
        spring(a, [x, r.next_int(b), z], 10);
    }
}
