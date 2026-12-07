//! The `BiomeGenBase` facts that the layers read: which ids exist, their class, temperature
//! category and snow.

/// `BiomeGenBase.getBiomeClass()` as the base id of the class, or `None` if `biomeList[id]` is
/// null. Mutated biomes share the class of their base biome.
pub(super) fn class(id: i32) -> Option<i32> {
    Some(match id {
        0 | 10 | 24 => 0,
        1 | 129 => 1,
        2 | 17 | 130 => 2,
        3 | 20 | 34 | 131 | 162 => 3,
        4 | 18 | 27 | 28 | 29 | 132 | 155 | 156 | 157 => 4,
        5 | 19 | 30..=33 | 133 | 158 | 160 | 161 => 5,
        6 | 134 => 6,
        7 | 11 => 7,
        8 | 9 | 25 => id,
        _ => return class_high(id),
    })
}

fn class_high(id: i32) -> Option<i32> {
    Some(match id {
        12 | 13 | 140 => 12,
        14 | 15 => 14,
        16 | 26 => 16,
        21..=23 | 149 | 151 => 21,
        35 | 36 | 163 | 164 => 35,
        37..=39 | 165..=167 => 37,
        _ => return None,
    })
}

pub(super) fn exists(id: i32) -> bool {
    class(id).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Temp {
    Ocean,
    Cold,
    Medium,
    Warm,
}

/// `BiomeGenBase.getTempCategory()`: ocean class, else temperature below 0.2, below 1.0, other.
pub(super) fn temp(id: i32) -> Option<Temp> {
    Some(match class(id)? {
        0 => Temp::Ocean,
        _ => match id {
            11..=13 | 26 | 30 | 31 | 140 | 158 => Temp::Cold,
            2 | 8 | 17 | 35..=39 | 130 | 163..=167 => Temp::Warm,
            _ => Temp::Medium,
        },
    })
}

/// `BiomeGenBase.isSnowyBiome()`.
pub(super) fn snowy(id: i32) -> bool {
    matches!(id, 10..=13 | 26 | 30 | 31 | 140 | 158)
}

/// `instanceof BiomeGenMesa`.
pub(super) fn mesa(id: i32) -> bool {
    class(id) == Some(37)
}

/// `GenLayer.isBiomeOceanic`.
pub(super) fn oceanic(id: i32) -> bool {
    matches!(id, 0 | 10 | 24)
}

/// `GenLayer.biomesEqualOrMesaPlateau`.
pub(super) fn equal_or_mesa_plateau(a: i32, b: i32) -> bool {
    if a == b {
        return true;
    }
    if a == 38 || a == 39 {
        return b == 38 || b == 39;
    }
    matches!((class(a), class(b)), (Some(x), Some(y)) if x == y)
}
