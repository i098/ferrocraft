//! Shared piece code: vanilla 1.8.9 `StructureBoundingBox`, `EnumFacing` (horizontal) and the
//! `StructureComponent` helpers every structure piece uses.

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::{loot, Blocks};
use crate::server::JavaRandom;

pub(super) const AIR: u16 = 0;

/// `StructureBoundingBox`; all bounds inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BBox {
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
}

impl BBox {
    pub const fn new(
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
    ) -> Self {
        Self {
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        }
    }

    /// `getNewBoundingBox`: the box that grows by every `expandTo`.
    pub const fn empty() -> Self {
        Self::new(i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN)
    }

    /// The 4-int constructor: a column box from y 1 to 512.
    pub const fn xz(min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> Self {
        Self::new(min_x, 1, min_z, max_x, 512, max_z)
    }

    /// `func_175897_a` (`getComponentToAddBoundingBox`): a box of size `s` at offset `o` from
    /// `p`, turned to `facing`.
    pub fn rotated(p: [i32; 3], o: [i32; 3], s: [i32; 3], facing: Facing) -> Self {
        let ([x, y, z], [ox, oy, oz], [sx, sy, sz]) = (p, o, s);
        match facing {
            Facing::North => Self::new(
                x + ox,
                y + oy,
                z - sz + 1 + oz,
                x + sx - 1 + ox,
                y + sy - 1 + oy,
                z + oz,
            ),
            Facing::South => Self::new(
                x + ox,
                y + oy,
                z + oz,
                x + sx - 1 + ox,
                y + sy - 1 + oy,
                z + sz - 1 + oz,
            ),
            Facing::West => Self::new(
                x - sz + 1 + oz,
                y + oy,
                z + ox,
                x + oz,
                y + sy - 1 + oy,
                z + sx - 1 + ox,
            ),
            Facing::East => Self::new(
                x + oz,
                y + oy,
                z + ox,
                x + sz - 1 + oz,
                y + sy - 1 + oy,
                z + sx - 1 + ox,
            ),
        }
    }

    /// `func_175899_a`: the box spanned by two corners in any order.
    pub fn corners(a: [i32; 3], b: [i32; 3]) -> Self {
        Self::new(
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].min(b[2]),
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].max(b[2]),
        )
    }

    pub fn intersects(&self, o: &Self) -> bool {
        self.max_x >= o.min_x
            && self.min_x <= o.max_x
            && self.max_z >= o.min_z
            && self.min_z <= o.max_z
            && self.max_y >= o.min_y
            && self.min_y <= o.max_y
    }

    pub fn intersects_xz(&self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> bool {
        self.max_x >= min_x && self.min_x <= max_x && self.max_z >= min_z && self.min_z <= max_z
    }

    /// `expandTo`.
    pub fn encompass(&mut self, o: &Self) {
        self.min_x = self.min_x.min(o.min_x);
        self.min_y = self.min_y.min(o.min_y);
        self.min_z = self.min_z.min(o.min_z);
        self.max_x = self.max_x.max(o.max_x);
        self.max_y = self.max_y.max(o.max_y);
        self.max_z = self.max_z.max(o.max_z);
    }

    /// `offset`.
    pub fn shift(&mut self, dx: i32, dy: i32, dz: i32) {
        self.min_x += dx;
        self.min_y += dy;
        self.min_z += dz;
        self.max_x += dx;
        self.max_y += dy;
        self.max_z += dz;
    }

    /// `isVecInside`.
    pub fn contains(&self, [x, y, z]: [i32; 3]) -> bool {
        x >= self.min_x
            && x <= self.max_x
            && z >= self.min_z
            && z <= self.max_z
            && y >= self.min_y
            && y <= self.max_y
    }

    pub fn len_x(&self) -> i32 {
        self.max_x - self.min_x + 1
    }

    pub fn len_y(&self) -> i32 {
        self.max_y - self.min_y + 1
    }

    pub fn len_z(&self) -> i32 {
        self.max_z - self.min_z + 1
    }
}

/// A horizontal `EnumFacing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Facing {
    North,
    South,
    West,
    East,
}

