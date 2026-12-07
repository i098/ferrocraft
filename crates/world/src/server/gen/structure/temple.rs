//! Temples: vanilla 1.8.9 `MapGenScatteredFeature` and `ComponentScatteredFeaturePieces` (desert
//! pyramid, jungle pyramid and swamp hut).

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::{
    loot::{self, e, Entry},
    piece::{BBox, Base, Facing, AIR},
    Blocks,
};
use crate::server::JavaRandom;

/// `MapGenScatteredFeature.biomelist`: desert, desert hills, jungle, jungle hills, swampland.
const BIOMES: [u8; 5] = [2, 17, 21, 22, 6];

/// `MapGenScatteredFeature.canSpawnStructureAtCoords`: one try per 32x32 chunk cell, at least
/// 8 chunks from the next cell.
pub(super) fn can_spawn(ctx: &super::Ctx, cx: i32, cz: i32) -> bool {
    const DIST: i32 = 32;
    const MIN: i32 = 8;
    let cell = |c: i32| if c < 0 { c - (DIST - 1) } else { c } / DIST;
    let (gx, gz) = (cell(cx), cell(cz));
    let mut r = ctx.structure_random(gx, gz, 14_357_617);
    let x = gx * DIST + r.next_int(DIST - MIN);
    let z = gz * DIST + r.next_int(DIST - MIN);
    cx == x && cz == z && BIOMES.contains(&ctx.biome_at(cx * 16 + 8, cz * 16 + 8))
}

/// `MapGenScatteredFeature.Start`: the biome at the chunk picks the one piece.
pub(super) struct Start {
    bb: BBox,
    pieces: Vec<Piece>,
}

impl Start {
    pub fn new(ctx: &super::Ctx, r: &mut JavaRandom, cx: i32, cz: i32) -> Self {
        let (x, z) = (cx * 16, cz * 16);
        let piece = match ctx.biome_at(x + 8, z + 8) {
            21 | 22 => Some(Piece::new(
                r,
                x,
                z,
                [12, 10, 15],
                Kind::Jungle {
                    main: false,
                    hidden: false,
                    trap1: false,
                    trap2: false,
                },
            )),
            6 => Some(Piece::new(r, x, z, [7, 7, 9], Kind::Swamp { witch: false })),
            2 | 17 => Some(Piece::new(
                r,
                x,
                z,
                [21, 15, 21],
                Kind::Desert { placed: [false; 4] },
            )),
            _ => None,
        };
        let mut bb = BBox::empty();
        if let Some(p) = &piece {
            bb.encompass(&p.b.bb);
        }
        Self {
            bb,
            pieces: piece.into_iter().collect(),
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
        super::generate_pieces(
            &mut self.pieces,
            |p| p.b.bb,
            |p, w, r, clip| p.generate(w, r, clip),
            w,
            r,
            clip,
        );
        true
    }
}

/// The placed-once flags of each temple kind.
enum Kind {
    Desert {
        placed: [bool; 4],
    },
    Jungle {
        main: bool,
        hidden: bool,
        trap1: bool,
        trap2: bool,
    },
    Swamp {
        witch: bool,
    },
}

/// `ComponentScatteredFeaturePieces.Feature` with its kind.
struct Piece {
    b: Base,
    /// `scatteredFeatureSizeX`, `scatteredFeatureSizeZ`.
    width: i32,
    depth: i32,
    /// `field_74936_d`: the fitted ground height, -1 until fitted.
    h_pos: i32,
    kind: Kind,
}

/// `JunglePyramid.junglePyramidsChestContents` and `DesertPyramid.itemsToGenerateInTemple`.
const CHEST: [Entry; 10] = [
    e(264, 0, 1, 3, 3),
    e(265, 0, 1, 5, 10),
    e(266, 0, 2, 7, 15),
    e(388, 0, 1, 3, 2),
    e(352, 0, 4, 6, 20),
    e(367, 0, 3, 7, 16),
    e(329, 0, 1, 1, 3),
    e(417, 0, 1, 1, 1),
    e(418, 0, 1, 1, 1),
    e(419, 0, 1, 1, 1),
];

/// `JunglePyramid.junglePyramidsDispenserContents`: arrows.
const DISPENSER: [Entry; 1] = [e(262, 0, 2, 7, 30)];

/// The chest table with the random enchanted book vanilla adds on each chest.
fn chest_table(r: &mut JavaRandom) -> Vec<Entry> {
    let mut t = CHEST.to_vec();
    t.push(loot::enchanted_book(r));
    t
}

/// `BlockLever.EnumOrientation.forFacings` metadata of a horizontal `EnumFacing` index.
fn lever_meta(index: i32) -> u16 {
    match index {
        5 => 1,
        4 => 2,
        3 => 3,
        _ => 4,
    }
}

/// `World.getTopSolidOrLiquidBlock`: above the top block that blocks movement, leaves aside.
fn top(w: &dyn Blocks, x: i32, z: i32) -> i32 {
    (0..256)
        .rev()
        .find(|&y| {
            let id = w.get([x, y, z]) >> 4;
            crate::shape::blocks_movement(id) && !matches!(id, 18 | 161)
        })
        .map_or(0, |y| y + 1)
}

/// The red mushroom flower pot: its state has meta 0, so the tile the world makes is empty.
fn flower_pot(b: &Base, w: &mut dyn Blocks, clip: &BBox) {
    let p = b.pos(1, 3, 5);
    if clip.contains(p) {
        w.set(p, 140 << 4);
        w.set_tile(
            p,
            vec![
                ("id".into(), Tag::String("FlowerPot".into())),
                ("x".into(), Tag::Int(p[0])),
                ("y".into(), Tag::Int(p[1])),
                ("z".into(), Tag::Int(p[2])),
                ("Item".into(), Tag::String(String::new())),
                ("Data".into(), Tag::Int(0)),
            ],
        );
    }
}

/// The swamp hut witch at block `p`, kept from despawning.
fn witch_nbt([x, y, z]: [i32; 3]) -> Compound {
    vec![
        ("id".into(), Tag::String("Witch".into())),
        (
            "Pos".into(),
            Tag::List(vec![
                Tag::Double(f64::from(x) + 0.5),
                Tag::Double(f64::from(y)),
                Tag::Double(f64::from(z) + 0.5),
            ]),
        ),
        (
            "Rotation".into(),
            Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
        ),
        ("PersistenceRequired".into(), Tag::Byte(1)),
    ]
}

impl Piece {
    /// The `Feature` constructor at (`x`, 64, `z`) with size `[width, height, depth]`.
    fn new(
        r: &mut JavaRandom,
        x: i32,
        z: i32,
        [width, height, depth]: [i32; 3],
        kind: Kind,
    ) -> Self {
        let facing = Facing::random(r);
        let (sx, sz) = match facing {
            Facing::North | Facing::South => (width, depth),
            _ => (depth, width),
        };
        let mut b = Base::new(0);
        b.facing = Some(facing);
        b.bb = BBox::new(x, 64, z, x + sx - 1, 64 + height - 1, z + sz - 1);
        Self {
            b,
            width,
            depth,
            h_pos: -1,
            kind,
        }
    }

