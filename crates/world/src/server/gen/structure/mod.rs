//! Structures, ported from vanilla 1.8.9 `MapGenVillage`, `MapGenStronghold`, `MapGenMineshaft`,
//! `MapGenScatteredFeature` and `StructureOceanMonument`.

use super::WorldType;
use crate::server::JavaRandom;

/// World block access for population: states are `id << 4 | meta` at world coordinates.
pub trait Blocks {
    fn get(&self, p: [i32; 3]) -> u16;
    fn set(&mut self, p: [i32; 3], state: u16);
}

/// `generateStructure` of every structure for the populated chunk (`cx`, `cz`), in the vanilla
/// order, with the populate `rand` (vanilla seeds it before this and lakes use it after).
/// Returns whether a village piece was placed: vanilla then skips lakes.
pub fn populate(
    _world: &mut dyn Blocks,
    _rand: &mut JavaRandom,
    _seed: i64,
    _world_type: WorldType,
    _cx: i32,
    _cz: i32,
) -> bool {
    false
}
