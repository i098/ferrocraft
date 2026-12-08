//! `FlatGeneratorInfo` and `FlatLayerInfo`: the superflat generator options string.

use super::achievements::java_hash;

/// `Block.blockRegistry` of 1.8.9: the registry name of each block id, from `Block.registerBlocks`.
pub(crate) const BLOCKS: [&str; 198] = [
    "air",
    "stone",
    "grass",
    "dirt",
    "cobblestone",
    "planks",
    "sapling",
    "bedrock",
    "flowing_water",
    "water",
    "flowing_lava",
    "lava",
    "sand",
    "gravel",
    "gold_ore",
    "iron_ore",
    "coal_ore",
    "log",
    "leaves",
    "sponge",
    "glass",
    "lapis_ore",
    "lapis_block",
    "dispenser",
    "sandstone",
    "noteblock",
    "bed",
    "golden_rail",
    "detector_rail",
    "sticky_piston",
    "web",
    "tallgrass",
    "deadbush",
    "piston",
    "piston_head",
    "wool",
    "piston_extension",
    "yellow_flower",
    "red_flower",
    "brown_mushroom",
    "red_mushroom",
    "gold_block",
    "iron_block",
    "double_stone_slab",
    "stone_slab",
    "brick_block",
    "tnt",
    "bookshelf",
    "mossy_cobblestone",
    "obsidian",
    "torch",
    "fire",
    "mob_spawner",
    "oak_stairs",
    "chest",
    "redstone_wire",
    "diamond_ore",
    "diamond_block",
    "crafting_table",
    "wheat",
    "farmland",
    "furnace",
    "lit_furnace",
    "standing_sign",
    "wooden_door",
    "ladder",
    "rail",
    "stone_stairs",
    "wall_sign",
    "lever",
    "stone_pressure_plate",
    "iron_door",
    "wooden_pressure_plate",
    "redstone_ore",
    "lit_redstone_ore",
    "unlit_redstone_torch",
    "redstone_torch",
    "stone_button",
    "snow_layer",
    "ice",
    "snow",
    "cactus",
    "clay",
    "reeds",
    "jukebox",
    "fence",
    "pumpkin",
    "netherrack",
    "soul_sand",
    "glowstone",
    "portal",
    "lit_pumpkin",
    "cake",
    "unpowered_repeater",
    "powered_repeater",
    "stained_glass",
    "trapdoor",
    "monster_egg",
    "stonebrick",
    "brown_mushroom_block",
    "red_mushroom_block",
    "iron_bars",
    "glass_pane",
    "melon_block",
    "pumpkin_stem",
    "melon_stem",
    "vine",
    "fence_gate",
    "brick_stairs",
    "stone_brick_stairs",
    "mycelium",
    "waterlily",
    "nether_brick",
    "nether_brick_fence",
    "nether_brick_stairs",
    "nether_wart",
    "enchanting_table",
    "brewing_stand",
    "cauldron",
    "end_portal",
    "end_portal_frame",
    "end_stone",
    "dragon_egg",
    "redstone_lamp",
    "lit_redstone_lamp",
    "double_wooden_slab",
    "wooden_slab",
    "cocoa",
    "sandstone_stairs",
    "emerald_ore",
    "ender_chest",
    "tripwire_hook",
    "tripwire",
    "emerald_block",
    "spruce_stairs",
    "birch_stairs",
    "jungle_stairs",
    "command_block",
    "beacon",
    "cobblestone_wall",
    "flower_pot",
    "carrots",
    "potatoes",
    "wooden_button",
    "skull",
    "anvil",
    "trapped_chest",
    "light_weighted_pressure_plate",
    "heavy_weighted_pressure_plate",
    "unpowered_comparator",
    "powered_comparator",
    "daylight_detector",
    "redstone_block",
    "quartz_ore",
    "hopper",
    "quartz_block",
    "quartz_stairs",
    "activator_rail",
    "dropper",
    "stained_hardened_clay",
    "stained_glass_pane",
    "leaves2",
    "log2",
    "acacia_stairs",
    "dark_oak_stairs",
    "slime",
    "barrier",
    "iron_trapdoor",
    "prismarine",
    "sea_lantern",
    "hay_block",
    "carpet",
    "hardened_clay",
    "coal_block",
    "packed_ice",
    "double_plant",
    "standing_banner",
    "wall_banner",
    "daylight_detector_inverted",
    "red_sandstone",
    "red_sandstone_stairs",
    "double_stone_slab2",
    "stone_slab2",
    "spruce_fence_gate",
    "birch_fence_gate",
    "jungle_fence_gate",
    "dark_oak_fence_gate",
    "acacia_fence_gate",
    "spruce_fence",
    "birch_fence",
    "jungle_fence",
    "dark_oak_fence",
    "acacia_fence",
    "spruce_door",
    "birch_door",
    "jungle_door",
    "acacia_door",
    "dark_oak_door",
];

