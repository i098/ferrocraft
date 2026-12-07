//! Villages: vanilla 1.8.9 `MapGenVillage` and `StructureVillagePieces`.

use ferrocraft_protocol::nbt::Tag;

use super::{
    generate_pieces, loot,
    piece::{find_intersecting, BBox, Base, Facing, AIR},
    Blocks, Ctx,
};
use crate::server::JavaRandom;

/// `MapGenVillage.villageSpawnBiomes`: plains, desert, savanna.
const BIOMES: [u8; 3] = [1, 2, 35];
/// `MapGenVillage.terrainType` (the `size` option), 0 in the default world.
const SIZE: i32 = 0;

const COBBLE: u16 = 4 << 4;
const PLANKS: u16 = 5 << 4;
const LOG: u16 = 17 << 4;
const DIRT: u16 = 3 << 4;
const GRAVEL: u16 = 13 << 4;
const FENCE: u16 = 85 << 4;
const PANE: u16 = 102 << 4;
const PLATE: u16 = 72 << 4;
const FARMLAND: u16 = 60 << 4;
const WATER: u16 = 9 << 4;
const FLOWING_WATER: u16 = 8 << 4;
const FLOWING_LAVA: u16 = 10 << 4;
const SLAB: u16 = 44 << 4;
const DOUBLE_SLAB: u16 = 43 << 4;
const IRON_BARS: u16 = 101 << 4;
/// Default state: facing north.
const FURNACE: u16 = 61 << 4 | 2;
const CRAFTING_TABLE: u16 = 58 << 4;
const BOOKSHELF: u16 = 47 << 4;
/// `Blocks.wool` with `EnumDyeColor.WHITE.getDyeDamage()` (15): black wool.
const BLACK_WOOL: u16 = 35 << 4 | 15;

/// `House2.villageBlacksmithChestContents`.
const BLACKSMITH_LOOT: [loot::Entry; 17] = [
    loot::e(264, 0, 1, 3, 3),
    loot::e(265, 0, 1, 5, 10),
    loot::e(266, 0, 1, 3, 5),
    loot::e(297, 0, 1, 3, 15),
    loot::e(260, 0, 1, 3, 15),
    loot::e(257, 0, 1, 1, 5),
    loot::e(267, 0, 1, 1, 5),
    loot::e(307, 0, 1, 1, 5),
    loot::e(306, 0, 1, 1, 5),
    loot::e(308, 0, 1, 1, 5),
    loot::e(309, 0, 1, 1, 5),
    loot::e(49, 0, 3, 7, 5),
    loot::e(6, 0, 3, 7, 5),
    loot::e(329, 0, 1, 1, 3),
    loot::e(417, 0, 1, 1, 1),
    loot::e(418, 0, 1, 1, 1),
    loot::e(419, 0, 1, 1, 1),
];

/// `MapGenVillage.canSpawnStructureAtCoords`.
pub(super) fn can_spawn(ctx: &Ctx, cx: i32, cz: i32) -> bool {
    const DISTANCE: i32 = 32;
    const MIN: i32 = 8;
    let gx = if cx < 0 { cx - (DISTANCE - 1) } else { cx } / DISTANCE;
    let gz = if cz < 0 { cz - (DISTANCE - 1) } else { cz } / DISTANCE;
    let mut r = ctx.structure_random(gx, gz, 10_387_312);
    let x = gx * DISTANCE + r.next_int(DISTANCE - MIN);
    let z = gz * DISTANCE + r.next_int(DISTANCE - MIN);
    cx == x && cz == z && ctx.biomes_viable(cx * 16 + 8, cz * 16 + 8, 0, &BIOMES)
}

/// `MathHelper.getRandomIntegerInRange`.
fn int_in(r: &mut JavaRandom, a: i32, b: i32) -> i32 {
    if a >= b {
        a
    } else {
        r.next_int(b - a + 1) + a
    }
}

/// The house kinds of the `PieceWeight` list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum House {
    House4,
    Church,
    House1,
    WoodHut,
    Hall,
    Field1,
    Field2,
    Blacksmith,
    House3,
}

/// `PieceWeight`.
struct Weight {
    house: House,
    weight: i32,
    count: i32,
    limit: i32,
}

impl Weight {
    /// `canSpawnMoreVillagePieces`.
    fn more(&self) -> bool {
        self.limit == 0 || self.count < self.limit
    }
}

/// `getStructureVillageWeightedPieceList`.
fn weights(r: &mut JavaRandom) -> Vec<Weight> {
    let s = SIZE;
    let mut v = Vec::with_capacity(9);
    for (house, weight, a, b) in [
        (House::House4, 4, 2 + s, 4 + s * 2),
        (House::Church, 20, s, 1 + s),
        (House::House1, 20, s, 2 + s),
        (House::WoodHut, 3, 2 + s, 5 + s * 3),
        (House::Hall, 15, s, 2 + s),
        (House::Field1, 3, 1 + s, 4 + s),
        (House::Field2, 3, 2 + s, 4 + s * 2),
        (House::Blacksmith, 15, 0, 1 + s),
        (House::House3, 8, s, 3 + s * 2),
    ] {
        let limit = int_in(r, a, b);
        v.push(Weight {
            house,
            weight,
            count: 0,
            limit,
        });
    }
    v.retain(|w| w.limit != 0);
    v
}

/// `Field1.func_151559_a` (`Field2` alike): a crop block id.
fn crop(r: &mut JavaRandom) -> u16 {
    match r.next_int(5) {
        0 => 141,
        1 => 142,
        _ => 59,
    }
}

/// `BlockTorch` facing a horizontal direction.
fn torch(f: Facing) -> u16 {
    50 << 4
        | match f {
            Facing::East => 1,
            Facing::West => 2,
            Facing::South => 3,
            Facing::North => 4,
        }
}

/// `World.getTopSolidOrLiquidBlock`: above the top block that blocks movement and is no leaves.
fn top(w: &dyn Blocks, x: i32, z: i32) -> i32 {
    (0..256)
        .rev()
        .find(|&y| {
            let id = w.get([x, y, z]) >> 4;
            crate::shape::blocks_movement(id) && id != 18 && id != 161
        })
        .map_or(0, |y| y + 1)
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    /// `Well`, also the `Start` piece.
    Well,
    /// `Path`.
    Road {
        len: i32,
    },
    /// `Torch`.
    Lamp,
    House4 {
        terrace: bool,
    },
    Church,
    House1,
    WoodHut {
        tall: bool,
        table: i32,
    },
    Hall,
    Field1 {
        crops: [u16; 4],
    },
    Field2 {
        crops: [u16; 2],
    },
    /// `House2`.
    Blacksmith {
        chest: bool,
    },
    House3,
}

/// A `StructureVillagePieces.Village` piece.
struct Piece {
    b: Base,
    /// `field_143014_b` (in desert): logs, cobblestone, planks, stairs and gravel turn sandstone.
    desert: bool,
    /// `field_143015_k`: the average ground level, found on first draw.
    hpos: i32,
    /// `villagersSpawned`.
    villagers: i32,
    kind: Kind,
}

impl Piece {
    /// `func_175847_a`: the desert form of `s`.
    fn swap(&self, s: u16) -> u16 {
        if !self.desert {
            return s;
        }
        match s >> 4 {
            17 | 162 | 4 | 13 => 24 << 4,
            5 => 24 << 4 | 2,
            53 | 67 => 128 << 4 | (s & 3),
            _ => s,
        }
    }

    fn set(&self, w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32, clip: &BBox) {
        self.b.set(w, self.swap(s), x, y, z, clip);
    }

    fn fill(&self, w: &mut dyn Blocks, clip: &BBox, a: [i32; 3], b: [i32; 3], s: u16) {
        self.fill2(w, clip, a, b, s, s);
    }

    fn fill2(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        a: [i32; 3],
        b: [i32; 3],
        edge: u16,
        inside: u16,
    ) {
        self.b
            .fill(w, clip, a, b, self.swap(edge), self.swap(inside), false);
    }