    /// `func_74935_a`: moves the piece to the average ground height of its columns in `clip`.
    fn adjust(&mut self, w: &dyn Blocks, clip: &BBox) -> bool {
        if self.h_pos >= 0 {
            return true;
        }
        let (mut sum, mut n) = (0, 0);
        for z in self.b.bb.min_z..=self.b.bb.max_z {
            for x in self.b.bb.min_x..=self.b.bb.max_x {
                if clip.contains([x, 64, z]) {
                    // `WorldProvider.getAverageGroundLevel`: 64 outside superflat.
                    sum += top(w, x, z).max(64);
                    n += 1;
                }
            }
        }
        if n == 0 {
            return false;
        }
        self.h_pos = sum / n;
        self.b.bb.shift(0, self.h_pos - self.b.bb.min_y, 0);
        true
    }

    /// `addComponentParts`.
    fn generate(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        match self.kind {
            Kind::Desert { .. } => self.desert(w, r, clip),
            Kind::Jungle { .. } => self.jungle(w, r, clip),
            Kind::Swamp { .. } => self.swamp(w, clip),
        }
    }

    fn swamp(&mut self, w: &mut dyn Blocks, clip: &BBox) -> bool {
        if !self.adjust(w, clip) {
            return false;
        }
        let (b, Kind::Swamp { witch }) = (&self.b, &mut self.kind) else {
            return true;
        };
        b.fill(w, clip, [1, 1, 1], [5, 1, 7], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [1, 4, 2], [5, 4, 7], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [2, 1, 0], [4, 1, 0], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [2, 2, 2], [3, 3, 2], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [1, 2, 3], [1, 3, 6], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [5, 2, 3], [5, 3, 6], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [2, 2, 7], [4, 3, 7], 5 << 4 | 1, 5 << 4 | 1, false);
        b.fill(w, clip, [1, 0, 2], [1, 3, 2], 17 << 4, 17 << 4, false);
        b.fill(w, clip, [5, 0, 2], [5, 3, 2], 17 << 4, 17 << 4, false);
        b.fill(w, clip, [1, 0, 7], [1, 3, 7], 17 << 4, 17 << 4, false);
        b.fill(w, clip, [5, 0, 7], [5, 3, 7], 17 << 4, 17 << 4, false);
        b.set(w, 85 << 4, 2, 3, 2, clip);
        b.set(w, 85 << 4, 3, 3, 7, clip);
        b.set(w, AIR, 1, 3, 4, clip);
        b.set(w, AIR, 5, 3, 4, clip);
        b.set(w, AIR, 5, 3, 5, clip);
        flower_pot(b, w, clip);
        b.set(w, 58 << 4, 3, 2, 6, clip);
        b.set(w, 118 << 4, 4, 2, 6, clip);
        b.set(w, 85 << 4, 1, 2, 1, clip);
        b.set(w, 85 << 4, 5, 2, 1, clip);
        let n4 = b.meta(53, 3);
        let n5 = b.meta(53, 1);
        let n6 = b.meta(53, 0);
        let n7 = b.meta(53, 2);
        b.fill(
            w,
            clip,
            [0, 4, 1],
            [6, 4, 1],
            134 << 4 | n4 as u16,
            134 << 4 | n4 as u16,
            false,
        );
        b.fill(
            w,
            clip,
            [0, 4, 2],
            [0, 4, 7],
            134 << 4 | n6 as u16,
            134 << 4 | n6 as u16,
            false,
        );
        b.fill(
            w,
            clip,
            [6, 4, 2],
            [6, 4, 7],
            134 << 4 | n5 as u16,
            134 << 4 | n5 as u16,
            false,
        );
        b.fill(
            w,
            clip,
            [0, 4, 8],
            [6, 4, 8],
            134 << 4 | n7 as u16,
            134 << 4 | n7 as u16,
            false,
        );
        for n3 in (2..=7).step_by(5) {
            for n2 in (1..=5).step_by(4) {
                b.fill_down(w, 17 << 4, n2, -1, n3, clip);
            }
        }
        let p = b.pos(2, 2, 5);
        if !*witch && clip.contains(p) {
            *witch = true;
            w.spawn(witch_nbt(p));
        }
        true
    }

