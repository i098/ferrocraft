//! Per-biome facts of vanilla 1.8.9 `BiomeGenBase`, dumped from the 1.8.9 server.

/// The `BiomeGenBase` subclass of a biome.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Beach,
    Desert,
    End,
    ExtremeHills,
    Forest,
    Forest1,
    Forest2,
    Ice,
    Jungle,
    Mesa,
    Mushroom,
    Mutated,
    Nether,
    Ocean,
    Plains,
    River,
    Savanna,
    ShatteredSavanna,
    StoneBeach,
    Swamp,
    Taiga,
}

/// `BiomeDecorator` counts and the biome temperature. `orig` is the base biome of a
/// `BiomeGenMutated` (`baseBiome`), else the biome itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Info {
    pub(crate) id: u8,
    pub(crate) kind: Kind,
    pub(crate) orig: u8,
    pub(crate) temperature: f32,
    /// `BiomeDecorator.treesPerChunk`.
    pub(crate) trees: i32,
    /// `BiomeDecorator.flowersPerChunk`.
    pub(crate) flowers: i32,
    /// `BiomeDecorator.grassPerChunk`.
    pub(crate) grass: i32,
    /// `BiomeDecorator.deadBushesPerChunk`.
    pub(crate) dead_bushes: i32,
    /// `BiomeDecorator.mushroomsPerChunk`.
    pub(crate) mushrooms: i32,
    /// `BiomeDecorator.sugarcanePerChunk`.
    pub(crate) sugarcane: i32,
    /// `BiomeDecorator.cactusPerChunk`.
    pub(crate) cactus: i32,
    /// `BiomeDecorator.gravelDisksPerChunk`.
    pub(crate) gravel_disks: i32,
    /// `BiomeDecorator.sandDisksPerChunk`.
    pub(crate) sand_disks: i32,
    /// `BiomeDecorator.clayPerChunk`.
    pub(crate) clay: i32,
    /// `BiomeDecorator.hugeMushroomsPerChunk`.
    pub(crate) huge_mushrooms: i32,
    /// `BiomeDecorator.lilyPadsPerChunk`.
    pub(crate) lily_pads: i32,
    /// `BiomeDecorator.generateLakes`.
    pub(crate) lakes: bool,
}