    fn air(&self, w: &dyn Blocks, x: i32, y: i32, z: i32, clip: &BBox) -> bool {
        self.b.get(w, x, y, z, clip) >> 4 == 0
    }

    fn stairs(&self, m: i32) -> u16 {
        53 << 4 | self.b.meta(53, m) as u16
    }

    fn stone_stairs(&self, m: i32) -> u16 {
        67 << 4 | self.b.meta(67, m) as u16
    }

    fn ladder(&self, m: i32) -> u16 {
        65 << 4 | self.b.meta(65, m) as u16
    }

    fn door(&self, w: &mut dyn Blocks, clip: &BBox, x: i32, y: i32, z: i32) {
        self.b.door(
            w,
            clip,
            x,
            y,
            z,
            Facing::from_horizontal(self.b.meta(64, 1)),
        );
    }

    /// The stone stair in front of a door at local `x`, when the ground there is open.
    fn step(&self, w: &mut dyn Blocks, clip: &BBox, x: i32) {
        if self.air(w, x, 0, -1, clip) && !self.air(w, x, -1, -1, clip) {
            self.set(w, self.stone_stairs(3), x, 0, -1, clip);
        }
    }

    /// `setBlockState` of a furnace, with its tile entity.
    fn furnace(&self, w: &mut dyn Blocks, x: i32, y: i32, z: i32, clip: &BBox) {
        self.set(w, FURNACE, x, y, z, clip);
        let p = self.b.pos(x, y, z);
        if clip.contains(p) {
            w.set_tile(
                p,
                vec![
                    ("id".into(), Tag::String("Furnace".into())),
                    ("x".into(), Tag::Int(p[0])),
                    ("y".into(), Tag::Int(p[1])),
                    ("z".into(), Tag::Int(p[2])),
                ],
            );
        }
    }

    /// The closing loops: clears above each column of `nx` x `nz` and fills below with `s`.
    fn foundation(&self, w: &mut dyn Blocks, clip: &BBox, nx: i32, nz: i32, height: i32, s: u16) {
        for z in 0..nz {
            for x in 0..nx {
                self.b.clear_up(w, x, height, z, clip);
                self.b.fill_down(w, self.swap(s), x, -1, z, clip);
            }
        }
    }

    /// `getAverageGroundLevel`.
    fn ground(&self, w: &dyn Blocks, clip: &BBox) -> i32 {
        let (mut sum, mut n) = (0, 0);
        let bb = &self.b.bb;
        for z in bb.min_z..=bb.max_z {
            for x in bb.min_x..=bb.max_x {
                if clip.contains([x, 64, z]) {
                    // `WorldProvider.getAverageGroundLevel`: sea level + 1.
                    sum += top(w, x, z).max(64);
                    n += 1;
                }
            }
        }
        if n == 0 {
            -1
        } else {
            sum / n
        }
    }

    /// Moves the piece onto the ground on first draw; false when no column is in `clip`.
    fn settle(&mut self, w: &dyn Blocks, clip: &BBox, height: i32) -> bool {
        if self.hpos < 0 {
            self.hpos = self.ground(w, clip);
            if self.hpos < 0 {
                return false;
            }
            let dy = self.hpos - self.b.bb.max_y + height - 1;
            self.b.bb.shift(0, dy, 0);
        }
        true
    }

    /// `spawnVillagers`.
    fn villagers(&mut self, w: &mut dyn Blocks, clip: &BBox, x: i32, y: i32, z: i32, n: i32) {
        while self.villagers < n {
            let i = self.villagers;
            let p = self.b.pos(x + i, y, z);
            if !clip.contains(p) {
                break;
            }
            self.villagers += 1;
            let profession = match (self.kind, i) {
                (Kind::Blacksmith { .. }, _) => 3,
                (Kind::House1, _) => 1,
                (Kind::Church, _) => 2,
                (Kind::Hall, 0) => 4,
                // shortcut: vanilla draws this from `world.rand`, which population cannot see;
                // a position hash stands in. Upgrade if the world random gets modelled.
                _ => (p[0] ^ p[2]).rem_euclid(5),
            };
            w.spawn(vec![
                ("id".into(), Tag::String("Villager".into())),
                (
                    "Pos".into(),
                    Tag::List(vec![
                        Tag::Double(f64::from(p[0]) + 0.5),
                        Tag::Double(f64::from(p[1])),
                        Tag::Double(f64::from(p[2]) + 0.5),
                    ]),
                ),
                (
                    "Rotation".into(),
                    Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
                ),
                ("Profession".into(), Tag::Int(profession)),
            ]);
        }
    }

    /// `addComponentParts`.
    fn add(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        let Some(height) = self.kind.height() else {
            self.road(w, clip);
            return true;
        };
        if self.settle(w, clip, height) {
            self.draw(w, r, clip);
        }
        true
    }

    fn draw(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        match self.kind {
            Kind::Road { .. } => {}
            Kind::Well => self.well(w, clip),
            Kind::Lamp => self.lamp(w, clip),
            Kind::House4 { terrace } => self.house4(w, clip, terrace),
            Kind::Church => self.church(w, clip),
            Kind::House1 => self.house1(w, clip),
            Kind::WoodHut { tall, table } => self.wood_hut(w, clip, tall, table),
            Kind::Hall => self.hall(w, clip),
            Kind::Field1 { crops } => self.field1(w, r, clip, crops),
            Kind::Field2 { crops } => self.field2(w, r, clip, crops),
            Kind::Blacksmith { .. } => self.blacksmith(w, r, clip),
            Kind::House3 => self.house3(w, clip),
        }
    }

    /// `Path.addComponentParts`: gravel over cobblestone on the ground of each column.
    fn road(&self, w: &mut dyn Blocks, clip: &BBox) {
        let (top_state, under) = (self.swap(GRAVEL), self.swap(COBBLE));
        let bb = self.b.bb;
        for x in bb.min_x..=bb.max_x {
            for z in bb.min_z..=bb.max_z {
                if clip.contains([x, 64, z]) {
                    let y = top(w, x, z) - 1;
                    w.set([x, y, z], top_state);
                    w.set([x, y - 1, z], under);
                }
            }
        }
    }