    fn jungle(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        if !self.adjust(w, clip) {
            return false;
        }
        let (width, depth) = (self.width, self.depth);
        let (
            b,
            Kind::Jungle {
                main,
                hidden,
                trap1,
                trap2,
            },
        ) = (&self.b, &mut self.kind)
        else {
            return true;
        };
        // `JunglePyramid.Stones`.
        let mut stones = |r: &mut JavaRandom, _: i32, _: i32, _: i32, _: bool| {
            if r.next_float() < 0.4 {
                4 << 4
            } else {
                48 << 4
            }
        };
        let n2 = b.meta(67, 3);
        let n3 = b.meta(67, 2);
        let n4 = b.meta(67, 0);
        let n5 = b.meta(67, 1);
        b.fill_random(
            w,
            clip,
            [0, -4, 0],
            [width - 1, 0, depth - 1],
            false,
            r,
            &mut stones,
        );
        b.fill_random(w, clip, [2, 1, 2], [9, 2, 2], false, r, &mut stones);
        b.fill_random(w, clip, [2, 1, 12], [9, 2, 12], false, r, &mut stones);
        b.fill_random(w, clip, [2, 1, 3], [2, 2, 11], false, r, &mut stones);
        b.fill_random(w, clip, [9, 1, 3], [9, 2, 11], false, r, &mut stones);
        b.fill_random(w, clip, [1, 3, 1], [10, 6, 1], false, r, &mut stones);
        b.fill_random(w, clip, [1, 3, 13], [10, 6, 13], false, r, &mut stones);
        b.fill_random(w, clip, [1, 3, 2], [1, 6, 12], false, r, &mut stones);
        b.fill_random(w, clip, [10, 3, 2], [10, 6, 12], false, r, &mut stones);
        b.fill_random(w, clip, [2, 3, 2], [9, 3, 12], false, r, &mut stones);
        b.fill_random(w, clip, [2, 6, 2], [9, 6, 12], false, r, &mut stones);
        b.fill_random(w, clip, [3, 7, 3], [8, 7, 11], false, r, &mut stones);
        b.fill_random(w, clip, [4, 8, 4], [7, 8, 10], false, r, &mut stones);
        b.air(w, clip, [3, 1, 3], [8, 2, 11]);
        b.air(w, clip, [4, 3, 6], [7, 3, 9]);
        b.air(w, clip, [2, 4, 2], [9, 5, 12]);
        b.air(w, clip, [4, 6, 5], [7, 6, 9]);
        b.air(w, clip, [5, 7, 6], [6, 7, 8]);
        b.air(w, clip, [5, 1, 2], [6, 2, 2]);
        b.air(w, clip, [5, 2, 12], [6, 2, 12]);
        b.air(w, clip, [5, 5, 1], [6, 5, 1]);
        b.air(w, clip, [5, 5, 13], [6, 5, 13]);
        b.set(w, AIR, 1, 5, 5, clip);
        b.set(w, AIR, 10, 5, 5, clip);
        b.set(w, AIR, 1, 5, 9, clip);
        b.set(w, AIR, 10, 5, 9, clip);
        for n in (0..=14).step_by(14) {
            b.fill_random(w, clip, [2, 4, n], [2, 5, n], false, r, &mut stones);
            b.fill_random(w, clip, [4, 4, n], [4, 5, n], false, r, &mut stones);
            b.fill_random(w, clip, [7, 4, n], [7, 5, n], false, r, &mut stones);
            b.fill_random(w, clip, [9, 4, n], [9, 5, n], false, r, &mut stones);
        }
        b.fill_random(w, clip, [5, 6, 0], [6, 6, 0], false, r, &mut stones);
        for n in (0..=11).step_by(11) {
            for i in (2..=12).step_by(2) {
                b.fill_random(w, clip, [n, 4, i], [n, 5, i], false, r, &mut stones);
            }
            b.fill_random(w, clip, [n, 6, 5], [n, 6, 5], false, r, &mut stones);
            b.fill_random(w, clip, [n, 6, 9], [n, 6, 9], false, r, &mut stones);
        }
        b.fill_random(w, clip, [2, 7, 2], [2, 9, 2], false, r, &mut stones);
        b.fill_random(w, clip, [9, 7, 2], [9, 9, 2], false, r, &mut stones);
        b.fill_random(w, clip, [2, 7, 12], [2, 9, 12], false, r, &mut stones);
        b.fill_random(w, clip, [9, 7, 12], [9, 9, 12], false, r, &mut stones);
        b.fill_random(w, clip, [4, 9, 4], [4, 9, 4], false, r, &mut stones);
        b.fill_random(w, clip, [7, 9, 4], [7, 9, 4], false, r, &mut stones);
        b.fill_random(w, clip, [4, 9, 10], [4, 9, 10], false, r, &mut stones);
        b.fill_random(w, clip, [7, 9, 10], [7, 9, 10], false, r, &mut stones);
        b.fill_random(w, clip, [5, 9, 7], [6, 9, 7], false, r, &mut stones);
        b.set(w, 67 << 4 | n2 as u16, 5, 9, 6, clip);
        b.set(w, 67 << 4 | n2 as u16, 6, 9, 6, clip);
        b.set(w, 67 << 4 | n3 as u16, 5, 9, 8, clip);
        b.set(w, 67 << 4 | n3 as u16, 6, 9, 8, clip);
        b.set(w, 67 << 4 | n2 as u16, 4, 0, 0, clip);
        b.set(w, 67 << 4 | n2 as u16, 5, 0, 0, clip);
        b.set(w, 67 << 4 | n2 as u16, 6, 0, 0, clip);
        b.set(w, 67 << 4 | n2 as u16, 7, 0, 0, clip);
        b.set(w, 67 << 4 | n2 as u16, 4, 1, 8, clip);
        b.set(w, 67 << 4 | n2 as u16, 4, 2, 9, clip);
        b.set(w, 67 << 4 | n2 as u16, 4, 3, 10, clip);
        b.set(w, 67 << 4 | n2 as u16, 7, 1, 8, clip);
        b.set(w, 67 << 4 | n2 as u16, 7, 2, 9, clip);
        b.set(w, 67 << 4 | n2 as u16, 7, 3, 10, clip);
        b.fill_random(w, clip, [4, 1, 9], [4, 1, 9], false, r, &mut stones);
        b.fill_random(w, clip, [7, 1, 9], [7, 1, 9], false, r, &mut stones);
        b.fill_random(w, clip, [4, 1, 10], [7, 2, 10], false, r, &mut stones);
        b.fill_random(w, clip, [5, 4, 5], [6, 4, 5], false, r, &mut stones);
        b.set(w, 67 << 4 | n4 as u16, 4, 4, 5, clip);
        b.set(w, 67 << 4 | n5 as u16, 7, 4, 5, clip);
        for n in 0..4 {
            b.set(w, 67 << 4 | n3 as u16, 5, 0 - n, 6 + n, clip);
            b.set(w, 67 << 4 | n3 as u16, 6, 0 - n, 6 + n, clip);
            b.air(w, clip, [5, 0 - n, 7 + n], [6, 0 - n, 9 + n]);
        }
        b.air(w, clip, [1, -3, 12], [10, -1, 13]);
        b.air(w, clip, [1, -3, 1], [3, -1, 13]);
        b.air(w, clip, [1, -3, 1], [9, -1, 5]);
        for n in (1..=13).step_by(2) {
            b.fill_random(w, clip, [1, -3, n], [1, -2, n], false, r, &mut stones);
        }
        for n in (2..=12).step_by(2) {
            b.fill_random(w, clip, [1, -1, n], [3, -1, n], false, r, &mut stones);
        }
        b.fill_random(w, clip, [2, -2, 1], [5, -2, 1], false, r, &mut stones);
        b.fill_random(w, clip, [7, -2, 1], [9, -2, 1], false, r, &mut stones);
        b.fill_random(w, clip, [6, -3, 1], [6, -3, 1], false, r, &mut stones);
        b.fill_random(w, clip, [6, -1, 1], [6, -1, 1], false, r, &mut stones);
        b.set(w, 131 << 4 | b.meta(131, 3) as u16 | 4, 1, -3, 8, clip);
        b.set(w, 131 << 4 | b.meta(131, 1) as u16 | 4, 4, -3, 8, clip);
        b.set(w, 132 << 4 | 4, 2, -3, 8, clip);
        b.set(w, 132 << 4 | 4, 3, -3, 8, clip);
        b.set(w, 55 << 4, 5, -3, 7, clip);
        b.set(w, 55 << 4, 5, -3, 6, clip);
        b.set(w, 55 << 4, 5, -3, 5, clip);
        b.set(w, 55 << 4, 5, -3, 4, clip);
        b.set(w, 55 << 4, 5, -3, 3, clip);
        b.set(w, 55 << 4, 5, -3, 2, clip);
        b.set(w, 55 << 4, 5, -3, 1, clip);
        b.set(w, 55 << 4, 4, -3, 1, clip);
        b.set(w, 48 << 4, 3, -3, 1, clip);
        if !*trap1 {
            *trap1 = b.dispenser(w, clip, r, [3, -2, 1], 2, &DISPENSER, 2);
        }
        b.set(w, 106 << 4 | 15, 3, -2, 2, clip);
        b.set(w, 131 << 4 | b.meta(131, 2) as u16 | 4, 7, -3, 1, clip);
        b.set(w, 131 << 4 | b.meta(131, 0) as u16 | 4, 7, -3, 5, clip);
        b.set(w, 132 << 4 | 4, 7, -3, 2, clip);
        b.set(w, 132 << 4 | 4, 7, -3, 3, clip);
        b.set(w, 132 << 4 | 4, 7, -3, 4, clip);
        b.set(w, 55 << 4, 8, -3, 6, clip);
        b.set(w, 55 << 4, 9, -3, 6, clip);
        b.set(w, 55 << 4, 9, -3, 5, clip);
        b.set(w, 48 << 4, 9, -3, 4, clip);
        b.set(w, 55 << 4, 9, -2, 4, clip);
        if !*trap2 {
            *trap2 = b.dispenser(w, clip, r, [9, -2, 3], 4, &DISPENSER, 2);
        }
        b.set(w, 106 << 4 | 15, 8, -1, 3, clip);
        b.set(w, 106 << 4 | 15, 8, -2, 3, clip);
        if !*main {
            let t = chest_table(r);
            let count = 2 + r.next_int(5);
            *main = b.chest(w, clip, r, 8, -3, 3, &t, count);
        }
        b.set(w, 48 << 4, 9, -3, 2, clip);
        b.set(w, 48 << 4, 8, -3, 1, clip);
        b.set(w, 48 << 4, 4, -3, 5, clip);
        b.set(w, 48 << 4, 5, -2, 5, clip);
        b.set(w, 48 << 4, 5, -1, 5, clip);
        b.set(w, 48 << 4, 6, -3, 5, clip);
        b.set(w, 48 << 4, 7, -2, 5, clip);
        b.set(w, 48 << 4, 7, -1, 5, clip);
        b.set(w, 48 << 4, 8, -3, 5, clip);
        b.fill_random(w, clip, [9, -1, 1], [9, -1, 5], false, r, &mut stones);
        b.air(w, clip, [8, -3, 8], [10, -1, 10]);
        b.set(w, 98 << 4 | 3, 8, -2, 11, clip);
        b.set(w, 98 << 4 | 3, 9, -2, 11, clip);
        b.set(w, 98 << 4 | 3, 10, -2, 11, clip);
        b.set(w, 69 << 4 | lever_meta(b.meta(69, 2)), 8, -2, 12, clip);
        b.set(w, 69 << 4 | lever_meta(b.meta(69, 2)), 9, -2, 12, clip);
        b.set(w, 69 << 4 | lever_meta(b.meta(69, 2)), 10, -2, 12, clip);
        b.fill_random(w, clip, [8, -3, 8], [8, -3, 10], false, r, &mut stones);
        b.fill_random(w, clip, [10, -3, 8], [10, -3, 10], false, r, &mut stones);
        b.set(w, 48 << 4, 10, -2, 9, clip);
        b.set(w, 55 << 4, 8, -2, 9, clip);
        b.set(w, 55 << 4, 8, -2, 10, clip);
        b.set(w, 55 << 4, 10, -1, 9, clip);
        b.set(w, 29 << 4 | 1, 9, -2, 8, clip);
        b.set(w, 29 << 4 | b.meta(29, 4) as u16, 10, -2, 8, clip);
        b.set(w, 29 << 4 | b.meta(29, 4) as u16, 10, -1, 8, clip);
        b.set(w, 93 << 4 | b.meta(93, 2) as u16, 10, -2, 10, clip);
        if !*hidden {
            let t = chest_table(r);
            let count = 2 + r.next_int(5);
            *hidden = b.chest(w, clip, r, 9, -3, 10, &t, count);
        }
        true
    }

