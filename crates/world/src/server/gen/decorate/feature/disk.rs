//! `WorldGenSand`, `WorldGenClay`, `WorldGenDesertWells` and `WorldGenBlockBlob`.

use super::down;
use crate::server::{
    gen::decorate::{
        area::Area,
        block::{self, Mat},
    },
    JavaRandom,
};

/// A disk of radius `2..radius` around `p` under water, `half` blocks up and down, replacing
/// the blocks `hit` accepts with `state`.
fn water_disk(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    (radius, half, state): (i32, i32, u16),
    hit: fn(u16) -> bool,
) {
    if block::material(a.block([x, y, z])) != Mat::Water {
        return;
    }
    let k = r.next_int(radius - 2) + 2;
    for i in x - k..=x + k {
        for j in z - k..=z + k {
            if (i - x) * (i - x) + (j - z) * (j - z) <= k * k {
                for h in y - half..=y + half {
                    if hit(block::id(a.block([i, h, j]))) {
                        a.put([i, h, j], state);
                    }
                }
            }
        }
    }
}

/// `WorldGenSand(state, radius).generate`: sand or gravel over dirt and grass.
pub(in crate::server::gen::decorate) fn disk(
    a: &mut Area,
    r: &mut JavaRandom,
    p: [i32; 3],
    state: u16,
    radius: i32,
) {
    water_disk(a, r, p, (radius, 2, state), |id| id == 3 || id == 2);
}

/// `WorldGenClay(4).generate`: clay over dirt and clay.
pub(in crate::server::gen::decorate) fn clay(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    water_disk(a, r, p, (4, 1, 82 << 4), |id| id == 3 || id == 82);
}

const SANDSTONE: u16 = 24 << 4;
const SANDSTONE_SLAB: u16 = 44 << 4 | 1;
const FLOWING_WATER: u16 = 8 << 4;

/// `WorldGenDesertWells.generate`.
pub(in crate::server::gen::decorate) fn desert_well(a: &mut Area, p: [i32; 3]) {
    let mut p = p;
    while a.air(p) && p[1] > 2 {
        p = down(p);
    }
    if a.block(p) != 12 << 4 {
        return;
    }
    let [x, y, z] = p;
    for i in -2..=2 {
        for j in -2..=2 {
            if a.air([x + i, y - 1, z + j]) && a.air([x + i, y - 2, z + j]) {
                return;
            }
        }
    }
    for h in -1..=0 {
        for i in -2..=2 {
            for j in -2..=2 {
                a.put([x + i, y + h, z + j], SANDSTONE);
            }
        }
    }
    for q in [
        p,
        [x, y, z - 1],
        [x + 1, y, z],
        [x, y, z + 1],
        [x - 1, y, z],
    ] {
        a.put(q, FLOWING_WATER);
    }
    well_top(a, p);
}

/// The rim, roof and pillars of `WorldGenDesertWells`.
fn well_top(a: &mut Area, [x, y, z]: [i32; 3]) {
    for i in -2..=2 {
        for j in -2..=2 {
            if i == -2 || i == 2 || j == -2 || j == 2 {
                a.put([x + i, y + 1, z + j], SANDSTONE);
            }
        }
    }
    for q in [[2, 0], [-2, 0], [0, 2], [0, -2]] {
        a.put([x + q[0], y + 1, z + q[1]], SANDSTONE_SLAB);
    }
    for i in -1..=1 {
        for j in -1..=1 {
            let s = if i == 0 && j == 0 {
                SANDSTONE
            } else {
                SANDSTONE_SLAB
            };
            a.put([x + i, y + 4, z + j], s);
        }
    }
    for h in 1..=3 {
        for (i, j) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            a.put([x + i, y + h, z + j], SANDSTONE);
        }
    }
}

/// `WorldGenBlockBlob(mossy_cobblestone, 0).generate`: the taiga boulder.
pub(in crate::server::gen::decorate) fn boulder(a: &mut Area, r: &mut JavaRandom, mut p: [i32; 3]) {
    while p[1] > 3 {
        let below = a.block(down(p));
        if !a.air(down(p)) && matches!(block::id(below), 1..=3) {
            break;
        }
        p = down(p);
    }
    if p[1] <= 3 {
        return;
    }
    for _ in 0..3 {
        let j = r.next_int(2);
        let k = r.next_int(2);
        let l = r.next_int(2);
        let f = (j + k + l) as f32 * 0.333 + 0.5;
        let limit = f64::from(f * f);
        let [x, y, z] = p;
        for i in x - j..=x + j {
            for h in y - k..=y + k {
                for g in z - l..=z + l {
                    let d = [i - x, h - y, g - z].map(f64::from);
                    if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= limit {
                        a.put([i, h, g], 48 << 4);
                    }
                }
            }
        }
        let dx = -1 + r.next_int(2);
        let dy = -r.next_int(2);
        p = [x + dx, y + dy, z - 1 + r.next_int(2)];
    }
}