impl Facing {
    /// `EnumFacing.Plane.HORIZONTAL.random`: one `nextInt(4)` over `{N, E, S, W}`.
    pub fn random(r: &mut JavaRandom) -> Self {
        [Self::North, Self::East, Self::South, Self::West][r.next_int(4) as usize]
    }

    /// `getHorizontalIndex`: S 0, W 1, N 2, E 3.
    pub fn horizontal(self) -> i32 {
        match self {
            Self::South => 0,
            Self::West => 1,
            Self::North => 2,
            Self::East => 3,
        }
    }

    /// `getHorizontal`.
    pub fn from_horizontal(i: i32) -> Self {
        [Self::South, Self::West, Self::North, Self::East][(i & 3) as usize]
    }

    /// `getIndex`: N 2, S 3, W 4, E 5.
    pub fn index(self) -> i32 {
        match self {
            Self::North => 2,
            Self::South => 3,
            Self::West => 4,
            Self::East => 5,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    /// `rotateY`: clockwise seen from above.
    pub fn cw(self) -> Self {
        match self {
            Self::North => Self::East,
            Self::East => Self::South,
            Self::South => Self::West,
            Self::West => Self::North,
        }
    }

    /// `rotateYCCW`.
    pub fn ccw(self) -> Self {
        self.cw().opposite()
    }

    /// `getFrontOffsetX`, `getFrontOffsetZ`.
    pub fn offset(self) -> (i32, i32) {
        match self {
            Self::North => (0, -1),
            Self::South => (0, 1),
            Self::West => (-1, 0),
            Self::East => (1, 0),
        }
    }
}

/// The fields of `StructureComponent`: `boundingBox`, `coordBaseMode` and `componentType`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Base {
    pub bb: BBox,
    pub facing: Option<Facing>,
    pub depth: i32,
}

/// `findIntersecting`: the first piece of `pieces` whose box intersects `bb`.
pub(super) fn find_intersecting<'a, T>(
    pieces: &'a [T],
    bb: &BBox,
    base: impl Fn(&T) -> &Base,
) -> Option<&'a T> {
    pieces.iter().find(|p| base(p).bb.intersects(bb))
}

/// `Material.isLiquid` of a state.
pub(super) fn liquid(state: u16) -> bool {
    matches!(state >> 4, 8..=11)
}

impl Base {
    pub fn new(depth: i32) -> Self {
        Self {
            bb: BBox::empty(),
            facing: None,
            depth,
        }
    }