    fn desert(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        let (width, depth) = (self.width, self.depth);
        let (b, Kind::Desert { placed }) = (&self.b, &mut self.kind) else {
            return true;
        };
        b.fill(
            w,
            clip,
            [0, -4, 0],
            [width - 1, 0, depth - 1],
            24 << 4,
            24 << 4,
            false,
        );
        for n4 in 1..=9 {
            b.fill(
                w,
                clip,
                [n4, n4, n4],
                [width - 1 - n4, n4, depth - 1 - n4],
                24 << 4,
                24 << 4,
                false,
            );
            b.fill(
                w,
                clip,
                [n4 + 1, n4, n4 + 1],
                [width - 2 - n4, n4, depth - 2 - n4],
                AIR,
                AIR,
                false,
            );
        }
        for n4 in 0..width {
            for n3 in 0..depth {
                b.fill_down(w, 24 << 4, n4, -5, n3, clip);
            }
        }
        let n4 = b.meta(128, 3);
        let n3 = b.meta(128, 2);
        let n2 = b.meta(128, 0);
        let n5 = b.meta(128, 1);
        let n6 = 1; // orange
        let n7 = 11; // blue
        b.fill(w, clip, [0, 0, 0], [4, 9, 4], 24 << 4, AIR, false);
        b.fill(w, clip, [1, 10, 1], [3, 10, 3], 24 << 4, 24 << 4, false);
        b.set(w, 128 << 4 | n4 as u16, 2, 10, 0, clip);
        b.set(w, 128 << 4 | n3 as u16, 2, 10, 4, clip);
        b.set(w, 128 << 4 | n2 as u16, 0, 10, 2, clip);
        b.set(w, 128 << 4 | n5 as u16, 4, 10, 2, clip);
        b.fill(
            w,
            clip,
            [width - 5, 0, 0],
            [width - 1, 9, 4],
            24 << 4,
            AIR,
            false,
        );
        b.fill(
            w,
            clip,
            [width - 4, 10, 1],
            [width - 2, 10, 3],
            24 << 4,
            24 << 4,
            false,
        );
        b.set(w, 128 << 4 | n4 as u16, width - 3, 10, 0, clip);
        b.set(w, 128 << 4 | n3 as u16, width - 3, 10, 4, clip);
        b.set(w, 128 << 4 | n2 as u16, width - 5, 10, 2, clip);
        b.set(w, 128 << 4 | n5 as u16, width - 1, 10, 2, clip);
        b.fill(w, clip, [8, 0, 0], [12, 4, 4], 24 << 4, AIR, false);
        b.fill(w, clip, [9, 1, 0], [11, 3, 4], AIR, AIR, false);
        b.set(w, 24 << 4 | 2, 9, 1, 1, clip);
        b.set(w, 24 << 4 | 2, 9, 2, 1, clip);
        b.set(w, 24 << 4 | 2, 9, 3, 1, clip);
        b.set(w, 24 << 4 | 2, 10, 3, 1, clip);
        b.set(w, 24 << 4 | 2, 11, 3, 1, clip);
        b.set(w, 24 << 4 | 2, 11, 2, 1, clip);
        b.set(w, 24 << 4 | 2, 11, 1, 1, clip);
        b.fill(w, clip, [4, 1, 1], [8, 3, 3], 24 << 4, AIR, false);
        b.fill(w, clip, [4, 1, 2], [8, 2, 2], AIR, AIR, false);
        b.fill(w, clip, [12, 1, 1], [16, 3, 3], 24 << 4, AIR, false);
        b.fill(w, clip, [12, 1, 2], [16, 2, 2], AIR, AIR, false);
        b.fill(
            w,
            clip,
            [5, 4, 5],
            [width - 6, 4, depth - 6],
            24 << 4,
            24 << 4,
            false,
        );
        b.fill(w, clip, [9, 4, 9], [11, 4, 11], AIR, AIR, false);
        b.fill(
            w,
            clip,
            [8, 1, 8],
            [8, 3, 8],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(
            w,
            clip,
            [12, 1, 8],
            [12, 3, 8],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(
            w,
            clip,
            [8, 1, 12],
            [8, 3, 12],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(
            w,
            clip,
            [12, 1, 12],
            [12, 3, 12],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(w, clip, [1, 1, 5], [4, 4, 11], 24 << 4, 24 << 4, false);
        b.fill(
            w,
            clip,
            [width - 5, 1, 5],
            [width - 2, 4, 11],
            24 << 4,
            24 << 4,
            false,
        );
        b.fill(w, clip, [6, 7, 9], [6, 7, 11], 24 << 4, 24 << 4, false);
        b.fill(
            w,
            clip,
            [width - 7, 7, 9],
            [width - 7, 7, 11],
            24 << 4,
            24 << 4,
            false,
        );
        b.fill(
            w,
            clip,
            [5, 5, 9],
            [5, 7, 11],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(
            w,
            clip,
            [width - 6, 5, 9],
            [width - 6, 7, 11],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.set(w, AIR, 5, 5, 10, clip);
        b.set(w, AIR, 5, 6, 10, clip);
        b.set(w, AIR, 6, 6, 10, clip);
        b.set(w, AIR, width - 6, 5, 10, clip);
        b.set(w, AIR, width - 6, 6, 10, clip);
        b.set(w, AIR, width - 7, 6, 10, clip);
        b.fill(w, clip, [2, 4, 4], [2, 6, 4], AIR, AIR, false);
        b.fill(
            w,
            clip,
            [width - 3, 4, 4],
            [width - 3, 6, 4],
            AIR,
            AIR,
            false,
        );
        b.set(w, 128 << 4 | n4 as u16, 2, 4, 5, clip);
        b.set(w, 128 << 4 | n4 as u16, 2, 3, 4, clip);
        b.set(w, 128 << 4 | n4 as u16, width - 3, 4, 5, clip);
        b.set(w, 128 << 4 | n4 as u16, width - 3, 3, 4, clip);
        b.fill(w, clip, [1, 1, 3], [2, 2, 3], 24 << 4, 24 << 4, false);
        b.fill(
            w,
            clip,
            [width - 3, 1, 3],
            [width - 2, 2, 3],
            24 << 4,
            24 << 4,
            false,
        );
        // `BlockStairs` default state: facing north, meta 3.
        b.set(w, 128 << 4 | 3, 1, 1, 2, clip);
        b.set(w, 128 << 4 | 3, width - 2, 1, 2, clip);
        b.set(w, 44 << 4 | 1, 1, 2, 2, clip);
        b.set(w, 44 << 4 | 1, width - 2, 2, 2, clip);
        b.set(w, 128 << 4 | n5 as u16, 2, 1, 2, clip);
        b.set(w, 128 << 4 | n2 as u16, width - 3, 1, 2, clip);
        b.fill(w, clip, [4, 3, 5], [4, 3, 18], 24 << 4, 24 << 4, false);
        b.fill(
            w,
            clip,
            [width - 5, 3, 5],
            [width - 5, 3, 17],
            24 << 4,
            24 << 4,
            false,
        );
        b.fill(w, clip, [3, 1, 5], [4, 2, 16], AIR, AIR, false);
        b.fill(
            w,
            clip,
            [width - 6, 1, 5],
            [width - 5, 2, 16],
            AIR,
            AIR,
            false,
        );
        for n in (5..=17).step_by(2) {
            b.set(w, 24 << 4 | 2, 4, 1, n, clip);
            b.set(w, 24 << 4 | 1, 4, 2, n, clip);
            b.set(w, 24 << 4 | 2, width - 5, 1, n, clip);
            b.set(w, 24 << 4 | 1, width - 5, 2, n, clip);
        }
        b.set(w, 159 << 4 | n6 as u16, 10, 0, 7, clip);
        b.set(w, 159 << 4 | n6 as u16, 10, 0, 8, clip);
        b.set(w, 159 << 4 | n6 as u16, 9, 0, 9, clip);
        b.set(w, 159 << 4 | n6 as u16, 11, 0, 9, clip);
        b.set(w, 159 << 4 | n6 as u16, 8, 0, 10, clip);
        b.set(w, 159 << 4 | n6 as u16, 12, 0, 10, clip);
        b.set(w, 159 << 4 | n6 as u16, 7, 0, 10, clip);
        b.set(w, 159 << 4 | n6 as u16, 13, 0, 10, clip);
        b.set(w, 159 << 4 | n6 as u16, 9, 0, 11, clip);
        b.set(w, 159 << 4 | n6 as u16, 11, 0, 11, clip);
        b.set(w, 159 << 4 | n6 as u16, 10, 0, 12, clip);
        b.set(w, 159 << 4 | n6 as u16, 10, 0, 13, clip);
        b.set(w, 159 << 4 | n7 as u16, 10, 0, 10, clip);
        for n in (0..=width - 1).step_by((width - 1) as usize) {
            b.set(w, 24 << 4 | 2, n, 2, 1, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 2, 2, clip);
            b.set(w, 24 << 4 | 2, n, 2, 3, clip);
            b.set(w, 24 << 4 | 2, n, 3, 1, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 3, 2, clip);
            b.set(w, 24 << 4 | 2, n, 3, 3, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 4, 1, clip);
            b.set(w, 24 << 4 | 1, n, 4, 2, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 4, 3, clip);
            b.set(w, 24 << 4 | 2, n, 5, 1, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 5, 2, clip);
            b.set(w, 24 << 4 | 2, n, 5, 3, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 6, 1, clip);
            b.set(w, 24 << 4 | 1, n, 6, 2, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 6, 3, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 7, 1, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 7, 2, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 7, 3, clip);
            b.set(w, 24 << 4 | 2, n, 8, 1, clip);
            b.set(w, 24 << 4 | 2, n, 8, 2, clip);
            b.set(w, 24 << 4 | 2, n, 8, 3, clip);
        }
        for n in (2..=width - 3).step_by((width - 3 - 2) as usize) {
            b.set(w, 24 << 4 | 2, n - 1, 2, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 2, 0, clip);
            b.set(w, 24 << 4 | 2, n + 1, 2, 0, clip);
            b.set(w, 24 << 4 | 2, n - 1, 3, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 3, 0, clip);
            b.set(w, 24 << 4 | 2, n + 1, 3, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n - 1, 4, 0, clip);
            b.set(w, 24 << 4 | 1, n, 4, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n + 1, 4, 0, clip);
            b.set(w, 24 << 4 | 2, n - 1, 5, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 5, 0, clip);
            b.set(w, 24 << 4 | 2, n + 1, 5, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n - 1, 6, 0, clip);
            b.set(w, 24 << 4 | 1, n, 6, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n + 1, 6, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n - 1, 7, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n, 7, 0, clip);
            b.set(w, 159 << 4 | n6 as u16, n + 1, 7, 0, clip);
            b.set(w, 24 << 4 | 2, n - 1, 8, 0, clip);
            b.set(w, 24 << 4 | 2, n, 8, 0, clip);
            b.set(w, 24 << 4 | 2, n + 1, 8, 0, clip);
        }
        b.fill(
            w,
            clip,
            [8, 4, 0],
            [12, 6, 0],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.set(w, AIR, 8, 6, 0, clip);
        b.set(w, AIR, 12, 6, 0, clip);
        b.set(w, 159 << 4 | n6 as u16, 9, 5, 0, clip);
        b.set(w, 24 << 4 | 1, 10, 5, 0, clip);
        b.set(w, 159 << 4 | n6 as u16, 11, 5, 0, clip);
        b.fill(
            w,
            clip,
            [8, -14, 8],
            [12, -11, 12],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(
            w,
            clip,
            [8, -10, 8],
            [12, -10, 12],
            24 << 4 | 1,
            24 << 4 | 1,
            false,
        );
        b.fill(
            w,
            clip,
            [8, -9, 8],
            [12, -9, 12],
            24 << 4 | 2,
            24 << 4 | 2,
            false,
        );
        b.fill(w, clip, [8, -8, 8], [12, -1, 12], 24 << 4, 24 << 4, false);
        b.fill(w, clip, [9, -11, 9], [11, -1, 11], AIR, AIR, false);
        b.set(w, 70 << 4, 10, -11, 10, clip);
        b.fill(w, clip, [9, -13, 9], [11, -13, 11], 46 << 4, AIR, false);
        b.set(w, AIR, 8, -11, 10, clip);
        b.set(w, AIR, 8, -10, 10, clip);
        b.set(w, 24 << 4 | 1, 7, -10, 10, clip);
        b.set(w, 24 << 4 | 2, 7, -11, 10, clip);
        b.set(w, AIR, 12, -11, 10, clip);
        b.set(w, AIR, 12, -10, 10, clip);
        b.set(w, 24 << 4 | 1, 13, -10, 10, clip);
        b.set(w, 24 << 4 | 2, 13, -11, 10, clip);
        b.set(w, AIR, 10, -11, 8, clip);
        b.set(w, AIR, 10, -10, 8, clip);
        b.set(w, 24 << 4 | 1, 10, -10, 7, clip);
        b.set(w, 24 << 4 | 2, 10, -11, 7, clip);
        b.set(w, AIR, 10, -11, 12, clip);
        b.set(w, AIR, 10, -10, 12, clip);
        b.set(w, 24 << 4 | 1, 10, -10, 13, clip);
        b.set(w, 24 << 4 | 2, 10, -11, 13, clip);
        for f in [Facing::North, Facing::East, Facing::South, Facing::West] {
            let i = f.horizontal() as usize;
            if placed[i] {
                continue;
            }
            let (ox, oz) = f.offset();
            let t = chest_table(r);
            let count = 2 + r.next_int(5);
            placed[i] = b.chest(w, clip, r, 10 + ox * 2, -11, 10 + oz * 2, &t, count);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::gen::{structure::tests::FakeWorld, WorldType};

    // Values printed by the vanilla 1.8.9 harness /tmp/fc-w1081/temple/H.java (real `TempleStructure`).
    const SPAWNS: &[(i64, &[(i32, i32)])] = &[
        (
            0,
            &[
                (-155, -73),
                (-149, -107),
                (-144, -60),
                (-106, -76),
                (-77, 135),
                (-30, -160),
                (3, 47),
                (12, 148),
                (13, 111),
                (38, 105),
                (151, 32),
            ],
        ),
        (
            12345,
            &[
                (-159, 107),
                (-138, -45),
                (-89, 70),
                (-74, -75),
                (-26, 49),
                (49, -18),
                (72, -155),
                (86, -14),
                (87, -75),
                (96, -145),
                (98, 18),
                (99, 37),
                (140, -111),
                (141, -18),
                (146, 70),
            ],
        ),
        (
            -4172144997902289642,
            &[
                (-149, 86),
                (-143, 54),
                (-83, -115),
                (3, -141),
                (101, 138),
                (102, -128),
                (114, -93),
            ],
        ),
    ];

    /// (seed, chunk x, chunk z, populate longs, block hash, tile dump, witch positions).
    type Run = (
        i64,
        i32,
        i32,
        &'static [i64],
        u64,
        &'static str,
        &'static [[f64; 3]],
    );
    const RUNS: &[(&str, Run)] = &[
        ("DesertPyramid", (0, -155, -73, &[-233889983555748971, 2735601610431632282, -4250438426368035231, -8758533815396157165, -363827216306530732, 1186287305814353991, -4573508190334732771, -7051467609858531535, -8239855851503393581], 5449608496943427242, "-2472,53,-1158: 6=418:0*1 13=367:0*5 21=265:0*2;-2470,53,-1160: 1=352:0*5 5=265:0*3 17=266:0*6;-2470,53,-1156: 3=265:0*2 14=367:0*3;-2468,53,-1158: 2=264:0*3 4=388:0*1 5=265:0*3 19=352:0*5;", &[])),
        ("SwampHut", (0, 3, 47, &[2359014259079685841, -3289011163779480096, 7841809798387750730, -2286485136925905373], 754584107758574762, "53,68,753:;", &[[53.5, 67.0, 754.5]])),
        ("SwampHut", (12345, -159, 107, &[-7396979982814138847, 7600837924285457172, 9110405497710353902, -2027668282173833401], 4243104842634248289, "-2543,68,1717:;", &[[-2541.5, 67.0, 1717.5]])),
        ("DesertPyramid", (12345, -74, -75, &[3382286561840060394, -2239623869920083556, 6574012799574059849, 4763912673754061196, -729954396955368975, 8272616410809316513, 2931548882928925233, 5584383366703106442, 3265863379581532753], 10632863589367497514, "-1176,53,-1190: 0=266:0*4 10=266:0*7 13=367:0*5 14=266:0*4 25=352:0*5;-1174,53,-1192: 5=352:0*4 6=264:0*1 17=264:0*2;-1174,53,-1188: 1=352:0*4 6=352:0*5 8=352:0*4 12=264:0*2 24=352:0*6;-1172,53,-1190: 7=352:0*6 8=367:0*7 13=417:0*1 22=265:0*1;", &[])),
        ("JunglePyramid", (12345, 72, -155, &[8218308629224170653, 5036109015114389930, -7759775918791241982, 3333428554352164953], 18269357171198540586, "1155,63,-2479: 1=262:0*4 6=262:0*6;1160,62,-2477: 5=265:0*3 15=265:0*4;1161,62,-2470: 7=352:0*6 8=367:0*4 9=265:0*3 11=352:0*4 20=329:0*1;1161,63,-2477: 2=262:0*7 5=262:0*7;", &[])),
        ("SwampHut", (-4172144997902289642, -149, 86, &[2791313833165241034, 8345521567707731991, 3340669267925979811, 2106512963818146796], 1414101120761577787, "-2381,68,1377:;", &[[-2380.5, 67.0, 1378.5]])),
    ];

    #[test]
    fn can_spawn_matches_vanilla() {
        for &(seed, want) in SPAWNS {
            let ctx = super::super::Ctx {
                seed,
                world_type: WorldType::Default,
            };
            let got: Vec<(i32, i32)> = (-160..160)
                .flat_map(|x| (-160..160).map(move |z| (x, z)))
                .filter(|&(x, z)| can_spawn(&ctx, x, z))
                .collect();
            assert_eq!(got, want, "seed {seed}");
        }
    }

    fn pos(e: &Compound) -> [f64; 3] {
        match e.iter().find(|(k, _)| k == "Pos") {
            Some((_, Tag::List(l))) => {
                let v: Vec<f64> = l
                    .iter()
                    .filter_map(|t| {
                        if let Tag::Double(d) = t {
                            Some(*d)
                        } else {
                            None
                        }
                    })
                    .collect();
                [v[0], v[1], v[2]]
            }
            _ => panic!("no Pos"),
        }
    }

    #[test]
    fn temples_match_vanilla() {
        for &(kind, (seed, cx, cz, longs, hash, dump, witches)) in RUNS {
            let ctx = super::super::Ctx {
                seed,
                world_type: WorldType::Default,
            };
            let mut r = JavaRandom::new(seed as u64);
            let (a, b) = (r.next_long(), r.next_long());
            let mut r = JavaRandom::new(
                (i64::from(cx).wrapping_mul(a) ^ i64::from(cz).wrapping_mul(b) ^ seed) as u64,
            );
            r.next_int_unbounded();
            let mut start = Start::new(&ctx, &mut r, cx, cz);
            let bb = super::super::Start::bb(&start);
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
                    if bb.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                        super::super::Start::generate(
                            &mut start,
                            &mut w,
                            &mut r2,
                            &BBox::xz(x0, z0, x0 + 15, z0 + 15),
                            (x, z),
                        );
                    }
                    got.push(r2.next_long());
                }
            }
            assert_eq!(got, longs, "{kind} seed {seed} longs");
            assert_eq!(w.tile_dump(), dump, "{kind} seed {seed} tiles");
            assert_eq!(w.block_hash(), hash, "{kind} seed {seed} blocks");
            assert_eq!(
                w.spawned.iter().map(pos).collect::<Vec<_>>(),
                witches,
                "{kind} seed {seed} witches"
            );
        }
    }
}