    fn well(&self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill2(w, clip, [1, 0, 1], [4, 12, 4], COBBLE, FLOWING_WATER);
        for (x, z) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
            self.set(w, AIR, x, 12, z, clip);
        }
        for (x, y, z) in [
            (1, 13, 1),
            (1, 14, 1),
            (4, 13, 1),
            (4, 14, 1),
            (1, 13, 4),
            (1, 14, 4),
            (4, 13, 4),
            (4, 14, 4),
        ] {
            self.set(w, FENCE, x, y, z, clip);
        }
        self.fill(w, clip, [1, 15, 1], [4, 15, 4], COBBLE);
        for z in 0..=5 {
            for x in 0..=5 {
                if x == 0 || x == 5 || z == 0 || z == 5 {
                    self.set(w, GRAVEL, x, 11, z, clip);
                    self.b.clear_up(w, x, 12, z, clip);
                }
            }
        }
    }

    fn lamp(&self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill(w, clip, [0, 0, 0], [2, 3, 1], AIR);
        for y in 0..3 {
            self.set(w, FENCE, 1, y, 0, clip);
        }
        self.set(w, BLACK_WOOL, 1, 3, 0, clip);
        let Some(f) = self.b.facing else { return };
        let east_north = f == Facing::East || f == Facing::North;
        self.set(w, torch(f.cw()), if east_north { 2 } else { 0 }, 3, 0, clip);
        self.set(w, torch(f), 1, 3, 1, clip);
        self.set(
            w,
            torch(f.ccw()),
            if east_north { 0 } else { 2 },
            3,
            0,
            clip,
        );
        self.set(w, torch(f.opposite()), 1, 3, -1, clip);
    }

    fn facing_torch(&self, opposite: bool) -> u16 {
        let f = self.b.facing.unwrap_or(Facing::North);
        torch(if opposite { f.opposite() } else { f })
    }

    fn house4(&mut self, w: &mut dyn Blocks, clip: &BBox, terrace: bool) {
        self.fill(w, clip, [0, 0, 0], [4, 0, 4], COBBLE);
        self.fill(w, clip, [0, 4, 0], [4, 4, 4], LOG);
        self.fill(w, clip, [1, 4, 1], [3, 4, 3], PLANKS);
        for (x, z) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
            for y in 1..=3 {
                self.set(w, COBBLE, x, y, z, clip);
            }
        }
        self.fill(w, clip, [0, 1, 1], [0, 3, 3], PLANKS);
        self.fill(w, clip, [4, 1, 1], [4, 3, 3], PLANKS);
        self.fill(w, clip, [1, 1, 4], [3, 3, 4], PLANKS);
        self.set(w, PANE, 0, 2, 2, clip);
        self.set(w, PANE, 2, 2, 4, clip);
        self.set(w, PANE, 4, 2, 2, clip);
        for (x, y) in [(1, 1), (1, 2), (1, 3), (2, 3), (3, 3), (3, 2), (3, 1)] {
            self.set(w, PLANKS, x, y, 0, clip);
        }
        self.step(w, clip, 2);
        self.fill(w, clip, [1, 1, 1], [3, 3, 3], AIR);
        if terrace {
            for (x, z) in [
                (0, 0),
                (1, 0),
                (2, 0),
                (3, 0),
                (4, 0),
                (0, 4),
                (1, 4),
                (2, 4),
                (3, 4),
                (4, 4),
                (4, 1),
                (4, 2),
                (4, 3),
                (0, 1),
                (0, 2),
                (0, 3),
            ] {
                self.set(w, FENCE, x, 5, z, clip);
            }
            let ladder = self.ladder(3);
            for y in 1..=4 {
                self.set(w, ladder, 3, y, 3, clip);
            }
        }
        self.set(w, self.facing_torch(false), 2, 3, 1, clip);
        self.foundation(w, clip, 5, 5, 6, COBBLE);
        self.villagers(w, clip, 1, 1, 2, 1);
    }

    fn church(&mut self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill(w, clip, [1, 1, 1], [3, 3, 7], AIR);
        self.fill(w, clip, [1, 5, 1], [3, 9, 3], AIR);
        for (a, b) in [
            ([1, 0, 0], [3, 0, 8]),
            ([1, 1, 0], [3, 10, 0]),
            ([0, 1, 1], [0, 10, 3]),
            ([4, 1, 1], [4, 10, 3]),
            ([0, 0, 4], [0, 4, 7]),
            ([4, 0, 4], [4, 4, 7]),
            ([1, 1, 8], [3, 4, 8]),
            ([1, 5, 4], [3, 10, 4]),
            ([1, 5, 5], [3, 5, 7]),
            ([0, 9, 0], [4, 9, 4]),
            ([0, 4, 0], [4, 4, 4]),
        ] {
            self.fill(w, clip, a, b, COBBLE);
        }
        for (x, y, z) in [
            (0, 11, 2),
            (4, 11, 2),
            (2, 11, 0),
            (2, 11, 4),
            (1, 1, 6),
            (1, 1, 7),
            (2, 1, 7),
            (3, 1, 6),
            (3, 1, 7),
        ] {
            self.set(w, COBBLE, x, y, z, clip);
        }
        self.set(w, self.stone_stairs(3), 1, 1, 5, clip);
        self.set(w, self.stone_stairs(3), 2, 1, 6, clip);
        self.set(w, self.stone_stairs(3), 3, 1, 5, clip);
        self.set(w, self.stone_stairs(1), 1, 2, 7, clip);
        self.set(w, self.stone_stairs(0), 3, 2, 7, clip);
        for (x, y, z) in [
            (0, 2, 2),
            (0, 3, 2),
            (4, 2, 2),
            (4, 3, 2),
            (0, 6, 2),
            (0, 7, 2),
            (4, 6, 2),
            (4, 7, 2),
            (2, 6, 0),
            (2, 7, 0),
            (2, 6, 4),
            (2, 7, 4),
            (0, 3, 6),
            (4, 3, 6),
            (2, 3, 8),
        ] {
            self.set(w, PANE, x, y, z, clip);
        }
        let f = self.b.facing.unwrap_or(Facing::North);
        self.set(w, torch(f.opposite()), 2, 4, 7, clip);
        self.set(w, torch(f.cw()), 1, 4, 6, clip);
        self.set(w, torch(f.ccw()), 3, 4, 6, clip);
        self.set(w, torch(f), 2, 4, 5, clip);
        let ladder = self.ladder(4);
        for y in 1..=9 {
            self.set(w, ladder, 3, y, 3, clip);
        }
        self.set(w, AIR, 2, 1, 0, clip);
        self.set(w, AIR, 2, 2, 0, clip);
        self.door(w, clip, 2, 1, 0);
        self.step(w, clip, 2);
        self.foundation(w, clip, 5, 9, 12, COBBLE);
        self.villagers(w, clip, 2, 1, 2, 1);
    }

    fn house1(&mut self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill(w, clip, [1, 1, 1], [7, 5, 4], AIR);
        self.fill(w, clip, [0, 0, 0], [8, 0, 5], COBBLE);
        self.fill(w, clip, [0, 5, 0], [8, 5, 5], COBBLE);
        self.fill(w, clip, [0, 6, 1], [8, 6, 4], COBBLE);
        self.fill(w, clip, [0, 7, 2], [8, 7, 3], COBBLE);
        let (s3, s2) = (self.stairs(3), self.stairs(2));
        for k in -1..=2 {
            for x in 0..=8 {
                self.set(w, s3, x, 6 + k, k, clip);
                self.set(w, s2, x, 6 + k, 5 - k, clip);
            }
        }
        for (a, b) in [
            ([0, 1, 0], [0, 1, 5]),
            ([1, 1, 5], [8, 1, 5]),
            ([8, 1, 0], [8, 1, 4]),
            ([2, 1, 0], [7, 1, 0]),
            ([0, 2, 0], [0, 4, 0]),
            ([0, 2, 5], [0, 4, 5]),
            ([8, 2, 5], [8, 4, 5]),
            ([8, 2, 0], [8, 4, 0]),
        ] {
            self.fill(w, clip, a, b, COBBLE);
        }
        self.fill(w, clip, [0, 2, 1], [0, 4, 4], PLANKS);
        self.fill(w, clip, [1, 2, 5], [7, 4, 5], PLANKS);
        self.fill(w, clip, [8, 2, 1], [8, 4, 4], PLANKS);
        self.fill(w, clip, [1, 2, 0], [7, 4, 0], PLANKS);
        for (x, y, z) in [
            (4, 2, 0),
            (5, 2, 0),
            (6, 2, 0),
            (4, 3, 0),
            (5, 3, 0),
            (6, 3, 0),
            (0, 2, 2),
            (0, 2, 3),
            (0, 3, 2),
            (0, 3, 3),
            (8, 2, 2),
            (8, 2, 3),
            (8, 3, 2),
            (8, 3, 3),
            (2, 2, 5),
            (3, 2, 5),
            (5, 2, 5),
            (6, 2, 5),
        ] {
            self.set(w, PANE, x, y, z, clip);
        }
        self.fill(w, clip, [1, 4, 1], [7, 4, 1], PLANKS);
        self.fill(w, clip, [1, 4, 4], [7, 4, 4], PLANKS);
        self.fill(w, clip, [1, 3, 4], [7, 3, 4], BOOKSHELF);
        self.set(w, PLANKS, 7, 1, 4, clip);
        self.set(w, self.stairs(0), 7, 1, 3, clip);
        let s3 = self.stairs(3);
        for x in [6, 5, 4, 3] {
            self.set(w, s3, x, 1, 4, clip);
        }
        self.set(w, FENCE, 6, 1, 3, clip);
        self.set(w, PLATE, 6, 2, 3, clip);
        self.set(w, FENCE, 4, 1, 3, clip);
        self.set(w, PLATE, 4, 2, 3, clip);
        self.set(w, CRAFTING_TABLE, 7, 1, 1, clip);
        self.set(w, AIR, 1, 1, 0, clip);
        self.set(w, AIR, 1, 2, 0, clip);
        self.door(w, clip, 1, 1, 0);
        self.step(w, clip, 1);
        self.foundation(w, clip, 9, 6, 9, COBBLE);
        self.villagers(w, clip, 2, 1, 2, 1);
    }

    fn wood_hut(&mut self, w: &mut dyn Blocks, clip: &BBox, tall: bool, table: i32) {
        self.fill(w, clip, [1, 1, 1], [3, 5, 4], AIR);
        self.fill(w, clip, [0, 0, 0], [3, 0, 4], COBBLE);
        self.fill(w, clip, [1, 0, 1], [2, 0, 3], DIRT);
        if tall {
            self.fill(w, clip, [1, 4, 1], [2, 4, 3], LOG);
        } else {
            self.fill(w, clip, [1, 5, 1], [2, 5, 3], LOG);
        }
        for (x, z) in [
            (1, 0),
            (2, 0),
            (1, 4),
            (2, 4),
            (0, 1),
            (0, 2),
            (0, 3),
            (3, 1),
            (3, 2),
            (3, 3),
        ] {
            self.set(w, LOG, x, 4, z, clip);
        }
        self.fill(w, clip, [0, 1, 0], [0, 3, 0], LOG);
        self.fill(w, clip, [3, 1, 0], [3, 3, 0], LOG);
        self.fill(w, clip, [0, 1, 4], [0, 3, 4], LOG);
        self.fill(w, clip, [3, 1, 4], [3, 3, 4], LOG);
        self.fill(w, clip, [0, 1, 1], [0, 3, 3], PLANKS);
        self.fill(w, clip, [3, 1, 1], [3, 3, 3], PLANKS);
        self.fill(w, clip, [1, 1, 0], [2, 3, 0], PLANKS);
        self.fill(w, clip, [1, 1, 4], [2, 3, 4], PLANKS);
        self.set(w, PANE, 0, 2, 2, clip);
        self.set(w, PANE, 3, 2, 2, clip);
        if table > 0 {
            self.set(w, FENCE, table, 1, 3, clip);
            self.set(w, PLATE, table, 2, 3, clip);
        }
        self.set(w, AIR, 1, 1, 0, clip);
        self.set(w, AIR, 1, 2, 0, clip);
        self.door(w, clip, 1, 1, 0);
        self.step(w, clip, 1);
        self.foundation(w, clip, 4, 5, 6, COBBLE);
        self.villagers(w, clip, 1, 1, 2, 1);
    }

    fn hall(&mut self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill(w, clip, [1, 1, 1], [7, 4, 4], AIR);
        self.fill(w, clip, [2, 1, 6], [8, 4, 10], AIR);
        self.fill(w, clip, [2, 0, 6], [8, 0, 10], DIRT);
        self.set(w, COBBLE, 6, 0, 6, clip);
        self.fill(w, clip, [2, 1, 6], [2, 1, 10], FENCE);
        self.fill(w, clip, [8, 1, 6], [8, 1, 10], FENCE);
        self.fill(w, clip, [3, 1, 10], [7, 1, 10], FENCE);
        self.fill(w, clip, [1, 0, 1], [7, 0, 4], PLANKS);
        self.fill(w, clip, [0, 0, 0], [0, 3, 5], COBBLE);
        self.fill(w, clip, [8, 0, 0], [8, 3, 5], COBBLE);
        self.fill(w, clip, [1, 0, 0], [7, 1, 0], COBBLE);
        self.fill(w, clip, [1, 0, 5], [7, 1, 5], COBBLE);
        self.fill(w, clip, [1, 2, 0], [7, 3, 0], PLANKS);
        self.fill(w, clip, [1, 2, 5], [7, 3, 5], PLANKS);
        self.fill(w, clip, [0, 4, 1], [8, 4, 1], PLANKS);
        self.fill(w, clip, [0, 4, 4], [8, 4, 4], PLANKS);
        self.fill(w, clip, [0, 5, 2], [8, 5, 3], PLANKS);
        for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3)] {
            self.set(w, PLANKS, x, 4, z, clip);
        }
        let (s3, s2) = (self.stairs(3), self.stairs(2));
        for k in -1..=2 {
            for x in 0..=8 {
                self.set(w, s3, x, 4 + k, k, clip);
                self.set(w, s2, x, 4 + k, 5 - k, clip);
            }
        }
        for (x, z) in [(0, 1), (0, 4), (8, 1), (8, 4)] {
            self.set(w, LOG, x, 2, z, clip);
        }
        for (x, z) in [
            (0, 2),
            (0, 3),
            (8, 2),
            (8, 3),
            (2, 5),
            (3, 5),
            (5, 0),
            (6, 5),
        ] {
            self.set(w, PANE, x, 2, z, clip);
        }
        self.set(w, FENCE, 2, 1, 3, clip);
        self.set(w, PLATE, 2, 2, 3, clip);
        self.set(w, PLANKS, 1, 1, 4, clip);
        self.set(w, self.stairs(3), 2, 1, 4, clip);
        self.set(w, self.stairs(1), 1, 1, 3, clip);
        self.fill(w, clip, [5, 0, 1], [7, 0, 3], DOUBLE_SLAB);
        self.set(w, DOUBLE_SLAB, 6, 1, 1, clip);
        self.set(w, DOUBLE_SLAB, 6, 1, 2, clip);
        self.set(w, AIR, 2, 1, 0, clip);
        self.set(w, AIR, 2, 2, 0, clip);
        self.set(w, self.facing_torch(false), 2, 3, 1, clip);
        self.door(w, clip, 2, 1, 0);
        self.step(w, clip, 2);
        self.set(w, AIR, 6, 1, 5, clip);
        self.set(w, AIR, 6, 2, 5, clip);
        self.set(w, self.facing_torch(true), 6, 3, 4, clip);
        self.door(w, clip, 6, 1, 5);
        self.foundation(w, clip, 9, 5, 7, COBBLE);
        self.villagers(w, clip, 4, 1, 2, 2);
    }

    fn field1(&self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, crops: [u16; 4]) {
        self.fill(w, clip, [0, 1, 0], [12, 4, 8], AIR);
        for x in [1, 4, 7, 10] {
            self.fill(w, clip, [x, 0, 1], [x + 1, 0, 7], FARMLAND);
        }
        self.fill(w, clip, [0, 0, 0], [0, 0, 8], LOG);
        self.fill(w, clip, [6, 0, 0], [6, 0, 8], LOG);
        self.fill(w, clip, [12, 0, 0], [12, 0, 8], LOG);
        self.fill(w, clip, [1, 0, 0], [11, 0, 0], LOG);
        self.fill(w, clip, [1, 0, 8], [11, 0, 8], LOG);
        self.fill(w, clip, [3, 0, 1], [3, 0, 7], WATER);
        self.fill(w, clip, [9, 0, 1], [9, 0, 7], WATER);
        for z in 1..=7 {
            for (i, crop) in crops.iter().enumerate() {
                let x = 1 + 3 * i as i32;
                for x in [x, x + 1] {
                    let s = crop << 4 | int_in(r, 2, 7) as u16;
                    self.set(w, s, x, 1, z, clip);
                }
            }
        }
        self.foundation(w, clip, 13, 9, 4, DIRT);
    }

    fn field2(&self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, crops: [u16; 2]) {
        self.fill(w, clip, [0, 1, 0], [6, 4, 8], AIR);
        self.fill(w, clip, [1, 0, 1], [2, 0, 7], FARMLAND);
        self.fill(w, clip, [4, 0, 1], [5, 0, 7], FARMLAND);
        self.fill(w, clip, [0, 0, 0], [0, 0, 8], LOG);
        self.fill(w, clip, [6, 0, 0], [6, 0, 8], LOG);
        self.fill(w, clip, [1, 0, 0], [5, 0, 0], LOG);
        self.fill(w, clip, [1, 0, 8], [5, 0, 8], LOG);
        self.fill(w, clip, [3, 0, 1], [3, 0, 7], WATER);
        for z in 1..=7 {
            for (i, crop) in crops.iter().enumerate() {
                let x = 1 + 3 * i as i32;
                for x in [x, x + 1] {
                    let s = crop << 4 | int_in(r, 2, 7) as u16;
                    self.set(w, s, x, 1, z, clip);
                }
            }
        }
        self.foundation(w, clip, 7, 9, 4, DIRT);
    }

    fn blacksmith(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        self.fill(w, clip, [0, 1, 0], [9, 4, 6], AIR);
        self.fill(w, clip, [0, 0, 0], [9, 0, 6], COBBLE);
        self.fill(w, clip, [0, 4, 0], [9, 4, 6], COBBLE);
        self.fill(w, clip, [0, 5, 0], [9, 5, 6], SLAB);
        self.fill(w, clip, [1, 5, 1], [8, 5, 5], AIR);
        self.fill(w, clip, [1, 1, 0], [2, 3, 0], PLANKS);
        self.fill(w, clip, [0, 1, 0], [0, 4, 0], LOG);
        self.fill(w, clip, [3, 1, 0], [3, 4, 0], LOG);
        self.fill(w, clip, [0, 1, 6], [0, 4, 6], LOG);
        self.set(w, PLANKS, 3, 3, 1, clip);
        self.fill(w, clip, [3, 1, 2], [3, 3, 2], PLANKS);
        self.fill(w, clip, [4, 1, 3], [5, 3, 3], PLANKS);
        self.fill(w, clip, [0, 1, 1], [0, 3, 5], PLANKS);
        self.fill(w, clip, [1, 1, 6], [5, 3, 6], PLANKS);
        self.fill(w, clip, [5, 1, 0], [5, 3, 0], FENCE);
        self.fill(w, clip, [9, 1, 0], [9, 3, 0], FENCE);
        self.fill(w, clip, [6, 1, 4], [9, 4, 6], COBBLE);
        self.set(w, FLOWING_LAVA, 7, 1, 5, clip);
        self.set(w, FLOWING_LAVA, 8, 1, 5, clip);
        self.set(w, IRON_BARS, 9, 2, 5, clip);
        self.set(w, IRON_BARS, 9, 2, 4, clip);
        self.fill(w, clip, [7, 2, 4], [8, 2, 5], AIR);
        self.set(w, COBBLE, 6, 1, 3, clip);
        self.furnace(w, 6, 2, 3, clip);
        self.furnace(w, 6, 3, 3, clip);
        self.set(w, DOUBLE_SLAB, 8, 1, 1, clip);
        self.set(w, PANE, 0, 2, 2, clip);
        self.set(w, PANE, 0, 2, 4, clip);
        self.set(w, PANE, 2, 2, 6, clip);
        self.set(w, PANE, 4, 2, 6, clip);
        self.set(w, FENCE, 2, 1, 4, clip);
        self.set(w, PLATE, 2, 2, 4, clip);
        self.set(w, PLANKS, 1, 1, 5, clip);
        self.set(w, self.stairs(3), 2, 1, 5, clip);
        self.set(w, self.stairs(1), 1, 1, 4, clip);
        if let Kind::Blacksmith { chest } = &mut self.kind {
            if !*chest && clip.contains(self.b.pos(5, 1, 5)) {
                *chest = true;
                let count = 3 + r.next_int(6);
                self.b.chest(w, clip, r, 5, 1, 5, &BLACKSMITH_LOOT, count);
            }
        }
        for x in 6..=8 {
            if self.air(w, x, 0, -1, clip) && !self.air(w, x, -1, -1, clip) {
                self.set(w, self.stone_stairs(3), x, 0, -1, clip);
            }
        }
        self.foundation(w, clip, 10, 7, 6, COBBLE);
        self.villagers(w, clip, 7, 1, 1, 1);
    }

    fn house3(&mut self, w: &mut dyn Blocks, clip: &BBox) {
        self.fill(w, clip, [1, 1, 1], [7, 4, 4], AIR);
        self.fill(w, clip, [2, 1, 6], [8, 4, 10], AIR);
        self.fill(w, clip, [2, 0, 5], [8, 0, 10], PLANKS);
        self.fill(w, clip, [1, 0, 1], [7, 0, 4], PLANKS);
        self.fill(w, clip, [0, 0, 0], [0, 3, 5], COBBLE);
        self.fill(w, clip, [8, 0, 0], [8, 3, 10], COBBLE);
        self.fill(w, clip, [1, 0, 0], [7, 2, 0], COBBLE);
        self.fill(w, clip, [1, 0, 5], [2, 1, 5], COBBLE);
        self.fill(w, clip, [2, 0, 6], [2, 3, 10], COBBLE);
        self.fill(w, clip, [3, 0, 10], [7, 3, 10], COBBLE);
        self.fill(w, clip, [1, 2, 0], [7, 3, 0], PLANKS);
        self.fill(w, clip, [1, 2, 5], [2, 3, 5], PLANKS);
        self.fill(w, clip, [0, 4, 1], [8, 4, 1], PLANKS);
        self.fill(w, clip, [0, 4, 4], [3, 4, 4], PLANKS);
        self.fill(w, clip, [0, 5, 2], [8, 5, 3], PLANKS);
        for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3), (8, 4)] {
            self.set(w, PLANKS, x, 4, z, clip);
        }
        self.house3_roof(w, clip);
        for (s, x, y, z) in [
            (LOG, 0, 2, 1),
            (LOG, 0, 2, 4),
            (PANE, 0, 2, 2),
            (PANE, 0, 2, 3),
            (LOG, 4, 2, 0),
            (PANE, 5, 2, 0),
            (LOG, 6, 2, 0),
            (LOG, 8, 2, 1),
            (PANE, 8, 2, 2),
            (PANE, 8, 2, 3),
            (LOG, 8, 2, 4),
            (PLANKS, 8, 2, 5),
            (LOG, 8, 2, 6),
            (PANE, 8, 2, 7),
            (PANE, 8, 2, 8),
            (LOG, 8, 2, 9),
            (LOG, 2, 2, 6),
            (PANE, 2, 2, 7),
            (PANE, 2, 2, 8),
            (LOG, 2, 2, 9),
            (LOG, 4, 4, 10),
            (PANE, 5, 4, 10),
            (LOG, 6, 4, 10),
            (PLANKS, 5, 5, 10),
            (AIR, 2, 1, 0),
            (AIR, 2, 2, 0),
        ] {
            self.set(w, s, x, y, z, clip);
        }
        self.set(w, self.facing_torch(false), 2, 3, 1, clip);
        self.door(w, clip, 2, 1, 0);
        self.fill(w, clip, [1, 0, -1], [3, 2, -1], AIR);
        self.step(w, clip, 2);
        self.foundation(w, clip, 9, 5, 7, COBBLE);
        for z in 5..11 {
            for x in 2..9 {
                self.b.clear_up(w, x, 7, z, clip);
                self.b.fill_down(w, self.swap(COBBLE), x, -1, z, clip);
            }
        }
        self.villagers(w, clip, 4, 1, 2, 2);
    }

    fn house3_roof(&self, w: &mut dyn Blocks, clip: &BBox) {
        let (s3, s2) = (self.stairs(3), self.stairs(2));
        for k in -1..=2 {
            for x in 0..=8 {
                self.set(w, s3, x, 4 + k, k, clip);
                if house3_front_stair(k, x) {
                    self.set(w, s2, x, 4 + k, 5 - k, clip);
                }
            }
        }
        for (x, y, z) in [(3, 4, 5), (7, 4, 2), (4, 5, 4), (6, 5, 4), (5, 6, 3)] {
            self.fill(w, clip, [x, y, z], [x, y, 10], PLANKS);
        }
        let s0 = self.stairs(0);
        for x in (1..=4).rev() {
            self.set(w, PLANKS, x, 2 + x, 7 - x, clip);
            for z in 8 - x..=10 {
                self.set(w, s0, x, 2 + x, z, clip);
            }
        }
        let s1 = self.stairs(1);
        self.set(w, PLANKS, 6, 6, 3, clip);
        self.set(w, PLANKS, 7, 5, 4, clip);
        self.set(w, s1, 6, 6, 4, clip);
        for x in 6..=8 {
            for z in 5..=10 {
                self.set(w, s1, x, 12 - x, z, clip);
            }
        }
    }
}

