//! Strongholds: vanilla 1.8.9 `MapGenStronghold` and `StructureStrongholdPieces`.

use std::f64::consts::PI;

use ferrocraft_protocol::nbt::Tag;

use super::{
    below_sea, generate_pieces,
    loot::{self, e, Entry},
    piece::{find_intersecting, BBox, Base, Facing, AIR},
    Blocks, Ctx,
};
use crate::server::JavaRandom;

/// Every biome id whose `minHeight` is above 0: the biomes a stronghold may move to.
const BIOMES: [u8; 51] = [
    1, 2, 3, 4, 5, 8, 9, 12, 13, 14, 17, 18, 19, 20, 21, 22, 23, 25, 27, 28, 29, 30, 31, 32, 33,
    34, 35, 36, 37, 38, 39, 129, 130, 131, 132, 133, 140, 149, 151, 155, 156, 157, 158, 160, 161,
    162, 163, 164, 165, 166, 167,
];

/// `MapGenStronghold.structureCoords`: the three stronghold chunks.
pub(super) fn positions(ctx: &Ctx) -> Vec<(i32, i32)> {
    let mut r = JavaRandom::new(ctx.seed as u64);
    let mut angle = r.next_double() * PI * 2.0;
    let (mut ring, mut spread) = (1, 3);
    (0..3)
        .map(|i| {
            let d = (1.25 * f64::from(ring) + r.next_double()) * (32.0 * f64::from(ring));
            // `(int) Math.round(v)`.
            let round = |v: f64| (v + 0.5).floor() as i64 as i32;
            let (mut x, mut z) = (round(angle.cos() * d), round(angle.sin() * d));
            if let Some([bx, bz]) = ctx.find_biome((x << 4) + 8, (z << 4) + 8, 112, &BIOMES, &mut r)
            {
                (x, z) = (bx >> 4, bz >> 4);
            }
            angle += PI * 2.0 * f64::from(ring) / f64::from(spread);
            if i == spread {
                ring += 2 + r.next_int(5);
                spread += 1 + r.next_int(2);
            }
            (x, z)
        })
        .collect()
}

/// `EnumDoor`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Door {
    Opening,
    Wood,
    Grates,
    Iron,
}