    /// `getXWithOffset`.
    pub fn x(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            Some(Facing::North | Facing::South) => self.bb.min_x + x,
            Some(Facing::West) => self.bb.max_x - z,
            Some(Facing::East) => self.bb.min_x + z,
            None => x,
        }
    }

    /// `getYWithOffset`.
    pub fn y(&self, y: i32) -> i32 {
        if self.facing.is_none() {
            y
        } else {
            y + self.bb.min_y
        }
    }

    /// `getZWithOffset`.
    pub fn z(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            Some(Facing::North) => self.bb.max_z - z,
            Some(Facing::South) => self.bb.min_z + z,
            Some(Facing::West | Facing::East) => self.bb.min_z + x,
            None => z,
        }
    }

    /// The world position of local (`x`, `y`, `z`).
    pub fn pos(&self, x: i32, y: i32, z: i32) -> [i32; 3] {
        [self.x(x, z), self.y(y), self.z(x, z)]
    }

    /// `getMetadataWithOffset`: block `id`'s `meta` turned with the piece.
    pub fn meta(&self, id: u16, meta: i32) -> i32 {
        // Row per piece facing: South, West, East. North and no facing keep `meta`.
        let f = match self.facing {
            Some(Facing::South) => 0,
            Some(Facing::West) => 1,
            Some(Facing::East) => 2,
            _ => return meta,
        };
        match id {
            66 if f == 0 => meta,
            66 => i32::from(meta != 1),
            64 | 71 | 193..=197 => [
                remap(meta, 0, &[2, 1, 0, 3]),
                (meta + 1) & 3,
                (meta + 3) & 3,
            ][f],
            67 | 53 | 114 | 109 | 128 => remap(meta, 0, &STAIRS[f]),
            // Ladders, and pistons/dispensers (`Direction.getById`: only ids 2..=5 turn).
            65 | 33 | 29 | 69 | 23 => remap(meta, 2, &INDEX[f]),
            77 => remap(meta, 1, &LEVER[f]),
            // Tripwire hooks and `BlockDirectional`: beds, cocoa, fence gates, pumpkins, diodes.
            131 | 26 | 127 | 107 | 183..=187 | 86 | 91 | 93 | 94 | 149 | 150 => {
                match DIRECTIONAL[f][(meta & 3) as usize] {
                    -1 => meta,
                    t => t,
                }
            }
            _ => meta,
        }
    }

    /// `setBlockState`: places `state` at local (`x`, `y`, `z`) when it lies in `clip`.
    pub fn set(&self, w: &mut dyn Blocks, state: u16, x: i32, y: i32, z: i32, clip: &BBox) {
        let p = self.pos(x, y, z);
        if clip.contains(p) {
            w.set(p, state);
        }
    }

    /// `getBlockStateFromPos`: air outside `clip`.
    pub fn get(&self, w: &dyn Blocks, x: i32, y: i32, z: i32, clip: &BBox) -> u16 {
        let p = self.pos(x, y, z);
        if clip.contains(p) {
            w.get(p)
        } else {
            AIR
        }
    }

    /// `fillWithAir`.
    pub fn air(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    self.set(w, AIR, x, y, z, clip);
                }
            }
        }
    }

    /// `fillWithBlocks`: `edge` on the box shell, `inside` within; `keep_air` skips air cells.
    #[allow(clippy::too_many_arguments, reason = "mirrors vanilla fillWithBlocks")]
    pub fn fill(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
        edge: u16,
        inside: u16,
        keep_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if keep_air && self.get(w, x, y, z, clip) >> 4 == 0 {
                        continue;
                    }
                    let shell = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                    self.set(w, if shell { edge } else { inside }, x, y, z, clip);
                }
            }
        }
    }

    /// `fillWithRandomizedBlocks`: `pick(rand, x, y, z, shell)` chooses each state.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors vanilla fillWithRandomizedBlocks"
    )]
    pub fn fill_random(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
        keep_air: bool,
        r: &mut JavaRandom,
        pick: &mut dyn FnMut(&mut JavaRandom, i32, i32, i32, bool) -> u16,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if keep_air && self.get(w, x, y, z, clip) >> 4 == 0 {
                        continue;
                    }
                    let shell = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                    let state = pick(r, x, y, z, shell);
                    self.set(w, state, x, y, z, clip);
                }
            }
        }
    }

    /// `func_175805_a` (`randomlyFillWithBlocks`): each cell placed when `nextFloat() <= chance`.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors vanilla randomlyFillWithBlocks"
    )]
    pub fn fill_chance(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        r: &mut JavaRandom,
        chance: f32,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
        edge: u16,
        inside: u16,
        keep_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if r.next_float() > chance || keep_air && self.get(w, x, y, z, clip) >> 4 == 0 {
                        continue;
                    }
                    let shell = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                    self.set(w, if shell { edge } else { inside }, x, y, z, clip);
                }
            }
        }
    }

    /// `randomlyPlaceBlock`.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors vanilla randomlyPlaceBlock"
    )]
    pub fn place_chance(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        r: &mut JavaRandom,
        chance: f32,
        x: i32,
        y: i32,
        z: i32,
        state: u16,
    ) {
        if r.next_float() < chance {
            self.set(w, state, x, y, z, clip);
        }
    }

    /// `randomlyRareFillWithBlocks`: the half ellipsoid in the box.
    pub fn ellipsoid(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
        state: u16,
        keep_air: bool,
    ) {
        let fx = (x1 - x0 + 1) as f32;
        let fy = (y1 - y0 + 1) as f32;
        let fz = (z1 - z0 + 1) as f32;
        let cx = x0 as f32 + fx / 2.0;
        let cz = z0 as f32 + fz / 2.0;
        for y in y0..=y1 {
            let dy = (y - y0) as f32 / fy;
            for x in x0..=x1 {
                let dx = (x as f32 - cx) / (fx * 0.5);
                for z in z0..=z1 {
                    let dz = (z as f32 - cz) / (fz * 0.5);
                    if keep_air && self.get(w, x, y, z, clip) >> 4 == 0 {
                        continue;
                    }
                    if dx * dx + dy * dy + dz * dz <= 1.05 {
                        self.set(w, state, x, y, z, clip);
                    }
                }
            }
        }
    }

    /// `clearCurrentPositionBlocksUpwards`.
    pub fn clear_up(&self, w: &mut dyn Blocks, x: i32, y: i32, z: i32, clip: &BBox) {
        let mut p = self.pos(x, y, z);
        if !clip.contains(p) {
            return;
        }
        while w.get(p) >> 4 != 0 && p[1] < 255 {
            w.set(p, AIR);
            p[1] += 1;
        }
    }

    /// `replaceAirAndLiquidDownwards`.
    pub fn fill_down(&self, w: &mut dyn Blocks, state: u16, x: i32, y: i32, z: i32, clip: &BBox) {
        let mut p = self.pos(x, y, z);
        if !clip.contains(p) {
            return;
        }
        while (w.get(p) >> 4 == 0 || liquid(w.get(p))) && p[1] > 1 {
            w.set(p, state);
            p[1] -= 1;
        }
    }

    /// `isLiquidInStructureBoundingBox`: liquid on a face of the piece box grown by one,
    /// clipped to `clip`.
    pub fn touches_liquid(&self, w: &dyn Blocks, clip: &BBox) -> bool {
        let b = &self.bb;
        let x0 = (b.min_x - 1).max(clip.min_x);
        let y0 = (b.min_y - 1).max(clip.min_y);
        let z0 = (b.min_z - 1).max(clip.min_z);
        let x1 = (b.max_x + 1).min(clip.max_x);
        let y1 = (b.max_y + 1).min(clip.max_y);
        let z1 = (b.max_z + 1).min(clip.max_z);
        for x in x0..=x1 {
            for z in z0..=z1 {
                if liquid(w.get([x, y0, z])) || liquid(w.get([x, y1, z])) {
                    return true;
                }
            }
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                if liquid(w.get([x, y, z0])) || liquid(w.get([x, y, z1])) {
                    return true;
                }
            }
        }
        for z in z0..=z1 {
            for y in y0..=y1 {
                if liquid(w.get([x0, y, z])) || liquid(w.get([x1, y, z])) {
                    return true;
                }
            }
        }
        false
    }

    /// `generateChestContents`: a chest at local (`x`, `y`, `z`) turned like `BlockChest.correctFacing`,
    /// filled with `count` draws from `table`. False when outside `clip` or a chest is there.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors vanilla generateChestContents"
    )]
    pub fn chest(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        r: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        table: &[loot::Entry],
        count: i32,
    ) -> bool {
        let p = self.pos(x, y, z);
        if !clip.contains(p) || w.get(p) >> 4 == 54 {
            return false;
        }
        w.set(p, 54 << 4 | chest_facing(w, p));
        let items = loot::fill(r, table, 27, count);
        w.set_tile(p, container("Chest", p, items));
        true
    }

    /// `generateDispenserContents`: `meta` is turned with the piece first.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors vanilla generateDispenserContents"
    )]
    pub fn dispenser(
        &self,
        w: &mut dyn Blocks,
        clip: &BBox,
        r: &mut JavaRandom,
        [x, y, z]: [i32; 3],
        meta: i32,
        table: &[loot::Entry],
        count: i32,
    ) -> bool {
        let p = self.pos(x, y, z);
        if !clip.contains(p) || w.get(p) >> 4 == 23 {
            return false;
        }
        w.set(p, 23 << 4 | self.meta(23, meta) as u16);
        let items = loot::fill(r, table, 9, count);
        w.set_tile(p, container("Trap", p, items));
        true
    }

    /// `placeDoorCurrentPosition`: an oak door facing `facing.rotateYCCW()`, both halves.
    pub fn door(&self, w: &mut dyn Blocks, clip: &BBox, x: i32, y: i32, z: i32, facing: Facing) {
        let p = self.pos(x, y, z);
        if clip.contains(p) {
            place_door(w, p, facing.ccw(), 64);
        }
    }
}

