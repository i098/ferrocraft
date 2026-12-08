//! The small `WorldGen*` features that `BiomeDecorator` and the biome `decorate` overrides place.

mod disk;
mod flower;
mod ice;
mod ore;
mod plant;
pub(in crate::server::gen::decorate) mod spring;
#[cfg(test)]
mod tests;

pub(super) use self::{
    disk::{boulder, clay, desert_well, disk},
    flower::{foliage_noise, pick_flower, Flowers},
    ice::{ice_disk, ice_spike},
    ore::{ore, ores},
    plant::{
        cactus, dead_bush, double_plant, flower_patch, lily_pad, melon, mushroom, pumpkin, reeds,
        tall_grass,
    },
    spring::spring,
};
use crate::server::JavaRandom;

/// `random.nextInt(n) - random.nextInt(n)`.
fn spread(r: &mut JavaRandom, n: i32) -> i32 {
    let a = r.next_int(n);
    a - r.next_int(n)
}

/// `pos.add(nextInt(8) - nextInt(8), nextInt(4) - nextInt(4), nextInt(8) - nextInt(8))`, the
/// try position of the plant patch features.
fn scatter(r: &mut JavaRandom, [x, y, z]: [i32; 3]) -> [i32; 3] {
    let dx = spread(r, 8);
    let dy = spread(r, 4);
    [x + dx, y + dy, z + spread(r, 8)]
}

/// `pos.down()`.
fn down([x, y, z]: [i32; 3]) -> [i32; 3] {
    [x, y - 1, z]
}

/// The four horizontal neighbours of `p`.
fn sides([x, y, z]: [i32; 3]) -> [[i32; 3]; 4] {
    [[x, y, z - 1], [x + 1, y, z], [x, y, z + 1], [x - 1, y, z]]
}
