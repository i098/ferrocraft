//! Features against values from vanilla 1.8.9 (`/tmp/fc-w1082/Decorator/H.java` on the
//! named server jar, a `World` with a map of set blocks over a flat base).

use std::collections::HashMap;

use super::{flower_patch, ore};
use crate::server::{
    gen::{
        decorate::area::{Area, Raw},
        noise::{simplex::Perlin, Generator},
        WorldType,
    },
    JavaRandom,
};

/// The base column: stone below `ground`, grass at 63 when `ground` is 63, air above.
fn base(ground: i32, y: i32) -> u16 {
    if y < ground {
        1 << 4
    } else if y == ground && ground == 63 {
        2 << 4
    } else {
        0
    }
}

/// Runs `f` in a 3x3 chunk world around the origin and returns the changed blocks as
/// vanilla's `x,y,z,state;` list (sorted as strings), and the next `nextInt(1000)`.
fn run(ground: i32, seed: u64, f: impl FnOnce(&mut Area, &mut JavaRandom)) -> (String, i32) {
    let mut chunks = HashMap::new();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut blocks = Box::new([0u16; 65536]);
            for (i, b) in blocks.iter_mut().enumerate() {
                *b = base(ground, (i & 255) as i32);
            }
            let raw = Raw {
                blocks,
                biomes: [1; 256],
                tiles: Vec::new(),
                entities: Vec::new(),
                populated: false,
            };
            chunks.insert((cx, cz), raw);
        }
    }
    let generator = Generator::new(0, WorldType::Default);
    let temperature = Perlin::new(&mut JavaRandom::new(1234), 1);
    let mut a = Area {
        chunks: &mut chunks,
        generator: &generator,
        temperature: &temperature,
    };
    let mut r = JavaRandom::new(seed);
    f(&mut a, &mut r);
    let mut changed = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            for y in 0..256 {
                let s = a.block([x, y, z]);
                if s != base(ground, y) {
                    changed.push(format!("{x},{y},{z},{s};"));
                }
            }
        }
    }
    changed.sort();
    (changed.concat(), r.next_int(1000))
}

#[test]
fn coal_vein_matches_vanilla() {
    let (blocks, next) = run(64, 42, |a, r| ore(a, r, [3, 40, -5], 16 << 4, 17));
    assert_eq!(
        blocks,
        "10,37,2,256;10,37,3,256;10,37,4,256;10,38,2,256;10,38,3,256;10,38,4,256;\
         11,37,1,256;11,37,2,256;11,37,3,256;11,38,1,256;11,38,2,256;11,38,3,256;\
         12,37,1,256;12,37,2,256;12,38,1,256;12,38,2,256;9,37,3,256;9,37,4,256;\
         9,38,3,256;9,38,4,256;"
    );
    assert_eq!(next, 93);
}

#[test]
fn tulip_patch_matches_vanilla() {
    let (blocks, next) = run(63, 7, |a, r| flower_patch(a, r, [0, 64, 0], 38 << 4 | 5));
    assert_eq!(
        blocks,
        "-1,64,0,613;-1,64,1,613;-3,64,0,613;-5,64,0,613;0,64,-2,613;0,64,-3,613;\
         1,64,-2,613;1,64,-7,613;2,64,-5,613;2,64,1,613;3,64,0,613;3,64,1,613;\
         4,64,5,613;5,64,4,613;"
    );
    assert_eq!(next, 443);
}
