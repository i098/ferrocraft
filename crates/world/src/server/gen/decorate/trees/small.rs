//! The small round trees: `WorldGenTrees`, `WorldGenForest`, `WorldGenSwamp` and
//! `WorldGenShrub`.

use super::{
    clear, keep, leaf_vines, on_soil, replaceable, set_dirt, soft, Area, JavaRandom, Mat, EAST,
    LEAVES, LOG, NORTH, SOUTH, WEST,
};
use crate::server::gen::decorate::block;

/// Air, leaves or a replaceable plant: what `WorldGenTrees` writes over.
fn plant(s: u16) -> bool {
    soft(s) || block::material(s) == Mat::ReplaceablePlant
}

/// The check and ground rule of `WorldGenTrees` and `WorldGenForest`, then `setDirtAt`.
fn start(a: &mut Area, p: [i32; 3], h: i32, farmland: bool) -> bool {
    let y = p[1];
    let ok = y >= 1
        && y + h < 256
        && clear(
            a,
            p,
            h,
            |dy| if dy >= h - 1 { 2 } else { i32::from(dy != 0) },
            |s, _| replaceable(s),
        )
        && on_soil(a, p, farmland)
        && y < 256 - h - 1;
    if ok {
        set_dirt(a, [p[0], y - 1, p[2]]);
    }
    ok
}

/// The four square leaf layers on top of the trunk, of radius `base - dy / 2`.
fn canopy(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    h: i32,
    base: i32,
    (leaf, over): (u16, fn(u16) -> bool),
) {
    for ly in y - 3 + h..=y + h {
        let dy = ly - (y + h);
        let radius = base - dy / 2;
        for lx in x - radius..=x + radius {
            for lz in z - radius..=z + radius {
                if keep(r, lx - x, lz - z, radius, dy == 0) && over(a.block([lx, ly, lz])) {
                    a.put([lx, ly, lz], leaf);
                }
            }
        }
    }
}

/// `WorldGenTrees.generate`: an oak, or with `jungle` (log, leaves) a jungle tree with vines
/// and cocoa.
pub(super) fn trees(
    a: &mut Area,
    r: &mut JavaRandom,
    p @ [x, y, z]: [i32; 3],
    base: i32,
    jungle: Option<(u16, u16)>,
) -> bool {
    let h = r.next_int(3) + base;
    if !start(a, p, h, true) {
        return false;
    }
    let (log, leaf) = jungle.unwrap_or((LOG, LEAVES));
    canopy(a, r, p, h, 1, (leaf, plant));
    for dy in 0..h {
        if !plant(a.block([x, y + dy, z])) {
            continue;
        }
        a.put([x, y + dy, z], log);
        if jungle.is_some() && dy > 0 {
            for (q, side) in [
                ([x - 1, y + dy, z], EAST),
                ([x + 1, y + dy, z], WEST),
                ([x, y + dy, z - 1], SOUTH),
                ([x, y + dy, z + 1], NORTH),
            ] {
                if r.next_int(3) > 0 && a.air(q) {
                    a.put(q, super::VINE | side);
                }
            }
        }
    }
    if jungle.is_some() {
        leaf_vines(a, r, p, h);
        if r.next_int(5) == 0 && h > 5 {
            cocoa(a, r, p, h);
        }
    }
    true
}

/// The cocoa pods of `WorldGenTrees`: two rings below the leaves, facing the trunk.
fn cocoa(a: &mut Area, r: &mut JavaRandom, [x, y, z]: [i32; 3], h: i32) {
    // `EnumFacing.Plane.HORIZONTAL` order (north, east, south, west) with the facing's
    // horizontal index (south 0, west 1, north 2, east 3).
    const SIDES: [([i32; 2], u16); 4] = [([0, -1], 2), ([1, 0], 3), ([0, 1], 0), ([-1, 0], 1)];
    for ring in 0..2 {
        for ([dx, dz], facing) in SIDES {
            if r.next_int(4 - ring) == 0 {
                let age = r.next_int(3) as u16;
                a.put(
                    [x - dx, y + h - 5 + ring, z - dz],
                    127 << 4 | age << 2 | facing,
                );
            }
        }
    }
}

/// `WorldGenForest.generate`: a birch, taller if `tall`.
pub(super) fn birch(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3], tall: bool) -> bool {
    let mut h = r.next_int(3) + 5;
    if tall {
        h += r.next_int(7);
    }
    if !start(a, p, h, true) {
        return false;
    }
    canopy(a, r, p, h, 1, (LEAVES | 2, soft));
    for dy in 0..h {
        if soft(a.block([x, y + dy, z])) {
            a.put([x, y + dy, z], LOG | 2);
        }
    }
    true
}

/// Water, which `WorldGenSwamp` stands in and grows its trunk through.
fn water(s: u16) -> bool {
    matches!(block::id(s), 8 | 9)
}

/// `WorldGenSwamp.generate`: an oak that may stand in water, with vines on its leaves.
pub(super) fn swamp(a: &mut Area, r: &mut JavaRandom, [x, mut y, z]: [i32; 3]) -> bool {
    let h = r.next_int(4) + 5;
    while block::material(a.block([x, y - 1, z])) == Mat::Water {
        y -= 1;
    }
    let p = [x, y, z];
    let radius = |dy| match dy {
        0 => 0,
        _ if dy >= h - 1 => 3,
        _ => 1,
    };
    if y < 1 || y + h >= 256 || !clear(a, p, h, radius, |s, dy| soft(s) || water(s) && dy == 0) {
        return false;
    }
    if !on_soil(a, p, false) || y >= 256 - h - 1 {
        return false;
    }
    set_dirt(a, [x, y - 1, z]);
    canopy(a, r, p, h, 2, (LEAVES, |s| !block::opaque_cube(s)));
    for dy in 0..h {
        let s = a.block([x, y + dy, z]);
        if soft(s) || water(s) {
            a.put([x, y + dy, z], LOG);
        }
    }
    leaf_vines(a, r, p, h);
    true
}

/// `WorldGenShrub.generate`: a jungle log with a small leaf cone on the first ground below.
pub(super) fn bush(a: &mut Area, r: &mut JavaRandom, [x, mut y, z]: [i32; 3]) -> bool {
    while soft(a.block([x, y, z])) && y > 0 {
        y -= 1;
    }
    if !matches!(block::id(a.block([x, y, z])), super::DIRT | super::GRASS) {
        return true;
    }
    y += 1;
    a.put([x, y, z], LOG | 3);
    for ly in y..=y + 2 {
        let radius = 2 - (ly - y);
        for lx in x - radius..=x + radius {
            for lz in z - radius..=z + radius {
                if keep(r, lx - x, lz - z, radius, false)
                    && !block::opaque_cube(a.block([lx, ly, lz]))
                {
                    a.put([lx, ly, lz], LEAVES);
                }
            }
        }
    }
    true
}
