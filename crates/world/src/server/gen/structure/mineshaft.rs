//! `MapGenMineshaft` and `StructureMineshaftPieces`.

use ferrocraft_protocol::nbt::Tag;

use super::{
    loot::{self, e, Entry},
    piece::{find_intersecting, BBox, Base, Facing, AIR},
    Blocks,
};
use crate::server::JavaRandom;

const DIRT: u16 = 3 << 4;
const PLANKS: u16 = 5 << 4;
const COBWEB: u16 = 30 << 4;
/// `Blocks.torch.getStateFromMeta(EnumFacing.UP.getIndex())`: meta 1, as vanilla does.
const TORCH: u16 = 50 << 4 | 1;
const SPAWNER: u16 = 52 << 4;
const RAIL: u16 = 66;
const FENCE: u16 = 85 << 4;

/// `StructureMineshaftPieces.CHEST_CONTENT_WEIGHT_LIST`.
const TABLE: [Entry; 13] = [
    e(265, 0, 1, 5, 10),
    e(266, 0, 1, 3, 5),
    e(331, 0, 4, 9, 5),
    e(351, 4, 4, 9, 5),
    e(264, 0, 1, 2, 3),
    e(263, 0, 3, 8, 10),
    e(297, 0, 1, 3, 15),
    e(257, 0, 1, 1, 1),
    e(66, 0, 4, 8, 1),
    e(362, 0, 2, 4, 10),
    e(361, 0, 2, 4, 10),
    e(329, 0, 1, 1, 3),
    e(417, 0, 1, 1, 1),
];

/// `MapGenMineshaft.canSpawnStructureAtCoords` with the `MapGenBase` random.
pub(super) fn can_spawn(r: &mut JavaRandom, cx: i32, cz: i32) -> bool {
    r.next_double() < 0.004 && r.next_int(80) < cx.abs().max(cz.abs())
}

enum Kind {
    Room {
        entrances: Vec<BBox>,
    },
    Corridor {
        rails: bool,
        webs: bool,
        spawner: bool,
        len: i32,
    },
    Crossing {
        dir: Facing,
        two: bool,
    },
    Stairs,
}

struct Piece {
    base: Base,
    kind: Kind,
}

/// `StructureMineshaftStart`.
pub(super) struct Start {
    bb: BBox,
    pieces: Vec<Piece>,
}

impl Start {
    pub fn new(r: &mut JavaRandom, cx: i32, cz: i32) -> Self {
        let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
        let mut base = Base::new(0);
        let (x1, y1, z1) = (
            x + 7 + r.next_int(6),
            54 + r.next_int(6),
            z + 7 + r.next_int(6),
        );
        base.bb = BBox::new(x, 50, z, x1, y1, z1);
        let mut pieces = vec![Piece {
            base,
            kind: Kind::Room {
                entrances: Vec::new(),
            },
        }];
        room_openings(&mut pieces, r);
        let mut bb = BBox::empty();
        for p in &pieces {
            bb.encompass(&p.base.bb);
        }
        super::below_sea(&mut bb, &mut pieces, r, 10, |p, dy| {
            p.base.bb.shift(0, dy, 0);
            if let Kind::Room { entrances } = &mut p.kind {
                for b in entrances {
                    b.shift(0, dy, 0);
                }
            }
        });
        Self { bb, pieces }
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
            |p| p.base.bb,
            |p, w, r, clip| p.add(w, r, clip),
            w,
            r,
            clip,
        );
        true
    }
}

/// `StructureMineshaftPieces.Room.buildComponent` for the room `pieces[0]`.
fn room_openings(pieces: &mut Vec<Piece>, r: &mut JavaRandom) {
    let bb = pieces[0].base.bb;
    let h = (bb.len_y() - 4).max(1);
    for side in [Facing::North, Facing::South, Facing::West, Facing::East] {
        let count = if matches!(side, Facing::North | Facing::South) {
            bb.len_x()
        } else {
            bb.len_z()
        };
        let mut n = 0;
        while n < count {
            n += r.next_int(count);
            if n + 3 > count {
                break;
            }
            let y = bb.min_y + r.next_int(h) + 1;
            let (x, z) = room_exit(&bb, side, n);
            if let Some(c) = generator(&bb, pieces, r, [x, y, z], side, 0) {
                if let Kind::Room { entrances } = &mut pieces[0].kind {
                    entrances.push(room_entrance(&bb, &c, side));
                }
            }
            n += 4;
        }
    }
}

/// The position of the room's `n`th block out of `side`.
fn room_exit(bb: &BBox, side: Facing, n: i32) -> (i32, i32) {
    match side {
        Facing::North => (bb.min_x + n, bb.min_z - 1),
        Facing::South => (bb.min_x + n, bb.max_z + 1),
        Facing::West => (bb.min_x - 1, bb.min_z + n),
        Facing::East => (bb.max_x + 1, bb.min_z + n),
    }
}

/// The room wall cut for child `c` on `side`.
fn room_entrance(bb: &BBox, c: &BBox, side: Facing) -> BBox {
    match side {
        Facing::North => BBox::new(c.min_x, c.min_y, bb.min_z, c.max_x, c.max_y, bb.min_z + 1),
        Facing::South => BBox::new(c.min_x, c.min_y, bb.max_z - 1, c.max_x, c.max_y, bb.max_z),
        Facing::West => BBox::new(bb.min_x, c.min_y, c.min_z, bb.min_x + 1, c.max_y, c.max_z),
        Facing::East => BBox::new(bb.max_x - 1, c.min_y, c.min_z, bb.max_x, c.max_y, c.max_z),
    }
}

fn free(pieces: &[Piece], bb: &BBox) -> bool {
    find_intersecting(pieces, bb, |p| &p.base).is_none()
}

/// `getNextComponent`: the new piece's box, after it and its children are added.
fn generator(
    start: &BBox,
    pieces: &mut Vec<Piece>,
    r: &mut JavaRandom,
    p: [i32; 3],
    f: Facing,
    depth: i32,
) -> Option<BBox> {
    if depth > 8 || (p[0] - start.min_x).abs() > 80 || (p[2] - start.min_z).abs() > 80 {
        return None;
    }
    let piece = pick(pieces, r, p, f, depth + 1)?;
    let bb = piece.base.bb;
    pieces.push(piece);
    let i = pieces.len() - 1;
    openings(i, start, pieces, r);
    Some(bb)
}

