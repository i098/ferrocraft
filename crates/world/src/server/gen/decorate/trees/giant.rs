//! The 2x2 trees of `WorldGenHugeTrees`: `WorldGenMegaJungle` and `WorldGenMegaPineTree`.

use super::{
    clear, replaceable, set_dirt, soft, Area, JavaRandom, EAST, LEAVES, LOG, NORTH, SOUTH, VINE,
    WEST,
};
use crate::server::gen::decorate::block;

const JUNGLE_LOG: u16 = LOG | 3;
const JUNGLE_LEAVES: u16 = LEAVES | 3;
const SPRUCE_LOG: u16 = LOG | 1;
const SPRUCE_LEAVES: u16 = LEAVES | 1;
const PODZOL: u16 = 3 << 4 | 2;

/// `WorldGenHugeTrees.func_150533_a` (`getHeight`): `base + nextInt(3) + nextInt(extra)`.
fn height(r: &mut JavaRandom, base: i32, extra: i32) -> i32 {
    let mut h = r.next_int(3) + base;
    if extra > 1 {
        h += r.next_int(extra);
    }
    h
}

/// `WorldGenHugeTrees.ensureGrowable`: room for the tree and grass or dirt under it, then
/// dirt under the four trunk blocks.
fn growable(a: &mut Area, p @ [x, y, z]: [i32; 3], h: i32) -> bool {
    let radius = |dy| if dy == 0 { 1 } else { 2 };
    if y < 1 || y + h >= 256 || !clear(a, p, h, radius, |s, _| replaceable(s)) {
        return false;
    }
    if !matches!(
        block::id(a.block([x, y - 1, z])),
        super::GRASS | super::DIRT
    ) || y < 2
    {
        return false;
    }
    for [dx, dz] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
        set_dirt(a, [x + dx, y - 1, z + dz]);
    }
    true
}

/// `WorldGenHugeTrees.func_175925_a`: a leaf disc of radius `radius` around a 2x2 trunk.
fn wide_layer(a: &mut Area, [x, y, z]: [i32; 3], radius: i32, leaf: u16) {
    let rr = radius * radius;
    for dx in -radius..=radius + 1 {
        for dz in -radius..=radius + 1 {
            let (ex, ez) = (dx - 1, dz - 1);
            let inside = dx * dx + dz * dz <= rr
                || ex * ex + ez * ez <= rr
                || dx * dx + ez * ez <= rr
                || ex * ex + dz * dz <= rr;
            if inside && soft(a.block([x + dx, y, z + dz])) {
                a.put([x + dx, y, z + dz], leaf);
            }
        }
    }
}

/// `WorldGenHugeTrees.func_175928_b`: a leaf disc of radius `radius` around one block.
fn layer(a: &mut Area, [x, y, z]: [i32; 3], radius: i32, leaf: u16) {
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            if dx * dx + dz * dz <= radius * radius && soft(a.block([x + dx, y, z + dz])) {
                a.put([x + dx, y, z + dz], leaf);
            }
        }
    }
}

/// `WorldGenMegaJungle.func_181632_a`: a vine on two in three sides that are air.
fn vine(a: &mut Area, r: &mut JavaRandom, p: [i32; 3], side: u16) {
    if r.next_int(3) > 0 && a.air(p) {
        a.put(p, VINE | side);
    }
}

/// `WorldGenMegaJungle.generate`: a 2x2 jungle tree with side branches and vines.
pub(super) fn jungle(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3]) -> bool {
    let h = height(r, 10, 20);
    if !growable(a, p, h) {
        return false;
    }
    for dy in -2..=0 {
        wide_layer(a, [x, y + h + dy, z], 3 - dy, JUNGLE_LEAVES);
    }
    let mut by = y + h - 2 - r.next_int(4);
    while by > y + h / 2 {
        jungle_branch(a, r, p, by);
        by -= 2 + r.next_int(4);
    }
    for dy in 0..h {
        jungle_trunk(a, r, [x, y + dy, z], dy, h);
    }
    true
}

/// One side branch of `WorldGenMegaJungle` at height `by`, with its leaf blob.
fn jungle_branch(a: &mut Area, r: &mut JavaRandom, [x, _, z]: [i32; 3], by: i32) {
    let angle = r.next_float() * std::f32::consts::PI * 2.0;
    let (mut bx, mut bz) = (x, z);
    for i in 0..5 {
        bx = x + (1.5 + crate::cos(angle) * i as f32) as i32;
        bz = z + (1.5 + crate::sin(angle) * i as f32) as i32;
        a.put([bx, by - 3 + i / 2, bz], JUNGLE_LOG);
    }
    let n = 1 + r.next_int(2);
    for ly in by - n..=by {
        layer(a, [bx, ly, bz], 1 - (ly - by), JUNGLE_LEAVES);
    }
}