/// `ItemDoor.placeDoor`: the hinge goes right when only the left side has a door or the right
/// side has more full blocks.
/// shortcut: opaque cubes stand in for `isFullCube` (glass, leaves, ice differ); exact enough
/// next to structure walls.
pub(super) fn place_door(w: &mut dyn Blocks, [x, y, z]: [i32; 3], facing: Facing, id: u16) {
    let full = |p: [i32; 3]| crate::dig::opaque_cube(w.get(p) >> 4);
    let side = |f: Facing| {
        let (ox, oz) = f.offset();
        let (a, b) = ([x + ox, y, z + oz], [x + ox, y + 1, z + oz]);
        (
            i32::from(full(a)) + i32::from(full(b)),
            w.get(a) >> 4 == id || w.get(b) >> 4 == id,
        )
    };
    let (right_full, right_door) = side(facing.cw());
    let (left_full, left_door) = side(facing.ccw());
    let hinge_right = left_door && !right_door || right_full > left_full;
    w.set([x, y, z], id << 4 | facing.cw().horizontal() as u16);
    w.set([x, y + 1, z], id << 4 | 8 | u16::from(hinge_right));
}

/// `BlockChest.correctFacing` of a chest placed facing north: away from its one full neighbour,
/// else turned off full blocks in front.
fn chest_facing(w: &dyn Blocks, [x, y, z]: [i32; 3]) -> u16 {
    let at = |f: Facing| {
        let (ox, oz) = f.offset();
        w.get([x + ox, y, z + oz]) >> 4
    };
    let full = |f: Facing| crate::dig::opaque_cube(at(f));
    let mut one = None;
    for f in [Facing::North, Facing::East, Facing::South, Facing::West] {
        if at(f) == 54 {
            return Facing::North.index() as u16;
        }
        if full(f) {
            if one.is_some() {
                one = None;
                break;
            }
            one = Some(f);
        }
    }
    if let Some(f) = one {
        return f.opposite().index() as u16;
    }
    let mut f = Facing::North;
    if full(f) {
        f = f.opposite();
    }
    if full(f) {
        f = f.cw();
    }
    if full(f) {
        f = f.opposite();
    }
    f.index() as u16
}