/// `BiomeGenBase.plains.biomeID`.
const PLAINS: i32 = 1;

/// `FlatLayerInfo`: `height` blocks of `block:meta`, written in format `version`.
/// shortcut: keeps the parsed meta; vanilla writes `getMetaFromState(getStateFromMeta(meta))`,
/// which is 0 for blocks with no meta states. Add a state table if a preset needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub version: i32,
    pub height: i32,
    pub block: u16,
    pub meta: u8,
}

impl Layer {
    pub fn new(height: i32, block: u16) -> Layer {
        Layer {
            version: 3,
            height,
            block,
            meta: 0,
        }
    }

    /// `FlatLayerInfo.toString`.
    fn write(&self, out: &mut String) {
        let n = self.height;
        if self.version >= 3 {
            if n > 1 {
                out.push_str(&format!("{n}*"));
            }
            out.push_str("minecraft:");
            out.push_str(BLOCKS[self.block as usize]);
        } else {
            if n > 1 {
                out.push_str(&format!("{n}x"));
            }
            out.push_str(&self.block.to_string());
        }
        if self.meta > 0 {
            out.push_str(&format!(":{}", self.meta));
        }
    }
}

/// A Java `HashMap<String, V>`: keys in insertion order; [`java_order`] gives its iteration order.
type Map<V> = Vec<(String, V)>;

fn put<V>(map: &mut Map<V>, key: String, value: V) {
    match map.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => e.1 = value,
        None => map.push((key, value)),
    }
}

/// Iteration order of a `HashMap` that got these keys in this order and never lost one: by
/// bucket, then by insertion inside a bucket (a resize keeps that order).
/// shortcut: no tree bins; a bucket needs 8 colliding keys before Java turns it into a tree.
fn java_order<V>(map: &Map<V>) -> Vec<&(String, V)> {
    let mut cap = 16;
    while map.len() > cap * 3 / 4 {
        cap *= 2;
    }
    let bucket = |k: &str| {
        let h = java_hash(k) as u32;
        ((h ^ (h >> 16)) as usize) & (cap - 1)
    };
    let mut v: Vec<_> = map.iter().collect();
    v.sort_by_key(|(k, _)| bucket(k));
    v
}

/// `FlatGeneratorInfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatInfo {
    /// Bottom layer first.
    pub layers: Vec<Layer>,
    pub biome: i32,
    /// Structure names and their options (`village(size=2)`).
    pub features: Map<Map<String>>,
}

impl Default for FlatInfo {
    /// `getDefaultFlatGenerator`.
    fn default() -> FlatInfo {
        FlatInfo {
            layers: vec![Layer::new(1, 7), Layer::new(2, 3), Layer::new(1, 2)],
            biome: PLAINS,
            features: vec![("village".into(), Vec::new())],
        }
    }
}

/// `MathHelper.parseIntWithDefault`.
fn int_or(s: &str, default: i32) -> i32 {
    s.parse().unwrap_or(default)
}

/// `String.split(regex)` with no limit: trailing empty strings go.
fn java_split(s: &str, sep: char) -> Vec<&str> {
    let mut v: Vec<&str> = s.split(sep).collect();
    while v.len() > 1 && v.last() == Some(&"") {
        v.pop();
    }
    if v == [""] && !s.is_empty() {
        v.clear();
    }
    v
}

/// `Block.getBlockById`: an unknown id is air.
fn block_by_id(id: i32) -> u16 {
    if (0..BLOCKS.len() as i32).contains(&id) {
        id as u16
    } else {
        0
    }
}

