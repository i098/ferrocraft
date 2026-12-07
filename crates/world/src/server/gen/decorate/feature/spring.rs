//! `WorldGenLiquids` and the block ticks it runs at once through `World.forceBlockUpdateTick`
//! (`scheduledUpdatesAreImmediate`): `BlockDynamicLiquid.updateTick`, `BlockStaticLiquid`
//! neighbour updates, `BlockLiquid.checkForMixing` and sand and gravel that fall.
//!
//! shortcut: of the neighbour updates the flow sends, only liquids, sand and gravel react;
//! plants next to a flow do not drop. Port their `onNeighborBlockChange` if a spring test shows
//! a difference.

use super::{down, sides};
use crate::server::gen::decorate::{
    area::Area,
    block::{self, Mat},
};

/// `WorldGenLiquids(flowing).generate`: a spring in a stone wall with one open side.
/// `flowing` is the flowing liquid block id (8 or 10). It reads no random number: the spring
/// ticks at level 0.
pub(in crate::server::gen::decorate) fn spring(a: &mut Area, p: [i32; 3], flowing: u16) {
    let [x, y, z] = p;
    let stone = |a: &Area, q| block::id(a.block(q)) == 1;
    if !stone(a, [x, y + 1, z]) || !stone(a, down(p)) || !(a.air(p) || stone(a, p)) {
        return;
    }
    let walls = sides(p).iter().filter(|&&q| stone(a, q)).count();
    let open = sides(p).iter().filter(|&&q| a.air(q)).count();
    if walls == 3 && open == 1 {
        // `onBlockAdded` schedules a tick that runs later, not at once; it is not modelled.
        a.put(p, flowing << 4);
        tick(a, p);
    }
}

/// `World.setBlockState`: `onBlockAdded` when the block changes, and the neighbour updates
/// with flag 1.
fn set(a: &mut Area, p: [i32; 3], state: u16, notify: bool) {
    let old = a.block(p);
    if old == state || !(0..256).contains(&p[1]) {
        return;
    }
    a.put(p, state);
    if block::id(old) != block::id(state) {
        match block::id(state) {
            8 | 10 if !mixes(a, p) => schedule(a, p, block::id(state)),
            id @ (12 | 13) => schedule(a, p, id),
            9 | 11 => {
                mixes(a, p);
            }
            _ => {}
        }
    }
    if notify {
        let [x, y, z] = p;
        for q in [
            [x - 1, y, z],
            [x + 1, y, z],
            [x, y - 1, z],
            [x, y + 1, z],
            [x, y, z - 1],
            [x, y, z + 1],
        ] {
            neighbour(a, q);
        }
    }
}

/// `onNeighborBlockChange` of a liquid or a falling block at `p`.
fn neighbour(a: &mut Area, p: [i32; 3]) {
    let s = a.block(p);
    match block::id(s) {
        8 | 10 => {
            mixes(a, p);
        }
        9 | 11 if !mixes(a, p) => {
            let flowing = block::id(s) - 1;
            set(a, p, flowing << 4 | block::meta(s), false);
            schedule(a, p, flowing);
        }
        id @ (12 | 13) => schedule(a, p, id),
        _ => {}
    }
}

/// `BlockFalling.checkFallable` with `fallInstantly` (set while a chunk populates): the block
/// drops to the bottom of the air or liquid below it as its default state.
fn fall(a: &mut Area, p @ [x, y, z]: [i32; 3]) {
    let open = |a: &Area, q| {
        let s = a.block(q);
        block::id(s) == 51 || matches!(block::material(s), Mat::Air | Mat::Water | Mat::Lava)
    };
    if y < 0 || !open(a, [x, y - 1, z]) {
        return;
    }
    let id = block::id(a.block(p));
    set(a, p, 0, true);
    let mut b = y - 1;
    while open(a, [x, b, z]) && b > 0 {
        b -= 1;
    }
    if b > 0 {
        set(a, [x, b + 1, z], id << 4, true);
    }
}

/// `WorldServer.updateBlockTick` in immediate mode: ticks the block `id` at `p` now if the 8
/// block area is loaded and the block is still there.
fn schedule(a: &mut Area, p: [i32; 3], id: u16) {
    if a.loaded(p, 8) && block::id(a.block(p)) == id {
        if matches!(id, 12 | 13) {
            fall(a, p);
        } else {
            tick(a, p);
        }
    }
}

/// `BlockLiquid.checkForMixing`: lava touching water (not below) turns into obsidian (source)
/// or cobblestone (level 1 to 4).
fn mixes(a: &mut Area, p @ [x, y, z]: [i32; 3]) -> bool {
    let s = a.block(p);
    if block::material(s) != Mat::Lava {
        return false;
    }
    let wet = [
        [x, y + 1, z],
        [x, y, z - 1],
        [x, y, z + 1],
        [x - 1, y, z],
        [x + 1, y, z],
    ]
    .iter()
    .any(|&q| block::material(a.block(q)) == Mat::Water);
    match block::meta(s) {
        0 if wet => set(a, p, 49 << 4, true),
        1..=4 if wet => set(a, p, 4 << 4, true),
        _ => return false,
    }
    true
}

/// `getLevel`: the liquid level at `p` if it is the material `m`, else -1.
fn level(a: &Area, p: [i32; 3], m: Mat) -> i32 {
    let s = a.block(p);
    if block::material(s) == m {
        i32::from(block::meta(s))
    } else {
        -1
    }
}