/// Whether `House3` puts a front roof stair at (`x`, layer `k`): the garden wing cuts it.
fn house3_front_stair(k: i32, x: i32) -> bool {
    (k > -1 || x <= 1) && (k > 0 || x <= 3) && (k > 1 || x <= 4 || x >= 6)
}

impl Kind {
    /// The piece height that `settle` lifts by; `None` for roads, which follow the ground.
    fn height(self) -> Option<i32> {
        Some(match self {
            Kind::Road { .. } => return None,
            Kind::Well | Kind::Lamp | Kind::Field1 { .. } | Kind::Field2 { .. } => 4,
            Kind::House4 { .. } | Kind::WoodHut { .. } | Kind::Blacksmith { .. } => 6,
            Kind::Hall | Kind::House3 => 7,
            Kind::House1 => 9,
            Kind::Church => 12,
        })
    }
}

impl House {
    /// The box size and whether the piece needs `minY > 10` (`canVillageGoDeeper`).
    fn size(self) -> ([i32; 3], bool) {
        match self {
            House::House4 => ([5, 6, 5], false),
            House::Church => ([5, 12, 9], true),
            House::House1 => ([9, 9, 6], true),
            House::WoodHut => ([4, 6, 5], true),
            House::Hall => ([9, 7, 11], true),
            House::Field1 => ([13, 4, 9], true),
            House::Field2 => ([7, 4, 9], true),
            House::Blacksmith => ([10, 6, 7], true),
            House::House3 => ([9, 7, 12], true),
        }
    }

