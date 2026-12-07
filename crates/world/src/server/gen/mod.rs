//! World generation for non-flat worlds, ported from vanilla 1.8.9.

pub mod carver;
pub mod decorate;
pub mod layer;
pub mod light;
pub mod noise;
pub mod structure;

/// `WorldType` of a generated world. `Amplified` changes only the terrain heights, not the biomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldType {
    Default,
    LargeBiomes,
    Amplified,
}