/// `func_175892_a`: a crossing, stairs or corridor that fits at `p`.
fn pick(pieces: &[Piece], r: &mut JavaRandom, p: [i32; 3], f: Facing, depth: i32) -> Option<Piece> {
    let n = r.next_int(100);
    let mut base = Base::new(depth);
    let kind = if n >= 80 {
        base.bb = crossing_box(pieces, r, p, f)?;
        Kind::Crossing {
            dir: f,
            two: base.bb.len_y() > 3,
        }
    } else if n >= 70 {
        base.bb = stairs_box(pieces, p, f)?;
        base.facing = Some(f);
        Kind::Stairs
    } else {
        base.bb = corridor_box(pieces, r, p, f)?;
        base.facing = Some(f);
        let rails = r.next_int(3) == 0;
        let webs = !rails && r.next_int(23) == 0;
        let len = if matches!(f, Facing::North | Facing::South) {
            base.bb.len_z()
        } else {
            base.bb.len_x()
        } / 5;
        Kind::Corridor {
            rails,
            webs,
            spawner: false,
            len,
        }
    };
    Some(Piece { base, kind })
}

/// `Cross.func_175813_a`.
fn crossing_box(
    pieces: &[Piece],
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    f: Facing,
) -> Option<BBox> {
    let mut bb = BBox::new(x, y, z, x, y + 2, z);
    if r.next_int(4) == 0 {
        bb.max_y += 4;
    }
    match f {
        Facing::North => (bb.min_x, bb.max_x, bb.min_z) = (x - 1, x + 3, z - 4),
        Facing::South => (bb.min_x, bb.max_x, bb.max_z) = (x - 1, x + 3, z + 4),
        Facing::West => (bb.min_x, bb.min_z, bb.max_z) = (x - 4, z - 1, z + 3),
        Facing::East => (bb.max_x, bb.min_z, bb.max_z) = (x + 4, z - 1, z + 3),
    }
    free(pieces, &bb).then_some(bb)
}

/// `Stairs.func_175812_a`.
fn stairs_box(pieces: &[Piece], [x, y, z]: [i32; 3], f: Facing) -> Option<BBox> {
    let mut bb = BBox::new(x, y - 5, z, x, y + 2, z);
    stretch(&mut bb, x, z, f, 8);
    free(pieces, &bb).then_some(bb)
}

/// `Corridor.func_175814_a`: the longest of 2..=4 sections (random start) that fits.
fn corridor_box(
    pieces: &[Piece],
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    f: Facing,
) -> Option<BBox> {
    let mut bb = BBox::new(x, y, z, x, y + 2, z);
    let mut n = r.next_int(3) + 2;
    while n > 0 {
        stretch(&mut bb, x, z, f, n * 5 - 1);
        if free(pieces, &bb) {
            return Some(bb);
        }
        n -= 1;
    }
    None
}

/// A 3 wide box from (`x`, `z`) reaching `l` blocks to `f`.
fn stretch(bb: &mut BBox, x: i32, z: i32, f: Facing, l: i32) {
    match f {
        Facing::North => (bb.max_x, bb.min_z) = (x + 2, z - l),
        Facing::South => (bb.max_x, bb.max_z) = (x + 2, z + l),
        Facing::West => (bb.min_x, bb.max_z) = (x - l, z + 2),
        Facing::East => (bb.max_x, bb.max_z) = (x + l, z + 2),
    }
}

/// `buildComponent` of the corridor, crossing or stairs `pieces[i]`.
fn openings(i: usize, start: &BBox, pieces: &mut Vec<Piece>, r: &mut JavaRandom) {
    let base = pieces[i].base;
    match pieces[i].kind {
        Kind::Room { .. } => {}
        Kind::Stairs => stairs_openings(&base, start, pieces, r),
        Kind::Crossing { dir, two } => crossing_openings(&base, dir, two, start, pieces, r),
        Kind::Corridor { .. } => corridor_openings(&base, start, pieces, r),
    }
}

fn stairs_openings(b: &Base, start: &BBox, pieces: &mut Vec<Piece>, r: &mut JavaRandom) {
    let bb = b.bb;
    let Some(f) = b.facing else { return };
    let (x, z) = match f {
        Facing::North => (bb.min_x, bb.min_z - 1),
        Facing::South => (bb.min_x, bb.max_z + 1),
        Facing::West => (bb.min_x - 1, bb.min_z),
        Facing::East => (bb.max_x + 1, bb.min_z),
    };
    generator(start, pieces, r, [x, bb.min_y, z], f, b.depth);
}

fn crossing_openings(
    b: &Base,
    dir: Facing,
    two: bool,
    start: &BBox,
    pieces: &mut Vec<Piece>,
    r: &mut JavaRandom,
) {
    use Facing::*;
    let bb = b.bb;
    let north = (bb.min_x + 1, bb.min_z - 1, North);
    let south = (bb.min_x + 1, bb.max_z + 1, South);
    let west = (bb.min_x - 1, bb.min_z + 1, West);
    let east = (bb.max_x + 1, bb.min_z + 1, East);
    let sides = match dir {
        North => [north, west, east],
        South => [south, west, east],
        West => [north, south, west],
        East => [north, south, east],
    };
    for (x, z, f) in sides {
        generator(start, pieces, r, [x, bb.min_y, z], f, b.depth);
    }
    if !two {
        return;
    }
    for (x, z, f) in [north, west, east, south] {
        if r.next_boolean() {
            generator(start, pieces, r, [x, bb.min_y + 4, z], f, b.depth);
        }
    }
}