impl Door {
    /// `getRandomDoor`.
    fn random(r: &mut JavaRandom) -> Self {
        match r.next_int(5) {
            2 => Self::Wood,
            3 => Self::Grates,
            4 => Self::Iron,
            _ => Self::Opening,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Straight {
        left: bool,
        right: bool,
    },
    Prison,
    /// Also every `RightTurn`: vanilla's `RightTurn.func_175867_a` is the inherited `LeftTurn` one.
    LeftTurn,
    RoomCrossing {
        ty: i32,
    },
    StairsStraight,
    /// `Stairs2` (the start) when `source`.
    Stairs {
        source: bool,
    },
    Crossing {
        left_low: bool,
        left_high: bool,
        right_low: bool,
        right_high: bool,
    },
    ChestCorridor {
        chest: bool,
    },
    Library {
        tall: bool,
    },
    PortalRoom {
        spawner: bool,
    },
    Corridor {
        steps: i32,
    },
}

#[derive(Clone, Copy)]
struct Piece {
    b: Base,
    door: Door,
    kind: Kind,
}

/// `PieceWeight`s in vanilla order: weight and instance limit (0 = none).
const WEIGHTS: [(i32, i32); 11] = [
    (40, 0),
    (5, 5),
    (20, 0),
    (20, 0),
    (10, 6),
    (5, 5),
    (5, 5),
    (5, 4),
    (5, 4),
    (10, 2),
    (20, 1),
];
const CROSSING: usize = 7;
const LIBRARY: usize = 9;
const PORTAL: usize = 10;

/// One `StructureStrongholdPieces` run: the static piece weights plus the start's state.
struct Gen {
    pieces: Vec<Piece>,
    /// `Stairs2.field_75026_c`: pieces whose openings are not filled yet.
    pending: Vec<usize>,
    possible: Vec<usize>,
    count: [i32; 11],
    active: Option<usize>,
    last: Option<usize>,
    portal: bool,
    start: (i32, i32),
}

impl Gen {
    fn can(&self, i: usize) -> bool {
        let (_, limit) = WEIGHTS[i];
        limit == 0 || self.count[i] < limit
    }

    fn can_at(&self, i: usize, depth: i32) -> bool {
        self.can(i)
            && match i {
                LIBRARY => depth > 4,
                PORTAL => depth > 5,
                _ => true,
            }
    }

    fn free(&self, bb: &BBox) -> bool {
        bb.min_y > 10 && find_intersecting(&self.pieces, bb, |p| &p.b).is_none()
    }

    /// `func_175954_a`: piece type `t` at (`x`, `y`, `z`) or `None` when it does not fit.
    #[allow(clippy::too_many_arguments, reason = "mirrors vanilla func_175954_a")]
    fn create(
        &self,
        t: usize,
        r: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        f: Facing,
        depth: i32,
    ) -> Option<Piece> {
        let rot = |(o, s): ([i32; 3], [i32; 3])| BBox::rotated([x, y, z], o, s, f);
        let tall = rot(BOXES[t]);
        let bb = if t == LIBRARY && !self.free(&tall) {
            rot(([-4, -1, 0], [14, 6, 15]))
        } else {
            tall
        };
        if !self.free(&bb) {
            return None;
        }
        let door = if t == PORTAL {
            Door::Opening
        } else {
            Door::random(r)
        };
        let kind = new_kind(t, r, &bb);
        Some(Piece {
            b: Base {
                bb,
                facing: Some(f),
                depth,
            },
            door,
            kind,
        })
    }
}

/// The `getComponentToAddBoundingBox` offset and size of each piece type (the tall library).
const BOXES: [([i32; 3], [i32; 3]); 11] = [
    ([-1, -1, 0], [5, 5, 7]),
    ([-1, -1, 0], [9, 5, 11]),
    ([-1, -1, 0], [5, 5, 5]),
    ([-1, -1, 0], [5, 5, 5]),
    ([-4, -1, 0], [11, 7, 11]),
    ([-1, -7, 0], [5, 11, 8]),
    ([-1, -7, 0], [5, 11, 5]),
    ([-4, -3, 0], [10, 9, 11]),
    ([-1, -1, 0], [5, 5, 7]),
    ([-4, -1, 0], [14, 11, 15]),
    ([-4, -1, 0], [11, 8, 16]),
];

/// The piece constructor's own random fields, after the door.
fn new_kind(t: usize, r: &mut JavaRandom, bb: &BBox) -> Kind {
    match t {
        0 => Kind::Straight {
            left: r.next_int(2) == 0,
            right: r.next_int(2) == 0,
        },
        1 => Kind::Prison,
        2 | 3 => Kind::LeftTurn,
        4 => Kind::RoomCrossing { ty: r.next_int(5) },
        5 => Kind::StairsStraight,
        6 => Kind::Stairs { source: false },
        7 => Kind::Crossing {
            left_low: r.next_boolean(),
            left_high: r.next_boolean(),
            right_low: r.next_boolean(),
            right_high: r.next_int(3) > 0,
        },
        8 => Kind::ChestCorridor { chest: false },
        9 => Kind::Library {
            tall: bb.len_y() > 6,
        },
        _ => Kind::PortalRoom { spawner: false },
    }
}

impl Gen {
    /// `func_175955_b`: a weighted piece, else a filler corridor.
    #[allow(clippy::too_many_arguments, reason = "mirrors vanilla func_175955_b")]
    fn pick(
        &mut self,
        r: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        f: Facing,
        depth: i32,
    ) -> Option<Piece> {
        let mut total = 0;
        let mut any = false;
        for &i in &self.possible {
            let (weight, limit) = WEIGHTS[i];
            any |= limit > 0 && self.count[i] < limit;
            total += weight;
        }
        if !any {
            return None;
        }
        if let Some(t) = self.active.take() {
            if let Some(p) = self.create(t, r, x, y, z, f, depth) {
                return Some(p);
            }
        }
        'attempt: for _ in 0..5 {
            let mut n = r.next_int(total);
            for k in 0..self.possible.len() {
                let i = self.possible[k];
                n -= WEIGHTS[i].0;
                if n >= 0 {
                    continue;
                }
                if !self.can_at(i, depth) || self.last == Some(i) {
                    continue 'attempt;
                }
                if let Some(p) = self.create(i, r, x, y, z, f, depth) {
                    self.count[i] += 1;
                    self.last = Some(i);
                    if !self.can(i) {
                        self.possible.remove(k);
                    }
                    return Some(p);
                }
            }
        }
        let bb = self.corridor(x, y, z, f)?;
        (bb.min_y > 1).then(|| {
            let steps = if matches!(f, Facing::North | Facing::South) {
                bb.len_z()
            } else {
                bb.len_x()
            };
            Piece {
                b: Base {
                    bb,
                    facing: Some(f),
                    depth,
                },
                door: Door::Opening,
                kind: Kind::Corridor { steps },
            }
        })
    }

    /// `Corridor.func_175869_a`: the longest corridor up to the piece in front.
    fn corridor(&self, x: i32, y: i32, z: i32, f: Facing) -> Option<BBox> {
        let rot = |len: i32| BBox::rotated([x, y, z], [-1, -1, 0], [5, 5, len], f);
        let bb = rot(4);
        let hit = find_intersecting(&self.pieces, &bb, |p| &p.b)?.b.bb;
        if hit.min_y != bb.min_y {
            return None;
        }
        (1..=3)
            .rev()
            .find(|&len| !hit.intersects(&rot(len - 1)))
            .map(rot)
    }

    /// `func_175953_c`.
    #[allow(clippy::too_many_arguments, reason = "mirrors vanilla func_175953_c")]
    fn generate(&mut self, r: &mut JavaRandom, x: i32, y: i32, z: i32, f: Facing, depth: i32) {
        if depth > 50 || (x - self.start.0).abs() > 112 || (z - self.start.1).abs() > 112 {
            return;
        }
        if let Some(p) = self.pick(r, x, y, z, f, depth + 1) {
            self.pieces.push(p);
            self.pending.push(self.pieces.len() - 1);
        }
    }

    /// `getNextComponentNormal`.
    fn forward(&mut self, b: &Base, r: &mut JavaRandom, lr: i32, h: i32) {
        let bb = b.bb;
        if let Some(f) = b.facing {
            let (x, z) = match f {
                Facing::North => (bb.min_x + lr, bb.min_z - 1),
                Facing::South => (bb.min_x + lr, bb.max_z + 1),
                Facing::West => (bb.min_x - 1, bb.min_z + lr),
                Facing::East => (bb.max_x + 1, bb.min_z + lr),
            };
            self.generate(r, x, bb.min_y + h, z, f, b.depth);
        }
    }

    /// `getNextComponentX`: to the west or north.
    fn left(&mut self, b: &Base, r: &mut JavaRandom, h: i32, lr: i32) {
        let bb = b.bb;
        match b.facing {
            Some(Facing::North | Facing::South) => self.generate(
                r,
                bb.min_x - 1,
                bb.min_y + h,
                bb.min_z + lr,
                Facing::West,
                b.depth,
            ),
            Some(Facing::West | Facing::East) => self.generate(
                r,
                bb.min_x + lr,
                bb.min_y + h,
                bb.min_z - 1,
                Facing::North,
                b.depth,
            ),
            None => {}
        }
    }

    /// `getNextComponentZ`: to the east or south.
    fn right(&mut self, b: &Base, r: &mut JavaRandom, h: i32, lr: i32) {
        let bb = b.bb;
        match b.facing {
            Some(Facing::North | Facing::South) => self.generate(
                r,
                bb.max_x + 1,
                bb.min_y + h,
                bb.min_z + lr,
                Facing::East,
                b.depth,
            ),
            Some(Facing::West | Facing::East) => self.generate(
                r,
                bb.min_x + lr,
                bb.min_y + h,
                bb.max_z + 1,
                Facing::South,
                b.depth,
            ),
            None => {}
        }
    }

    /// `buildComponent` of piece `i`.
    fn open(&mut self, i: usize, r: &mut JavaRandom) {
        let Piece { b, kind, .. } = self.pieces[i];
        let north_east = matches!(b.facing, Some(Facing::North | Facing::East));
        match kind {
            Kind::Straight { left, right } => self.open_straight(&b, r, left, right),
            Kind::Prison | Kind::StairsStraight | Kind::ChestCorridor { .. } => {
                self.forward(&b, r, 1, 1)
            }
            Kind::LeftTurn if north_east => self.left(&b, r, 1, 1),
            Kind::LeftTurn => self.right(&b, r, 1, 1),
            Kind::RoomCrossing { .. } => {
                self.forward(&b, r, 4, 1);
                self.left(&b, r, 1, 4);
                self.right(&b, r, 1, 4);
            }
            Kind::Stairs { source } => {
                if source {
                    self.active = Some(CROSSING);
                }
                self.forward(&b, r, 1, 1);
            }
            Kind::Crossing {
                left_low,
                left_high,
                right_low,
                right_high,
            } => self.open_crossing(&b, r, [left_low, left_high, right_low, right_high]),
            Kind::PortalRoom { .. } => self.portal = true,
            Kind::Library { .. } | Kind::Corridor { .. } => {}
        }
    }

    fn open_straight(&mut self, b: &Base, r: &mut JavaRandom, left: bool, right: bool) {
        self.forward(b, r, 1, 1);
        if left {
            self.left(b, r, 1, 2);
        }
        if right {
            self.right(b, r, 1, 2);
        }
    }

    fn open_crossing(
        &mut self,
        b: &Base,
        r: &mut JavaRandom,
        [left_low, left_high, right_low, right_high]: [bool; 4],
    ) {
        let (low, high) = if matches!(b.facing, Some(Facing::West | Facing::North)) {
            (5, 3)
        } else {
            (3, 5)
        };
        self.forward(b, r, 5, 1);
        if left_low {
            self.left(b, r, low, 1);
        }
        if left_high {
            self.left(b, r, high, 7);
        }
        if right_low {
            self.right(b, r, low, 1);
        }
        if right_high {
            self.right(b, r, high, 7);
        }
    }
}

/// `MapGenStronghold.Start` with `getStructureStart`'s retry until a portal room exists.
pub(super) struct Start {
    bb: BBox,
    pieces: Vec<Piece>,
}

impl Start {
    pub fn new(r: &mut JavaRandom, cx: i32, cz: i32) -> Self {
        loop {
            let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
            let facing = Facing::random(r);
            let start = Piece {
                b: Base {
                    bb: BBox::new(x, 64, z, x + 4, 74, z + 4),
                    facing: Some(facing),
                    depth: 0,
                },
                door: Door::Opening,
                kind: Kind::Stairs { source: true },
            };
            let mut g = Gen {
                pieces: vec![start],
                pending: Vec::new(),
                possible: (0..WEIGHTS.len()).collect(),
                count: [0; 11],
                active: None,
                last: None,
                portal: false,
                start: (x, z),
            };
            g.open(0, r);
            while !g.pending.is_empty() {
                let k = r.next_int(g.pending.len() as i32) as usize;
                let i = g.pending.remove(k);
                g.open(i, r);
            }
            let mut bb = BBox::empty();
            for p in &g.pieces {
                bb.encompass(&p.b.bb);
            }
            below_sea(&mut bb, &mut g.pieces, r, 10, |p, dy| {
                p.b.bb.shift(0, dy, 0)
            });
            if g.portal {
                return Self {
                    bb,
                    pieces: g.pieces,
                };
            }
        }
    }
}

impl super::Start for Start {
    fn bb(&self) -> BBox {
        self.bb
    }