    /// The piece state the constructor draws from `r`.
    fn kind(self, r: &mut JavaRandom) -> Kind {
        match self {
            House::House4 => Kind::House4 {
                terrace: r.next_boolean(),
            },
            House::Church => Kind::Church,
            House::House1 => Kind::House1,
            House::WoodHut => {
                let tall = r.next_boolean();
                Kind::WoodHut {
                    tall,
                    table: r.next_int(3),
                }
            }
            House::Hall => Kind::Hall,
            House::Field1 => Kind::Field1 {
                crops: [crop(r), crop(r), crop(r), crop(r)],
            },
            House::Field2 => Kind::Field2 {
                crops: [crop(r), crop(r)],
            },
            House::Blacksmith => Kind::Blacksmith { chest: false },
            House::House3 => Kind::House3,
        }
    }
}

/// Where a road's side road starts and runs: on the left (`left`) or right end.
fn branch(bb: &BBox, f: Facing, left: bool) -> ([i32; 3], Facing) {
    let y = bb.min_y;
    match (f, left) {
        (Facing::North, true) => ([bb.min_x - 1, y, bb.min_z], Facing::West),
        (Facing::South, true) => ([bb.min_x - 1, y, bb.max_z - 2], Facing::West),
        (Facing::East, true) => ([bb.max_x - 2, y, bb.min_z - 1], Facing::North),
        (Facing::West, true) => ([bb.min_x, y, bb.min_z - 1], Facing::North),
        (Facing::North, false) => ([bb.max_x + 1, y, bb.min_z], Facing::East),
        (Facing::South, false) => ([bb.max_x + 1, y, bb.max_z - 2], Facing::East),
        (Facing::East, false) => ([bb.max_x - 2, y, bb.max_z + 1], Facing::South),
        (Facing::West, false) => ([bb.min_x, y, bb.max_z + 1], Facing::South),
    }
}

