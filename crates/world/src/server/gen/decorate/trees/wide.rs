//! The trees with leaning trunks: `WorldGenSavannaTree` (acacia) and `WorldGenCanopyTree`
//! (dark oak).

use super::{clear, on_soil, replaceable, set_dirt, soft, Area, JavaRandom};
use crate::server::gen::decorate::block::{self, Mat};

const ACACIA_LOG: u16 = 162 << 4;
const ACACIA_LEAVES: u16 = 161 << 4;
const DARK_LOG: u16 = 162 << 4 | 1;
const DARK_LEAVES: u16 = 161 << 4 | 1;

/// `EnumFacing.Plane.HORIZONTAL.random(rand)`: north, east, south or west as `[dx, dz]`.
fn direction(r: &mut JavaRandom) -> [i32; 2] {
    [[0, -1], [1, 0], [0, 1], [-1, 0]][r.next_int(4) as usize]
}

/// `WorldGenSavannaTree.func_175924_b`: an acacia leaf over air or leaves.
fn acacia_leaf(a: &mut Area, p: [i32; 3]) {
    if soft(a.block(p)) {
        a.put(p, ACACIA_LEAVES);
    }
}

/// An acacia crown: a layer of radius `wide` without its corners and a 3x3 layer on it, as
/// both crowns of `WorldGenSavannaTree` are.
fn crown(a: &mut Area, [x, y, z]: [i32; 3], wide: i32) {
    for dx in -wide..=wide {
        for dz in -wide..=wide {
            if dx.abs() != wide || dz.abs() != wide {
                acacia_leaf(a, [x + dx, y, z + dz]);
            }
        }
    }
    for dx in -1..=1 {
        for dz in -1..=1 {
            acacia_leaf(a, [x + dx, y + 1, z + dz]);
        }
    }
}

/// `WorldGenSavannaTree.generate`: an acacia with a bent trunk and maybe a second branch.
pub(super) fn acacia(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3]) -> bool {
    let h = r.next_int(3) + r.next_int(3) + 5;
    let radius = |dy| if dy >= h - 1 { 2 } else { i32::from(dy != 0) };
    if y < 1 || y + h >= 256 || !clear(a, p, h, radius, |s, _| replaceable(s)) {
        return false;
    }
    if !on_soil(a, p, false) || y >= 256 - h - 1 {
        return false;
    }
    set_dirt(a, [x, y - 1, z]);
    let [fx, fz] = direction(r);
    let bend = h - r.next_int(4) - 1;
    let mut steps = 3 - r.next_int(3);
    let (mut bx, mut bz, mut top) = (x, z, 0);
    for dy in 0..h {
        if dy >= bend && steps > 0 {
            bx += fx;
            bz += fz;
            steps -= 1;
        }
        if soft(a.block([bx, y + dy, bz])) {
            a.put([bx, y + dy, bz], ACACIA_LOG);
            top = y + dy;
        }
    }
    crown(a, [bx, top, bz], 3);
    for q in [
        [bx + 2, top + 1, bz],
        [bx - 2, top + 1, bz],
        [bx, top + 1, bz + 2],
        [bx, top + 1, bz - 2],
    ] {
        acacia_leaf(a, q);
    }
    let branch = direction(r);
    if branch != [fx, fz] {
        acacia_branch(a, r, p, h, bend, branch);
    }
    true
}

/// The second branch of `WorldGenSavannaTree`, leaning towards `[fx, fz]`.
fn acacia_branch(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    h: i32,
    bend: i32,
    [fx, fz]: [i32; 2],
) {
    let mut dy = bend - r.next_int(2) - 1;
    let mut steps = 1 + r.next_int(3);
    let (mut bx, mut bz, mut top) = (x, z, 0);
    while dy < h && steps > 0 {
        if dy >= 1 {
            bx += fx;
            bz += fz;
            if soft(a.block([bx, y + dy, bz])) {
                a.put([bx, y + dy, bz], ACACIA_LOG);
                top = y + dy;
            }
        }
        dy += 1;
        steps -= 1;
    }
    if top > 0 {
        crown(a, [bx, top, bz], 2);
    }
}

/// `WorldGenCanopyTree.func_181639_b`: a dark oak log over a block a tree can grow into.
fn dark_log(a: &mut Area, p: [i32; 3]) {
    if replaceable(a.block(p)) {
        a.put(p, DARK_LOG);
    }
}

