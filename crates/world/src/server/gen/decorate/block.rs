//! The vanilla 1.8.9 block facts that population reads: light opacity, material and cube shape.
//! States are `id << 4 | meta`.

/// `Material`, as `Block.getMaterial()` returns it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mat {
    Air,
    Anvil,
    Barrier,
    Cactus,
    Cake,
    Carpet,
    Clay,
    Cobweb,
    Decoration,
    Dirt,
    Egg,
    Fire,
    Foliage,
    Glass,
    Grass,
    Ice,
    Iron,
    Lava,
    PackedIce,
    Piston,
    Plant,
    Portal,
    Pumpkin,
    RedstoneLamp,
    ReplaceablePlant,
    Sand,
    Snow,
    SnowLayer,
    Sponge,
    Stone,
    Tnt,
    Water,
    Wood,
    Wool,
}

impl Mat {
    /// `Material.isLiquid`.
    pub(super) fn is_liquid(self) -> bool {
        matches!(self, Mat::Water | Mat::Lava)
    }

    /// `Material.isSolid`.
    pub(super) fn is_solid(self) -> bool {
        !matches!(
            self,
            Mat::Air
                | Mat::Water
                | Mat::Lava
                | Mat::Carpet
                | Mat::Decoration
                | Mat::Fire
                | Mat::Plant
                | Mat::Portal
                | Mat::ReplaceablePlant
                | Mat::SnowLayer
        )
    }

    /// `Material.blocksMovement`.
    pub(super) fn blocks_movement(self) -> bool {
        self.is_solid() && self != Mat::Cobweb
    }

    /// `Material.isReplaceable`.
    pub(super) fn is_replaceable(self) -> bool {
        matches!(
            self,
            Mat::Air | Mat::Water | Mat::Lava | Mat::Fire | Mat::ReplaceablePlant | Mat::SnowLayer
        )
    }
}

/// `Block.isOpaqueCube`.
const OPAQUE_CUBE: u8 = 1;