/// `StructureVillagePieces.Start`'s build state: the weights and pending lists.
struct Build<'a> {
    ctx: &'a Ctx,
    desert: bool,
    /// The well box's `minX`, `minZ`.
    origin: (i32, i32),
    weights: Vec<Weight>,
    /// `structVillagePieceWeight`: the last house kind placed.
    last: Option<House>,
    pieces: Vec<Piece>,
    /// `field_74930_j` (pending roads) and `field_74932_i` (pending houses), as piece indexes.
    roads: Vec<usize>,
    houses: Vec<usize>,
}

impl Build<'_> {
    fn piece(&self, kind: Kind, bb: BBox, facing: Facing, depth: i32) -> Piece {
        Piece {
            b: Base {
                bb,
                facing: Some(facing),
                depth,
            },
            desert: self.desert,
            hpos: -1,
            villagers: 0,
            kind,
        }
    }

    fn overlaps(&self, bb: &BBox) -> bool {
        find_intersecting(&self.pieces, bb, |p| &p.b).is_some()
    }

    /// `areBiomesViable` around the centre of `bb`.
    fn viable(&self, bb: &BBox) -> bool {
        let (x, z) = ((bb.min_x + bb.max_x) / 2, (bb.min_z + bb.max_z) / 2);
        let k = (bb.max_x - bb.min_x).max(bb.max_z - bb.min_z);
        self.ctx.biomes_viable(x, z, k / 2 + 4, &BIOMES)
    }

    fn far(&self, p: [i32; 3]) -> bool {
        (p[0] - self.origin.0).abs() > 112 || (p[2] - self.origin.1).abs() > 112
    }

    /// `func_176065_a`: each house kind's `func_175850_a` / `func_175853_a`.
    fn create(
        &self,
        r: &mut JavaRandom,
        house: House,
        p: [i32; 3],
        f: Facing,
        depth: i32,
    ) -> Option<Piece> {
        let (size, ground_check) = house.size();
        let bb = BBox::rotated(p, [0; 3], size, f);
        if ground_check && bb.min_y <= 10 || self.overlaps(&bb) {
            return None;
        }
        let kind = house.kind(r);
        Some(self.piece(kind, bb, f, depth))
    }

    /// `func_176067_c`: a weighted house, else a lamp post.
    fn pick(&mut self, r: &mut JavaRandom, p: [i32; 3], f: Facing, depth: i32) -> Option<Piece> {
        let any = self
            .weights
            .iter()
            .any(|w| w.limit > 0 && w.count < w.limit);
        let total: i32 = self.weights.iter().map(|w| w.weight).sum();
        if !any || total <= 0 {
            return None;
        }
        'tries: for _ in 0..5 {
            let mut k = r.next_int(total);
            for i in 0..self.weights.len() {
                let w = &self.weights[i];
                k -= w.weight;
                if k >= 0 {
                    continue;
                }
                if !w.more() || Some(w.house) == self.last && self.weights.len() > 1 {
                    continue 'tries;
                }
                let house = w.house;
                if let Some(piece) = self.create(r, house, p, f, depth) {
                    let w = &mut self.weights[i];
                    w.count += 1;
                    self.last = Some(house);
                    if !w.more() {
                        self.weights.remove(i);
                    }
                    return Some(piece);
                }
            }
        }
        let bb = BBox::rotated(p, [0; 3], [3, 4, 2], f);
        (!self.overlaps(&bb)).then(|| self.piece(Kind::Lamp, bb, f, depth))
    }

    /// `func_176066_d`: a house at `p`.
    fn house(&mut self, r: &mut JavaRandom, p: [i32; 3], f: Facing, depth: i32) -> Option<usize> {
        if depth > 50 || self.far(p) {
            return None;
        }
        let piece = self.pick(r, p, f, depth + 1)?;
        if !self.viable(&piece.b.bb) {
            return None;
        }
        self.pieces.push(piece);
        self.houses.push(self.pieces.len() - 1);
        Some(self.pieces.len() - 1)
    }

    /// `func_176069_e`: a road at `p`.
    fn road(&mut self, r: &mut JavaRandom, p: [i32; 3], f: Facing, depth: i32) {
        if depth > 3 + SIZE || self.far(p) {
            return;
        }
        let mut len = 7 * int_in(r, 3, 5);
        let bb = loop {
            if len < 7 {
                return;
            }
            let bb = BBox::rotated(p, [0; 3], [3, 3, len], f);
            if !self.overlaps(&bb) {
                break bb;
            }
            len -= 7;
        };
        if bb.min_y <= 10 || !self.viable(&bb) {
            return;
        }
        let len = bb.len_x().max(bb.len_z());
        let piece = self.piece(Kind::Road { len }, bb, f, depth);
        self.pieces.push(piece);
        self.roads.push(self.pieces.len() - 1);
    }

    /// `getNextComponentNN` (`left`) / `getNextComponentPP` of a road.
    fn side(&mut self, r: &mut JavaRandom, b: &Base, n: i32, left: bool) -> Option<usize> {
        let bb = &b.bb;
        let along_z = matches!(b.facing, Some(Facing::North | Facing::South));
        let (p, f) = match (along_z, left) {
            (true, true) => ([bb.min_x - 1, bb.min_y, bb.min_z + n], Facing::West),
            (true, false) => ([bb.max_x + 1, bb.min_y, bb.min_z + n], Facing::East),
            (false, true) => ([bb.min_x + n, bb.min_y, bb.min_z - 1], Facing::North),
            (false, false) => ([bb.min_x + n, bb.min_y, bb.max_z + 1], Facing::South),
        };
        self.house(r, p, f, b.depth)
    }

    /// `buildComponent` of piece `i`.
    fn open(&mut self, r: &mut JavaRandom, i: usize) {
        let b = self.pieces[i].b;
        match self.pieces[i].kind {
            Kind::Well => self.open_well(r, &b),
            Kind::Road { len } => self.open_road(r, &b, len),
            _ => {}
        }
    }

    fn open_well(&mut self, r: &mut JavaRandom, b: &Base) {
        let (bb, d) = (b.bb, b.depth);
        let y = bb.max_y - 4;
        self.road(r, [bb.min_x - 1, y, bb.min_z + 1], Facing::West, d);
        self.road(r, [bb.max_x + 1, y, bb.min_z + 1], Facing::East, d);
        self.road(r, [bb.min_x + 1, y, bb.min_z - 1], Facing::North, d);
        self.road(r, [bb.min_x + 1, y, bb.max_z + 1], Facing::South, d);
    }

    /// The houses along one side of a road; true when any was placed.
    fn line(&mut self, r: &mut JavaRandom, b: &Base, len: i32, left: bool) -> bool {
        let mut any = false;
        let mut n = r.next_int(5);
        while n < len - 8 {
            if let Some(j) = self.side(r, b, n, left) {
                let pb = self.pieces[j].b.bb;
                n += pb.len_x().max(pb.len_z());
                any = true;
            }
            n += 2 + r.next_int(5);
        }
        any
    }

    fn open_road(&mut self, r: &mut JavaRandom, b: &Base, len: i32) {
        let left = self.line(r, b, len, true);
        let any = self.line(r, b, len, false) || left;
        let Some(f) = b.facing else { return };
        for end in [true, false] {
            if any && r.next_int(3) > 0 {
                let (p, to) = branch(&b.bb, f, end);
                self.road(r, p, to, b.depth);
            }
        }
    }
}

