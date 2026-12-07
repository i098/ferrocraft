//! Biome ids of each column, ported from vanilla 1.8.9 `GenLayer.initializeAllBiomeGenerators`
//! and `WorldChunkManager`.

mod biome;
mod ops;

use super::WorldType;
use ops::{Layer, Op, Src};
use std::rc::Rc;

/// `(genBiomes, biomeIndexLayer)`: the 1:4 noise-scale biomes and the 1:1 voronoi biomes.
fn stack(seed: i64, world_type: WorldType) -> (Rc<Layer>, Rc<Layer>) {
    let l = |base: i64, op: Op, a: &Rc<Layer>| Layer::new(seed, base, op, Src::One(a.clone()));
    let magnify = |base: i64, mut a: Rc<Layer>, n: i64| {
        for i in 0..n {
            a = l(base + i, Op::Zoom, &a);
        }
        a
    };
    let mut g = Layer::new(seed, 1, Op::Island, Src::None);
    for (base, op) in [
        (2000, Op::FuzzyZoom),
        (1, Op::AddIsland),
        (2001, Op::Zoom),
        (2, Op::AddIsland),
        (50, Op::AddIsland),
        (70, Op::AddIsland),
        (2, Op::RemoveTooMuchOcean),
        (2, Op::AddSnow),
        (3, Op::AddIsland),
        (2, Op::EdgeCoolWarm),
        (2, Op::EdgeHeatIce),
        (3, Op::EdgeSpecial),
        (2002, Op::Zoom),
        (2003, Op::Zoom),
        (4, Op::AddIsland),
        (5, Op::AddMushroomIsland),
        (4, Op::DeepOcean),
    ] {
        g = l(base, op, &g);
    }
    let g = magnify(1000, g, 0);
    let biome_size = if world_type == WorldType::LargeBiomes {
        6
    } else {
        4
    };
    let river_init = l(100, Op::RiverInit, &magnify(1000, g.clone(), 0));
    let biomes = l(
        1000,
        Op::BiomeEdge,
        &magnify(1000, l(200, Op::Biome, &g), 2),
    );
    // GenLayerHills.initWorldGenSeed reaches only its biome parent, so these two zooms keep seed 0.
    let hill_noise = Layer::uninit(Op::Zoom, Layer::uninit(Op::Zoom, river_init.clone()));
    let mut hills = Layer::new(seed, 1000, Op::Hills, Src::Two(biomes, hill_noise));
    let rivers = magnify(1000, magnify(1000, river_init, 2), 4);
    let rivers = l(1000, Op::Smooth, &l(1, Op::River, &rivers));
    hills = l(1001, Op::RareBiome, &hills);
    for k in 0..biome_size {
        hills = l(1000 + k, Op::Zoom, &hills);
        if k == 0 {
            hills = l(3, Op::AddIsland, &hills);
        }
        if k == 1 {
            hills = l(1000, Op::Shore, &hills);
        }
    }
    let hills = l(1000, Op::Smooth, &hills);
    let mix = Layer::new(seed, 100, Op::RiverMix, Src::Two(hills, rivers));
    let voronoi = l(10, Op::VoronoiZoom, &mix);
    (mix, voronoi)
}

/// `BiomeGenBase.getBiomeFromBiomeList(id, ocean)`: an id with no biome reads as ocean.
fn to_ids(v: Vec<i32>) -> Vec<u8> {
    v.into_iter()
        .map(|id| if biome::exists(id) { id as u8 } else { 0 })
        .collect()
}

/// The biome id of each column of chunk `(cx, cz)`, indexed `z << 4 | x` like the chunk biome
/// array (`WorldChunkManager.loadBlockGeneratorData`).
pub fn biomes_for_chunk(seed: i64, world_type: WorldType, cx: i32, cz: i32) -> [u8; 256] {
    let ids = to_ids(stack(seed, world_type).1.get(cx << 4, cz << 4, 16, 16));
    let mut out = [0; 256];
    out.copy_from_slice(&ids);
    out
}

/// The 1:4 noise-scale biome ids of the `w * h` area at `(x, z)`, row-major by z
/// (`WorldChunkManager.getBiomesForGeneration`; terrain noise reads it).
pub fn biomes_for_area(
    seed: i64,
    world_type: WorldType,
    x: i32,
    z: i32,
    w: i32,
    h: i32,
) -> Vec<u8> {
    to_ids(stack(seed, world_type).0.get(x, z, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(a: &[i32]) -> i64 {
        let mut h = 0xcbf29ce484222325u64 as i64;
        for &v in a {
            h ^= v as u32 as i64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Hashes printed by vanilla 1.8.9 `GenLayer.initializeAllBiomeGenerators` (obfuscated
    /// `ase.a`) for the same areas: a 12x12 grid of chunk areas on the voronoi layer and two
    /// areas on the noise-scale layer.
    #[test]
    fn matches_vanilla_hashes() {
        #[rustfmt::skip]
        let cases: [(WorldType, i64, i64, i64, i64); 10] = [
            (WorldType::Default, 0, -1720004707467708043, 2459072094383566511, 754159834656226774),
            (WorldType::Default, 12345, -3551507451802523067, 6630361780246700937, 1651821089877716663),
            (WorldType::Default, -4172144997902289642, -8102334661750810482, 4164504766756777560, -2158209061644082868),
            (WorldType::Default, 8091867987493326313, 8939878093852900472, 7968645432454304972, 7509225992862743606),
            (WorldType::Amplified, -1, -7347324815513390283, 2329367460944761327, -955979037899711127),
            (WorldType::LargeBiomes, 0, 6155688824382536940, 5297988637176197253, -5485749379000925724),
            (WorldType::LargeBiomes, 12345, 110803918583553148, 552170524675489137, 5357165077710526835),
            (WorldType::LargeBiomes, -4172144997902289642, 5609473589419564624, 2752596174768298239, 6218374781248167468),
            (WorldType::LargeBiomes, 8091867987493326313, -8767117652001142879, 3045334825649266677, 4027280740433301623),
            (WorldType::LargeBiomes, -1, -417533167674645295, -5189323447966207947, 3753457817933286895),
        ];
        for (t, seed, chunks, gen1, gen2) in cases {
            let (g, v) = stack(seed, t);
            let mut h = 0xcbf29ce484222325u64 as i64;
            for cz in -6..6 {
                for cx in -6..6 {
                    h ^= fnv(&v.get(cx * 16 + cz * 997, cz * 16 - cx * 613, 16, 16));
                    h = h.wrapping_mul(0x100000001b3);
                }
            }
            assert_eq!(h, chunks, "{t:?} {seed} voronoi");
            assert_eq!(fnv(&g.get(-123, 456, 10, 10)), gen1, "{t:?} {seed} gen1");
            assert_eq!(fnv(&g.get(5000, -7000, 37, 23)), gen2, "{t:?} {seed} gen2");
        }
    }

    #[test]
    fn chunk_matches_vanilla_ids() {
        let b = biomes_for_chunk(12345, WorldType::Default, -3, 2);
        assert_eq!(&b[..16], &[133; 16]);
        assert_eq!(&b[61..64], &[131; 3]);
    }
}