/// One layer of the 2x2 trunk of `WorldGenMegaJungle`, with vines on its outer sides.
fn jungle_trunk(a: &mut Area, r: &mut JavaRandom, [x, y, z]: [i32; 3], dy: i32, h: i32) {
    jungle_log(a, r, [x, y, z], dy, [([-1, 0], EAST), ([0, -1], SOUTH)]);
    if dy < h - 1 {
        jungle_log(a, r, [x + 1, y, z], dy, [([1, 0], WEST), ([0, -1], SOUTH)]);
        jungle_log(
            a,
            r,
            [x + 1, y, z + 1],
            dy,
            [([1, 0], WEST), ([0, 1], NORTH)],
        );
        jungle_log(a, r, [x, y, z + 1], dy, [([-1, 0], EAST), ([0, 1], NORTH)]);
    }
}

/// One trunk block of `WorldGenMegaJungle` and, above the first layer, its two vines.
fn jungle_log(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    dy: i32,
    vines: [([i32; 2], u16); 2],
) {
    if replaceable(a.block([x, y, z])) {
        a.put([x, y, z], JUNGLE_LOG);
        if dy > 0 {
            for ([vx, vz], side) in vines {
                vine(a, r, [x + vx, y, z + vz], side);
            }
        }
    }
}

/// `WorldGenMegaPineTree.generate`: a mega pine, or a mega spruce if `spruce`.
pub(super) fn pine(
    a: &mut Area,
    r: &mut JavaRandom,
    p @ [x, y, z]: [i32; 3],
    spruce: bool,
) -> bool {
    let h = height(r, 13, 15);
    if !growable(a, p, h) {
        return false;
    }
    pine_crown(a, r, [x, y + h, z], spruce);
    for dy in 0..h {
        for [dx, dz] in [[0, 0], [1, 0], [1, 1], [0, 1]] {
            if (dx, dz) != (0, 0) && dy >= h - 1 {
                break;
            }
            if soft(a.block([x + dx, y + dy, z + dz])) {
                a.put([x + dx, y + dy, z + dz], SPRUCE_LOG);
            }
        }
    }
    podzol_patches(a, r, p);
    true
}

/// `WorldGenMegaPineTree.func_150541_a`: the leaf cone down from the top `[x, top, z]`.
fn pine_crown(a: &mut Area, r: &mut JavaRandom, [x, top, z]: [i32; 3], spruce: bool) {
    let length = r.next_int(5) + if spruce { 13 } else { 3 };
    let mut last = 0;
    for ly in top - length..=top {
        let d = top - ly;
        let radius = (d as f32 / length as f32 * 3.5).floor() as i32;
        let bump = d > 0 && radius == last && ly & 1 == 0;
        wide_layer(a, [x, ly, z], radius + i32::from(bump), SPRUCE_LEAVES);
        last = radius;
    }
}

/// `WorldGenMegaPineTree.genDecorations`: podzol discs at the corners and at random spots of
/// the ring three blocks out.
fn podzol_patches(a: &mut Area, r: &mut JavaRandom, [x, y, z]: [i32; 3]) {
    for [dx, dz] in [[-1, -1], [2, -1], [-1, 2], [2, 2]] {
        podzol_disc(a, [x + dx, y, z + dz]);
    }
    for _ in 0..5 {
        let n = r.next_int(64);
        let (i, j) = (n % 8, n / 8);
        if i == 0 || i == 7 || j == 0 || j == 7 {
            podzol_disc(a, [x - 3 + i, y, z - 3 + j]);
        }
    }
}

/// `WorldGenMegaPineTree.func_175934_c`: a 5x5 disc without corners.
fn podzol_disc(a: &mut Area, [x, y, z]: [i32; 3]) {
    for dx in -2..=2i32 {
        for dz in -2..=2i32 {
            if dx.abs() != 2 || dz.abs() != 2 {
                podzol(a, [x + dx, y, z + dz]);
            }
        }
    }
}

/// `WorldGenMegaPineTree.func_175933_b`: the first grass or dirt from two above down to three
/// below turns to podzol; a solid block below stops the search.
fn podzol(a: &mut Area, [x, y, z]: [i32; 3]) {
    for dy in (-3..=2).rev() {
        let s = a.block([x, y + dy, z]);
        if matches!(block::id(s), super::GRASS | super::DIRT) {
            a.put([x, y + dy, z], PODZOL);
            return;
        }
        if block::material(s) != block::Mat::Air && dy < 0 {
            return;
        }
    }
}