/// The start of a tile entity's NBT: its `id`, `x`, `y` and `z`.
pub(super) fn tile(id: &str, [x, y, z]: [i32; 3]) -> Compound {
    vec![
        ("id".into(), Tag::String(id.into())),
        ("x".into(), Tag::Int(x)),
        ("y".into(), Tag::Int(y)),
        ("z".into(), Tag::Int(z)),
    ]
}

/// The tile entity NBT of a container: `id` (`Chest`, `Trap`), position and `Items`.
pub(super) fn container(id: &str, p: [i32; 3], items: Vec<Tag>) -> Compound {
    let mut t = tile(id, p);
    t.push(("Items".into(), Tag::List(items)));
    t
}

/// `World.getTopSolidOrLiquidBlock`: above the top block that blocks movement and is no leaves.
pub(super) fn top(w: &dyn Blocks, x: i32, z: i32) -> i32 {
    (0..256)
        .rev()
        .find(|&y| {
            let id = w.get([x, y, z]) >> 4;
            crate::shape::blocks_movement(id) && !matches!(id, 18 | 161)
        })
        .map_or(0, |y| y + 1)
}

/// `meta` through `table` (starting at meta `base`); metas outside it stay.
fn remap(meta: i32, base: i32, table: &[i32]) -> i32 {
    usize::try_from(meta - base)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or(meta)
}

/// `getMetadataWithOffset` turn tables, rows South, West, East (see `Base::meta`).
const STAIRS: [[i32; 4]; 3] = [[0, 1, 3, 2], [2, 3, 0, 1], [2, 3, 1, 0]];
/// Direction indexes 2 N, 3 S, 4 W, 5 E.
const INDEX: [[i32; 4]; 3] = [[3, 2, 4, 5], [4, 5, 2, 3], [5, 4, 2, 3]];
/// Lever metas 1..=4.
const LEVER: [[i32; 4]; 3] = [[1, 2, 4, 3], [4, 3, 1, 2], [4, 3, 2, 1]];
/// By horizontal index (S, W, N, E); -1 keeps the whole `meta`.
const DIRECTIONAL: [[i32; 4]; 3] = [[2, -1, 0, -1], [3, 2, 1, 0], [1, 2, 3, 0]];