/// `(lightOpacity, material, flags, lightValue)` of each block id, dumped from vanilla 1.8.9 `Block.blockRegistry`.
/// Flags: `OPAQUE_CUBE`. Ids with no block read as air.
#[rustfmt::skip]
const TABLE: [(u8, Mat, u8, u8); 198] = [
    (0, Mat::Air, 0, 0), // 0 air
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 1 stone
    (255, Mat::Grass, OPAQUE_CUBE, 0), // 2 grass
    (255, Mat::Dirt, OPAQUE_CUBE, 0), // 3 dirt
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 4 cobblestone
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 5 planks
    (0, Mat::Plant, 0, 0), // 6 sapling
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 7 bedrock
    (3, Mat::Water, 0, 0), // 8 flowing_water
    (3, Mat::Water, 0, 0), // 9 water
    (0, Mat::Lava, 0, 15), // 10 flowing_lava
    (0, Mat::Lava, 0, 15), // 11 lava
    (255, Mat::Sand, OPAQUE_CUBE, 0), // 12 sand
    (255, Mat::Sand, OPAQUE_CUBE, 0), // 13 gravel
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 14 gold_ore
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 15 iron_ore
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 16 coal_ore
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 17 log
    (1, Mat::Foliage, OPAQUE_CUBE, 0), // 18 leaves
    (255, Mat::Sponge, OPAQUE_CUBE, 0), // 19 sponge
    (0, Mat::Glass, 0, 0), // 20 glass
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 21 lapis_ore
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 22 lapis_block
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 23 dispenser
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 24 sandstone
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 25 noteblock
    (0, Mat::Wool, 0, 0), // 26 bed
    (0, Mat::Decoration, 0, 0), // 27 golden_rail
    (0, Mat::Decoration, 0, 0), // 28 detector_rail
    (0, Mat::Piston, 0, 0), // 29 sticky_piston
    (1, Mat::Cobweb, 0, 0), // 30 web
    (0, Mat::ReplaceablePlant, 0, 0), // 31 tallgrass
    (0, Mat::ReplaceablePlant, 0, 0), // 32 deadbush
    (0, Mat::Piston, 0, 0), // 33 piston
    (0, Mat::Piston, 0, 0), // 34 piston_head
    (255, Mat::Wool, OPAQUE_CUBE, 0), // 35 wool
    (0, Mat::Piston, 0, 0), // 36 piston_extension
    (0, Mat::Plant, 0, 0), // 37 yellow_flower
    (0, Mat::Plant, 0, 0), // 38 red_flower
    (0, Mat::Plant, 0, 1), // 39 brown_mushroom
    (0, Mat::Plant, 0, 0), // 40 red_mushroom
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 41 gold_block
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 42 iron_block
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 43 double_stone_slab
    (255, Mat::Stone, 0, 0), // 44 stone_slab
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 45 brick_block
    (255, Mat::Tnt, OPAQUE_CUBE, 0), // 46 tnt
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 47 bookshelf
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 48 mossy_cobblestone
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 49 obsidian
    (0, Mat::Decoration, 0, 14), // 50 torch
    (0, Mat::Fire, 0, 15), // 51 fire
    (0, Mat::Stone, 0, 0), // 52 mob_spawner
    (255, Mat::Wood, 0, 0), // 53 oak_stairs
    (0, Mat::Wood, 0, 0), // 54 chest
    (0, Mat::Decoration, 0, 0), // 55 redstone_wire
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 56 diamond_ore
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 57 diamond_block
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 58 crafting_table
    (0, Mat::Plant, 0, 0), // 59 wheat
    (255, Mat::Dirt, 0, 0), // 60 farmland
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 61 furnace
    (255, Mat::Stone, OPAQUE_CUBE, 13), // 62 lit_furnace
    (0, Mat::Wood, 0, 0), // 63 standing_sign
    (0, Mat::Wood, 0, 0), // 64 wooden_door
    (0, Mat::Decoration, 0, 0), // 65 ladder
    (0, Mat::Decoration, 0, 0), // 66 rail
    (255, Mat::Stone, 0, 0), // 67 stone_stairs
    (0, Mat::Wood, 0, 0), // 68 wall_sign
    (0, Mat::Decoration, 0, 0), // 69 lever
    (0, Mat::Stone, 0, 0), // 70 stone_pressure_plate
    (0, Mat::Iron, 0, 0), // 71 iron_door
    (0, Mat::Wood, 0, 0), // 72 wooden_pressure_plate
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 73 redstone_ore
    (255, Mat::Stone, OPAQUE_CUBE, 9), // 74 lit_redstone_ore
    (0, Mat::Decoration, 0, 0), // 75 unlit_redstone_torch
    (0, Mat::Decoration, 0, 7), // 76 redstone_torch
    (0, Mat::Decoration, 0, 0), // 77 stone_button
    (0, Mat::SnowLayer, 0, 0), // 78 snow_layer
    (3, Mat::Ice, 0, 0), // 79 ice
    (255, Mat::Snow, OPAQUE_CUBE, 0), // 80 snow
    (0, Mat::Cactus, 0, 0), // 81 cactus
    (255, Mat::Clay, OPAQUE_CUBE, 0), // 82 clay
    (0, Mat::Plant, 0, 0), // 83 reeds
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 84 jukebox
    (0, Mat::Wood, 0, 0), // 85 fence
    (255, Mat::Pumpkin, OPAQUE_CUBE, 0), // 86 pumpkin
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 87 netherrack
    (255, Mat::Sand, OPAQUE_CUBE, 0), // 88 soul_sand
    (255, Mat::Glass, OPAQUE_CUBE, 15), // 89 glowstone
    (0, Mat::Portal, 0, 11), // 90 portal
    (255, Mat::Pumpkin, OPAQUE_CUBE, 15), // 91 lit_pumpkin
    (0, Mat::Cake, 0, 0), // 92 cake
    (0, Mat::Decoration, 0, 0), // 93 unpowered_repeater
    (0, Mat::Decoration, 0, 0), // 94 powered_repeater
    (0, Mat::Glass, 0, 0), // 95 stained_glass
    (0, Mat::Wood, 0, 0), // 96 trapdoor
    (255, Mat::Clay, OPAQUE_CUBE, 0), // 97 monster_egg
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 98 stonebrick
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 99 brown_mushroom_block
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 100 red_mushroom_block
    (0, Mat::Iron, 0, 0), // 101 iron_bars
    (0, Mat::Glass, 0, 0), // 102 glass_pane
    (255, Mat::Pumpkin, OPAQUE_CUBE, 0), // 103 melon_block
    (0, Mat::Plant, 0, 0), // 104 pumpkin_stem
    (0, Mat::Plant, 0, 0), // 105 melon_stem
    (0, Mat::ReplaceablePlant, 0, 0), // 106 vine
    (0, Mat::Wood, 0, 0), // 107 fence_gate
    (255, Mat::Stone, 0, 0), // 108 brick_stairs
    (255, Mat::Stone, 0, 0), // 109 stone_brick_stairs
    (255, Mat::Grass, OPAQUE_CUBE, 0), // 110 mycelium
    (0, Mat::Plant, 0, 0), // 111 waterlily
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 112 nether_brick
    (0, Mat::Stone, 0, 0), // 113 nether_brick_fence
    (255, Mat::Stone, 0, 0), // 114 nether_brick_stairs
    (0, Mat::Plant, 0, 0), // 115 nether_wart
    (0, Mat::Stone, 0, 0), // 116 enchanting_table
    (0, Mat::Iron, 0, 1), // 117 brewing_stand
    (0, Mat::Iron, 0, 0), // 118 cauldron
    (0, Mat::Portal, 0, 15), // 119 end_portal
    (0, Mat::Stone, 0, 1), // 120 end_portal_frame
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 121 end_stone
    (0, Mat::Egg, 0, 1), // 122 dragon_egg
    (255, Mat::RedstoneLamp, OPAQUE_CUBE, 0), // 123 redstone_lamp
    (255, Mat::RedstoneLamp, OPAQUE_CUBE, 15), // 124 lit_redstone_lamp
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 125 double_wooden_slab
    (255, Mat::Wood, 0, 0), // 126 wooden_slab
    (0, Mat::Plant, 0, 0), // 127 cocoa
    (255, Mat::Stone, 0, 0), // 128 sandstone_stairs
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 129 emerald_ore
    (0, Mat::Stone, 0, 7), // 130 ender_chest
    (0, Mat::Decoration, 0, 0), // 131 tripwire_hook
    (0, Mat::Decoration, 0, 0), // 132 tripwire
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 133 emerald_block
    (255, Mat::Wood, 0, 0), // 134 spruce_stairs
    (255, Mat::Wood, 0, 0), // 135 birch_stairs
    (255, Mat::Wood, 0, 0), // 136 jungle_stairs
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 137 command_block
    (0, Mat::Glass, 0, 15), // 138 beacon
    (0, Mat::Stone, 0, 0), // 139 cobblestone_wall
    (0, Mat::Decoration, 0, 0), // 140 flower_pot
    (0, Mat::Plant, 0, 0), // 141 carrots
    (0, Mat::Plant, 0, 0), // 142 potatoes
    (0, Mat::Decoration, 0, 0), // 143 wooden_button
    (0, Mat::Decoration, 0, 0), // 144 skull
    (0, Mat::Anvil, 0, 0), // 145 anvil
    (0, Mat::Wood, 0, 0), // 146 trapped_chest
    (0, Mat::Iron, 0, 0), // 147 light_weighted_pressure_plate
    (0, Mat::Iron, 0, 0), // 148 heavy_weighted_pressure_plate
    (0, Mat::Decoration, 0, 0), // 149 unpowered_comparator
    (0, Mat::Decoration, 0, 9), // 150 powered_comparator
    (0, Mat::Wood, 0, 0), // 151 daylight_detector
    (255, Mat::Iron, OPAQUE_CUBE, 0), // 152 redstone_block
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 153 quartz_ore
    (0, Mat::Iron, 0, 0), // 154 hopper
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 155 quartz_block
    (255, Mat::Stone, 0, 0), // 156 quartz_stairs
    (0, Mat::Decoration, 0, 0), // 157 activator_rail
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 158 dropper
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 159 stained_hardened_clay
    (0, Mat::Glass, 0, 0), // 160 stained_glass_pane
    (1, Mat::Foliage, OPAQUE_CUBE, 0), // 161 leaves2
    (255, Mat::Wood, OPAQUE_CUBE, 0), // 162 log2
    (255, Mat::Wood, 0, 0), // 163 acacia_stairs
    (255, Mat::Wood, 0, 0), // 164 dark_oak_stairs
    (0, Mat::Clay, 0, 0), // 165 slime
    (0, Mat::Barrier, 0, 0), // 166 barrier
    (0, Mat::Iron, 0, 0), // 167 iron_trapdoor
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 168 prismarine
    (255, Mat::Glass, OPAQUE_CUBE, 15), // 169 sea_lantern
    (255, Mat::Grass, OPAQUE_CUBE, 0), // 170 hay_block
    (0, Mat::Carpet, 0, 0), // 171 carpet
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 172 hardened_clay
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 173 coal_block
    (255, Mat::PackedIce, OPAQUE_CUBE, 0), // 174 packed_ice
    (0, Mat::ReplaceablePlant, 0, 0), // 175 double_plant
    (0, Mat::Wood, 0, 0), // 176 standing_banner
    (0, Mat::Wood, 0, 0), // 177 wall_banner
    (0, Mat::Wood, 0, 0), // 178 daylight_detector_inverted
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 179 red_sandstone
    (255, Mat::Stone, 0, 0), // 180 red_sandstone_stairs
    (255, Mat::Stone, OPAQUE_CUBE, 0), // 181 double_stone_slab2
    (255, Mat::Stone, 0, 0), // 182 stone_slab2
    (0, Mat::Wood, 0, 0), // 183 spruce_fence_gate
    (0, Mat::Wood, 0, 0), // 184 birch_fence_gate
    (0, Mat::Wood, 0, 0), // 185 jungle_fence_gate
    (0, Mat::Wood, 0, 0), // 186 dark_oak_fence_gate
    (0, Mat::Wood, 0, 0), // 187 acacia_fence_gate
    (0, Mat::Wood, 0, 0), // 188 spruce_fence
    (0, Mat::Wood, 0, 0), // 189 birch_fence
    (0, Mat::Wood, 0, 0), // 190 jungle_fence
    (0, Mat::Wood, 0, 0), // 191 dark_oak_fence
    (0, Mat::Wood, 0, 0), // 192 acacia_fence
    (0, Mat::Wood, 0, 0), // 193 spruce_door
    (0, Mat::Wood, 0, 0), // 194 birch_door
    (0, Mat::Wood, 0, 0), // 195 jungle_door
    (0, Mat::Wood, 0, 0), // 196 acacia_door
    (0, Mat::Wood, 0, 0), // 197 dark_oak_door
];

fn row(state: u16) -> (u8, Mat, u8, u8) {
    TABLE
        .get(usize::from(state >> 4))
        .copied()
        .unwrap_or((0, Mat::Air, 0, 0))
}

/// `Block.getLightOpacity`.
pub(crate) fn opacity(state: u16) -> i32 {
    i32::from(row(state).0)
}

/// `Block.getMaterial`.
pub(super) fn material(state: u16) -> Mat {
    row(state).1
}

/// `Block.isOpaqueCube`.
pub(super) fn opaque_cube(state: u16) -> bool {
    row(state).2 != 0
}

/// `Block.getLightValue`.
pub(super) fn light(state: u16) -> i32 {
    i32::from(row(state).3)
}

/// The block id of a state.
pub(super) fn id(state: u16) -> u16 {
    state >> 4
}

/// The metadata of a state.
pub(super) fn meta(state: u16) -> u16 {
    state & 15
}