/// `MapGenVillage.Start`.
pub(super) struct Start {
    bb: BBox,
    /// `hasMoreThanTwoComponents`.
    valid: bool,
    pieces: Vec<Piece>,
}

impl Start {
    pub fn new(ctx: &Ctx, r: &mut JavaRandom, cx: i32, cz: i32) -> Self {
        let weights = weights(r);
        let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
        let facing = Facing::random(r);
        let desert = matches!(ctx.biome_at(x, z), 2 | 17);
        let mut b = Build {
            ctx,
            desert,
            origin: (x, z),
            weights,
            last: None,
            pieces: Vec::new(),
            roads: Vec::new(),
            houses: Vec::new(),
        };
        let well = b.piece(Kind::Well, BBox::new(x, 64, z, x + 5, 78, z + 5), facing, 0);
        b.pieces.push(well);
        b.open(r, 0);
        while !b.roads.is_empty() || !b.houses.is_empty() {
            let i = if b.roads.is_empty() {
                let k = r.next_int(b.houses.len() as i32) as usize;
                b.houses.remove(k)
            } else {
                let k = r.next_int(b.roads.len() as i32) as usize;
                b.roads.remove(k)
            };
            b.open(r, i);
        }
        let mut bb = BBox::empty();
        for p in &b.pieces {
            bb.encompass(&p.b.bb);
        }
        let valid = b
            .pieces
            .iter()
            .filter(|p| !matches!(p.kind, Kind::Road { .. }))
            .count()
            > 2;
        Self {
            bb,
            valid,
            pieces: b.pieces,
        }
    }
}

impl super::Start for Start {
    fn bb(&self) -> BBox {
        self.bb
    }

    fn valid(&self) -> bool {
        self.valid
    }

    fn generate(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        _chunk: (i32, i32),
    ) -> bool {
        generate_pieces(
            &mut self.pieces,
            |p| p.b.bb,
            |p, w, r, clip| p.add(w, r, clip),
            w,
            r,
            clip,
        );
        true
    }
}

/// Vanilla values from `/tmp/fc-w1081/village/H.java` (the brief's test protocol on the real
/// 1.8.9 `MapGenVillage.Start` over the harness `FakeWorld`).
#[cfg(test)]
mod tests {
    use ferrocraft_protocol::nbt::Tag;

    use super::super::{super::WorldType, tests::FakeWorld, Start as _};
    use super::*;

    fn ctx(seed: i64) -> Ctx {
        Ctx {
            seed,
            world_type: WorldType::Default,
        }
    }

