//! Trees against the vanilla 1.8.9 server: each feature runs with `new Random(seed * 7919)`
//! at (0, 64, 0) on dirt with grass at y 63.

use std::collections::HashMap;

use super::{big, Tree};
use crate::server::{
    gen::{
        decorate::area::{Area, Raw},
        noise::{simplex::Perlin, Generator},
        WorldType,
    },
    JavaRandom,
};

/// The flat world of the harness in scenario `scen` (1: water at y 63; 2: stone dots).
fn base([x, y, z]: [i32; 3], scen: u8) -> u16 {
    if scen == 1 && y == 63 {
        return 9 << 4;
    }
    if scen == 2 && (x * 7 + z * 13 + y * 5) & 127 == 0 && y > 64 && y < 90 {
        return 1 << 4;
    }
    match y {
        ..=62 => 3 << 4,
        63 => 2 << 4,
        _ => 0,
    }
}

fn world(scen: u8) -> HashMap<(i32, i32), Raw> {
    let mut chunks = HashMap::new();
    for cx in -2..2 {
        for cz in -2..2 {
            let mut blocks = Box::new([0u16; 65536]);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..256 {
                        blocks[(x << 12 | z << 8 | y) as usize] =
                            base([cx * 16 + x, y, cz * 16 + z], scen);
                    }
                }
            }
            let raw = Raw {
                blocks,
                biomes: [1; 256],
                tiles: Vec::new(),
                entities: Vec::new(),
                populated: true,
            };
            chunks.insert((cx, cz), raw);
        }
    }
    chunks
}

/// A copy of the harness world, for one run.
fn copy(template: &HashMap<(i32, i32), Raw>) -> HashMap<(i32, i32), Raw> {
    template
        .iter()
        .map(|(&k, c)| {
            let raw = Raw {
                blocks: c.blocks.clone(),
                biomes: c.biomes,
                tiles: Vec::new(),
                entities: Vec::new(),
                populated: true,
            };
            (k, raw)
        })
        .collect()
}

/// Runs `f` like the harness and returns `(placed, rand after, changed blocks)`.
fn run(
    (generator, temperature): (&Generator, &Perlin),
    template: &HashMap<(i32, i32), Raw>,
    seed: i64,
    f: impl FnOnce(&mut Area, &mut JavaRandom, [i32; 3]) -> bool,
) -> (bool, i32, String) {
    let mut chunks = copy(template);
    let mut a = Area {
        chunks: &mut chunks,
        generator,
        temperature,
    };
    let mut r = JavaRandom::new((seed * 7919) as u64);
    let placed = f(&mut a, &mut r, [0, 64, 0]);
    let mut changed = Vec::new();
    for (&(cx, cz), c) in &chunks {
        for (i, (&s, &b)) in c
            .blocks
            .iter()
            .zip(template[&(cx, cz)].blocks.iter())
            .enumerate()
        {
            if s != b {
                let i = i as i32;
                changed.push([
                    cx * 16 + (i >> 12),
                    i & 255,
                    cz * 16 + (i >> 8 & 15),
                    i32::from(s),
                ]);
            }
        }
    }
    changed.sort_unstable();
    let out = changed
        .iter()
        .map(|[x, y, z, s]| format!("{x},{y},{z},{s};"))
        .collect();
    (placed, r.next(32), out)
}

/// Block lists and rand state from vanilla 1.8.9 (`/tmp/fc-w1082/Trees/H.java` and `P.java`
/// against the server jar). A tree line is `name scenario seed base placed next blocks`; a
/// `pick` line is `pick biome next picks`.
const VANILLA: &str = include_str!("vanilla.txt");

/// A feature run as the harness runs it.
type Feature = Box<dyn FnOnce(&mut Area, &mut JavaRandom, [i32; 3]) -> bool>;

/// The feature a fixture line names; the big tree gets a fresh height, as a new instance has.
fn feature(name: &str, base: i32) -> Feature {
    match name {
        "oak" => Box::new(|a, r, p| Tree::Oak.generate(a, r, p)),
        "jungle" => Box::new(move |a, r, p| Tree::Jungle(base).generate(a, r, p)),
        "big" => Box::new(|a, r, p| big::generate(a, r, p, &mut 0)),
        "swamp" => Box::new(|a, r, p| Tree::Swamp.generate(a, r, p)),
        n => panic!("no feature {n}"),
    }
}

#[test]
fn trees_match_vanilla() {
    let generator = Generator::new(0, WorldType::Default);
    let temperature = Perlin::new(&mut JavaRandom::new(0), 1);
    let worlds = [world(0), world(1), world(2)];
    for line in VANILLA.lines().filter(|l| !l.starts_with("pick")) {
        let f: Vec<&str> = line.split(' ').collect();
        let scen: usize = f[1].parse().unwrap();
        let seed: i64 = f[2].parse().unwrap();
        let base: i32 = f[3].parse().unwrap();
        let mut got = run(
            (&generator, &temperature),
            &worlds[scen],
            seed,
            feature(f[0], base),
        );
        // The harness world has no `Block.breakBlock`, so its leaves never get `CHECK_DECAY`
        // when a log replaces them; the vanilla world oracle in column.rs covers that bit.
        got.2 = got
            .2
            .split_terminator(';')
            .map(|e| {
                let (pos, s) = e.rsplit_once(',').unwrap_or((e, "0"));
                let s: u16 = s.parse().unwrap();
                let s = if matches!(s >> 4, 18 | 161) {
                    s & !8
                } else {
                    s
                };
                format!("{pos},{s};")
            })
            .collect();
        let want = (
            f[4] == "true",
            f[5].parse().unwrap(),
            f.get(6).copied().unwrap_or("").to_owned(),
        );
        assert_eq!(got, want, "{} {scen} {seed}", f[0]);
    }
}

#[test]
fn picks_match_vanilla() {
    for line in VANILLA.lines().filter_map(|l| l.strip_prefix("pick ")) {
        let (id, want) = line.split_once(' ').unwrap();
        let id: u8 = id.parse().unwrap();
        let mut r = JavaRandom::new((i64::from(id) * 31 + 5) as u64);
        let picks: Vec<String> = (0..40)
            .map(|_| format!("{:?}", super::random_tree(id, &mut r)).replace(' ', ""))
            .collect();
        assert_eq!(
            format!("{} {}", r.next(32), picks.join(" ")),
            want,
            "biome {id}"
        );
    }
}