fn corridor_openings(b: &Base, start: &BBox, pieces: &mut Vec<Piece>, r: &mut JavaRandom) {
    use Facing::*;
    let (bb, n) = (b.bb, b.depth);
    let Some(f) = b.facing else { return };
    let (x, z, d) = corridor_exit(&bb, f, r.next_int(4));
    let y = bb.min_y - 1 + r.next_int(3);
    generator(start, pieces, r, [x, y, z], d, n);
    if n >= 8 {
        return;
    }
    let along_z = matches!(f, North | South);
    let (mut v, end) = if along_z {
        (bb.min_z + 3, bb.max_z)
    } else {
        (bb.min_x + 3, bb.max_x)
    };
    while v + 3 <= end {
        let side = match (r.next_int(5), along_z) {
            (0, true) => Some(([bb.min_x - 1, bb.min_y, v], West)),
            (1, true) => Some(([bb.max_x + 1, bb.min_y, v], East)),
            (0, false) => Some(([v, bb.min_y, bb.min_z - 1], North)),
            (1, false) => Some(([v, bb.min_y, bb.max_z + 1], South)),
            _ => None,
        };
        if let Some((p, d)) = side {
            generator(start, pieces, r, p, d, n + 1);
        }
        v += 5;
    }
}

/// The corridor's end exit for draw `k`: straight on, or a turn.
fn corridor_exit(bb: &BBox, f: Facing, k: i32) -> (i32, i32, Facing) {
    use Facing::*;
    match (f, k) {
        (North, 0 | 1) => (bb.min_x, bb.min_z - 1, f),
        (North, 2) => (bb.min_x - 1, bb.min_z, West),
        (North, _) => (bb.max_x + 1, bb.min_z, East),
        (South, 0 | 1) => (bb.min_x, bb.max_z + 1, f),
        (South, 2) => (bb.min_x - 1, bb.max_z - 3, West),
        (South, _) => (bb.max_x + 1, bb.max_z - 3, East),
        (West, 0 | 1) => (bb.min_x - 1, bb.min_z, f),
        (West, 2) => (bb.min_x, bb.min_z - 1, North),
        (West, _) => (bb.min_x, bb.max_z + 1, South),
        (East, 0 | 1) => (bb.max_x + 1, bb.min_z, f),
        (East, 2) => (bb.max_x - 3, bb.min_z - 1, North),
        (East, _) => (bb.max_x - 3, bb.max_z + 1, South),
    }
}

impl Piece {
    /// `addComponentParts`.
    fn add(&mut self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) -> bool {
        let b = &self.base;
        if b.touches_liquid(w, clip) {
            return false;
        }
        match &mut self.kind {
            Kind::Room { entrances } => add_room(b, entrances, w, clip),
            Kind::Stairs => add_stairs(b, w, clip),
            Kind::Crossing { two, .. } => add_crossing(b, *two, w, clip),
            Kind::Corridor {
                rails,
                webs,
                spawner,
                len,
            } => add_corridor(b, (*rails, *webs, *len), spawner, w, r, clip),
        }
        true
    }
}

fn add_room(b: &Base, entrances: &[BBox], w: &mut dyn Blocks, clip: &BBox) {
    let bb = b.bb;
    b.fill(
        w,
        clip,
        [bb.min_x, bb.min_y, bb.min_z],
        [bb.max_x, bb.min_y, bb.max_z],
        DIRT,
        AIR,
        true,
    );
    let top = (bb.min_y + 3).min(bb.max_y);
    b.fill(
        w,
        clip,
        [bb.min_x, bb.min_y + 1, bb.min_z],
        [bb.max_x, top, bb.max_z],
        AIR,
        AIR,
        false,
    );
    for e in entrances {
        b.fill(
            w,
            clip,
            [e.min_x, e.max_y - 2, e.min_z],
            [e.max_x, e.max_y, e.max_z],
            AIR,
            AIR,
            false,
        );
    }
    b.ellipsoid(
        w,
        clip,
        [bb.min_x, bb.min_y + 4, bb.min_z],
        [bb.max_x, bb.max_y, bb.max_z],
        AIR,
        false,
    );
}

fn add_stairs(b: &Base, w: &mut dyn Blocks, clip: &BBox) {
    b.fill(w, clip, [0, 5, 0], [2, 7, 1], AIR, AIR, false);
    b.fill(w, clip, [0, 0, 7], [2, 2, 8], AIR, AIR, false);
    for i in 0..5 {
        b.fill(
            w,
            clip,
            [0, 5 - i - i32::from(i < 4), 2 + i],
            [2, 7 - i, 2 + i],
            AIR,
            AIR,
            false,
        );
    }
}

