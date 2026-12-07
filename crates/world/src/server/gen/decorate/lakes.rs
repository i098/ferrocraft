//! `WorldGenLakes`.
use super::{
    area::Area,
    biome::{self, Kind},
    block::{self, Mat},
};
use crate::server::JavaRandom;

const STONE: u16 = 1 << 4;
const GRASS: u16 = 2 << 4;
const DIRT_ID: u16 = 3;
const ICE: u16 = 79 << 4;
const MYCELIUM: u16 = 110 << 4;

/// The 16x8x16 lake shape of `WorldGenLakes.generate`, indexed `(x * 16 + z) * 8 + y`.
type Shape = [bool; 2048];

fn at(s: &Shape, x: i32, z: i32, y: i32) -> bool {
    s[((x * 16 + z) * 8 + y) as usize]
}

/// `WorldGenLakes(liquid).generate`: a blob of `liquid` (lower half) and air (upper half),
/// with grass edges, a stone rim for lava and ice on cold water.
pub(super) fn lake(a: &mut Area, r: &mut JavaRandom, p: [i32; 3], liquid: u16) -> bool {
    let (x, mut y, z) = (p[0] - 8, p[1], p[2] - 8);
    while y > 5 && a.air([x, y, z]) {
        y -= 1;
    }
    if y <= 4 {
        return false;
    }
    let o = [x, y - 4, z];
    let s = shape(r);
    if !fits(a, &s, o, liquid) {
        return false;
    }
    each(0..8, |x, z, y| {
        if at(&s, x, z, y) {
            a.put(add(o, x, y, z), if y >= 4 { 0 } else { liquid });
        }
    });
    grass_edges(a, &s, o);
    match block::material(liquid) {
        Mat::Lava => stone_rim(a, r, &s, o),
        Mat::Water => freeze(a, o),
        _ => {}
    }
    true
}

fn add(o: [i32; 3], x: i32, y: i32, z: i32) -> [i32; 3] {
    [o[0] + x, o[1] + y, o[2] + z]
}

/// Runs `f(x, z, y)` over the 16x16 columns and the layers `ys`, in the vanilla loop order.
fn each(ys: std::ops::Range<i32>, mut f: impl FnMut(i32, i32, i32)) {
    for x in 0..16 {
        for z in 0..16 {
            for y in ys.clone() {
                f(x, z, y);
            }
        }
    }
}

/// The 4 to 7 ellipsoids that make the lake shape.
fn shape(r: &mut JavaRandom) -> Shape {
    let mut s = [false; 2048];
    for _ in 0..r.next_int(4) + 4 {
        let sx = r.next_double() * 6.0 + 3.0;
        let sy = r.next_double() * 4.0 + 2.0;
        let sz = r.next_double() * 6.0 + 3.0;
        let cx = r.next_double() * (16.0 - sx - 2.0) + 1.0 + sx / 2.0;
        let cy = r.next_double() * (8.0 - sy - 4.0) + 2.0 + sy / 2.0;
        let cz = r.next_double() * (16.0 - sz - 2.0) + 1.0 + sz / 2.0;
        for x in 1..15 {
            for z in 1..15 {
                for y in 1..7 {
                    let dx = (f64::from(x) - cx) / (sx / 2.0);
                    let dy = (f64::from(y) - cy) / (sy / 2.0);
                    let dz = (f64::from(z) - cz) / (sz / 2.0);
                    if dx * dx + dy * dy + dz * dz < 1.0 {
                        s[((x * 16 + z) * 8 + y) as usize] = true;
                    }
                }
            }
        }
    }
    s
}

/// A cell outside the shape next to a cell in it.
fn edge(s: &Shape, x: i32, z: i32, y: i32) -> bool {
    !at(s, x, z, y)
        && (x < 15 && at(s, x + 1, z, y)
            || x > 0 && at(s, x - 1, z, y)
            || z < 15 && at(s, x, z + 1, y)
            || z > 0 && at(s, x, z - 1, y)
            || y < 7 && at(s, x, z, y + 1)
            || y > 0 && at(s, x, z, y - 1))
}

/// No liquid at the upper edge and only solid or the same liquid at the lower edge.
fn fits(a: &Area, s: &Shape, o: [i32; 3], liquid: u16) -> bool {
    let mut ok = true;
    each(0..8, |x, z, y| {
        if ok && edge(s, x, z, y) {
            let b = a.block(add(o, x, y, z));
            let m = block::material(b);
            ok = !(y >= 4 && m.is_liquid()
                || y < 4 && !m.is_solid() && block::id(b) != block::id(liquid));
        }
    });
    ok
}

/// Dirt under an open cell of the upper half that sees sky light becomes the biome's top block
/// (mycelium in mushroom biomes, else grass). The cell has sky light when its column is open
/// (`Chunk.relightBlock`), or from the side when `World.checkLight` could run for the air the
/// lake made (the chunks within 17 blocks are there); else it keeps the light of the solid
/// block it was, 0.
fn grass_edges(a: &mut Area, s: &Shape, o: [i32; 3]) {
    each(4..8, |x, z, y| {
        let below = add(o, x, y - 1, z);
        let q = add(o, x, y, z);
        if at(s, x, z, y)
            && block::id(a.block(below)) == DIRT_ID
            && (a.sees_sky(q) || a.loaded(q, 17) && a.sky_light(q) > 0)
        {
            let top = match biome::info(a.biome(below[0], below[2])).kind {
                Kind::Mushroom => MYCELIUM,
                _ => GRASS,
            };
            a.put(below, top);
        }
    });
}

/// Lava lakes: solid edge cells become stone, the upper ones at a 1 in 2 chance.
fn stone_rim(a: &mut Area, r: &mut JavaRandom, s: &Shape, o: [i32; 3]) {
    each(0..8, |x, z, y| {
        let q = add(o, x, y, z);
        if edge(s, x, z, y)
            && (y < 4 || r.next_int(2) != 0)
            && block::material(a.block(q)).is_solid()
        {
            a.put(q, STONE);
        }
    });
}

/// Water lakes: `World.canBlockFreezeWater` on layer 4 turns still water to ice.
fn freeze(a: &mut Area, o: [i32; 3]) {
    each(4..5, |x, z, y| {
        let q = add(o, x, y, z);
        let b = a.block(q);
        if (b == 8 << 4 || b == 9 << 4)
            && a.temperature(q) <= 0.15
            && (0..256).contains(&q[1])
            && a.block_light(q) < 10
        {
            a.put(q, ICE);
        }
    });
}
