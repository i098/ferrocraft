//! The plant patch features: flowers, tall grass, dead bushes, lily pads, mushrooms, reeds,
//! cacti, pumpkins, double plants and melons, with the `canBlockStay` / `canPlaceBlockAt` rules
//! of the blocks they place.

use super::{down, scatter, sides};
use crate::server::{
    gen::decorate::{
        area::Area,
        block::{self, Mat},
    },
    JavaRandom,
};

/// `BlockBush.canPlaceBlockOn`: grass, dirt or farmland.
pub(super) fn soil(a: &Area, p: [i32; 3]) -> bool {
    matches!(block::id(a.block(down(p))), 2 | 3 | 60)
}

/// `Block.canPlaceBlockAt`: the material at `p` is replaceable.
fn replaceable(a: &Area, p: [i32; 3]) -> bool {
    block::material(a.block(p)).is_replaceable()
}

/// Walks down from `p` through air and leaves, as `WorldGenTallGrass` and `WorldGenDeadBush` do.
fn ground(a: &Area, mut p: [i32; 3]) -> [i32; 3] {
    while matches!(block::material(a.block(p)), Mat::Air | Mat::Foliage) && p[1] > 0 {
        p = down(p);
    }
    p
}

/// `WorldGenFlowers.generate`: 64 tries of `state` on air above grass, dirt or farmland.
pub(in crate::server::gen::decorate) fn flower_patch(
    a: &mut Area,
    r: &mut JavaRandom,
    p: [i32; 3],
    state: u16,
) {
    for _ in 0..64 {
        let q = scatter(r, p);
        if a.air(q) && soil(a, q) {
            a.put(q, state);
        }
    }
}

/// `WorldGenTallGrass(state).generate`: 128 tries around the ground under `p`.
pub(in crate::server::gen::decorate) fn tall_grass(
    a: &mut Area,
    r: &mut JavaRandom,
    p: [i32; 3],
    state: u16,
) {
    let p = ground(a, p);
    for _ in 0..128 {
        let q = scatter(r, p);
        if a.air(q) && soil(a, q) {
            a.put(q, state);
        }
    }
}

/// `WorldGenDeadBush.generate`: 4 tries on sand, hardened clay or dirt.
pub(in crate::server::gen::decorate) fn dead_bush(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    let p = ground(a, p);
    for _ in 0..4 {
        let q = scatter(r, p);
        if a.air(q) && matches!(block::id(a.block(down(q))), 12 | 172 | 159 | 3) {
            a.put(q, 32 << 4);
        }
    }
}

/// `WorldGenWaterlily.generate`: 10 tries on still water.
pub(in crate::server::gen::decorate) fn lily_pad(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    for _ in 0..10 {
        let q = scatter(r, p);
        if a.air(q) && replaceable(a, q) && block::id(a.block(down(q))) == 9 {
            a.put(q, 111 << 4);
        }
    }
}

/// `WorldGenBush(mushroom).generate`: 64 tries with `BlockMushroom.canBlockStay`.
/// shortcut: `World.getLight` is `Area::light`, an approximation of the vanilla light.
pub(in crate::server::gen::decorate) fn mushroom(
    a: &mut Area,
    r: &mut JavaRandom,
    p: [i32; 3],
    state: u16,
) {
    for _ in 0..64 {
        let q = scatter(r, p);
        if a.air(q) && mushroom_stays(a, q) {
            a.put(q, state);
        }
    }
}

/// `BlockMushroom.canBlockStay`: on mycelium or podzol, or dark on an opaque cube.
fn mushroom_stays(a: &Area, q: [i32; 3]) -> bool {
    if !(0..256).contains(&q[1]) {
        return false;
    }
    let below = a.block(down(q));
    // Both tests are pure, so the cheap opaque test runs before the light.
    below == 110 << 4 || below == 3 << 4 | 2 || block::opaque_cube(below) && a.light(q) < 13
}

/// `WorldGenReed.generate`: 20 tries beside water, each a column of 2 to 4 reeds. The column
/// test stays at the base block, as in vanilla.
pub(in crate::server::gen::decorate) fn reeds(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
) {
    for _ in 0..20 {
        let dx = super::spread(r, 4);
        let q = [x + dx, y, z + super::spread(r, 4)];
        if a.air(q) && wet(a, down(q)) {
            let bound = r.next_int(3) + 1;
            let h = 2 + r.next_int(bound);
            for i in 0..h {
                if reed_stays(a, q) {
                    a.put([q[0], q[1] + i, q[2]], 83 << 4);
                }
            }
        }
    }
}

/// Whether a horizontal neighbour of `p` is water.
fn wet(a: &Area, p: [i32; 3]) -> bool {
    sides(p)
        .iter()
        .any(|&s| block::material(a.block(s)) == Mat::Water)
}

/// `BlockReed.canPlaceBlockAt`.
fn reed_stays(a: &Area, q: [i32; 3]) -> bool {
    match block::id(a.block(down(q))) {
        83 => true,
        2 | 3 | 12 => wet(a, down(q)),
        _ => false,
    }
}

/// `WorldGenCactus.generate`: 10 tries, each a column of 1 to 3 cacti tested at the base.
pub(in crate::server::gen::decorate) fn cactus(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    for _ in 0..10 {
        let q = scatter(r, p);
        if a.air(q) {
            let bound = r.next_int(3) + 1;
            let h = 1 + r.next_int(bound);
            for i in 0..h {
                if cactus_stays(a, q) {
                    a.put([q[0], q[1] + i, q[2]], 81 << 4);
                }
            }
        }
    }
}

/// `BlockCactus.canBlockStay`: no solid side, on cactus or sand.
fn cactus_stays(a: &Area, q: [i32; 3]) -> bool {
    !sides(q)
        .iter()
        .any(|&s| block::material(a.block(s)).is_solid())
        && matches!(block::id(a.block(down(q))), 81 | 12)
}

/// `WorldGenPumpkin.generate`: 64 tries on grass, facing a random horizontal direction.
pub(in crate::server::gen::decorate) fn pumpkin(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    for _ in 0..64 {
        let q = scatter(r, p);
        if a.air(q) && block::id(a.block(down(q))) == 2 && replaceable(a, q) {
            // `EnumFacing.Plane.HORIZONTAL.random` picks N, E, S, W; the meta is S0 W1 N2 E3.
            let meta = (r.next_int(4) as u16 + 2) & 3;
            a.put(q, 86 << 4 | meta);
        }
    }
}

/// `WorldGenDoublePlant(kind).generate`: 64 tries of a two block plant of `kind` (the
/// `EnumPlantType` meta). Returns whether one was placed.
pub(in crate::server::gen::decorate) fn double_plant(
    a: &mut Area,
    r: &mut JavaRandom,
    p: [i32; 3],
    kind: u16,
) -> bool {
    let mut placed = false;
    for _ in 0..64 {
        let q = scatter(r, p);
        let up = [q[0], q[1] + 1, q[2]];
        if a.air(q) && replaceable(a, q) && soil(a, q) && a.air(up) {
            a.put(q, 175 << 4 | kind);
            a.put(up, 175 << 4 | 10);
            placed = true;
        }
    }
    placed
}

/// `WorldGenMelon.generate`: 64 tries on grass.
pub(in crate::server::gen::decorate) fn melon(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    for _ in 0..64 {
        let q = scatter(r, p);
        if replaceable(a, q) && block::id(a.block(down(q))) == 2 {
            a.put(q, 103 << 4);
        }
    }
}