fn add_crossing(b: &Base, two: bool, w: &mut dyn Blocks, clip: &BBox) {
    let bb = b.bb;
    let (x0, y0, z0, x1, y1, z1) = (bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
    if two {
        b.fill(
            w,
            clip,
            [x0 + 1, y0, z0],
            [x1 - 1, y0 + 2, z1],
            AIR,
            AIR,
            false,
        );
        b.fill(
            w,
            clip,
            [x0, y0, z0 + 1],
            [x1, y0 + 2, z1 - 1],
            AIR,
            AIR,
            false,
        );
        b.fill(
            w,
            clip,
            [x0 + 1, y1 - 2, z0],
            [x1 - 1, y1, z1],
            AIR,
            AIR,
            false,
        );
        b.fill(
            w,
            clip,
            [x0, y1 - 2, z0 + 1],
            [x1, y1, z1 - 1],
            AIR,
            AIR,
            false,
        );
        b.fill(
            w,
            clip,
            [x0 + 1, y0 + 3, z0 + 1],
            [x1 - 1, y0 + 3, z1 - 1],
            AIR,
            AIR,
            false,
        );
    } else {
        b.fill(w, clip, [x0 + 1, y0, z0], [x1 - 1, y1, z1], AIR, AIR, false);
        b.fill(w, clip, [x0, y0, z0 + 1], [x1, y1, z1 - 1], AIR, AIR, false);
    }
    for (x, z) in [
        (x0 + 1, z0 + 1),
        (x0 + 1, z1 - 1),
        (x1 - 1, z0 + 1),
        (x1 - 1, z1 - 1),
    ] {
        b.fill(w, clip, [x, y0, z], [x, y1, z], PLANKS, AIR, false);
    }
    floor(b, w, clip, x0..=x1, y0 - 1, z0..=z1);
}

/// Planks under every air cell of the area at local height `y`.
fn floor(
    b: &Base,
    w: &mut dyn Blocks,
    clip: &BBox,
    xs: std::ops::RangeInclusive<i32>,
    y: i32,
    zs: std::ops::RangeInclusive<i32>,
) {
    for x in xs {
        for z in zs.clone() {
            if b.get(w, x, y, z, clip) >> 4 == 0 {
                b.set(w, PLANKS, x, y, z, clip);
            }
        }
    }
}

/// The cobwebs and torches each corridor section may get: chance, local x, z offset, state.
const SECTION_DECOR: [(f32, i32, i32, u16); 10] = [
    (0.1, 0, -1, COBWEB),
    (0.1, 2, -1, COBWEB),
    (0.1, 0, 1, COBWEB),
    (0.1, 2, 1, COBWEB),
    (0.05, 0, -2, COBWEB),
    (0.05, 2, -2, COBWEB),
    (0.05, 0, 2, COBWEB),
    (0.05, 2, 2, COBWEB),
    (0.05, 1, -1, TORCH),
    (0.05, 1, 1, TORCH),
];

/// `Corridor.addComponentParts`; `(rails, webs, len)` are the corridor's fixed fields.
fn add_corridor(
    b: &Base,
    (rails, webs, len): (bool, bool, i32),
    spawner: &mut bool,
    w: &mut dyn Blocks,
    r: &mut JavaRandom,
    clip: &BBox,
) {
    let end = len * 5 - 1;
    b.fill(w, clip, [0, 0, 0], [2, 1, end], AIR, AIR, false);
    b.fill_chance(w, clip, r, 0.8, [0, 2, 0], [2, 2, end], AIR, AIR, false);
    if webs {
        b.fill_chance(w, clip, r, 0.6, [0, 0, 0], [2, 1, end], COBWEB, AIR, false);
    }
    for n in 0..len {
        let z = 2 + n * 5;
        corridor_section(b, w, r, clip, z);
        if webs && !*spawner {
            *spawner = cave_spawner(b, w, r, clip, z);
        }
    }
    floor(b, w, clip, 0..=2, -1, 0..=end);
    if rails {
        let rail = RAIL << 4 | b.meta(RAIL, 0) as u16;
        for z in 0..=end {
            let s = b.get(w, 1, -1, z, clip) >> 4;
            if s != 0 && crate::dig::opaque_cube(s) {
                b.place_chance(w, clip, r, 0.7, 1, 0, z, rail);
            }
        }
    }
}

/// One support of a corridor at local `z`, with its decor and chest minecarts.
fn corridor_section(b: &Base, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, z: i32) {
    b.fill(w, clip, [0, 0, z], [0, 1, z], FENCE, AIR, false);
    b.fill(w, clip, [2, 0, z], [2, 1, z], FENCE, AIR, false);
    if r.next_int(4) == 0 {
        b.fill(w, clip, [0, 2, z], [0, 2, z], PLANKS, AIR, false);
        b.fill(w, clip, [2, 2, z], [2, 2, z], PLANKS, AIR, false);
    } else {
        b.fill(w, clip, [0, 2, z], [2, 2, z], PLANKS, AIR, false);
    }
    for (c, x, dz, s) in SECTION_DECOR {
        b.place_chance(w, clip, r, c, x, 2, z + dz, s);
    }
    for (x, dz) in [(2, -1), (0, 1)] {
        if r.next_int(100) == 0 {
            let mut t = TABLE.to_vec();
            t.push(loot::enchanted_book(r));
            let count = 3 + r.next_int(4);
            cart(b, w, clip, r, [x, 0, z + dz], &t, count);
        }
    }
}

/// The cave spider spawner near local `z`; true when placed.
fn cave_spawner(b: &Base, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox, z: i32) -> bool {
    let y = b.y(0);
    let lz = z - 1 + r.next_int(3);
    let p = [b.x(1, lz), y, b.z(1, lz)];
    if !clip.contains(p) {
        return false;
    }
    w.set(p, SPAWNER);
    w.set_tile(
        p,
        vec![
            ("id".into(), Tag::String("MobSpawner".into())),
            ("x".into(), Tag::Int(p[0])),
            ("y".into(), Tag::Int(p[1])),
            ("z".into(), Tag::Int(p[2])),
            ("EntityId".into(), Tag::String("CaveSpider".into())),
        ],
    );
    true
}

/// `StructureMineshaftPieces.Corridor.generateChestContents`: a rail with a chest minecart.
fn cart(
    b: &Base,
    w: &mut dyn Blocks,
    clip: &BBox,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    table: &[Entry],
    count: i32,
) {
    let p = b.pos(x, y, z);
    if !clip.contains(p) || w.get(p) >> 4 != 0 {
        return;
    }
    let m = i32::from(r.next_boolean());
    w.set(p, RAIL << 4 | b.meta(RAIL, m) as u16);
    let items = loot::fill(r, table, 27, count);
    let pos = p.map(|v| Tag::Double(f64::from(v as f32 + 0.5)));
    w.spawn(vec![
        ("id".into(), Tag::String("MinecartChest".into())),
        ("Pos".into(), Tag::List(pos.into())),
        (
            "Rotation".into(),
            Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
        ),
        ("Items".into(), Tag::List(items)),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::gen::structure::{tests::FakeWorld, Start as _};

    /// The `MapGenBase` random of chunk (`cx`, `cz`).
    fn base(seed: i64, cx: i32, cz: i32) -> JavaRandom {
        let mut r = JavaRandom::new(seed as u64);
        let (a, b) = (r.next_long(), r.next_long());
        let mut r = JavaRandom::new(
            (i64::from(cx).wrapping_mul(a) ^ i64::from(cz).wrapping_mul(b) ^ seed) as u64,
        );
        r.next_int_unbounded();
        r
    }

    /// Vanilla values from `/tmp/fc-w1081/mineshaft/H.java` (`H spawn 0 40`): `shouldStartAt`
    /// of the real `MineshaftStructure` over chunks -40..=40.
    #[test]
    fn can_spawn_matches_vanilla() {
        let want = [
            (-38, 24),
            (-38, 32),
            (-37, 17),
            (-29, 1),
            (-19, 18),
            (2, 22),
            (4, -33),
            (6, 12),
            (30, -10),
            (38, -24),
            (39, -39),
            (40, 26),
        ];
        let mut got = Vec::new();
        for x in -40..=40 {
            for z in -40..=40 {
                if can_spawn(&mut base(0, x, z), x, z) {
                    got.push((x, z));
                }
            }
        }
        assert_eq!(got, want);
    }

    struct Case {
        seed: i64,
        chunk: (i32, i32),
        longs: &'static [i64],
        hash: i64,
        tiles: &'static str,
        spawned: &'static [&'static str],
        carts: &'static [&'static str],
    }

    /// Runs the brief's test protocol on `c` and checks it against the vanilla values.
    fn check(c: &Case) {
        let (cx, cz) = c.chunk;
        let mut s = Start::new(&mut base(c.seed, cx, cz), cx, cz);
        let mut w = FakeWorld::default();
        let bb = s.bb();
        let mut longs = Vec::new();
        for x in (bb.min_x >> 4) - 1..=bb.max_x >> 4 {
            for z in (bb.min_z >> 4) - 1..=bb.max_z >> 4 {
                let mut r = JavaRandom::new(c.seed as u64);
                let k = r.next_long() / 2 * 2 + 1;
                let l = r.next_long() / 2 * 2 + 1;
                let mut r = JavaRandom::new(
                    (i64::from(x)
                        .wrapping_mul(k)
                        .wrapping_add(i64::from(z).wrapping_mul(l))
                        ^ c.seed) as u64,
                );
                let clip = BBox::xz(x * 16 + 8, z * 16 + 8, x * 16 + 23, z * 16 + 23);
                if s.valid()
                    && s.bb()
                        .intersects_xz(clip.min_x, clip.min_z, clip.max_x, clip.max_z)
                {
                    s.generate(&mut w, &mut r, &clip, (x, z));
                }
                longs.push(r.next_long());
            }
        }
        assert_eq!(longs, c.longs, "longs {:?}", c.chunk);
        assert_eq!(w.block_hash() as i64, c.hash, "hash {:?}", c.chunk);
        assert_eq!(w.tile_dump(), c.tiles, "tiles {:?}", c.chunk);
        let mut spawned = Vec::new();
        let mut carts = Vec::new();
        for e in &w.spawned {
            let field = |k: &str| e.iter().find(|(n, _)| n == k).map(|(_, t)| t.clone());
            let Some(Tag::List(pos)) = field("Pos") else {
                panic!("no Pos")
            };
            let pos: Vec<String> = pos
                .iter()
                .map(|t| {
                    if let Tag::Double(v) = t {
                        v.to_string()
                    } else {
                        String::new()
                    }
                })
                .collect();
            spawned.push(format!("ChestMinecartEntity {}", pos.join(" ")));
            let Some(Tag::List(items)) = field("Items") else {
                panic!("no Items")
            };
            let mut one = FakeWorld::default();
            one.set_tile([0, 0, 0], loot::container("Chest", [0, 0, 0], items));
            let d = one.tile_dump();
            carts.push(
                d.trim_start_matches("0,0,0:")
                    .trim_end_matches(';')
                    .trim()
                    .to_string(),
            );
        }
        assert_eq!(spawned, c.spawned, "spawned {:?}", c.chunk);
        assert_eq!(carts, c.carts, "carts {:?}", c.chunk);
    }

    /// A start whose chunks place no chest minecart: blocks and rand only.
    #[test]
    fn vanilla_without_carts() {
        check(&CASES[0]);
    }

    /// Starts with chest minecarts (and their loot), over 3 seeds.
    #[test]
    fn vanilla_with_carts() {
        for c in &CASES[1..] {
            check(c);
        }
    }

    /// Vanilla values from `/tmp/fc-w1081/mineshaft/H.java` (`H gen <seed> <cx> <cz>`); every
    /// start has rooms, corridors, crossings and stairs, and the tiles are cave spider spawners.
    const CASES: &[Case] = &[
        Case {
            seed: 0,
            chunk: (2, 22),
            longs: &[-7870970779432859581, 3646835094161198365, 1587616117200621281, -1152634686926679271, 1932806363505697309, 5039831628707859232, 2161716864441705107, -3328855649132380554, 597101721612290441, 4596402081590500620, -2400185987197093746, -295203243789345453, -8138061009103286389, 4224401874973993871, 2516390387332994387, -8874017090856387351, -1938510678063523607, 6254953680271748818, -7407764626015902081, -8079560265336508014, 6158352527992739138, 4314541467656701693, -1250479103114900694, 2466525345646951000, -1793109453829238347, -980775022694146176, 326911446349288774, 983690626412031208, -1922057662542929188, -7073135981069821090, 2582144450916851559, 1320043855962813001, 1305043504631165611, -8939491990561172192, 2624261168655422192, -2927140811180942129, -5010450966242565029, 6839553989336038735, 1856642607476881703, 800024644407504561, -964367321367053075, 7544436218056377539, -6178225598805027459, 2600029333858044353, 7552956541377532676, -630854374743471740, 845412400976409793, 6454052538987524250, 5804546121263250722, 2373554969308170421, -4443320023366512086, -6769258027465929772, -7806967631731018362, -7434523408590166926, -2697589676318274138, -6059245581562546155, 8249267582462045576, -3893806166300805995, 7417736064839172136, 1278865984654337323, 1979133754384597831, -3003777631769526497, 8230655681986358501, -6637923145500418634, -3112681675340680358, -2611983271133213145, -3919106775075245963, -1700843816929504368, -7976613404892407020, -7736650304943790032, -85291378554398359, 2236514089331762264, -642116934827694296, -1805334282970341636, 3661195749161126766, 7008674427463424940, -2569330462568980233, 8075388193047932776, -7985569406380093829, -7977580693285440290, -2629185343042587142, -1493728493713519079, -6737133074076827236, 2285735266138838241, 9115544694873729651, -5941654482208968884, -3760253122512505727, -4968431478500316750, 8139578338893130943, 4890233133239447884, -8439495201509837940, 5728689277006568463, -4940558857970782422, -6790979851173556379, -37907495835219601, -7010743789159928444, -2962210265270816811, -3469367053834847074, 6789024407481674283, -3101467323568214409, 5828490591721822550, 7459164134380477083, -5453514364513428010, 6476717164675488338, 1354360467865201589, 9071413451971337205, -3486291407005148049, -7650022437141066239, -8244385085165656025, 6094448687091637466, 5293170793070169660, 2554358975564932895, -4601770975161605966, 2948626088805894184, 7458242009344282952, 3088549319607818180, 2951968665073747472, 3851280862171737745, -3537804237445315762, 7441538903120181958, -7500929841421718135, -405960939916282586, 6549233937718546064, -2187230789516077892, -6424914579725561113, 8398815711443117053, -5699199042862022863, 8914798243609639616, -8086718917374241520, -2660954003262320361, 4191448991594359960, -4828042036730959655, -5415566932374495953, 7090030702877504903, 687741922746758771, 3062412617606879652, -1064081460267718903, 7118469139153484418, 6087437782883174537, 7033014051474724567],
            hash: 6346216279903064828,
            tiles: "-20,24,325:;-10,24,342:;",
            spawned: &[],
            carts: &[],
        },
        Case {
            seed: 0,
            chunk: (6, 12),
            longs: &[8710609533811420362, 7548411569551057489, 5719235191392300352, 7176893483358497049, -7993530989129711419, -3344592863923140689, -7760451768387755447, -3718374824731621172, -3348298230681192247, 400031422338232610, 412757775378396255, -4443320023366512086, -7252547683494606908, 800656266019287777, -496171796181548190, 3507446376783521335, -1052997352454844126, -2755930287237041989, 4990357347033585469, 3208299354416292881, -5061839122703219086, 2664693676761371857, 3635611388737948576, 1979133754384597831, 1347228740459933737, 8199340505555218131, -2526354834546330455, -5714578575067586544, -5765855900615469991, -7013809360572817232, -6476833058824356220, -8432452899566197892, 8153490921533480852, 7765322065251135762, 7036534719944039866, -85291378554398359, -2437417027122120890, 8545882046868061848, -7557738321677265021, 5984410195110195360, -2337357234626653151, -2000865789553011182, 145298060681319879, -3676183813513293778, 7288772658270792104, -8017075549698426772, 7764354776858102492, -2629185343042587142, -8941563422918236916, 8775891895130707749, -4401581049817299478, 6252216816298977691, -242501978771980076, -4649621457026121669, -4547299696021517525, 6762902210926602238, 588299321516936117, -1920777640677513905, -3888712010630202033, -8439495201509837940, 6437454645096293588, 4931333507850594607, 6757479755414478855, 4318584474036334352, 6440161951394823351, 3357998333340007177, -9057109556837961807, -3569129685415587700, -8660696140738451780, -2809599933958661078, -3434973724654091779, 5828490591721822550, -9042532371821914161, -6674471614123497088, 7356260594572340116, 2297684508404303645, -4469754121886123222, 3880728779998419712, 3838686437176347790, -8984449928493463813, 5729312204702557273, 1048427303297384263, -3313428569978739411, -8285737562018517820, -7513075544521525304, 252202565024416965, 3674809605149752975, 8769916977946940393, -1251912644599988429, -6373886198380255227, 8645764980787328290, -8916242380359852954, 1695363740862041863, 1187539265422240571, -8109392185108380242, -7500929841421718135, 8062189106056629559, -7702466369299752744, -606421577093911347, 2816185463031424664, -4885998371764977553, 75854853503518404, 7196062651376611087, -6459640153410082910, -7892989719692061539, -3739630176912376327, 1694233100154201339, 4191448991594359960, -5357991369127760308, -984629284638170825, 7177898551738628279, 7566604109289977825, -6869911854292800457, 7808734480254425944, -5069295186636193259, 6337438509258282775, -1192247200866608227, -5238313737613677202, 7556706400239912673, 1315636556472060794],
            hash: -8118377925869075884,
            tiles: "68,31,226:;84,25,157:;85,25,190:;108,33,211:;",
            spawned: &["ChestMinecartEntity 69.5 24.5 169.5", "ChestMinecartEntity 85.5 24.5 177.5", "ChestMinecartEntity 97.5 33.5 227.5", "ChestMinecartEntity 112.5 29.5 217.5", "ChestMinecartEntity 128.5 26.5 211.5"],
            carts: &["3=297:0*3 13=66:0*5 15=266:0*3", "1=297:0*1 2=265:0*2 10=263:0*5 14=329:0*1", "8=265:0*3 10=329:0*1 18=297:0*3 26=362:0*4", "6=362:0*3 21=362:0*4 23=265:0*4", "9=265:0*2 11=331:0*7 17=264:0*2 23=361:0*2"],
        },
        Case {
            seed: 12345,
            chunk: (-24, 4),
            longs: &[8538292272980638408, 1385155411461222331, 5397261277277748836, 8568169595086635708, 7590619042837245059, 8380898575686461062, 6717935412350784750, -503944552939141942, -4410004309118818545, 6489711232049620995, -3857552248700145140, 1912737502359439797, 2592546340311660590, -1399075895911506987, 9021363160147813561, 1931539214582116034, 7596069992529276521, -7553337508382281349, -8328006815283049387, 8791063646668971114, 3550649012125410655, 3931229971564428577, 1718864031095111952, 2864185080968631562, -2578712905940444497, 4922485001606162883, 8075298001718599059, -7528123217120240950, 6669299530643004607, 951695569499449157, -4339700616667545761, 3974839306256018432, 9181126913812646810, 4477968119732754495, -1625082980085993291, 8296979022469961389, 8519258311141781583, 1627660472554274112, -590087213099486240, 1731617521198228201, -7031770699223110435, 6345824443183620273, -1158643353046066068, -5088506723887013902, 7004692136269198833, -4801994105354174218, -1139591689480239919, -7536989687279523230, 653730280279482324, 2266266060915437833, 1116074990291067442, -8505750634409900517, -2363550978036374932, -1920665522716216101, -6149604829752028981, 4268910061868477397, 3864117278607040209, -3393529723663224702, -1349802985748274718, 93648200371932953, -5180064959709662785, 6823044427239722776, 466052328506787131, 786198175648598069, -4415294347052607226, -2418584559976045949, 2197811843023958144, 3409774521484551442, -5499569258354940389, -6581154505329186935, -2282242210238490090, -3516028069556052379, -7788797533030578859, 8811029574128479042, 3362442742215371427, 775675346781609075, -3851052180928103416, -8989752041394759137, -6983205634180134855, 7054473203930685142, -5834512731394680707, -8587820035414120249, -3662809639324301837, -2526398064642330614, -3856459619789631971, 3119330676832485702, 475620189701164422, 963556106336498173, -4754047854807057277, -4134384754399925829, -3794583699909669979, 4682756819670635227, -4409681613351610909, -1191795678559387679, 4319438238521611814, 4574722758231182105, 8798346570272557511, 7313419078030261279, -6314282222406865375, -4840392909179878201, 6890958482691413567, 6375225765268381850, 4558621019946676980, 4053978933504982605, 4545727990122385924, -8881984744621512625, -1358923936374017411, 1342770741421500532, -8936700764061843144, -7777859584248527429, 7735817492926904386, 2472710983072558644, -1679715501159433639, -1967127038178173440, -9161132733927957752, 8176068928009249960, 4360792144137343181, -3298480579570381570, 4841230050211341132, 7199888789385761103, 4893345732810791945, -2631728530608567695, -3609805757909134512, 6641454744828635894, -2364954923122503374, -8733301734728329637, 132081904048840244, 204189144194811537, 7977570041399323479, 916584468359933545, 6695671037982215901, -6994460039991747435, 1048907253526961166, 721836102127933108, -2655169267966031182, -6252899828872535464, -5377497396095027254, -2684675430031390567, -3765393437485589703, -6008934693491470625, 3260239334886800762, -135807347314426258, 8364872121633812061, -5118675692673009484, 2524084046673289018, 9110266802420645626, 6094209367823835881, -4583873382306519230, -6438628186724493876, 8559189711785167551, -2553191511015974903, -7996089502220018258, 4503386366821021414, 4609866496529010316],
            hash: 5142833061194772888,
            tiles: "-405,35,77:;-403,41,74:;-381,34,4:;-379,33,90:;-372,34,114:;-361,41,57:;-328,41,57:;-317,40,71:;",
            spawned: &["ChestMinecartEntity -421.5 34.5 47.5", "ChestMinecartEntity -420.5 40.5 70.5", "ChestMinecartEntity -396.5 36.5 94.5", "ChestMinecartEntity -382.5 34.5 149.5", "ChestMinecartEntity -385.5 34.5 144.5", "ChestMinecartEntity -351.5 31.5 64.5", "ChestMinecartEntity -340.5 41.5 62.5"],
            carts: &["4=361:0*4 9=329:0*1 12=362:0*3 22=263:0*8 23=266:0*1", "5=265:0*1 7=266:0*3 24=297:0*3", "3=265:0*1 8=265:0*5 9=329:0*1 24=351:4*9", "4=331:0*4 10=66:0*8 11=362:0*4 20=265:0*2", "0=263:0*4 5=362:0*3 7=265:0*4 19=265:0*2", "1=297:0*3 9=266:0*3 11=297:0*2 25=329:0*1", "0=361:0*4 13=263:0*7 24=297:0*2 26=361:0*2"],
        },
        Case {
            seed: 12345,
            chunk: (28, 29),
            longs: &[-7795941711651055250, 8213303527501090610, -7567386188110872182, 6906776970072709179, 8560457764649393966, 7556467468048155380, 8762689174501219863, 3315071613966828367, 3027660076948088566, -8624294629806730540, -5077589962967565661, -1734616459667766309, -667838691785882750, -2269232094159895536, 3561187750309618433, -4201271206016387393, -7959276245012774583, -987702574293833549, 1449163454020795281, 864909837191013213, 4040511462073073845, -3666135915091420062, 533809758997897300, -8665775289208540805, 4784841953022359329, -965705739350770278, -2040680885329647457, 8216168583088742129, -8092986902220052105, -152351620427771488, 6051125027127844460, -8432370099249335770, -521392064732517775, 9072794425445302316, 446282553648111681, 1328654930354354069, 6678848631476443578, 8574596823513520115, -3064138013212858671, -8149885678051269660, -2308570140987881255, -3589153194988399992, -6875041151856711455, -428742510155396159, 7914691195924748603, -8453133996746628721, -6382364881898807772, 6431042688922737607, 6388661859907290570, -8701526192623932632, 3571395024397612092, 1519207650166022472, -1448869917372091439, 834296140401369285, -643904633771688580, 6647048000481557029, 5807560791769905986, 840707706967956737, 1600964040172902119, -117193558438101572, -8533942784115182179, 2886673826882208202, -8427734106307282030, -5673654468500716749, -9078662933651789006, 3763003951861180431, 5223673390764759989, -1972025149986918161, 2853311949189504537, -6965436207044231935, -7361694474177378455, -7826901963527834093, -2738786513597023133, -4529494733164689579, 1210831310236389788, -2378853398013825265, -4473317091953054424, -7502757617574470107, -1625732013984313538, -6602817529060734994, -4550485017990227024, -7381875519274361482, 5022855443423630667, 46056845736373816, -8119004360483406705, -4981845095624652523, 1736003329664581961, -4733128753839744103, -7036724312017596417, 8761002985204667838, 8849452439686105318, -8031067440205383396, -8839075787245469099, 4183501805778329340, -8366935306270215868, -7232738489628016098, 6238290542006824512, -5918889852708075194, 3246045483377424835, -4965398083515762339, 305913998409690440, 1343371145059762040, -2987215980057382807, -7997089356615650777, -918577095539564439, -6053825381279554244, -603870479861976822, 3288514959021879427, -5805714234092961238, -6926091860222415928, -6127495347143087201, 6382414555599993532, -777991367152981212, -674042800632816896, 1005275427949819052, 4086167627251296625, 1247050830108377034, 934061025960053285, 1927013139251015517, 687976491385520388, -2888807899338791145, -3873756883832767001, -4076355617921275100, -837319279867491142, -6346348981791032919, 2660393192699592733, 530109318319490992, -7665374252652290219, 5859068644169531242, -5270660709059258823, -6703098924486701211, 6026041188079294955, -8326902396957388697, -7932496422986480083, 1113379164852248352, 5104807697992782247, -3569353533655390000, -3894049295253620409, -3829249523577096774, 4808793936442560909, 3810625081920144732, -1493151455022560299, 1524552720564254079, 2145698022616771749, 2099154283236078197, -8127964404299778477, 4907833058752460282, 395614021097881395, 742961948443916545, 2658128847226640404, -5484475239336412229, -340541271410597644, 1193684988872670396, 6952571294336172909, 8413240737534719763, 2269838600123501853],
            hash: 876502648550365236,
            tiles: "",
            spawned: &["ChestMinecartEntity 423.5 30.5 425.5", "ChestMinecartEntity 431.5 35.5 489.5"],
            carts: &["16=265:0*2 19=297:0*3 21=361:0*4", "11=266:0*2 17=265:0*1 19=263:0*4"],
        },
        Case {
            seed: -4172144997902289642,
            chunk: (-14, 31),
            longs: &[1207975871167932200, -5901077546192750826, -3728125410348201738, 5997580921176642700, 2423512329831039505, 7689845378583797627, -3063900549178921462, -9085277015783650445, 6958250811491114232, 910434600534537313, 8301439459982960175, 5557646099694542227, 1159655401491769541, 4467821348512073090, 7900192473596243379, -1801701067503243389, -1176062935408831820, 1683676847359863076, -3998004798201625450, -6172935383416999141, 5587890799990272122, 3843419019556174590, -275501309573359869, -1556764024072365670, 1382900499740303356, -1095884744105268768, -7218122752379813641, 3652425520955777360, 8952547630793251676, 5285727353674609042, 6536010841448895567, 7571885352570807273, -8292090571462872364, 5368489600078335975, -907612267802686896, -5652935862182121034, -4098675898186266337, -7983511719332564176, 3737928383171363812, 276649449961657152, -5033233078422260011, 7924429844302457457, -430427783256679507, 6377375706973845866, 4643535764236580797, 3322573271481554880, 7311902335324267424, 849449501784205908, 9002605134282626655, -105771496954718079, -8438083545824033760, -8478877012021043591, 8950477668578819344, 3416146968223974307, 6783337975966781657, 3252081875058474558, -8516182748289489588, 992744677075634798, -3843737864743374869, -5390618897114107355, 6842889973967633220, -1529982229724812360, -6923808851674169018, 1869136288519582198, -4857660034511035594, -1575381600350999639, -8075775043840803123, -8158575158257581274, 3613311269906754671, -7765091190190886054, -2426534142721559898, -1259462361616205206, -1908754213090156220, 8969848515187051927, 8391961483548213368, 444561947663813711, -4143152112837733506, -4277639548406607737, 6939745753545298939, 8463084365243245941, 165665301665708813, 3195915699461443548, 3816079655651228261, 2583490887169264211, -9208607486604494749, -2234722540009399694, 2930217195450036136, -4714973965763259372, 6142264171433617511, 428178995434023786, -8927037411760255439, -8183543338911430674, -5861374742759939367, 5947090870004540443, -4666806000641276886, -1889344613145104600, 5766142841136524936, 3713156727346546377, 3531939755490702980, 8721346986195777778, -4451650605456538666, -1355450953898918979, 8458794703706873267, 9147028062099362921, 6731182394203879050, -9013020490059602945, -2568678004413442485, 1734353437502407535, 9049337403053379615, 2019443264656275900, -3003106076506382472, 7803581311276727874, -5740865696599743418, -5272687868362257093, 7757880623950040817, -8765909780213640325, 7213336280282600503, 65071756682157186, -7125338822647939526, -1161315069979158383, -4047156233433962712, 8538235185216134810, -7610734262229326705, -6380850666772861549, -3884268865508695203, -4992795812422072223, -7226726307167465919, -2337649115657793212, -9210036206974215633, -3096996741766128667, 7499897703445283251, 5291817833716470613],
            hash: 1311792930066554529,
            tiles: "-285,30,495:;-255,34,493:;-243,40,526:;-218,35,491:;-217,35,541:;-194,31,494:;-177,22,470:;",
            spawned: &["ChestMinecartEntity -300.5 31.5 479.5", "ChestMinecartEntity -241.5 39.5 509.5", "ChestMinecartEntity -197.5 35.5 544.5"],
            carts: &["15=361:0*2 18=362:0*2 19=264:0*1 21=66:0*7", "0=263:0*7 5=265:0*1 15=351:4*5 17=265:0*3", "11=331:0*5 16=297:0*3 21=263:0*4"],
        },
        Case {
            seed: -4172144997902289642,
            chunk: (-32, 7),
            longs: &[1186454533771698277, 1136773107021103822, -3589003566405760941, 2308970111906320393, 4848250269418264062, -472277504645936158, 3966527191703354829, 2619124954596480976, 597630001397768880, 4346914904547412976, -6620746188501889401, -1825045118015801367, -3093087966781334144, 3636414215131993710, -7459674606226934825, 706461179331408056, -1731072754202424088, 2012488748603178707, 1330054502611713520, -4910752872236037854, -28352125387725138, 7739026069771850740, 2700536317668946079, -58780476089831094, 8558258601625103004, 3806846422213969639, 2599981374502991437, -6401025052854399062, -5892390747582821203, 1334864471718714883, 3344257199712336739, 2158754881080138245, -6907471062638377503, 5938923331364777661, -8677023799195361585, 6654763195441682936, -1141213177995098609, -3498183842187687466, 6862683662316730764, -4930861695724691427, 1289192796400225479, -246071445611381103, 4163049455128192877, 3662142811877957154, 3710058112953101774, -686811657250671686, -1548077221167468750, -8915144348861085654, 781690696185572855, 6722306141468950938, 8134200655900573781, 616169346910205634, 8022583456953985100, 7058717971585751421, -8700432136796590438, -3438464205095881780, -4987186614399366552, -8693501208359929493, -8640773524983884903, 8474819701072037252, -3201604755407753310, -2359489504548112165, 8698873719802332173, -1354795829871826348, 6019191911238119918, -4199967888045625439, 482551938950678875, 1369314181025017455, -5867108888916115468, 7452755375032705792, 637719613932334060, 8127051862581839010],
            hash: -1659907162601616787,
            tiles: "-489,17,146:;-485,18,119:;-482,23,148:;",
            spawned: &["ChestMinecartEntity -502.5 22.5 149.5", "ChestMinecartEntity -491.5 17.5 151.5"],
            carts: &["2=362:0*2 8=263:0*3 17=257:0*1 18=361:0*2 20=331:0*9", "4=265:0*4 5=297:0*1 8=266:0*2 19=361:0*3 24=297:0*2"],
        },
    ];
}
