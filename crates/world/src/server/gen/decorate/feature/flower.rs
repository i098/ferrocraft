//! `BiomeGenBase.pickRandomFlower` and its plains and flower forest overrides.

use std::sync::LazyLock;

use crate::server::{gen::noise::simplex::Perlin, JavaRandom};

/// `BiomeGenBase.GRASS_COLOR_NOISE` (`new NoiseGeneratorPerlin(new Random(2345), 1)`).
static FOLIAGE: LazyLock<Perlin> = LazyLock::new(|| Perlin::new(&mut JavaRandom::new(2345), 1));

/// `GRASS_COLOR_NOISE.func_151601_a(x, z)`.
pub(in crate::server::gen::decorate) fn foliage_noise(x: f64, z: f64) -> f64 {
    FOLIAGE.at(x, z)
}

/// `BlockFlower.EnumFlowerType` by ordinal: dandelion, poppy, blue orchid, allium, houstonia,
/// red, orange, white and pink tulip, oxeye daisy. Dandelion is `yellow_flower`; the others
/// are `red_flower` with meta `ordinal - 1`.
fn flower(ordinal: u16) -> u16 {
    if ordinal == 0 {
        37 << 4
    } else {
        38 << 4 | (ordinal - 1)
    }
}

/// The flower kind of a biome's `pickRandomFlower`.
#[derive(Clone, Copy)]
pub(in crate::server::gen::decorate) enum Flowers {
    /// `BiomeGenBase.pickRandomFlower`.
    Default,
    /// `BiomeGenPlains.pickRandomFlower`.
    Plains,
    /// `BiomeGenForest.pickRandomFlower` of the flower forest.
    FlowerForest,
}

/// `pickRandomFlower(rand, pos)`: the flower state for a patch at `[x, z]`.
pub(in crate::server::gen::decorate) fn pick_flower(
    kind: Flowers,
    r: &mut JavaRandom,
    [x, z]: [i32; 2],
) -> u16 {
    match kind {
        Flowers::Default => flower(if r.next_int(3) > 0 { 0 } else { 1 }),
        Flowers::Plains => {
            if foliage_noise(f64::from(x) / 200.0, f64::from(z) / 200.0) < -0.8 {
                flower([6, 5, 8, 7][r.next_int(4) as usize])
            } else if r.next_int(3) > 0 {
                flower([1, 4, 9][r.next_int(3) as usize])
            } else {
                flower(0)
            }
        }
        Flowers::FlowerForest => {
            let n = foliage_noise(f64::from(x) / 48.0, f64::from(z) / 48.0);
            let d = ((1.0 + n) / 2.0).clamp(0.0, 0.9999);
            match (d * 10.0) as u16 {
                2 => flower(1),
                t => flower(t),
            }
        }
    }
}