/// `BlockDynamicLiquid.isBlocked`.
fn blocked(a: &Area, p: [i32; 3]) -> bool {
    let s = a.block(p);
    matches!(block::id(s), 64 | 71 | 193..=197 | 63 | 65 | 83)
        || matches!(block::material(s), Mat::Portal)
        || block::material(s).blocks_movement()
}

/// `BlockDynamicLiquid.canFlowInto`.
fn can_flow(a: &Area, p: [i32; 3], m: Mat) -> bool {
    let mat = block::material(a.block(p));
    mat != m && mat != Mat::Lava && !blocked(a, p)
}

/// `BlockDynamicLiquid.updateTick` of the flowing liquid at `p`.
fn tick(a: &mut Area, p: [i32; 3]) {
    let s = a.block(p);
    let (flowing, m) = (block::id(s), block::material(s));
    let decay = if m == Mat::Water { 1 } else { 2 };
    let mut l = i32::from(block::meta(s));
    if l > 0 {
        let next = settle(a, p, m, decay);
        if next == l {
            set(a, p, (flowing + 1) << 4 | block::meta(s), false);
        } else {
            l = next;
            if next < 0 {
                set(a, p, 0, true);
            } else {
                set(a, p, flowing << 4 | next as u16, false);
                schedule(a, p, flowing);
                notify(a, p);
            }
        }
    } else {
        set(a, p, (flowing + 1) << 4 | block::meta(s), false);
    }
    let below = down(p);
    if can_flow(a, below, m) {
        if m == Mat::Lava && block::material(a.block(below)) == Mat::Water {
            set(a, below, 1 << 4, true);
            return;
        }
        flow(a, below, m, flowing, if l >= 8 { l } else { l + 8 });
    } else if l >= 0 && (l == 0 || blocked(a, below)) {
        let n = if l >= 8 { 1 } else { l + decay };
        if n >= 8 {
            return;
        }
        for q in directions(a, p, m) {
            flow(a, q, m, flowing, n);
        }
    }
}

/// `notifyNeighborsOfStateChange`.
fn notify(a: &mut Area, [x, y, z]: [i32; 3]) {
    for q in [
        [x - 1, y, z],
        [x + 1, y, z],
        [x, y - 1, z],
        [x, y + 1, z],
        [x, y, z - 1],
        [x, y, z + 1],
    ] {
        neighbour(a, q);
    }
}

/// The new level of a flowing block from its neighbours, above and the source count.
fn settle(a: &Area, p @ [x, y, z]: [i32; 3], m: Mat, decay: i32) -> i32 {
    let mut lowest = -100;
    let mut sources = 0;
    for q in sides(p) {
        let mut v = level(a, q, m);
        if v < 0 {
            continue;
        }
        if v == 0 {
            sources += 1;
        }
        if v >= 8 {
            v = 0;
        }
        lowest = if lowest >= 0 && v >= lowest {
            lowest
        } else {
            v
        };
    }
    let mut next = lowest + decay;
    if next >= 8 || lowest < 0 {
        next = -1;
    }
    let up = level(a, [x, y + 1, z], m);
    if up >= 0 {
        next = if up >= 8 { up } else { up + 8 };
    }
    if sources >= 2 && m == Mat::Water {
        let b = a.block(down(p));
        if block::material(b).is_solid() || block::material(b) == m && block::meta(b) == 0 {
            next = 0;
        }
    }
    next
}

/// `tryFlowInto`: places the flowing liquid at level `l` (the replaced block drops nothing).
fn flow(a: &mut Area, p: [i32; 3], m: Mat, flowing: u16, l: i32) {
    if can_flow(a, p, m) {
        set(a, p, flowing << 4 | l as u16, true);
    }
}

/// `getPossibleFlowDirections`, in `EnumSet` order (north, south, west, east).
fn directions(a: &Area, p: [i32; 3], m: Mat) -> Vec<[i32; 3]> {
    let [n, e, s, w] = sides(p);
    let mut best = 1000;
    let mut found = [false; 4];
    for (i, q) in [n, e, s, w].into_iter().enumerate() {
        if blocked(a, q) || level(a, q, m) == 0 {
            continue;
        }
        let cost = if blocked(a, down(q)) {
            distance(a, q, 1, (i + 2) % 4, m)
        } else {
            0
        };
        if cost < best {
            found = [false; 4];
        }
        if cost <= best {
            found[i] = true;
            best = cost;
        }
    }
    [(0, n), (2, s), (3, w), (1, e)]
        .into_iter()
        .filter(|&(i, _)| found[i])
        .map(|(_, q)| q)
        .collect()
}

/// `func_176374_a`: the shortest way down within 4 blocks, not going back through `from`
/// (an index of north, east, south, west).
fn distance(a: &Area, p: [i32; 3], d: i32, from: usize, m: Mat) -> i32 {
    let mut best = 1000;
    for (i, q) in sides(p).into_iter().enumerate() {
        if i == from || blocked(a, q) || level(a, q, m) == 0 {
            continue;
        }
        if !blocked(a, down(q)) {
            return d;
        }
        if d < 4 {
            best = best.min(distance(a, q, d + 1, (i + 2) % 4, m));
        }
    }
    best
}