/// `Block.getBlockFromName`: a registry name, else a number id.
fn block_by_name(name: &str) -> Option<u16> {
    let (domain, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let domain = if domain.is_empty() {
        "minecraft"
    } else {
        domain
    };
    if domain.to_lowercase() == "minecraft" {
        if let Some(i) = BLOCKS.iter().position(|b| *b == path) {
            return Some(i as u16);
        }
    }
    name.parse().ok().map(block_by_id)
}

/// `FlatGeneratorInfo.func_180715_a`: one layer, `None` when it does not parse.
fn layer(version: i32, s: &str, below: i32) -> Option<Layer> {
    let parts: Vec<&str> = s.splitn(2, if version >= 3 { '*' } else { 'x' }).collect();
    let mut height = 1;
    if parts.len() == 2 {
        height = parts[0].parse::<i32>().ok()?;
        if below + height >= 256 {
            height = 256 - below;
        }
        height = height.max(0);
    }
    let (block, meta) = block_meta(version, parts[parts.len() - 1])?;
    let meta = if block == 0 || !(0..=15).contains(&meta) {
        0
    } else {
        meta as u8
    };
    Some(Layer {
        version,
        height,
        block,
        meta,
    })
}

/// The `block:meta` part of a layer: a number id before version 3, else a registry name.
fn block_meta(version: i32, name: &str) -> Option<(u16, i32)> {
    if version < 3 {
        let p: Vec<&str> = name.splitn(2, ':').collect();
        let meta = match p.get(1) {
            Some(m) => m.parse::<i32>().ok()?,
            None => 0,
        };
        return Some((block_by_id(p[0].parse().ok()?), meta));
    }
    let p: Vec<&str> = name.splitn(3, ':').collect();
    let meta_at = |i: usize| p.get(i).map_or(Some(0), |m| m.parse::<i32>().ok());
    match (p.len() > 1)
        .then(|| block_by_name(&format!("{}:{}", p[0], p[1])))
        .flatten()
    {
        Some(b) => Some((b, meta_at(2)?)),
        None => Some((block_by_name(p[0])?, meta_at(1)?)),
    }
}

/// `FlatGeneratorInfo.func_180716_a`: the layers, `None` when one does not parse or none is given.
fn layers(version: i32, s: &str) -> Option<Vec<Layer>> {
    if s.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut below = 0;
    for part in java_split(s, ',') {
        let l = layer(version, part, below)?;
        below += l.height;
        out.push(l);
    }
    Some(out)
}

impl FlatInfo {
    /// `createFlatGeneratorFromString`: anything that does not parse gives the default.
    pub fn parse(s: &str) -> FlatInfo {
        let parts: Vec<&str> = s.split(';').collect();
        let version = if parts.len() == 1 {
            0
        } else {
            int_or(parts[0], 0)
        };
        if !(0..=3).contains(&version) {
            return FlatInfo::default();
        }
        let mut i = usize::from(parts.len() != 1);
        let layers = match layers(version, parts[i]) {
            Some(l) if !l.is_empty() => l,
            _ => return FlatInfo::default(),
        };
        i += 1;
        let mut biome = PLAINS;
        if version > 0 && parts.len() > i {
            biome = int_or(parts[i], biome);
            i += 1;
        }
        let features = match parts.get(i) {
            Some(f) if version > 0 => features(f),
            _ => vec![("village".into(), Vec::new())],
        };
        FlatInfo {
            layers,
            biome,
            features,
        }
    }
}

/// The structures part: `name(key=value key=value),name`, lower-cased.
fn features(s: &str) -> Map<Map<String>> {
    let mut out = Vec::new();
    for f in java_split(&s.to_lowercase(), ',') {
        let (name, opts) = match f.split_once('(') {
            Some((n, o)) => (n, Some(o)),
            None => (f, None),
        };
        if name.is_empty() {
            continue;
        }
        let mut map = Vec::new();
        let inner = opts
            .filter(|o| o.len() > 1)
            .and_then(|o| o.strip_suffix(')'));
        for kv in inner.map(|o| java_split(o, ' ')).unwrap_or_default() {
            if let Some((k, v)) = kv.split_once('=') {
                put(&mut map, k.into(), v.into());
            }
        }
        put(&mut out, name.into(), map);
    }
    out
}

impl std::fmt::Display for FlatInfo {
    /// `FlatGeneratorInfo.toString`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::from("3;");
        for (i, l) in self.layers.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            l.write(&mut s);
        }
        s.push_str(&format!(";{};", self.biome));
        for (i, (name, opts)) in java_order(&self.features).into_iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(&name.to_lowercase());
            if !opts.is_empty() {
                let kv: Vec<String> = java_order(opts)
                    .into_iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                s.push_str(&format!("({})", kv.join(" ")));
            }
        }
        f.write_str(&s)
    }
}