/// `WorldGenCanopyTree.func_150526_a`: a dark oak leaf over air only.
fn dark_leaf(a: &mut Area, p: [i32; 3]) {
    if block::material(a.block(p)) == Mat::Air {
        a.put(p, DARK_LEAVES);
    }
}

/// `WorldGenCanopyTree.generate`: a 2x2 dark oak with a flat crown and hanging log stubs.
pub(super) fn dark_oak(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3]) -> bool {
    let h = r.next_int(3) + r.next_int(2) + 6;
    if y < 1 || y + h + 1 >= 256 || !on_soil(a, p, false) {
        return false;
    }
    let radius = |dy| if dy >= h - 1 { 2 } else { i32::from(dy != 0) };
    if !clear(a, p, h, radius, |s, _| replaceable(s)) {
        return false;
    }
    for [dx, dz] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
        set_dirt(a, [x + dx, y - 1, z + dz]);
    }
    let [fx, fz] = direction(r);
    let bend = h - r.next_int(4);
    let mut steps = 2 - r.next_int(3);
    let (mut bx, mut bz) = (x, z);
    for dy in 0..h {
        if dy >= bend && steps > 0 {
            bx += fx;
            bz += fz;
            steps -= 1;
        }
        if soft(a.block([bx, y + dy, bz])) {
            for [dx, dz] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                dark_log(a, [bx + dx, y + dy, bz + dz]);
            }
        }
    }
    dark_crown(a, r, [bx, y + h - 1, bz]);
    dark_stubs(a, r, p, [bx, y + h - 1, bz]);
    true
}

/// The crown of `WorldGenCanopyTree` around the trunk top `[bx, top, bz]`.
fn dark_crown(a: &mut Area, r: &mut JavaRandom, [bx, top, bz]: [i32; 3]) {
    for dx in -2..=0 {
        for dz in -2..=0 {
            let upper = (dx > -2 || dz > -1) && (dx != -1 || dz != -2);
            for ly in [top - 1, top + 1] {
                if ly > top && !upper {
                    continue;
                }
                dark_leaf(a, [bx + dx, ly, bz + dz]);
                dark_leaf(a, [1 + bx - dx, ly, bz + dz]);
                dark_leaf(a, [bx + dx, ly, 1 + bz - dz]);
                dark_leaf(a, [1 + bx - dx, ly, 1 + bz - dz]);
            }
        }
    }
    if r.next_boolean() {
        for [dx, dz] in [[0, 0], [1, 0], [1, 1], [0, 1]] {
            dark_leaf(a, [bx + dx, top + 2, bz + dz]);
        }
    }
    dark_layer(a, [bx, top, bz]);
}

/// The 8 by 8 leaf layer at the trunk top, less its corners.
fn dark_layer(a: &mut Area, [bx, top, bz]: [i32; 3]) {
    for dx in -3..=4i32 {
        for dz in -3..=4i32 {
            let corner = matches!(dx, -3 | 4) && matches!(dz, -3 | 4);
            if !corner && (dx.abs() < 3 || dz.abs() < 3) {
                dark_leaf(a, [bx + dx, top, bz + dz]);
            }
        }
    }
}

/// The log stubs around the trunk of `WorldGenCanopyTree`, each with a small leaf blob.
fn dark_stubs(a: &mut Area, r: &mut JavaRandom, [x, _, z]: [i32; 3], [bx, top, bz]: [i32; 3]) {
    for dx in -1..=2 {
        for dz in -1..=2 {
            if (0..=1).contains(&dx) && (0..=1).contains(&dz) || r.next_int(3) > 0 {
                continue;
            }
            let n = r.next_int(3) + 2;
            for i in 0..n {
                dark_log(a, [x + dx, top - i - 1, z + dz]);
            }
            for i in -1..=1 {
                for j in -1..=1 {
                    dark_leaf(a, [bx + dx + i, top, bz + dz + j]);
                }
            }
            for i in -2..=2i32 {
                for j in -2..=2i32 {
                    if i.abs() != 2 || j.abs() != 2 {
                        dark_leaf(a, [bx + dx + i, top - 1, bz + dz + j]);
                    }
                }
            }
        }
    }
}