#[rustfmt::skip]
const BIOMES: [Info; 61] = [
    Info { id: 0, kind: Kind::Ocean, orig: 0, temperature: 0.5, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 1, kind: Kind::Plains, orig: 1, temperature: 0.8, trees: -999, flowers: 4, grass: 10, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 2, kind: Kind::Desert, orig: 2, temperature: 2.0, trees: -999, flowers: 2, grass: 1, dead_bushes: 2, mushrooms: 0, sugarcane: 50, cactus: 10, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 3, kind: Kind::ExtremeHills, orig: 3, temperature: 0.2, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 4, kind: Kind::Forest, orig: 4, temperature: 0.7, trees: 10, flowers: 2, grass: 2, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 5, kind: Kind::Taiga, orig: 5, temperature: 0.25, trees: 10, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 6, kind: Kind::Swamp, orig: 6, temperature: 0.8, trees: 2, flowers: 1, grass: 5, dead_bushes: 1, mushrooms: 8, sugarcane: 10, cactus: 0, gravel_disks: 0, sand_disks: 0, clay: 1, huge_mushrooms: 0, lily_pads: 4, lakes: true },
    Info { id: 7, kind: Kind::River, orig: 7, temperature: 0.5, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 8, kind: Kind::Nether, orig: 8, temperature: 2.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 9, kind: Kind::End, orig: 9, temperature: 0.5, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 10, kind: Kind::Ocean, orig: 10, temperature: 0.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 11, kind: Kind::River, orig: 11, temperature: 0.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 12, kind: Kind::Ice, orig: 12, temperature: 0.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 13, kind: Kind::Ice, orig: 13, temperature: 0.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 14, kind: Kind::Mushroom, orig: 14, temperature: 0.9, trees: -100, flowers: -100, grass: -100, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 1, lily_pads: 0, lakes: true },
    Info { id: 15, kind: Kind::Mushroom, orig: 15, temperature: 0.9, trees: -100, flowers: -100, grass: -100, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 1, lily_pads: 0, lakes: true },
    Info { id: 16, kind: Kind::Beach, orig: 16, temperature: 0.8, trees: -999, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 17, kind: Kind::Desert, orig: 17, temperature: 2.0, trees: -999, flowers: 2, grass: 1, dead_bushes: 2, mushrooms: 0, sugarcane: 50, cactus: 10, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 18, kind: Kind::Forest, orig: 18, temperature: 0.7, trees: 10, flowers: 2, grass: 2, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 19, kind: Kind::Taiga, orig: 19, temperature: 0.25, trees: 10, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 20, kind: Kind::ExtremeHills, orig: 20, temperature: 0.2, trees: 3, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 21, kind: Kind::Jungle, orig: 21, temperature: 0.95, trees: 50, flowers: 4, grass: 25, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 22, kind: Kind::Jungle, orig: 22, temperature: 0.95, trees: 50, flowers: 4, grass: 25, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 23, kind: Kind::Jungle, orig: 23, temperature: 0.95, trees: 2, flowers: 4, grass: 25, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 24, kind: Kind::Ocean, orig: 24, temperature: 0.5, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 25, kind: Kind::StoneBeach, orig: 25, temperature: 0.2, trees: -999, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 26, kind: Kind::Beach, orig: 26, temperature: 0.05, trees: -999, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 27, kind: Kind::Forest, orig: 27, temperature: 0.6, trees: 10, flowers: 2, grass: 2, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 28, kind: Kind::Forest, orig: 28, temperature: 0.6, trees: 10, flowers: 2, grass: 2, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 29, kind: Kind::Forest, orig: 29, temperature: 0.7, trees: -999, flowers: 2, grass: 2, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 30, kind: Kind::Taiga, orig: 30, temperature: -0.5, trees: 10, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 31, kind: Kind::Taiga, orig: 31, temperature: -0.5, trees: 10, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 1, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 32, kind: Kind::Taiga, orig: 32, temperature: 0.3, trees: 10, flowers: 2, grass: 7, dead_bushes: 1, mushrooms: 3, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 33, kind: Kind::Taiga, orig: 33, temperature: 0.3, trees: 10, flowers: 2, grass: 7, dead_bushes: 1, mushrooms: 3, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 34, kind: Kind::ExtremeHills, orig: 34, temperature: 0.2, trees: 3, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 35, kind: Kind::Savanna, orig: 35, temperature: 1.2, trees: 1, flowers: 4, grass: 20, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 36, kind: Kind::Savanna, orig: 36, temperature: 1.0, trees: 1, flowers: 4, grass: 20, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 37, kind: Kind::Mesa, orig: 37, temperature: 2.0, trees: -999, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 38, kind: Kind::Mesa, orig: 38, temperature: 2.0, trees: 5, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 39, kind: Kind::Mesa, orig: 39, temperature: 2.0, trees: -999, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 129, kind: Kind::Plains, orig: 129, temperature: 0.8, trees: -999, flowers: 4, grass: 10, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 130, kind: Kind::Mutated, orig: 2, temperature: 2.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 131, kind: Kind::ExtremeHills, orig: 131, temperature: 0.2, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 132, kind: Kind::Forest, orig: 132, temperature: 0.7, trees: 6, flowers: 100, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 133, kind: Kind::Mutated, orig: 5, temperature: 0.25, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 134, kind: Kind::Mutated, orig: 6, temperature: 0.8, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 140, kind: Kind::Ice, orig: 140, temperature: 0.0, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 149, kind: Kind::Mutated, orig: 21, temperature: 0.95, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 151, kind: Kind::Mutated, orig: 23, temperature: 0.95, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 155, kind: Kind::Forest1, orig: 27, temperature: 0.6, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 156, kind: Kind::Forest1, orig: 28, temperature: 0.6, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 157, kind: Kind::Forest2, orig: 29, temperature: 0.7, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 158, kind: Kind::Mutated, orig: 30, temperature: -0.5, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 160, kind: Kind::Taiga, orig: 160, temperature: 0.25, trees: 10, flowers: 2, grass: 7, dead_bushes: 1, mushrooms: 3, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 161, kind: Kind::Taiga, orig: 161, temperature: 0.25, trees: 10, flowers: 2, grass: 7, dead_bushes: 1, mushrooms: 3, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 162, kind: Kind::ExtremeHills, orig: 162, temperature: 0.2, trees: 0, flowers: 2, grass: 1, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 163, kind: Kind::ShatteredSavanna, orig: 35, temperature: 1.1, trees: 2, flowers: 2, grass: 5, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 164, kind: Kind::ShatteredSavanna, orig: 36, temperature: 1.0, trees: 2, flowers: 2, grass: 5, dead_bushes: 0, mushrooms: 0, sugarcane: 0, cactus: 0, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 165, kind: Kind::Mesa, orig: 165, temperature: 2.0, trees: -999, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 166, kind: Kind::Mesa, orig: 166, temperature: 2.0, trees: 5, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
    Info { id: 167, kind: Kind::Mesa, orig: 167, temperature: 2.0, trees: -999, flowers: 0, grass: 1, dead_bushes: 20, mushrooms: 0, sugarcane: 3, cactus: 5, gravel_disks: 1, sand_disks: 3, clay: 1, huge_mushrooms: 0, lily_pads: 0, lakes: true },
];

/// The facts of biome `id`; plains for an id with no biome, as `getBiome` falls back.
pub(crate) fn info(id: u8) -> &'static Info {
    BIOMES.iter().find(|b| b.id == id).unwrap_or(&BIOMES[1])
}