    fn generate(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        _chunk: (i32, i32),
    ) -> bool {
        generate_pieces(&mut self.pieces, |p| p.b.bb, Piece::add, w, r, clip);
        true
    }
}

const BRICK: u16 = 98 << 4;
const SLAB: u16 = 44 << 4;
const BRICK_SLAB: u16 = 44 << 4 | 5;
const BARS: u16 = 101 << 4;
const TORCH: u16 = 50 << 4 | 5;
const PLANKS: u16 = 5 << 4;
const SHELF: u16 = 47 << 4;
const FENCE: u16 = 85 << 4;
const COBBLE: u16 = 4 << 4;
const LAVA: u16 = 10 << 4;

/// `StructureStrongholdPieces.Stones`.
fn stones(r: &mut JavaRandom, shell: bool) -> u16 {
    if !shell {
        return AIR;
    }
    let f = r.next_float();
    if f < 0.2 {
        BRICK | 2
    } else if f < 0.5 {
        BRICK | 1
    } else if f < 0.55 {
        97 << 4 | 2
    } else {
        BRICK
    }
}

const ROOM_LOOT: [Entry; 7] = [
    e(265, 0, 1, 5, 10),
    e(266, 0, 1, 3, 5),
    e(331, 0, 4, 9, 5),
    e(263, 0, 3, 8, 10),
    e(297, 0, 1, 3, 15),
    e(260, 0, 1, 3, 15),
    e(257, 0, 1, 1, 1),
];
const CORRIDOR_LOOT: [Entry; 18] = [
    e(368, 0, 1, 1, 10),
    e(264, 0, 1, 3, 3),
    e(265, 0, 1, 5, 10),
    e(266, 0, 1, 3, 5),
    e(331, 0, 4, 9, 5),
    e(297, 0, 1, 3, 15),
    e(260, 0, 1, 3, 15),
    e(257, 0, 1, 1, 5),
    e(267, 0, 1, 1, 5),
    e(307, 0, 1, 1, 5),
    e(306, 0, 1, 1, 5),
    e(308, 0, 1, 1, 5),
    e(309, 0, 1, 1, 5),
    e(322, 0, 1, 1, 1),
    e(329, 0, 1, 1, 1),
    e(417, 0, 1, 1, 1),
    e(418, 0, 1, 1, 1),
    e(419, 0, 1, 1, 1),
];
const LIBRARY_LOOT: [Entry; 4] = [
    e(340, 0, 1, 3, 20),
    e(339, 0, 2, 7, 20),
    e(395, 0, 1, 1, 1),
    e(345, 0, 1, 1, 1),
];

/// `table` plus an enchanted book drawn now.
fn with_book(table: &[Entry], r: &mut JavaRandom) -> Vec<Entry> {
    let mut t = table.to_vec();
    t.push(loot::enchanted_book(r));
    t
}

impl Piece {
    /// `fillWithRandomizedBlocks` with the `Stones` selector.
    fn stone(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        r: &mut JavaRandom,
        a: [i32; 3],
        b: [i32; 3],
        keep_air: bool,
    ) {
        self.b
            .fill_random(w, clip, a, b, keep_air, r, &mut |r, _, _, _, shell| {
                stones(r, shell)
            });
    }

    fn fill(&self, w: &mut dyn Blocks, clip: &BBox, a: [i32; 3], b: [i32; 3], state: u16) {
        self.b.fill(w, clip, a, b, state, state, false);
    }