/// `GuiFlatPresets.presets`: name, icon item `(id, damage)`, options string.
pub fn presets() -> Vec<(&'static str, (i16, i16), String)> {
    let p = |layers: &[(i32, u16)], biome, features: &[&str]| {
        FlatInfo {
            layers: layers
                .iter()
                .rev()
                .map(|&(h, b)| Layer::new(h, b))
                .collect(),
            biome,
            features: features
                .iter()
                .map(|f| (f.to_string(), Vec::new()))
                .collect(),
        }
        .to_string()
    };
    let (grass, dirt, stone, bedrock, sand, sandstone) = (2, 3, 1, 7, 12, 24);
    let ground = [(1, grass), (3, dirt), (59, stone), (1, bedrock)];
    vec![
        (
            "Classic Flat",
            (2, 0),
            p(&[(1, grass), (2, dirt), (1, bedrock)], 1, &["village"]),
        ),
        (
            "Tunnelers' Dream",
            (1, 0),
            p(
                &[(1, grass), (5, dirt), (230, stone), (1, bedrock)],
                3,
                &[
                    "biome_1",
                    "dungeon",
                    "decoration",
                    "stronghold",
                    "mineshaft",
                ],
            ),
        ),
        (
            "Water World",
            (326, 0),
            p(
                &[(90, 9), (5, sand), (5, dirt), (5, stone), (1, bedrock)],
                24,
                &["biome_1", "oceanmonument"],
            ),
        ),
        (
            "Overworld",
            (31, 1),
            p(
                &ground,
                1,
                &[
                    "village",
                    "biome_1",
                    "decoration",
                    "stronghold",
                    "mineshaft",
                    "dungeon",
                    "lake",
                    "lava_lake",
                ],
            ),
        ),
        (
            "Snowy Kingdom",
            (78, 0),
            p(
                &[(1, 78), (1, grass), (3, dirt), (59, stone), (1, bedrock)],
                12,
                &["village", "biome_1"],
            ),
        ),
        (
            "Bottomless Pit",
            (288, 0),
            p(&[(1, grass), (3, dirt), (2, 4)], 1, &["village", "biome_1"]),
        ),
        (
            "Desert",
            (12, 0),
            p(
                &[(8, sand), (52, sandstone), (3, stone), (1, bedrock)],
                2,
                &[
                    "village",
                    "biome_1",
                    "decoration",
                    "stronghold",
                    "mineshaft",
                    "dungeon",
                ],
            ),
        ),
        (
            "Redstone Ready",
            (331, 0),
            p(&[(52, sandstone), (3, stone), (1, bedrock)], 2, &[]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{presets, FlatInfo};

    /// Feature order is the `HashMap` order of a JDK 8 (checked with `java.util.HashMap`).
    #[test]
    fn presets_match_vanilla_strings() {
        let s: Vec<String> = presets().into_iter().map(|p| p.2).collect();
        assert_eq!(s, [
            "3;minecraft:bedrock,2*minecraft:dirt,minecraft:grass;1;village",
            "3;minecraft:bedrock,230*minecraft:stone,5*minecraft:dirt,minecraft:grass;3;biome_1,decoration,stronghold,mineshaft,dungeon",
            "3;minecraft:bedrock,5*minecraft:stone,5*minecraft:dirt,5*minecraft:sand,90*minecraft:water;24;oceanmonument,biome_1",
            "3;minecraft:bedrock,59*minecraft:stone,3*minecraft:dirt,minecraft:grass;1;village,biome_1,decoration,stronghold,mineshaft,lake,lava_lake,dungeon",
            "3;minecraft:bedrock,59*minecraft:stone,3*minecraft:dirt,minecraft:grass,minecraft:snow_layer;12;village,biome_1",
            "3;2*minecraft:cobblestone,3*minecraft:dirt,minecraft:grass;1;village,biome_1",
            "3;minecraft:bedrock,3*minecraft:stone,52*minecraft:sandstone,8*minecraft:sand;2;village,biome_1,decoration,stronghold,mineshaft,dungeon",
            "3;minecraft:bedrock,3*minecraft:stone,52*minecraft:sandstone;2;",
        ]);
    }

    #[test]
    fn parse_round_trips_like_vanilla() {
        let rt = |s: &str| FlatInfo::parse(s).to_string();
        let default = "3;minecraft:bedrock,2*minecraft:dirt,minecraft:grass;1;village";
        assert_eq!(rt(""), default);
        assert_eq!(rt("4;1;1"), default);
        assert_eq!(rt("3;bogus:thing;1"), default);
        // Version 2 keeps numeric ids; no biome or features give plains and a village.
        assert_eq!(rt("2;7,3x3:1,2"), "3;7,3x3:1,2;1;village");
        assert_eq!(rt("7,2x3"), "3;7,2x3;1;village");
        // Names without a domain, numbers, a meta, a height clamp and structure options.
        assert_eq!(
            rt("3;300*stone,minecraft:wool:14,5;8;VILLAGE(size=3 distance=9),,"),
            "3;256*minecraft:stone,minecraft:wool:14,minecraft:planks;8;village(size=3 distance=9)"
        );
        assert_eq!(rt("3;minecraft:air:4;1;"), "3;minecraft:air;1;");
    }
}
