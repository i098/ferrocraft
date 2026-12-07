//! `WorldGenBigMushroom`: the huge brown and red mushrooms.

use super::{clear, soft, Area, JavaRandom};
use crate::server::gen::decorate::block;

const BROWN: u16 = 99;
const RED: u16 = 100;
/// `BlockHugeMushroom.EnumType` metadata.
const ALL_INSIDE: u16 = 0;
const NORTH_WEST: u16 = 1;
const NORTH_EAST: u16 = 3;
const CENTER: u16 = 5;
const SOUTH_WEST: u16 = 7;
const SOUTH_EAST: u16 = 9;
const STEM: u16 = 10;

/// The type pick of `WorldGenBigMushroom.generate` when it has none: the block id.
pub(super) fn pick(r: &mut JavaRandom) -> u16 {
    if r.next_boolean() {
        BROWN
    } else {
        RED
    }
}

/// `WorldGenBigMushroom.generate` with mushroom block `id`.
pub(super) fn generate(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3], id: u16) -> bool {
    let h = r.next_int(3) + 4;
    let radius = |dy| if dy <= 3 { 0 } else { 3 };
    if y < 1 || y + h + 1 >= 256 || !clear(a, p, h, radius, |s, _| soft(s)) {
        return false;
    }
    if !matches!(block::id(a.block([x, y - 1, z])), 2 | 3 | 110) {
        return false;
    }
    let top = y + h;
    let start = if id == RED { top - 3 } else { top };
    for ly in start..=top {
        let radius = match (id == BROWN, ly < top) {
            (true, _) => 3,
            (false, true) => 2,
            (false, false) => 1,
        };
        cap_layer(a, [x, ly, z], radius, id, ly < top);
    }
    stem(a, p, h, id);
    true
}

/// The stem of height `h` through every block that is not an opaque cube.
fn stem(a: &mut Area, [x, y, z]: [i32; 3], h: i32, id: u16) {
    for dy in 0..h {
        if !block::opaque_cube(a.block([x, y + dy, z])) {
            a.put([x, y + dy, z], id << 4 | STEM);
        }
    }
}

/// One cap layer of radius `n` at `[x, y, z]`; `below` is a layer under the top one.
fn cap_layer(a: &mut Area, [x, y, z]: [i32; 3], n: i32, id: u16, below: bool) {
    let (x0, x1, z0, z1) = (x - n, x + n, z - n, z + n);
    for lx in x0..=x1 {
        for lz in z0..=z1 {
            let edge_x = lx == x0 || lx == x1;
            let edge_z = lz == z0 || lz == z1;
            if (id == BROWN || below) && edge_x && edge_z {
                continue;
            }
            let mut t = side(lx, lz, (x0, x1, z0, z1));
            if id == BROWN || below {
                t = corner(lx, lz, [x, z], n).unwrap_or(t);
            }
            if t == CENTER && below {
                t = ALL_INSIDE;
            }
            if t != ALL_INSIDE && !block::opaque_cube(a.block([lx, y, lz])) {
                a.put([lx, y, lz], id << 4 | t);
            }
        }
    }
}

/// The face type from the position in the square: 5 in the middle, minus 1 on the west edge,
/// plus 1 on the east, minus 3 on the north, plus 3 on the south.
fn side(lx: i32, lz: i32, (x0, x1, z0, z1): (i32, i32, i32, i32)) -> u16 {
    let mut t = 5i32;
    if lx == x0 {
        t -= 1;
    } else if lx == x1 {
        t += 1;
    }
    if lz == z0 {
        t -= 3;
    } else if lz == z1 {
        t += 3;
    }
    t as u16
}

/// The cut-corner faces next to each removed corner of a layer of radius `n`; the last match
/// wins, as in vanilla.
fn corner(lx: i32, lz: i32, [x, z]: [i32; 2], n: i32) -> Option<u16> {
    let (dx, dz) = (lx - x, lz - z);
    let m = n - 1;
    [
        (dx == -m && dz == -n || dx == -n && dz == -m, NORTH_WEST),
        (dx == m && dz == -n || dx == n && dz == -m, NORTH_EAST),
        (dx == -m && dz == n || dx == -n && dz == m, SOUTH_WEST),
        (dx == m && dz == n || dx == n && dz == m, SOUTH_EAST),
    ]
    .into_iter()
    .rev()
    .find(|&(hit, _)| hit)
    .map(|(_, t)| t)
}
