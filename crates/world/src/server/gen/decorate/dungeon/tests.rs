//! Lakes and a dungeon in flat test worlds against the 1.8.9 server (`/tmp/fc-w1082/LakesDungeons/H.java`
//! runs `WorldGenLakes` and `WorldGenDungeons` on the same worlds: sky light 15 at or above the
//! height map, else 0; no block light).
use std::collections::HashMap;

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::super::{
    area::{Area, Raw},
    lakes::lake,
};
use super::{dungeon, spawner, tile_base};
use crate::server::{
    gen::{
        noise::{simplex::Perlin, Generator},
        WorldType,
    },
    JavaRandom,
};

/// The flat test world: its block id at a position and the biome of a column.
struct World {
    block: fn(i32, i32, i32) -> u16,
    biome: fn(i32) -> u8,
}

/// Grass at 63 on dirt on stone; mushroom island west of x 8, ice plains east.
const LAKE_WORLD: World = World {
    block: |_, y, _| match y {
        ..=59 => 1,
        60..=62 => 3,
        63 => 2,
        _ => 0,
    },
    biome: |x| if x < 8 { 14 } else { 12 },
};

/// Stone up to 60 with a 2 high tunnel along x at z 8, y 30; plains.
const DUNGEON_WORLD: World = World {
    block: |_, y, z| u16::from(y <= 60 && !((y == 30 || y == 31) && z == 8)),
    biome: |_| 1,
};

fn chunks(w: &World) -> HashMap<(i32, i32), Raw> {
    let mut m = HashMap::new();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut blocks = Box::new([0u16; 65536]);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..256 {
                        let i = (x << 12 | z << 8 | y) as usize;
                        blocks[i] = (w.block)(cx * 16 + x, y, cz * 16 + z) << 4;
                    }
                }
            }
            let biomes = std::array::from_fn(|i| (w.biome)(cx * 16 + (i as i32 & 15)));
            m.insert(
                (cx, cz),
                Raw {
                    blocks,
                    biomes,
                    tiles: Vec::new(),
                    entities: Vec::new(),
                    populated: false,
                },
            );
        }
    }
    m
}

/// FNV-1a over the sorted (x, y, z, state) of every changed block, and their count.
fn changes(w: &World, m: &HashMap<(i32, i32), Raw>) -> (usize, i64) {
    let mut l = Vec::new();
    for (&(cx, cz), c) in m {
        for (i, &s) in c.blocks.iter().enumerate() {
            let (x, z, y) = (
                cx * 16 + (i >> 12) as i32,
                cz * 16 + (i >> 8 & 15) as i32,
                (i & 255) as i32,
            );
            if s != (w.block)(x, y, z) << 4 {
                l.push([x, y, z, i32::from(s)]);
            }
        }
    }
    l.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325_u64 as i64;
    for v in l.iter().flatten() {
        h = (h ^ i64::from(*v)).wrapping_mul(0x100_0000_01b3);
    }
    (l.len(), h)
}

fn run(w: &World, f: impl FnOnce(&mut Area) -> bool) -> (bool, HashMap<(i32, i32), Raw>) {
    let generator = Generator::new(0, WorldType::Default);
    let temperature = Perlin::new(&mut JavaRandom::new(1234), 1);
    let mut m = chunks(w);
    let mut a = Area {
        chunks: &mut m,
        generator: &generator,
        temperature: &temperature,
    };
    let ok = f(&mut a);
    (ok, m)
}

#[test]
fn water_and_lava_lakes_match_vanilla() {
    let (ok, m) = run(&LAKE_WORLD, |a| {
        lake(a, &mut JavaRandom::new(42), [8, 100, 8], 9 << 4)
    });
    assert!(ok);
    assert_eq!(changes(&LAKE_WORLD, &m), (200, -6_761_731_973_104_433_817));
    let (ok, m) = run(&LAKE_WORLD, |a| {
        lake(a, &mut JavaRandom::new(7), [8, 40, 8], 11 << 4)
    });
    assert!(ok);
    assert_eq!(changes(&LAKE_WORLD, &m), (399, 6_758_477_952_510_203_243));
}

fn item(slot: i8, name: &str, count: i8, tag: Option<Compound>) -> Tag {
    let mut c = vec![
        ("Slot".into(), Tag::Byte(slot)),
        ("id".into(), Tag::String(format!("minecraft:{name}"))),
        ("Count".into(), Tag::Byte(count)),
        ("Damage".into(), Tag::Short(0)),
    ];
    c.extend(tag.map(|t| ("tag".into(), Tag::Compound(t))));
    Tag::Compound(c)
}

fn chest(p: [i32; 3], items: Vec<Tag>) -> Compound {
    let mut c = tile_base("Chest", p);
    c.push(("Lock".into(), Tag::String(String::new())));
    c.push(("Items".into(), Tag::List(items)));
    c
}

#[test]
fn dungeon_matches_vanilla() {
    let (ok, m) = run(&DUNGEON_WORLD, |a| {
        dungeon(a, &mut JavaRandom::new(5), [8, 30, 8])
    });
    assert!(ok);
    assert_eq!(
        changes(&DUNGEON_WORLD, &m),
        (298, 8_233_191_795_157_575_632)
    );
    let enchant = |id, lvl| {
        Tag::Compound(vec![
            ("id".into(), Tag::Short(id)),
            ("lvl".into(), Tag::Short(lvl)),
        ])
    };
    let book = vec![(
        "StoredEnchantments".into(),
        Tag::List(vec![enchant(32, 3), enchant(6, 1)]),
    )];
    let want = [
        chest(
            [7, 30, 6],
            vec![
                item(0, "record_13", 1, None),
                item(1, "bread", 1, None),
                item(5, "wheat", 2, None),
                item(12, "enchanted_book", 1, Some(book)),
                item(16, "bucket", 1, None),
                item(19, "saddle", 1, None),
                item(23, "wheat", 1, None),
            ],
        ),
        chest(
            [10, 30, 10],
            vec![
                item(4, "wheat", 4, None),
                item(12, "iron_ingot", 4, None),
                item(13, "redstone", 2, None),
                item(17, "saddle", 1, None),
                item(18, "gunpowder", 4, None),
                item(19, "saddle", 1, None),
                item(20, "bread", 1, None),
            ],
        ),
        spawner([8, 30, 8], "Zombie"),
    ];
    let tiles = &m[&(0, 0)].tiles;
    assert_eq!(tiles.len(), 3);
    for t in want {
        assert!(tiles.contains(&t), "missing {t:?} in {tiles:?}");
    }
}