    fn check(
        seed: i64,
        (cx, cz): (i32, i32),
        longs: &[i64],
        hash: u64,
        dump: &str,
        spawned: &[&str],
    ) {
        let ctx = ctx(seed);
        let mut r = JavaRandom::new(seed as u64);
        let (a, b) = (r.next_long(), r.next_long());
        let mut r = JavaRandom::new(
            (i64::from(cx).wrapping_mul(a) ^ i64::from(cz).wrapping_mul(b) ^ seed) as u64,
        );
        r.next_int_unbounded();
        let mut s = Start::new(&ctx, &mut r, cx, cz);
        let bb = s.bb();
        let mut w = FakeWorld::default();
        let mut got = Vec::new();
        for x in (bb.min_x >> 4) - 1..=bb.max_x >> 4 {
            for z in (bb.min_z >> 4) - 1..=bb.max_z >> 4 {
                let mut r2 = JavaRandom::new(seed as u64);
                let k = r2.next_long() / 2 * 2 + 1;
                let l = r2.next_long() / 2 * 2 + 1;
                let mut r2 = JavaRandom::new(
                    (i64::from(x)
                        .wrapping_mul(k)
                        .wrapping_add(i64::from(z).wrapping_mul(l))
                        ^ seed) as u64,
                );
                let (x0, z0) = (x * 16 + 8, z * 16 + 8);
                if s.valid() && bb.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                    s.generate(&mut w, &mut r2, &BBox::xz(x0, z0, x0 + 15, z0 + 15), (x, z));
                }
                got.push(r2.next_long());
            }
        }
        assert_eq!(got, longs);
        assert_eq!(w.block_hash(), hash);
        assert_eq!(w.tile_dump(), dump);
        let pos: Vec<String> = w
            .spawned
            .iter()
            .map(|e| match e.iter().find(|(k, _)| k == "Pos") {
                Some((_, Tag::List(p))) => {
                    let v: Vec<String> = p
                        .iter()
                        .map(|t| match t {
                            Tag::Double(d) => format!("{d:?}"),
                            _ => String::new(),
                        })
                        .collect();
                    format!("VillagerEntity {}", v.join(" "))
                }
                _ => String::new(),
            })
            .collect();
        assert_eq!(pos, spawned);
    }

    /// `MapGenVillage.canSpawnStructureAtCoords` of seed 0 over chunks -150..=100 on both axes.
    #[test]
    fn vanilla_can_spawn() {
        let ctx = ctx(0);
        let mut got = Vec::new();
        for x in -150..=100 {
            for z in -150..=100 {
                if can_spawn(&ctx, x, z) {
                    got.push((x, z));
                }
            }
        }
        assert_eq!(
            got,
            [
                (-145, -58),
                (-127, -78),
                (-119, -58),
                (-92, 74),
                (-53, -16),
                (41, 84),
                (54, 98),
                (67, 40)
            ]
        );
    }

    /// Plains village of seed 0 at chunk (-53, -16).
    #[test]
    fn vanilla_plains() {
        check(
            0,
            (-53, -16),
            &[
                2503159823806793444,
                4049798013622534183,
                5209949930276059706,
                -346782276651785937,
                -3950230191497505060,
                -7126985945985116340,
                -1944343579032062054,
                -8626164333304474451,
                561164874940471773,
                -4055783054561768775,
                9140544916385687532,
                -7896711199888888852,
                6526144238814522910,
                6299519445413918535,
                4791793286164609467,
                -5195614576725259831,
                -1900904989216164514,
                -1090033614287553612,
                -7598192217045336272,
                6776534138307475921,
                1094917729069101464,
                -376373555126633654,
                8732020064740230141,
                -5979813966099686041,
                7710604227752721021,
                7946669065993258512,
                -5504589469458077850,
                1556141614836439450,
                7601230666645581577,
                1204646487153912686,
            ],
            0x2b27c3484fa8391e,
            "-851,66,-241: 18=260:0*3 20=265:0*2 25=297:0*2;-849,67,-240:;-849,68,-240:;",
            &[
                "VillagerEntity -865.5 66.0 -247.5",
                "VillagerEntity -847.5 66.0 -273.5",
                "VillagerEntity -847.5 66.0 -263.5",
                "VillagerEntity -846.5 66.0 -238.5",
                "VillagerEntity -847.5 66.0 -228.5",
                "VillagerEntity -834.5 66.0 -255.5",
                "VillagerEntity -839.5 66.0 -224.5",
                "VillagerEntity -839.5 66.0 -223.5",
            ],
        );
    }

    /// Desert village of seed 0 at chunk (67, 40).
    #[test]
    fn vanilla_desert() {
        check(
            0,
            (67, 40),
            &[4018530848045599284, 3694150613878518015, -7000101220818811446, 1490413103067996547, -4899561143556935832, -7613635652944296669, 2913333673111917472, -8362341829517692355, -1737923039790421514, 3848830642588559067, -6034347823368090556, -242182437325265861, -1358973088989782652, -6248387528178379952, 6085452045542536839, 6426684315926588692, -8670961133211172085, -8567249343192167674, 8347934228720234458, -7410516641894553149, 5346093253076932132, 774143381623649722, 5092341531126974591, 3054696130069461477, -2300236196221349833, 5446051442344244921, 1888555921605080501, -654379683480754527, 5412391000269894233, -1724711625288908652],
            0xad60297e6fc1c48f,
            "1069,66,668: 2=308:0*1 4=260:0*3 18=309:0*1 21=257:0*1 22=266:0*3;1071,67,669:;1071,68,669:;",
            &["VillagerEntity 1057.5 66.0 670.5", "VillagerEntity 1056.5 66.0 678.5", "VillagerEntity 1072.5 66.0 622.5", "VillagerEntity 1072.5 66.0 652.5", "VillagerEntity 1072.5 66.0 653.5", "VillagerEntity 1073.5 66.0 670.5", "VillagerEntity 1083.5 66.0 640.5", "VillagerEntity 1093.5 66.0 640.5"],
        );
    }

    /// Savanna village of seed 12345 at chunk (-42, -55).
    #[test]
    fn vanilla_savanna() {
        check(
            12345,
            (-42, -55),
            &[
                477733515177726147,
                1342827412944267036,
                -5784552257612139507,
                -7848302027973355521,
                -5763592928276294012,
                2077935792585521668,
                8934959479017483731,
                3105092562178744906,
                -2358733532887296528,
                5960461614004317636,
                1495869253896620378,
                7239981918933062031,
                -7698121562938445104,
                -6843912838629045073,
                2162870277432415723,
                7998209534850226198,
                -8811809795199312512,
                -2037114752705133632,
                -2490861675456743338,
                -4673582103134308665,
            ],
            0xa9911cf3d7f03128,
            "-663,66,-900:;-663,67,-900:;-661,65,-901: 7=49:0*3 13=306:0*1 14=309:0*1 19=307:0*1;",
            &[
                "VillagerEntity -686.5 66.0 -879.5",
                "VillagerEntity -687.5 65.0 -871.5",
                "VillagerEntity -671.5 66.0 -899.5",
                "VillagerEntity -671.5 66.0 -898.5",
                "VillagerEntity -664.5 65.0 -898.5",
                "VillagerEntity -671.5 66.0 -882.5",
                "VillagerEntity -671.5 66.0 -881.5",
                "VillagerEntity -674.5 66.0 -871.5",
                "VillagerEntity -673.5 66.0 -871.5",
            ],
        );
    }

    /// Plains, with a book house and a church village of seed -4172144997902289642 at chunk (107, 101).
    #[test]
    fn vanilla_book_house() {
        check(
            -4172144997902289642,
            (107, 101),
            &[1568950040024430181, 6907306762322262601, -7166772133350898784, -7557885955746281088, 563086918167579779, 2451045530600346990, 8515645735467008232, 4204050201513450415, 2439730297418788659, 7581574855969047842, -1278573538815124629, 856349003151769717, 8960665692565010633, 3280043687748013288, -6523481332087433393, 195505385003308681, 7365159025951751331, 787710931493451616, -3093806844440353724, -90114008592383593, -4542127780831929990, -4803493009944458701, 734186657807456511, 7780507932204010990, 8766797898833753542, 332161631544170084, -660336663648207426, -894753643405540839, -8734883619720659506, 6668807113673692991, 2787289342034854947, -2066915059701635974, 3848632086242677006, -3841094993988674412, 2030438939971558986, 6099165636049853259, -6276729593933847867, -5254625342067656063, 8343887916208877235, -2037738170118962854, 6712750103862704721, -1667958144418046005, 316561363849868821, -8990964039660688742, 1323641623789388291, -1814171205078076782, -1470653636162261431, -743922028864841165],
            0x2a183dce0360ee3c,
            "1721,67,1590:;1721,68,1590:;1723,66,1589: 4=260:0*3 16=260:0*1 18=309:0*1 22=309:0*1 24=418:0*1 25=419:0*1 26=309:0*1;",
            &["VillagerEntity 1688.5 66.0 1616.5", "VillagerEntity 1690.5 66.0 1624.5", "VillagerEntity 1697.5 66.0 1653.5", "VillagerEntity 1712.5 66.0 1586.5", "VillagerEntity 1719.5 66.0 1591.5", "VillagerEntity 1712.5 66.0 1596.5", "VillagerEntity 1712.5 66.0 1597.5", "VillagerEntity 1712.5 66.0 1625.5", "VillagerEntity 1712.5 66.0 1632.5", "VillagerEntity 1704.5 65.0 1653.5", "VillagerEntity 1720.5 66.0 1599.5", "VillagerEntity 1720.5 65.0 1609.5", "VillagerEntity 1720.5 65.0 1610.5", "VillagerEntity 1723.5 66.0 1616.5", "VillagerEntity 1720.5 65.0 1646.5"],
        );
    }
}