    /// `placeDoor`.
    #[allow(clippy::too_many_arguments, reason = "mirrors vanilla placeDoor")]
    fn entrance(&self, w: &mut dyn Blocks, clip: &BBox, door: Door, x: i32, y: i32, z: i32) {
        let b = &self.b;
        let frame = |w: &mut dyn Blocks, s: u16| {
            for (dx, dy) in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)] {
                b.set(w, s, x + dx, y + dy, z, clip);
            }
        };
        match door {
            Door::Opening => self.fill(w, clip, [x, y, z], [x + 2, y + 2, z], AIR),
            Door::Wood => {
                frame(w, BRICK);
                // A door's default state (facing north, closed) has meta 3.
                b.set(w, 64 << 4 | 3, x + 1, y, z, clip);
                b.set(w, 64 << 4 | 8, x + 1, y + 1, z, clip);
            }
            Door::Grates => {
                b.set(w, AIR, x + 1, y, z, clip);
                b.set(w, AIR, x + 1, y + 1, z, clip);
                frame(w, BARS);
            }
            Door::Iron => {
                frame(w, BRICK);
                b.set(w, 71 << 4 | 3, x + 1, y, z, clip);
                b.set(w, 71 << 4 | 8, x + 1, y + 1, z, clip);
                b.set(w, 77 << 4 | b.meta(77, 4) as u16, x + 2, y + 1, z + 1, clip);
                b.set(w, 77 << 4 | b.meta(77, 3) as u16, x + 2, y + 1, z - 1, clip);
            }
        }
    }

    /// `addComponentParts`.
    fn add(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        if !matches!(self.kind, Kind::PortalRoom { .. }) && self.b.touches_liquid(w, clip) {
            return false;
        }
        match self.kind {
            Kind::Straight { left, right } => self.add_straight(w, r, clip, left, right),
            Kind::Prison => self.add_prison(w, r, clip),
            Kind::LeftTurn => self.add_left_turn(w, r, clip),
            Kind::RoomCrossing { ty } => self.add_room_crossing(w, r, clip, ty),
            Kind::StairsStraight => self.add_stairs_straight(w, r, clip),
            Kind::Stairs { .. } => self.add_stairs(w, r, clip),
            Kind::Crossing {
                left_low,
                left_high,
                right_low,
                right_high,
            } => self.add_crossing(w, r, clip, [left_low, left_high, right_low, right_high]),
            Kind::ChestCorridor { chest } => self.add_chest_corridor(w, r, clip, chest),
            Kind::Library { tall } => self.add_library(w, r, clip, tall),
            Kind::PortalRoom { spawner } => self.add_portal_room(w, r, clip, spawner),
            Kind::Corridor { steps } => self.add_corridor(w, clip, steps),
        }
        true
    }

    fn add_straight(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        left: bool,
        right: bool,
    ) {
        let b = self.b;
        let door = self.door;
        self.stone(w, clip, r, [0, 0, 0], [4, 4, 6], true);
        self.entrance(w, clip, door, 1, 1, 0);
        self.entrance(w, clip, Door::Opening, 1, 1, 6);
        for (x, z) in [(1, 1), (3, 1), (1, 5), (3, 5)] {
            b.place_chance(w, clip, r, 0.1, x, 2, z, TORCH);
        }
        if left {
            self.fill(w, clip, [0, 1, 2], [0, 3, 4], AIR);
        }
        if right {
            self.fill(w, clip, [4, 1, 2], [4, 3, 4], AIR);
        }
    }

    fn add_prison(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(w, clip, r, [0, 0, 0], [8, 4, 10], true);
        self.entrance(w, clip, door, 1, 1, 0);
        self.fill(w, clip, [1, 1, 10], [3, 3, 10], AIR);
        for z in [1, 3, 7, 9] {
            self.stone(w, clip, r, [4, 1, z], [4, 3, z], false);
        }
        self.fill(w, clip, [4, 1, 4], [4, 3, 6], BARS);
        self.fill(w, clip, [5, 1, 5], [7, 3, 5], BARS);
        set(w, BARS, 4, 3, 2);
        set(w, BARS, 4, 3, 8);
        let m = b.meta(71, 3) as u16;
        for z in [2, 8] {
            set(w, 71 << 4 | m, 4, 1, z);
            set(w, 71 << 4 | (m + 8), 4, 2, z);
        }
    }

    fn add_left_turn(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let b = self.b;
        let door = self.door;
        self.stone(w, clip, r, [0, 0, 0], [4, 4, 4], true);
        self.entrance(w, clip, door, 1, 1, 0);
        let x = if matches!(b.facing, Some(Facing::North | Facing::East)) {
            0
        } else {
            4
        };
        self.fill(w, clip, [x, 1, 1], [x, 3, 3], AIR);
    }

    fn add_room_crossing(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, ty: i32) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(w, clip, r, [0, 0, 0], [10, 6, 10], true);
        self.entrance(w, clip, door, 4, 1, 0);
        self.fill(w, clip, [4, 1, 10], [6, 3, 10], AIR);
        self.fill(w, clip, [0, 1, 4], [0, 3, 6], AIR);
        self.fill(w, clip, [10, 1, 4], [10, 3, 6], AIR);
        match ty {
            0 => {
                for y in 1..=3 {
                    set(w, BRICK, 5, y, 5);
                }
                for (x, z) in [(4, 5), (6, 5), (5, 4), (5, 6)] {
                    set(w, TORCH, x, 3, z);
                }
                for (x, z) in [
                    (4, 4),
                    (4, 5),
                    (4, 6),
                    (6, 4),
                    (6, 5),
                    (6, 6),
                    (5, 4),
                    (5, 6),
                ] {
                    set(w, SLAB, x, 1, z);
                }
            }
            1 => {
                for i in 0..5 {
                    set(w, BRICK, 3, 1, 3 + i);
                    set(w, BRICK, 7, 1, 3 + i);
                    set(w, BRICK, 3 + i, 1, 3);
                    set(w, BRICK, 3 + i, 1, 7);
                }
                for y in 1..=3 {
                    set(w, BRICK, 5, y, 5);
                }
                set(w, 8 << 4, 5, 4, 5);
            }
            2 => {
                self.room_store(w, r, clip);
            }
            _ => {}
        }
    }

    /// `RoomCrossing` type 2: the storeroom with its chest.
    fn room_store(&self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let b = self.b;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        for n in 1..=9 {
            set(w, COBBLE, 1, 3, n);
            set(w, COBBLE, 9, 3, n);
        }
        for n in 1..=9 {
            set(w, COBBLE, n, 3, 1);
            set(w, COBBLE, n, 3, 9);
        }
        for (x, y, z) in [
            (5, 1, 4),
            (5, 1, 6),
            (5, 3, 4),
            (5, 3, 6),
            (4, 1, 5),
            (6, 1, 5),
            (4, 3, 5),
            (6, 3, 5),
        ] {
            set(w, COBBLE, x, y, z);
        }
        for n in 1..=3 {
            set(w, COBBLE, 4, n, 4);
            set(w, COBBLE, 6, n, 4);
            set(w, COBBLE, 4, n, 6);
            set(w, COBBLE, 6, n, 6);
        }
        set(w, TORCH, 5, 3, 5);
        for n in 2..=8 {
            set(w, PLANKS, 2, 3, n);
            set(w, PLANKS, 3, 3, n);
            if n <= 3 || n >= 7 {
                set(w, PLANKS, 4, 3, n);
                set(w, PLANKS, 5, 3, n);
                set(w, PLANKS, 6, 3, n);
            }
            set(w, PLANKS, 7, 3, n);
            set(w, PLANKS, 8, 3, n);
        }
        let ladder = 65 << 4 | b.meta(65, 4) as u16;
        for y in 1..=3 {
            set(w, ladder, 9, y, 3);
        }
        let t = with_book(&ROOM_LOOT, r);
        let n = 1 + r.next_int(4);
        b.chest(w, clip, r, 3, 4, 8, &t, n);
    }

    fn add_stairs_straight(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(w, clip, r, [0, 0, 0], [4, 10, 7], true);
        self.entrance(w, clip, door, 1, 7, 0);
        self.entrance(w, clip, Door::Opening, 1, 1, 7);
        let stairs = 67 << 4 | b.meta(67, 2) as u16;
        for i in 0..6 {
            for x in 1..=3 {
                set(w, stairs, x, 6 - i, 1 + i);
            }
            if i < 5 {
                for x in 1..=3 {
                    set(w, BRICK, x, 5 - i, 1 + i);
                }
            }
        }
    }

    fn add_stairs(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(w, clip, r, [0, 0, 0], [4, 10, 4], true);
        self.entrance(w, clip, door, 1, 7, 0);
        self.entrance(w, clip, Door::Opening, 1, 1, 4);
        for (s, x, y, z) in [
            (BRICK, 2, 6, 1),
            (BRICK, 1, 5, 1),
            (SLAB, 1, 6, 1),
            (BRICK, 1, 5, 2),
            (BRICK, 1, 4, 3),
            (SLAB, 1, 5, 3),
            (BRICK, 2, 4, 3),
            (BRICK, 3, 3, 3),
            (SLAB, 3, 4, 3),
            (BRICK, 3, 3, 2),
            (BRICK, 3, 2, 1),
            (SLAB, 3, 3, 1),
            (BRICK, 2, 2, 1),
            (BRICK, 1, 1, 1),
            (SLAB, 1, 2, 1),
            (BRICK, 1, 1, 2),
            (SLAB, 1, 1, 3),
        ] {
            set(w, s, x, y, z);
        }
    }

    fn add_crossing(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        [ll, lh, rl, rh]: [bool; 4],
    ) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(w, clip, r, [0, 0, 0], [9, 8, 10], true);
        self.entrance(w, clip, door, 4, 3, 0);
        if ll {
            self.fill(w, clip, [0, 3, 1], [0, 5, 3], AIR);
        }
        if rl {
            self.fill(w, clip, [9, 3, 1], [9, 5, 3], AIR);
        }
        if lh {
            self.fill(w, clip, [0, 5, 7], [0, 7, 9], AIR);
        }
        if rh {
            self.fill(w, clip, [9, 5, 7], [9, 7, 9], AIR);
        }
        self.fill(w, clip, [5, 1, 10], [7, 3, 10], AIR);
        self.stone(w, clip, r, [1, 2, 1], [8, 2, 6], false);
        self.stone(w, clip, r, [4, 1, 5], [4, 4, 9], false);
        self.stone(w, clip, r, [8, 1, 5], [8, 4, 9], false);
        self.stone(w, clip, r, [1, 4, 7], [3, 4, 9], false);
        self.stone(w, clip, r, [1, 3, 5], [3, 3, 6], false);
        self.fill(w, clip, [1, 3, 4], [3, 3, 4], SLAB);
        self.fill(w, clip, [1, 4, 6], [3, 4, 6], SLAB);
        self.stone(w, clip, r, [5, 1, 7], [7, 1, 8], false);
        self.fill(w, clip, [5, 1, 9], [7, 1, 9], SLAB);
        self.fill(w, clip, [5, 2, 7], [7, 2, 7], SLAB);
        self.fill(w, clip, [4, 5, 7], [4, 5, 9], SLAB);
        self.fill(w, clip, [8, 5, 7], [8, 5, 9], SLAB);
        self.fill(w, clip, [5, 5, 7], [7, 5, 9], 43 << 4);
        set(w, TORCH, 6, 5, 6);
    }

    fn add_chest_corridor(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        chest: bool,
    ) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        let done = chest;
        self.stone(w, clip, r, [0, 0, 0], [4, 4, 6], true);
        self.entrance(w, clip, door, 1, 1, 0);
        self.entrance(w, clip, Door::Opening, 1, 1, 6);
        self.fill(w, clip, [3, 1, 2], [3, 1, 4], BRICK);
        for (x, y, z) in [
            (3, 1, 1),
            (3, 1, 5),
            (3, 2, 2),
            (3, 2, 4),
            (2, 1, 2),
            (2, 1, 3),
            (2, 1, 4),
        ] {
            set(w, BRICK_SLAB, x, y, z);
        }
        if !done && clip.contains(b.pos(3, 2, 3)) {
            self.kind = Kind::ChestCorridor { chest: true };
            let t = with_book(&CORRIDOR_LOOT, r);
            let n = 2 + r.next_int(2);
            b.chest(w, clip, r, 3, 2, 3, &t, n);
        }
    }

    fn add_library(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, tall: bool) {
        let b = self.b;
        let door = self.door;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        self.stone(
            w,
            clip,
            r,
            [0, 0, 0],
            [13, if tall { 10 } else { 5 }, 14],
            true,
        );
        self.entrance(w, clip, door, 4, 1, 0);
        b.fill_chance(
            w,
            clip,
            r,
            0.07,
            [2, 1, 1],
            [11, 4, 13],
            30 << 4,
            30 << 4,
            false,
        );
        for z in 1..=13 {
            let s = if (z - 1) % 4 == 0 { PLANKS } else { SHELF };
            self.fill(w, clip, [1, 1, z], [1, 4, z], s);
            self.fill(w, clip, [12, 1, z], [12, 4, z], s);
            if s == PLANKS {
                set(w, TORCH, 2, 3, z);
                set(w, TORCH, 11, 3, z);
            }
            if tall {
                self.fill(w, clip, [1, 6, z], [1, 9, z], s);
                self.fill(w, clip, [12, 6, z], [12, 9, z], s);
            }
        }
        for z in (3..12).step_by(2) {
            self.fill(w, clip, [3, 1, z], [4, 3, z], SHELF);
            self.fill(w, clip, [6, 1, z], [7, 3, z], SHELF);
            self.fill(w, clip, [9, 1, z], [10, 3, z], SHELF);
        }
        if tall {
            self.fill(w, clip, [1, 5, 1], [3, 5, 13], PLANKS);
            self.fill(w, clip, [10, 5, 1], [12, 5, 13], PLANKS);
            self.fill(w, clip, [4, 5, 1], [9, 5, 2], PLANKS);
            self.fill(w, clip, [4, 5, 12], [9, 5, 13], PLANKS);
            set(w, PLANKS, 9, 5, 11);
            set(w, PLANKS, 8, 5, 11);
            set(w, PLANKS, 9, 5, 10);
            self.fill(w, clip, [3, 6, 2], [3, 6, 12], FENCE);
            self.fill(w, clip, [10, 6, 2], [10, 6, 10], FENCE);
            self.fill(w, clip, [4, 6, 2], [9, 6, 2], FENCE);
            self.fill(w, clip, [4, 6, 12], [8, 6, 12], FENCE);
            set(w, FENCE, 9, 6, 11);
            set(w, FENCE, 8, 6, 11);
            set(w, FENCE, 9, 6, 10);
            let ladder = 65 << 4 | b.meta(65, 3) as u16;
            for y in 1..=7 {
                set(w, ladder, 10, y, 13);
            }
            let (x, z) = (7, 7);
            for (s, dx, y, dz) in [
                (FENCE, -1, 9, 0),
                (FENCE, 0, 9, 0),
                (FENCE, -1, 8, 0),
                (FENCE, 0, 8, 0),
                (FENCE, -1, 7, 0),
                (FENCE, 0, 7, 0),
                (FENCE, -2, 7, 0),
                (FENCE, 1, 7, 0),
                (FENCE, -1, 7, -1),
                (FENCE, -1, 7, 1),
                (FENCE, 0, 7, -1),
                (FENCE, 0, 7, 1),
                (TORCH, -2, 8, 0),
                (TORCH, 1, 8, 0),
                (TORCH, -1, 8, -1),
                (TORCH, -1, 8, 1),
                (TORCH, 0, 8, -1),
                (TORCH, 0, 8, 1),
            ] {
                set(w, s, x + dx, y, z + dz);
            }
        }
        let book = |r: &mut JavaRandom| {
            let mut t = with_book(&LIBRARY_LOOT, r);
            if let Some(bk) = t.last_mut() {
                (bk.min, bk.max, bk.weight) = (1, 5, 2);
            }
            t
        };
        let t = book(r);
        let n = 1 + r.next_int(4);
        b.chest(w, clip, r, 3, 3, 5, &t, n);
        if tall {
            set(w, AIR, 12, 9, 1);
            let t = book(r);
            let n = 1 + r.next_int(4);
            b.chest(w, clip, r, 12, 8, 1, &t, n);
        }
    }

    fn add_portal_room(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        spawner: bool,
    ) {
        let b = self.b;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        let placed = spawner;
        self.stone(w, clip, r, [0, 0, 0], [10, 7, 15], false);
        self.entrance(w, clip, Door::Grates, 4, 1, 0);
        self.stone(w, clip, r, [1, 6, 1], [1, 6, 14], false);
        self.stone(w, clip, r, [9, 6, 1], [9, 6, 14], false);
        self.stone(w, clip, r, [2, 6, 1], [8, 6, 2], false);
        self.stone(w, clip, r, [2, 6, 14], [8, 6, 14], false);
        self.stone(w, clip, r, [1, 1, 1], [2, 1, 4], false);
        self.stone(w, clip, r, [8, 1, 1], [9, 1, 4], false);
        self.fill(w, clip, [1, 1, 1], [1, 1, 3], LAVA);
        self.fill(w, clip, [9, 1, 1], [9, 1, 3], LAVA);
        self.stone(w, clip, r, [3, 1, 8], [7, 1, 12], false);
        self.fill(w, clip, [4, 1, 9], [6, 1, 11], LAVA);
        for z in (3..14).step_by(2) {
            self.fill(w, clip, [0, 3, z], [0, 4, z], BARS);
            self.fill(w, clip, [10, 3, z], [10, 4, z], BARS);
        }
        for x in (2..9).step_by(2) {
            self.fill(w, clip, [x, 3, 15], [x, 4, 15], BARS);
        }
        let stairs = 109 << 4 | b.meta(109, 3) as u16;
        self.stone(w, clip, r, [4, 1, 5], [6, 1, 7], false);
        self.stone(w, clip, r, [4, 2, 6], [6, 2, 7], false);
        self.stone(w, clip, r, [4, 3, 7], [6, 3, 7], false);
        for x in 4..=6 {
            set(w, stairs, x, 1, 4);
            set(w, stairs, x, 2, 5);
            set(w, stairs, x, 3, 6);
        }
        let h = |f: Facing| f.horizontal() as u16;
        let [front, back, left, right] = match b.facing {
            Some(Facing::South) => [
                h(Facing::South),
                h(Facing::North),
                h(Facing::East),
                h(Facing::West),
            ],
            Some(Facing::East) => [
                h(Facing::East),
                h(Facing::West),
                h(Facing::South),
                h(Facing::North),
            ],
            Some(Facing::West) => [
                h(Facing::West),
                h(Facing::East),
                h(Facing::South),
                h(Facing::North),
            ],
            _ => [
                h(Facing::North),
                h(Facing::South),
                h(Facing::East),
                h(Facing::West),
            ],
        };
        for (m, x, z) in [
            (front, 4, 8),
            (front, 5, 8),
            (front, 6, 8),
            (back, 4, 12),
            (back, 5, 12),
            (back, 6, 12),
            (left, 3, 9),
            (left, 3, 10),
            (left, 3, 11),
            (right, 7, 9),
            (right, 7, 10),
            (right, 7, 11),
        ] {
            let eye = if r.next_float() > 0.9 { 4 } else { 0 };
            set(w, 120 << 4 | m | eye, x, 3, z);
        }
        let p = b.pos(5, 3, 6);
        if !placed && clip.contains(p) {
            self.kind = Kind::PortalRoom { spawner: true };
            w.set(p, 52 << 4);
            w.set_tile(
                p,
                vec![
                    ("id".into(), Tag::String("MobSpawner".into())),
                    ("x".into(), Tag::Int(p[0])),
                    ("y".into(), Tag::Int(p[1])),
                    ("z".into(), Tag::Int(p[2])),
                    ("EntityId".into(), Tag::String("Silverfish".into())),
                ],
            );
        }
    }

    fn add_corridor(&mut self, w: &mut dyn Blocks, clip: &BBox, steps: i32) {
        let b = self.b;
        let set = |w: &mut dyn Blocks, s: u16, x: i32, y: i32, z: i32| b.set(w, s, x, y, z, clip);
        for i in 0..steps {
            for x in 0..=4 {
                set(w, BRICK, x, 0, i);
            }
            for y in 1..=3 {
                set(w, BRICK, 0, y, i);
                for x in 1..=3 {
                    set(w, AIR, x, y, i);
                }
                set(w, BRICK, 4, y, i);
            }
            for x in 0..=4 {
                set(w, BRICK, x, 4, i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::gen::{
        structure::{tests::FakeWorld, Start as _},
        WorldType,
    };

    /// Vanilla values printed by `/tmp/fc-w1081/stronghold/H.java` (`StrongholdStructure` and
    /// `StrongholdGeneratorConfig` on the harness `FakeWorld`): seed, structureCoords, start box,
    /// populate-rand longs, block hash and tile dump.
    #[allow(clippy::type_complexity, reason = "test table")]
    const VANILLA: [(i64, [(i32, i32); 3], [i32; 6], &[i64], u64, &str); 3] = [
        (
            0,
            [(-9, -41), (67, 32), (-37, 39)],
            [-248, 17, -742, -72, 51, -599],
            &[-2819361787174531341, -6179082494832630157, -8559152980965506440, 672513338712994867, -8317022610001058322, -8302423968334635567, -8536770060545177746, -5895557267175670425, -3315116682594418052, -1449565557167641377, 4010354537802123218, -183276284159905818, -696286955524565268, 7794860926676736637, 4188459351167658338, -6872419382885490363, 951825484669812067, 6118290617195090395, 5433275103551076846, -7443707149822237615, 8153285084343750724, -9030600329978479794, 8052104834915896926, -8360287631269551120, 2022466009857350915, 8052241261623901070, 4398146933440697954, -874360869122564920, 864123107960725798, 1317904506351697604, 2159143487394187191, 3422002155371442881, -8912959387694994856, 401324029199351394, 2915665255048467573, -4398696601412926208, -8208112520815890230, 7822452366736065863, 4716409823521835947, -3000267981019830566, 8715149754970596875, 4755569376028524456, 3539643093359960522, -8568877112878232258, -8514490203809766723, 605824875442819954, 3292864845097342525, -5310200232234950392, -8681355462917317683, 7240663640616405491, -7880730109722066916, -2190197331767794406, 7856525617147235860, 3896945238205163441, -5916578823239648077, -9092527412121236764, 6658122253742895238, 846698230996510377, 5965752654083068301, -35003312380751774, -3447178161224063519, -8654684392149773005, -9160213875408137849, -3418977873337157350, 4909979455338586878, 699428378027663728, -1588954278840285703, 1369741068146657810, 7524910929290294756, 4301265843500194434, -725737572440285587, -3616500572127617736, -959071671906058287, -4908037355473748048, -5638268558784460155, -2542127643449129245, -2072261108845908164, -5562805765326253435, 6149450441973038934, 2514215785694545179, 9084220032961863166, -378318795747226390, 5586913033712070089, -7468567332414998026, -7889721960362423158, -8604226314691274021, 7574876308032580781, 3917635423718826730, -3588561455676338744, -1098075225710319298, 7776838837978874459, 1296835866386993986, -8763035137814891680, 4028746726250741021, 2924393048730725440, -1308401781239010030, 5686437303577292825, -6948696462072582084, 2430610726292293656, 6608107835801917787, 4723261224075401109, 7211746491425683172, 6262500746143599248, 4935378186104463731, 8508159286985943791, 98597392730864095, 4239866133549156577, -254341511634005927, -3654729471406086048, -2524051839980357684, 2501270356134985265, 4413852839901543710, -3844052914269307270, 3323277624835023451, 2517361009610892249, -1964784348935417228, 2632960977148270406, 3069121310842814929, -9066063661886327997, 8536385773113527692, -6346053685388621414, 8924284268049386510, 1695525702720352827, 2524333308817283492, -3091275057863484455, -6854421425724456412, -1006465767467703061, 4558779937845385233, -1279430952509868409, -3901332219894859265, 6102650538253221762, -4140120982546241419, 926027853287930500, -7160799108718332905, 1952906037667517260, -8723757458484140012, -2127591536306803865, 3555193831205360771, -7932898957578186197, 5240951237272331632, -2574919345132241974, -2802655500181080345, 5191146911726164873],
            15185042080053698930,
            "-157,32,-681: 11=340:0*2 17=339:0*5 19=340:0*2;-153,37,-672: 6=339:0*2 7=340:0*1 24=340:0*3;-148,37,-668: 7=265:0*5 24=297:0*1;-132,45,-643: 2=265:0*4 10=263:0*8 13=331:0*6 23=297:0*1;-126,44,-608: 4=339:0*6 12=339:0*5 24=340:0*3 26=395:0*1;-122,33,-683: 8=309:0*1 13=297:0*3 23=308:0*1;-117,49,-612: 4=339:0*2 8=340:0*2;-115,43,-651: 9=331:0*7 22=260:0*1 26=297:0*2;-108,44,-666:;-100,37,-651: 0=297:0*2 17=307:0*1 20=368:0*1;-96,39,-663: 1=263:0*5 6=260:0*3 15=260:0*3;",
        ),
        (
            12345,
            [(-44, 59), (-16, -38), (61, 18)],
            [-784, 18, 884, -657, 48, 999],
            &[1930491022242885746, -534876714998811399, 167178960141183468, -3651458409566119314, -791686500205911163, 100924518713008825, -9007051219481448327, -6320050695496634049, 7302161424671951211, 5212887154086540889, -557596295760710434, 6259439912676763447, 2364704901789814027, -3322383956470980243, 1791945657342691253, 1525178824263631644, -6408818642502110494, -758034409634566495, -3677938779920623965, -6306178669622540554, -8664358275419369796, 5536858878277201109, -6648564885324408852, 2955819287035924208, 1002568893133080944, 6271399412553264700, 3535726982941216952, -2509617007911678389, 7038211033596810847, 4059070911643054631, -7889594311274389553, 1211850828346094197, 4959449047256949457, 8366079482970428038, 5519143738295602944, 2594938812676720275, 624643380937207429, -631026387543530985, -5876773862040789689, -6017449050997463736, 7065806454821411691, 8338542337577702464, -3862061745613154616, 2451508819470320985, 7354902853372289247, -8327639431961597260, -2186096221584088924, -7951451840066365, 3273439222656695865, 3438852795107164796, 1026503572070086025, 5151592724850862615, 3161739027611105176, 2023857405601242528, -8968031115018729630, 1866828133303284017, -8882239347331726257, 1215324309794983303, 6064776636389034448, -359990639330812679, 2603675143089751873, 2213833945329093478, 6905234481173833431, 3275509824812032913, 5305646474003456409, -3166983610435126648, 7383158841950715199, -5221130818534835460, 4070048555332769490, 7902070452068768914, -9044453045862323485, -8626130307821174468, 4683041292881793178, -8919692222507212269, 1384447768934254010, 3743954294316263554, -287327551992224984, -8444218326846039604, -6758009710688986297, -2470932409080875965, -5174464694840589080],
            2783616870469580393,
            "-763,26,953: 8=266:0*1;-746,42,933: 5=368:0*1 12=266:0*3;-740,27,977: 2=339:0*6 17=339:0*7;-734,43,963:;-733,42,953: 5=257:0*1 15=260:0*2;-731,32,973: 1=403:0*1[1:3][49:1][18:4] 3=339:0*7 11=339:0*2 24=339:0*2;-714,31,911: 5=340:0*1 13=339:0*2 18=339:0*5;-686,30,931: 7=297:0*3 8=264:0*3;",
        ),
        (
            -4172144997902289642,
            [(-14, 46), (-24, -35), (56, 3)],
            [-273, 9, 688, -176, 49, 797],
            &[-2055352252615030136, -2153831345976034014, 835714079958639085, 8748082221057841838, 6358085844651495219, -1760832695579539044, -8922061708501031903, 2838764474906239360, -3885609057842248790, 5752973378017947367, -2213987382795112541, 6499851376106420463, 3017664166509335556, 3727264836204207361, 4238930660900589292, 4810733886740850594, 5034794877594392187, 5034868050059712246, -2203419757905076169, -650043197496464458, 2488167574678267688, 8733154070805167067, 7171211791473241975, 7794723126602921907, 7454449480556951038, -1373597508194612484, 1336749008264541887, -6034539768971236676, -9117832183330480674, -2992539502087589702, -1623484349530941679, -5108283832397096746, -5090876119998451511, -655102938778997299, 1072756293115107332, 8725352904420813626, -8251695014356991235, -8222580838523830829, 5545564862027246323, -6886109919858285449, -9181563442224585643, -3592557284954972787, 5368306926276610712, 2531804753472019553, -4463708182102950246, 1150790172675827879, -7458054984644584919, -2529624947196008172, 6862633432393161043, -3955079265869738967, 6063479777825711680, -973249705049213717, 5021672439887654761, -478003160514858243, -2078601165585421086, 7767474790135317336, -1768643775478294872, 6198336236981380212, 6055818141934591189, -7952121235425669440, 9147220601177008323, 6668496270422088366, 7600166468143364028, -4614674838733291610, 8033473824976915315, 863704086379524554, 1451697779992443490, 4590169483100156056, -8310247771347805561, -6831678626649073084, -3952987443177149986, 485817248877173705],
            18032921516924144947,
            "-264,12,740: 0=339:0*5;-260,17,749: 20=340:0*1;-220,18,727: 5=340:0*1 26=340:0*3;-216,29,743: 0=306:0*1 2=418:0*1 15=307:0*1;-214,41,724: 11=368:0*1 14=265:0*3 23=331:0*8;-208,43,748: 15=297:0*2 19=260:0*2;-203,39,728: 11=297:0*3 15=308:0*1 19=306:0*1;-194,30,742:;",
        ),
    ];

    fn ctx(seed: i64) -> Ctx {
        Ctx {
            seed,
            world_type: WorldType::Default,
        }
    }

    #[test]
    fn positions_match_vanilla() {
        for (seed, pos, ..) in VANILLA {
            assert_eq!(positions(&ctx(seed)), pos, "seed {seed}");
        }
    }

    #[test]
    fn stronghold_matches_vanilla() {
        for (seed, pos, bb, longs, hash, dump) in VANILLA {
            let (cx, cz) = pos[0];
            let mut r = JavaRandom::new(seed as u64);
            let (a, b) = (r.next_long(), r.next_long());
            let mut r = JavaRandom::new(
                (i64::from(cx).wrapping_mul(a) ^ i64::from(cz).wrapping_mul(b) ^ seed) as u64,
            );
            r.next_int_unbounded();
            let mut start = super::Start::new(&mut r, cx, cz);
            let sb = start.bb();
            assert_eq!(
                [sb.min_x, sb.min_y, sb.min_z, sb.max_x, sb.max_y, sb.max_z],
                bb,
                "seed {seed}"
            );
            let mut w = FakeWorld::default();
            let mut got = Vec::new();
            for x in (sb.min_x >> 4) - 1..=sb.max_x >> 4 {
                for z in (sb.min_z >> 4) - 1..=sb.max_z >> 4 {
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
                    if start.valid() && sb.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                        start.generate(
                            &mut w,
                            &mut r2,
                            &BBox::xz(x0, z0, x0 + 15, z0 + 15),
                            (x, z),
                        );
                    }
                    got.push(r2.next_long());
                }
            }
            assert_eq!(got, longs, "seed {seed}");
            assert_eq!(w.block_hash(), hash, "seed {seed}");
            assert_eq!(w.tile_dump(), dump, "seed {seed}");
            assert!(w.spawned.is_empty());
        }
    }
}
