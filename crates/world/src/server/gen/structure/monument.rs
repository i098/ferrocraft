//! Ocean monuments, ported from vanilla 1.8.9 `StructureOceanMonument` and
//! `StructureOceanMonumentPieces`.

use std::collections::HashSet;

use ferrocraft_protocol::nbt::Tag;

use super::{
    piece::{BBox, Base, Facing, AIR},
    Blocks,
};
use crate::server::JavaRandom;

const PRISMARINE: u16 = 168 << 4;
const PRISMARINE_BRICKS: u16 = 168 << 4 | 1;
const DARK_PRISMARINE: u16 = 168 << 4 | 2;
/// Vanilla's second name for the bricks, kept so the ported calls read like the source.
const PRISMARINE2: u16 = PRISMARINE_BRICKS;
const SEA_LANTERN: u16 = 169 << 4;
const WATER: u16 = 9 << 4;
const GOLD: u16 = 41 << 4;
const WET_SPONGE: u16 = 19 << 4 | 1;

/// `EnumFacing` indexes of the six room neighbours.
const DOWN: usize = 0;
const UP: usize = 1;
const NORTH: usize = 2;
const SOUTH: usize = 3;
const WEST: usize = 4;
const EAST: usize = 5;
/// The offsets (x, y, z) of the six directions, by index.
const OFFSETS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];
/// No room: vanilla's `null` neighbour.
const NONE: usize = usize::MAX;

/// The monument biomes: ocean, deep ocean, river, frozen ocean, frozen river.
const BIOMES: [u8; 5] = [0, 24, 7, 10, 11];

/// `StructureOceanMonument.canSpawnStructureAtCoords`: one monument per 32x32-chunk cell, in
/// deep ocean with only water biomes within 29 blocks.
pub(super) fn can_spawn(ctx: &super::Ctx, cx: i32, cz: i32) -> bool {
    let gx = if cx < 0 { cx - 31 } else { cx } / 32;
    let gz = if cz < 0 { cz - 31 } else { cz } / 32;
    let mut r = ctx.structure_random(gx, gz, 10_387_313);
    if cx != gx * 32 + (r.next_int(27) + r.next_int(27)) / 2
        || cz != gz * 32 + (r.next_int(27) + r.next_int(27)) / 2
    {
        return false;
    }
    let (x, z) = (cx * 16 + 8, cz * 16 + 8);
    ctx.biome_at(x, z) == 24 && ctx.biomes_viable(x, z, 29, &BIOMES)
}

/// `StructureOceanMonument.StartMonument`: the main building and the chunks already drawn.
pub(super) struct Start {
    main: Main,
    processed: HashSet<(i32, i32)>,
}

impl Start {
    /// `StartMonument.create`: its own random from the seed and chunk, not the `MapGenBase` one.
    pub fn new(ctx: &super::Ctx, cx: i32, cz: i32) -> Self {
        let mut r = JavaRandom::new(ctx.seed as u64);
        let (a, b) = (r.next_long(), r.next_long());
        let mut r = JavaRandom::new(
            (i64::from(cx).wrapping_mul(a) ^ i64::from(cz).wrapping_mul(b) ^ ctx.seed) as u64,
        );
        let facing = Facing::random(&mut r);
        Self {
            main: Main::new(&mut r, cx * 16 + 8 - 29, cz * 16 + 8 - 29, facing),
            processed: HashSet::new(),
        }
    }
}

impl super::Start for Start {
    fn bb(&self) -> BBox {
        self.main.o.bb
    }

    fn generate(
        &mut self,
        w: &mut dyn Blocks,
        r: &mut JavaRandom,
        clip: &BBox,
        chunk: (i32, i32),
    ) -> bool {
        if !self.processed.insert(chunk) {
            return false;
        }
        // The main building never fails, so it is never dropped.
        if self.main.o.bb.intersects(clip) {
            self.main.generate(w, r, clip);
        }
        true
    }
}

/// `StructureOceanMonumentPieces.RoomDefinition`: one 8x4x8 cell of the room grid.
struct Setting {
    room: i32,
    n: [usize; 6],
    p: [bool; 6],
    used: bool,
    /// `field_175963_d`: the entrance, which every room must stay connected to.
    root: bool,
    /// `field_175964_e`: the search mark of `func_175959_a`.
    mark: i32,
}

impl Setting {
    fn new(room: i32) -> Self {
        Self {
            room,
            n: [NONE; 6],
            p: [false; 6],
            used: false,
            root: false,
            mark: 0,
        }
    }

    fn count(&self) -> usize {
        self.p.iter().filter(|&&p| p).count()
    }
}

/// `setConnection`: `a`'s neighbour `d` is `b`, and `b`'s opposite neighbour is `a`.
fn link(g: &mut [Setting], a: usize, d: usize, b: usize) {
    g[a].n[d] = b;
    g[b].n[d ^ 1] = a;
}

/// `func_175959_a`: whether room `i` still reaches the entrance through open connections.
fn connected(g: &mut [Setting], i: usize, mark: i32) -> bool {
    if g[i].root {
        return true;
    }
    g[i].mark = mark;
    for d in 0..6 {
        let n = g[i].n[d];
        if n != NONE && g[i].p[d] && g[n].mark != mark && connected(g, n, mark) {
            return true;
        }
    }
    false
}

/// `getRoomIndex`.
const fn index(x: i32, y: i32, z: i32) -> i32 {
    y * 25 + z * 5 + x
}

#[derive(Clone, Copy)]
enum Kind {
    Entrance,
    Core,
    DoubleX,
    DoubleXY,
    DoubleY,
    DoubleYZ,
    DoubleZ,
    SimpleTop,
    Simple(i32),
    Wing(i32),
    Penthouse,
}

/// A monument piece; `s` is its grid cell (unused by the wings and the penthouse).
struct Room {
    o: Base,
    kind: Kind,
    s: usize,
}

impl Room {
    /// The grid constructor of `StructureOceanMonumentPieces.Piece`: `w` x `h` x `l` cells at cell `s`.
    fn grid(g: &[Setting], facing: Facing, s: usize, kind: Kind, [w, h, l]: [i32; 3]) -> Self {
        let i = g[s].room;
        let (x, z, y) = (i % 5, i / 5 % 5, i / 25);
        let mut bb = match facing {
            Facing::North | Facing::South => BBox::new(0, 0, 0, w * 8 - 1, h * 4 - 1, l * 8 - 1),
            _ => BBox::new(0, 0, 0, l * 8 - 1, h * 4 - 1, w * 8 - 1),
        };
        match facing {
            Facing::North => bb.shift(x * 8, y * 4, -(z + l) * 8 + 1),
            Facing::South => bb.shift(x * 8, y * 4, z * 8),
            Facing::West => bb.shift(-(z + l) * 8 + 1, y * 4, x * 8),
            Facing::East => bb.shift(z * 8, y * 4, x * 8),
        }
        Self {
            o: Base {
                bb,
                facing: Some(facing),
                depth: 1,
            },
            kind,
            s,
        }
    }

    fn boxed(facing: Facing, bb: BBox, kind: Kind) -> Self {
        Self {
            o: Base {
                bb,
                facing: Some(facing),
                depth: 1,
            },
            kind,
            s: NONE,
        }
    }

    fn generate(&self, g: &[Setting], w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let (o, s) = (&self.o, self.s);
        match self.kind {
            Kind::Entrance => entrance(o, g, s, w, clip),
            Kind::Core => core(o, w, clip),
            Kind::DoubleX => double_x(o, g, s, w, clip),
            Kind::DoubleXY => double_xy(o, g, s, w, clip),
            Kind::DoubleY => double_y(o, g, s, w, clip),
            Kind::DoubleYZ => double_yz(o, g, s, w, clip),
            Kind::DoubleZ => double_z(o, g, s, w, clip),
            Kind::SimpleTop => simple_top(o, g, s, w, r, clip),
            Kind::Simple(t) => simple(o, g, s, w, r, clip, t),
            Kind::Wing(t) => wing(o, w, clip, t),
            Kind::Penthouse => penthouse(o, w, clip),
        }
    }
}

/// `StructureOceanMonumentPieces.MonumentBuilding`.
struct Main {
    o: Base,
    g: Vec<Setting>,
    rooms: Vec<Room>,
}

impl Main {
    fn new(r: &mut JavaRandom, x: i32, z: i32, facing: Facing) -> Self {
        let o = Base {
            bb: BBox::new(x, 39, z, x + 57, 61, z + 57),
            facing: Some(facing),
            depth: 0,
        };
        let (mut g, order, entrance, core) = rooms(r);
        g[entrance].used = true;
        let mut rooms = vec![
            Room::grid(&g, facing, entrance, Kind::Entrance, [1, 1, 1]),
            Room::grid(&g, facing, core, Kind::Core, [2, 2, 2]),
        ];
        for s in order {
            if g[s].used || g[s].room >= 75 {
                continue;
            }
            rooms.push(fit(&mut g, facing, s, r));
        }
        let (dx, dy, dz) = (o.x(9, 22), o.bb.min_y, o.z(9, 22));
        for room in &mut rooms {
            room.o.bb.shift(dx, dy, dz);
        }
        let wing0 = BBox::corners(o.pos(1, 1, 1), o.pos(23, 8, 21));
        let wing1 = BBox::corners(o.pos(34, 1, 1), o.pos(56, 8, 21));
        let top = BBox::corners(o.pos(22, 13, 22), o.pos(35, 17, 35));
        let t = r.next_int_unbounded();
        rooms.push(Room::boxed(facing, wing0, Kind::Wing(t & 1)));
        rooms.push(Room::boxed(
            facing,
            wing1,
            Kind::Wing(t.wrapping_add(1) & 1),
        ));
        rooms.push(Room::boxed(facing, top, Kind::Penthouse));
        Self { o, g, rooms }
    }

    fn generate(&self, w: &mut dyn Blocks, r: &mut JavaRandom, clip: &BBox) {
        let o = &self.o;
        let top = 64 - o.bb.min_y;
        air_water(o, w, clip, [0, 0, 0], [58, top, 58]);
        main_wing(o, w, clip, false, 0);
        main_wing(o, w, clip, true, 33);
        main_9245(o, w, clip);
        main_9246(o, w, clip);
        main_9247(o, w, clip);
        main_9248(o, w, clip);
        main_9249(o, w, clip);
        main_9250(o, w, clip);
        for i in 0..7 {
            let mut j = 0;
            while j < 7 {
                if j == 0 && i == 3 {
                    j = 6;
                }
                let (x, z) = (i * 9, j * 9);
                for a in 0..4 {
                    for b in 0..4 {
                        o.set(w, PRISMARINE_BRICKS, x + a, 0, z + b, clip);
                        o.fill_down(w, PRISMARINE_BRICKS, x + a, -1, z + b, clip);
                    }
                }
                j += if i == 0 || i == 6 { 1 } else { 6 };
            }
        }
        for i in 0..5 {
            air_water(o, w, clip, [-1 - i, i * 2, -1 - i], [-1 - i, 23, 58 + i]);
            air_water(o, w, clip, [58 + i, i * 2, -1 - i], [58 + i, 23, 58 + i]);
            air_water(o, w, clip, [-i, i * 2, -1 - i], [57 + i, 23, -1 - i]);
            air_water(o, w, clip, [-i, i * 2, 58 + i], [57 + i, 23, 58 + i]);
        }
        for room in &self.rooms {
            if room.o.bb.intersects(clip) {
                room.generate(&self.g, w, r, clip);
            }
        }
    }
}

/// `func_175836_a`: the room grid with random closed connections. Returns the rooms, their
/// shuffled order (then the three outer cells), the entrance cell and the core cell.
fn rooms(r: &mut JavaRandom) -> (Vec<Setting>, Vec<usize>, usize, usize) {
    let mut g = Vec::new();
    let mut grid = [NONE; 75];
    for (y, xs, zs) in [(0, 0..5, 0..4), (1, 0..5, 0..4), (2, 1..4, 0..2)] {
        for x in xs {
            for z in zs.clone() {
                let i = index(x, y, z);
                grid[i as usize] = g.len();
                g.push(Setting::new(i));
            }
        }
    }
    let entrance = grid[index(2, 0, 0) as usize];
    link_grid(&mut g, &grid);
    let mut outer = [NONE; 3];
    for (k, (room, cell, d)) in [
        (1003, index(2, 2, 0), UP),
        (1001, index(0, 1, 0), SOUTH),
        (1002, index(4, 1, 0), SOUTH),
    ]
    .into_iter()
    .enumerate()
    {
        outer[k] = g.len();
        g.push(Setting::new(room));
        link(&mut g, grid[cell as usize], d, outer[k]);
        g[outer[k]].used = true;
    }
    g[entrance].root = true;
    let core = grid[index(r.next_int(4), 0, 2) as usize];
    let (e, n) = (g[core].n[EAST], g[core].n[NORTH]);
    let en = g[e].n[NORTH];
    for s in [
        core,
        e,
        n,
        en,
        g[core].n[UP],
        g[e].n[UP],
        g[n].n[UP],
        g[en].n[UP],
    ] {
        g[s].used = true;
    }
    let mut order: Vec<usize> = grid.iter().copied().filter(|&s| s != NONE).collect();
    for &s in &order {
        g[s].p = g[s].n.map(|n| n != NONE);
    }
    g[outer[0]].p = g[outer[0]].n.map(|n| n != NONE);
    // `Collections.shuffle`.
    for i in (1..order.len()).rev() {
        order.swap(i, r.next_int(i as i32 + 1) as usize);
    }
    close_connections(&mut g, &order, r);
    order.extend(outer);
    (g, order, entrance, core)
}

/// Links every grid room to its neighbours.
fn link_grid(g: &mut [Setting], grid: &[usize; 75]) {
    for x in 0..5 {
        for z in 0..5 {
            for y in 0..3 {
                let a = grid[index(x, y, z) as usize];
                if a == NONE {
                    continue;
                }
                for (d, &(ox, oy, oz)) in OFFSETS.iter().enumerate() {
                    let (nx, ny, nz) = (x + ox, y + oy, z + oz);
                    if !(0..5).contains(&nx) || !(0..5).contains(&nz) || !(0..3).contains(&ny) {
                        continue;
                    }
                    let b = grid[index(nx, ny, nz) as usize];
                    if b == NONE {
                        continue;
                    }
                    // Vanilla links a z neighbour under the opposite direction.
                    link(g, a, if nz == z { d } else { d ^ 1 }, b);
                }
            }
        }
    }
}

/// The random closing of up to two connections per room, keeping all rooms reachable.
fn close_connections(g: &mut [Setting], order: &[usize], r: &mut JavaRandom) {
    let mut mark = 1;
    for &s in order {
        mark = close_two(g, s, mark, r);
    }
}

/// Up to two closed connections of room `s` in five tries; returns the next search mark.
fn close_two(g: &mut [Setting], s: usize, mut mark: i32, r: &mut JavaRandom) -> i32 {
    let mut closed = 0;
    let mut tries = 0;
    while closed < 2 && tries < 5 {
        tries += 1;
        let d = r.next_int(6) as usize;
        if !g[s].p[d] {
            continue;
        }
        let n = g[s].n[d];
        g[s].p[d] = false;
        g[n].p[d ^ 1] = false;
        // `func_175959_a(n9++) && ...(n9++)`: the second mark is drawn only when needed.
        let mut ok = connected(g, s, mark);
        mark += 1;
        if ok {
            ok = connected(g, n, mark);
            mark += 1;
        }
        if ok {
            closed += 1;
        } else {
            g[s].p[d] = true;
            g[n].p[d ^ 1] = true;
        }
    }
    mark
}

/// The `MonumentRoomFitHelper`s in vanilla order: the first that fits cell `s` builds its room.
fn fit(g: &mut [Setting], facing: Facing, s: usize, r: &mut JavaRandom) -> Room {
    let (kind, size, cells) = if free_up(g, s, EAST) {
        let e = g[s].n[EAST];
        (
            Kind::DoubleXY,
            [2, 2, 1],
            vec![s, e, g[s].n[UP], g[e].n[UP]],
        )
    } else if free_up(g, s, NORTH) {
        let n = g[s].n[NORTH];
        (
            Kind::DoubleYZ,
            [1, 2, 2],
            vec![s, n, g[s].n[UP], g[n].n[UP]],
        )
    } else if free(g, s, NORTH) {
        (Kind::DoubleZ, [1, 1, 2], vec![s, g[s].n[NORTH]])
    } else if free(g, s, EAST) {
        (Kind::DoubleX, [2, 1, 1], vec![s, g[s].n[EAST]])
    } else if free(g, s, UP) {
        (Kind::DoubleY, [1, 2, 1], vec![s, g[s].n[UP]])
    } else if [WEST, EAST, NORTH, SOUTH, UP].iter().all(|&d| !g[s].p[d]) {
        (Kind::SimpleTop, [1, 1, 1], vec![s])
    } else {
        (Kind::Simple(r.next_int(3)), [1, 1, 1], vec![s])
    };
    for c in cells {
        g[c].used = true;
    }
    Room::grid(g, facing, s, kind, size)
}

/// Whether room `s` has an unused neighbour `d`.
fn free(g: &[Setting], s: usize, d: usize) -> bool {
    g[s].p[d] && !g[g[s].n[d]].used
}

/// Whether room `s`, its neighbour `d` and both rooms above them are free.
fn free_up(g: &[Setting], s: usize, d: usize) -> bool {
    free(g, s, d) && free(g, s, UP) && free(g, g[s].n[d], UP)
}

/// `func_181655_a`: air at or above sea level, water below.
fn air_water(
    o: &Base,
    w: &mut dyn Blocks,
    clip: &BBox,
    [x0, y0, z0]: [i32; 3],
    [x1, y1, z1]: [i32; 3],
) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                o.set(w, if o.y(y) >= 63 { AIR } else { WATER }, x, y, z, clip);
            }
        }
    }
}

/// `func_175819_a`: `state` over every still water block of the box.
fn water_to(
    o: &Base,
    w: &mut dyn Blocks,
    clip: &BBox,
    [x0, y0, z0]: [i32; 3],
    [x1, y1, z1]: [i32; 3],
    state: u16,
) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if o.get(w, x, y, z, clip) == WATER {
                    o.set(w, state, x, y, z, clip);
                }
            }
        }
    }
}

/// `func_175821_a`: a room floor at (`x`, `z`), with a hole pattern when `open` (a room below).
fn floor(o: &Base, w: &mut dyn Blocks, clip: &BBox, x: i32, z: i32, open: bool) {
    if open {
        o.fill(
            w,
            clip,
            [x, 0, z],
            [x + 2, 0, z + 7],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 5, 0, z],
            [x + 7, 0, z + 7],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 3, 0, z],
            [x + 4, 0, z + 2],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 3, 0, z + 5],
            [x + 4, 0, z + 7],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 3, 0, z + 2],
            [x + 4, 0, z + 2],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 3, 0, z + 5],
            [x + 4, 0, z + 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 2, 0, z + 3],
            [x + 2, 0, z + 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [x + 5, 0, z + 3],
            [x + 5, 0, z + 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    } else {
        o.fill(
            w,
            clip,
            [x, 0, z],
            [x + 7, 0, z + 7],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
}

/// `func_175818_a`: whether the turned local area (`x0`, `z0`)..(`x1`, `z1`) reaches `clip`.
fn reaches(o: &Base, clip: &BBox, x0: i32, z0: i32, x1: i32, z1: i32) -> bool {
    let (ax, az, bx, bz) = (o.x(x0, z0), o.z(x0, z0), o.x(x1, z1), o.z(x1, z1));
    clip.intersects_xz(ax.min(bx), az.min(bz), ax.max(bx), az.max(bz))
}

/// `func_175817_a`: a persistent elder guardian at local (`x`, `y`, `z`) when it lies in `clip`.
fn elder(o: &Base, w: &mut dyn Blocks, clip: &BBox, x: i32, y: i32, z: i32) {
    let [x, y, z] = o.pos(x, y, z);
    if !clip.contains([x, y, z]) {
        return;
    }
    w.spawn(vec![
        ("id".into(), Tag::String("Guardian".into())),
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
        ("Elder".into(), Tag::Byte(1)),
        ("PersistenceRequired".into(), Tag::Byte(1)),
    ]);
}

/// `EntryRoom`.
fn entrance(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [2, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 3, 0],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 2, 0],
        [1, 2, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 2, 0],
        [7, 2, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [0, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 0],
        [7, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 7],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 0],
        [2, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 0],
        [6, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    if g[s0].p[NORTH] {
        air_water(o, w, clip, [3, 1, 7], [4, 2, 7]);
    }
    if g[s0].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [1, 2, 4]);
    }
    if g[s0].p[EAST] {
        air_water(o, w, clip, [6, 1, 3], [7, 2, 4]);
    }
}

fn penthouse(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    o.fill(
        w,
        clip,
        [2, -1, 2],
        [11, -1, 11],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, -1, 0],
        [1, -1, 11],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [12, -1, 0],
        [13, -1, 11],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [2, -1, 0],
        [11, -1, 1],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [2, -1, 12],
        [11, -1, 13],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 0, 0],
        [0, 0, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [13, 0, 0],
        [13, 0, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 0, 0],
        [12, 0, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 0, 13],
        [12, 0, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    for n in (2..=11).step_by(3) {
        o.set(w, SEA_LANTERN, 0, 0, n, clip);
        o.set(w, SEA_LANTERN, 13, 0, n, clip);
        o.set(w, SEA_LANTERN, n, 0, 0, clip);
    }
    o.fill(
        w,
        clip,
        [2, 0, 3],
        [4, 0, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 0, 3],
        [11, 0, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [4, 0, 9],
        [9, 0, 11],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, PRISMARINE_BRICKS, 5, 0, 8, clip);
    o.set(w, PRISMARINE_BRICKS, 8, 0, 8, clip);
    o.set(w, PRISMARINE_BRICKS, 10, 0, 10, clip);
    o.set(w, PRISMARINE_BRICKS, 3, 0, 10, clip);
    o.fill(
        w,
        clip,
        [3, 0, 3],
        [3, 0, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 0, 3],
        [10, 0, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 0, 10],
        [7, 0, 10],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    let mut n = 3;
    for _ in 0..2 {
        for j in (2..=8).step_by(3) {
            o.fill(
                w,
                clip,
                [n, 0, j],
                [n, 2, j],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        n = 10;
    }
    o.fill(
        w,
        clip,
        [5, 0, 10],
        [5, 2, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [8, 0, 10],
        [8, 2, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, -1, 7],
        [7, -1, 8],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    air_water(o, w, clip, [6, -1, 3], [7, -1, 4]);
    elder(o, w, clip, 6, 1, 6);
}

fn wing(o: &Base, w: &mut dyn Blocks, clip: &BBox, t: i32) {
    if t == 0 {
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [10 - n, 3 - n, 20 - n],
                [12 + n, 3 - n, 20],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        o.fill(
            w,
            clip,
            [7, 0, 6],
            [15, 0, 16],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [6, 0, 6],
            [6, 3, 20],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [16, 0, 6],
            [16, 3, 20],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [7, 1, 7],
            [7, 1, 20],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [15, 1, 7],
            [15, 1, 20],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [7, 1, 6],
            [9, 3, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [13, 1, 6],
            [15, 3, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [8, 1, 7],
            [9, 1, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [13, 1, 7],
            [14, 1, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [9, 0, 5],
            [13, 0, 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [10, 0, 7],
            [12, 0, 7],
            DARK_PRISMARINE,
            DARK_PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [8, 0, 10],
            [8, 0, 12],
            DARK_PRISMARINE,
            DARK_PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [14, 0, 10],
            [14, 0, 12],
            DARK_PRISMARINE,
            DARK_PRISMARINE,
            false,
        );
        for n in (7..=18).rev().step_by(3) {
            o.set(w, SEA_LANTERN, 6, 3, n, clip);
            o.set(w, SEA_LANTERN, 16, 3, n, clip);
        }
        o.set(w, SEA_LANTERN, 10, 0, 10, clip);
        o.set(w, SEA_LANTERN, 12, 0, 10, clip);
        o.set(w, SEA_LANTERN, 10, 0, 12, clip);
        o.set(w, SEA_LANTERN, 12, 0, 12, clip);
        o.set(w, SEA_LANTERN, 8, 3, 6, clip);
        o.set(w, SEA_LANTERN, 14, 3, 6, clip);
        o.set(w, PRISMARINE_BRICKS, 4, 2, 4, clip);
        o.set(w, SEA_LANTERN, 4, 1, 4, clip);
        o.set(w, PRISMARINE_BRICKS, 4, 0, 4, clip);
        o.set(w, PRISMARINE_BRICKS, 18, 2, 4, clip);
        o.set(w, SEA_LANTERN, 18, 1, 4, clip);
        o.set(w, PRISMARINE_BRICKS, 18, 0, 4, clip);
        o.set(w, PRISMARINE_BRICKS, 4, 2, 18, clip);
        o.set(w, SEA_LANTERN, 4, 1, 18, clip);
        o.set(w, PRISMARINE_BRICKS, 4, 0, 18, clip);
        o.set(w, PRISMARINE_BRICKS, 18, 2, 18, clip);
        o.set(w, SEA_LANTERN, 18, 1, 18, clip);
        o.set(w, PRISMARINE_BRICKS, 18, 0, 18, clip);
        o.set(w, PRISMARINE_BRICKS, 9, 7, 20, clip);
        o.set(w, PRISMARINE_BRICKS, 13, 7, 20, clip);
        o.fill(
            w,
            clip,
            [6, 0, 21],
            [7, 4, 21],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [15, 0, 21],
            [16, 4, 21],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        elder(o, w, clip, 11, 2, 16);
    } else if t == 1 {
        o.fill(
            w,
            clip,
            [9, 3, 18],
            [13, 3, 20],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [9, 0, 18],
            [9, 2, 18],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [13, 0, 18],
            [13, 2, 18],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        let mut n2: i32 = 9;
        let n3: i32 = 20;
        let n4: i32 = 5;
        for _ in 0..2 {
            o.set(w, PRISMARINE_BRICKS, n2, n4 + 1, n3, clip);
            o.set(w, SEA_LANTERN, n2, n4, n3, clip);
            o.set(w, PRISMARINE_BRICKS, n2, n4 - 1, n3, clip);
            n2 = 13;
        }
        o.fill(
            w,
            clip,
            [7, 3, 7],
            [15, 3, 14],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        n2 = 10;
        for _ in 0..2 {
            o.fill(
                w,
                clip,
                [n2, 0, 10],
                [n2, 6, 10],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, 0, 12],
                [n2, 6, 12],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.set(w, SEA_LANTERN, n2, 0, 10, clip);
            o.set(w, SEA_LANTERN, n2, 0, 12, clip);
            o.set(w, SEA_LANTERN, n2, 4, 10, clip);
            o.set(w, SEA_LANTERN, n2, 4, 12, clip);
            n2 = 12;
        }
        n2 = 8;
        for _ in 0..2 {
            o.fill(
                w,
                clip,
                [n2, 0, 7],
                [n2, 2, 7],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, 0, 14],
                [n2, 2, 14],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            n2 = 14;
        }
        o.fill(
            w,
            clip,
            [8, 3, 8],
            [8, 3, 13],
            DARK_PRISMARINE,
            DARK_PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [14, 3, 8],
            [14, 3, 13],
            DARK_PRISMARINE,
            DARK_PRISMARINE,
            false,
        );
        elder(o, w, clip, 11, 5, 13);
    }
}

fn core(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    water_to(o, w, clip, [1, 8, 0], [14, 8, 14], PRISMARINE);
    let n: i32 = 7;
    let mut st: u16 = PRISMARINE_BRICKS;
    o.fill(w, clip, [0, n, 0], [0, n, 15], st, st, false);
    o.fill(w, clip, [15, n, 0], [15, n, 15], st, st, false);
    o.fill(w, clip, [1, n, 0], [15, n, 0], st, st, false);
    o.fill(w, clip, [1, n, 15], [14, n, 15], st, st, false);
    for n in 1..=6 {
        st = PRISMARINE_BRICKS;
        if n == 2 || n == 6 {
            st = PRISMARINE;
        }
        for i in (0..=15).step_by(15) {
            o.fill(w, clip, [i, n, 0], [i, n, 1], st, st, false);
            o.fill(w, clip, [i, n, 6], [i, n, 9], st, st, false);
            o.fill(w, clip, [i, n, 14], [i, n, 15], st, st, false);
        }
        o.fill(w, clip, [1, n, 0], [1, n, 0], st, st, false);
        o.fill(w, clip, [6, n, 0], [9, n, 0], st, st, false);
        o.fill(w, clip, [14, n, 0], [14, n, 0], st, st, false);
        o.fill(w, clip, [1, n, 15], [14, n, 15], st, st, false);
    }
    o.fill(
        w,
        clip,
        [6, 3, 6],
        [9, 6, 9],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(w, clip, [7, 4, 7], [8, 5, 8], GOLD, GOLD, false);
    for n in (3..=6).step_by(3) {
        for i in (6..=9).step_by(3) {
            o.set(w, SEA_LANTERN, i, n, 6, clip);
            o.set(w, SEA_LANTERN, i, n, 9, clip);
        }
    }
    o.fill(
        w,
        clip,
        [5, 1, 6],
        [5, 2, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 9],
        [5, 2, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 1, 6],
        [10, 2, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 1, 9],
        [10, 2, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 5],
        [6, 2, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 1, 5],
        [9, 2, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 10],
        [6, 2, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 1, 10],
        [9, 2, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 2, 5],
        [5, 6, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 2, 10],
        [5, 6, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 2, 5],
        [10, 6, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 2, 10],
        [10, 6, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 7, 1],
        [5, 7, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 7, 1],
        [10, 7, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 7, 9],
        [5, 7, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 7, 9],
        [10, 7, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 7, 5],
        [6, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 7, 10],
        [6, 7, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 7, 5],
        [14, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 7, 10],
        [14, 7, 10],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 1, 2],
        [2, 1, 3],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 2],
        [3, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [13, 1, 2],
        [13, 1, 3],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [12, 1, 2],
        [12, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 1, 12],
        [2, 1, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 13],
        [3, 1, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [13, 1, 12],
        [13, 1, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [12, 1, 13],
        [12, 1, 13],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
}

fn double_yz(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[NORTH];
    let ps2: usize = s0;
    let ps3: usize = g[ps].n[UP];
    let ps4: usize = g[ps2].n[UP];
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 0, 8, g[ps].p[DOWN]);
        floor(o, w, clip, 0, 0, g[ps2].p[DOWN]);
    }
    if g[ps4].n[UP] == NONE {
        water_to(o, w, clip, [1, 8, 1], [6, 8, 7], PRISMARINE);
    }
    if g[ps3].n[UP] == NONE {
        water_to(o, w, clip, [1, 8, 8], [6, 8, 14], PRISMARINE);
    }
    for n in 1..=7 {
        let mut st = PRISMARINE_BRICKS;
        if n == 2 || n == 6 {
            st = PRISMARINE;
        }
        o.fill(w, clip, [0, n, 0], [0, n, 15], st, st, false);
        o.fill(w, clip, [7, n, 0], [7, n, 15], st, st, false);
        o.fill(w, clip, [1, n, 0], [6, n, 0], st, st, false);
        o.fill(w, clip, [1, n, 15], [6, n, 15], st, st, false);
    }
    for n in 1..=7 {
        let mut st = DARK_PRISMARINE;
        if n == 2 || n == 6 {
            st = SEA_LANTERN;
        }
        o.fill(w, clip, [3, n, 7], [4, n, 8], st, st, false);
    }
    double_yz_doors(o, g, s0, w, clip);
}

fn double_yz_doors(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[NORTH];
    let ps2: usize = s0;
    let ps3: usize = g[ps].n[UP];
    let ps4: usize = g[ps2].n[UP];
    if g[ps2].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
    if g[ps2].p[EAST] {
        air_water(o, w, clip, [7, 1, 3], [7, 2, 4]);
    }
    if g[ps2].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [0, 2, 4]);
    }
    if g[ps].p[NORTH] {
        air_water(o, w, clip, [3, 1, 15], [4, 2, 15]);
    }
    if g[ps].p[WEST] {
        air_water(o, w, clip, [0, 1, 11], [0, 2, 12]);
    }
    if g[ps].p[EAST] {
        air_water(o, w, clip, [7, 1, 11], [7, 2, 12]);
    }
    if g[ps4].p[SOUTH] {
        air_water(o, w, clip, [3, 5, 0], [4, 6, 0]);
    }
    if g[ps4].p[EAST] {
        air_water(o, w, clip, [7, 5, 3], [7, 6, 4]);
        o.fill(
            w,
            clip,
            [5, 4, 2],
            [6, 4, 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [6, 1, 2],
            [6, 3, 2],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [6, 1, 5],
            [6, 3, 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[ps4].p[WEST] {
        air_water(o, w, clip, [0, 5, 3], [0, 6, 4]);
        o.fill(
            w,
            clip,
            [1, 4, 2],
            [2, 4, 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [1, 1, 2],
            [1, 3, 2],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [1, 1, 5],
            [1, 3, 5],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[ps3].p[NORTH] {
        air_water(o, w, clip, [3, 5, 15], [4, 6, 15]);
    }
    if g[ps3].p[WEST] {
        air_water(o, w, clip, [0, 5, 11], [0, 6, 12]);
        o.fill(
            w,
            clip,
            [1, 4, 10],
            [2, 4, 13],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [1, 1, 10],
            [1, 3, 10],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [1, 1, 13],
            [1, 3, 13],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[ps3].p[EAST] {
        air_water(o, w, clip, [7, 5, 11], [7, 6, 12]);
        o.fill(
            w,
            clip,
            [5, 4, 10],
            [6, 4, 13],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [6, 1, 10],
            [6, 3, 10],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [6, 1, 13],
            [6, 3, 13],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
}

fn double_xy(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[EAST];
    let ps2: usize = s0;
    let ps3: usize = g[ps2].n[UP];
    let ps4: usize = g[ps].n[UP];
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 8, 0, g[ps].p[DOWN]);
        floor(o, w, clip, 0, 0, g[ps2].p[DOWN]);
    }
    if g[ps3].n[UP] == NONE {
        water_to(o, w, clip, [1, 8, 1], [7, 8, 6], PRISMARINE);
    }
    if g[ps4].n[UP] == NONE {
        water_to(o, w, clip, [8, 8, 1], [14, 8, 6], PRISMARINE);
    }
    for i in 1..=7 {
        let mut st: u16 = PRISMARINE_BRICKS;
        if i == 2 || i == 6 {
            st = PRISMARINE;
        }
        o.fill(w, clip, [0, i, 0], [0, i, 7], st, st, false);
        o.fill(w, clip, [15, i, 0], [15, i, 7], st, st, false);
        o.fill(w, clip, [1, i, 0], [15, i, 0], st, st, false);
        o.fill(w, clip, [1, i, 7], [14, i, 7], st, st, false);
    }
    o.fill(
        w,
        clip,
        [2, 1, 3],
        [2, 7, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 2],
        [4, 7, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 5],
        [4, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [13, 1, 3],
        [13, 7, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [11, 1, 2],
        [12, 7, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [11, 1, 5],
        [12, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 3],
        [5, 3, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 1, 3],
        [10, 3, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 7, 2],
        [10, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 5, 2],
        [5, 7, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 5, 2],
        [10, 7, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 5, 5],
        [5, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [10, 5, 5],
        [10, 7, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, PRISMARINE_BRICKS, 6, 6, 2, clip);
    o.set(w, PRISMARINE_BRICKS, 9, 6, 2, clip);
    o.set(w, PRISMARINE_BRICKS, 6, 6, 5, clip);
    o.set(w, PRISMARINE_BRICKS, 9, 6, 5, clip);
    o.fill(
        w,
        clip,
        [5, 4, 3],
        [6, 4, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [9, 4, 3],
        [10, 4, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, SEA_LANTERN, 5, 4, 2, clip);
    o.set(w, SEA_LANTERN, 5, 4, 5, clip);
    o.set(w, SEA_LANTERN, 10, 4, 2, clip);
    o.set(w, SEA_LANTERN, 10, 4, 5, clip);
    double_xy_doors(o, g, s0, w, clip);
}

fn double_xy_doors(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[EAST];
    let ps2: usize = s0;
    let ps3: usize = g[ps2].n[UP];
    let ps4: usize = g[ps].n[UP];
    if g[ps2].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
    if g[ps2].p[NORTH] {
        air_water(o, w, clip, [3, 1, 7], [4, 2, 7]);
    }
    if g[ps2].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [0, 2, 4]);
    }
    if g[ps].p[SOUTH] {
        air_water(o, w, clip, [11, 1, 0], [12, 2, 0]);
    }
    if g[ps].p[NORTH] {
        air_water(o, w, clip, [11, 1, 7], [12, 2, 7]);
    }
    if g[ps].p[EAST] {
        air_water(o, w, clip, [15, 1, 3], [15, 2, 4]);
    }
    if g[ps3].p[SOUTH] {
        air_water(o, w, clip, [3, 5, 0], [4, 6, 0]);
    }
    if g[ps3].p[NORTH] {
        air_water(o, w, clip, [3, 5, 7], [4, 6, 7]);
    }
    if g[ps3].p[WEST] {
        air_water(o, w, clip, [0, 5, 3], [0, 6, 4]);
    }
    if g[ps4].p[SOUTH] {
        air_water(o, w, clip, [11, 5, 0], [12, 6, 0]);
    }
    if g[ps4].p[NORTH] {
        air_water(o, w, clip, [11, 5, 7], [12, 6, 7]);
    }
    if g[ps4].p[EAST] {
        air_water(o, w, clip, [15, 5, 3], [15, 6, 4]);
    }
}

fn double_z(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[NORTH];
    let ps2: usize = s0;
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 0, 8, g[ps].p[DOWN]);
        floor(o, w, clip, 0, 0, g[ps2].p[DOWN]);
    }
    if g[ps2].n[UP] == NONE {
        water_to(o, w, clip, [1, 4, 1], [6, 4, 7], PRISMARINE);
    }
    if g[ps].n[UP] == NONE {
        water_to(o, w, clip, [1, 4, 8], [6, 4, 14], PRISMARINE);
    }
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [0, 3, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 3, 0],
        [7, 3, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 0],
        [7, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 15],
        [6, 3, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 2, 0],
        [0, 2, 15],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 2, 0],
        [7, 2, 15],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(w, clip, [1, 2, 0], [7, 2, 0], PRISMARINE, PRISMARINE, false);
    o.fill(
        w,
        clip,
        [1, 2, 15],
        [6, 2, 15],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [0, 1, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 0],
        [7, 1, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 0],
        [7, 1, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 15],
        [6, 1, 15],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 1],
        [1, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 1],
        [6, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 1],
        [1, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 3, 1],
        [6, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 13],
        [1, 1, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 13],
        [6, 1, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 13],
        [1, 3, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 3, 13],
        [6, 3, 14],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 1, 6],
        [2, 3, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 6],
        [5, 3, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 1, 9],
        [2, 3, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 9],
        [5, 3, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 2, 6],
        [4, 2, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 2, 9],
        [4, 2, 9],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 2, 7],
        [2, 2, 8],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 2, 7],
        [5, 2, 8],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, SEA_LANTERN, 2, 2, 5, clip);
    o.set(w, SEA_LANTERN, 5, 2, 5, clip);
    o.set(w, SEA_LANTERN, 2, 2, 10, clip);
    o.set(w, SEA_LANTERN, 5, 2, 10, clip);
    o.set(w, PRISMARINE_BRICKS, 2, 3, 5, clip);
    o.set(w, PRISMARINE_BRICKS, 5, 3, 5, clip);
    o.set(w, PRISMARINE_BRICKS, 2, 3, 10, clip);
    o.set(w, PRISMARINE_BRICKS, 5, 3, 10, clip);
    if g[ps2].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
    if g[ps2].p[EAST] {
        air_water(o, w, clip, [7, 1, 3], [7, 2, 4]);
    }
    if g[ps2].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [0, 2, 4]);
    }
    if g[ps].p[NORTH] {
        air_water(o, w, clip, [3, 1, 15], [4, 2, 15]);
    }
    if g[ps].p[WEST] {
        air_water(o, w, clip, [0, 1, 11], [0, 2, 12]);
    }
    if g[ps].p[EAST] {
        air_water(o, w, clip, [7, 1, 11], [7, 2, 12]);
    }
}

fn double_x(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    let ps: usize = g[s0].n[EAST];
    let ps2: usize = s0;
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 8, 0, g[ps].p[DOWN]);
        floor(o, w, clip, 0, 0, g[ps2].p[DOWN]);
    }
    if g[ps2].n[UP] == NONE {
        water_to(o, w, clip, [1, 4, 1], [7, 4, 6], PRISMARINE);
    }
    if g[ps].n[UP] == NONE {
        water_to(o, w, clip, [8, 4, 1], [14, 4, 6], PRISMARINE);
    }
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [0, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [15, 3, 0],
        [15, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 0],
        [15, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 7],
        [14, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [0, 2, 0], [0, 2, 7], PRISMARINE, PRISMARINE, false);
    o.fill(
        w,
        clip,
        [15, 2, 0],
        [15, 2, 7],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 0],
        [15, 2, 0],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 7],
        [14, 2, 7],
        PRISMARINE,
        PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [0, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [15, 1, 0],
        [15, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 0],
        [15, 1, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 7],
        [14, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 0],
        [10, 1, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [6, 2, 0], [9, 2, 3], PRISMARINE, PRISMARINE, false);
    o.fill(
        w,
        clip,
        [5, 3, 0],
        [10, 3, 4],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, SEA_LANTERN, 6, 2, 3, clip);
    o.set(w, SEA_LANTERN, 9, 2, 3, clip);
    if g[ps2].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
    if g[ps2].p[NORTH] {
        air_water(o, w, clip, [3, 1, 7], [4, 2, 7]);
    }
    if g[ps2].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [0, 2, 4]);
    }
    if g[ps].p[SOUTH] {
        air_water(o, w, clip, [11, 1, 0], [12, 2, 0]);
    }
    if g[ps].p[NORTH] {
        air_water(o, w, clip, [11, 1, 7], [12, 2, 7]);
    }
    if g[ps].p[EAST] {
        air_water(o, w, clip, [15, 1, 3], [15, 2, 4]);
    }
}

fn double_y(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 0, 0, g[s0].p[DOWN]);
    }
    let ps: usize = g[s0].n[UP];
    if g[ps].n[UP] == NONE {
        water_to(o, w, clip, [1, 8, 1], [6, 8, 6], PRISMARINE);
    }
    o.fill(
        w,
        clip,
        [0, 4, 0],
        [0, 4, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 4, 0],
        [7, 4, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 4, 0],
        [6, 4, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 4, 7],
        [6, 4, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 4, 1],
        [2, 4, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 4, 2],
        [1, 4, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 4, 1],
        [5, 4, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 4, 2],
        [6, 4, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 4, 5],
        [2, 4, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 4, 5],
        [1, 4, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 4, 5],
        [5, 4, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 4, 5],
        [6, 4, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    let mut ps2: usize = s0;
    for i in (1..=5).step_by(4) {
        let mut n: i32 = 0;
        if g[ps2].p[SOUTH] {
            o.fill(
                w,
                clip,
                [2, i, n],
                [2, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [5, i, n],
                [5, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [3, i + 2, n],
                [4, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        } else {
            o.fill(
                w,
                clip,
                [0, i, n],
                [7, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [0, i + 1, n],
                [7, i + 1, n],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
        n = 7;
        if g[ps2].p[NORTH] {
            o.fill(
                w,
                clip,
                [2, i, n],
                [2, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [5, i, n],
                [5, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [3, i + 2, n],
                [4, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        } else {
            o.fill(
                w,
                clip,
                [0, i, n],
                [7, i + 2, n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [0, i + 1, n],
                [7, i + 1, n],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
        let mut n2: i32 = 0;
        if g[ps2].p[WEST] {
            o.fill(
                w,
                clip,
                [n2, i, 2],
                [n2, i + 2, 2],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i, 5],
                [n2, i + 2, 5],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i + 2, 3],
                [n2, i + 2, 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        } else {
            o.fill(
                w,
                clip,
                [n2, i, 0],
                [n2, i + 2, 7],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i + 1, 0],
                [n2, i + 1, 7],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
        n2 = 7;
        if g[ps2].p[EAST] {
            o.fill(
                w,
                clip,
                [n2, i, 2],
                [n2, i + 2, 2],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i, 5],
                [n2, i + 2, 5],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i + 2, 3],
                [n2, i + 2, 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        } else {
            o.fill(
                w,
                clip,
                [n2, i, 0],
                [n2, i + 2, 7],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n2, i + 1, 0],
                [n2, i + 1, 7],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
        ps2 = ps;
    }
}

fn simple_top(
    o: &Base,
    g: &[Setting],
    s0: usize,
    w: &mut dyn Blocks,
    r: &mut JavaRandom,
    clip: &BBox,
) {
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 0, 0, g[s0].p[DOWN]);
    }
    if g[s0].n[UP] == NONE {
        water_to(o, w, clip, [1, 4, 1], [6, 4, 6], PRISMARINE);
    }
    for i in 1..=6 {
        for j in 1..=6 {
            if r.next_int(3) == 0 {
                continue;
            }
            let n: i32 = 2 + i32::from(r.next_int(4) != 0);
            o.fill(w, clip, [i, n, j], [i, 3, j], WET_SPONGE, WET_SPONGE, false);
        }
    }
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [0, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 0],
        [7, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 0],
        [6, 1, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 7],
        [6, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 2, 0],
        [0, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 2, 0],
        [7, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 0],
        [6, 2, 0],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 7],
        [6, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [0, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 3, 0],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 0],
        [6, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 7],
        [6, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 3],
        [0, 2, 4],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 3],
        [7, 2, 4],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 0],
        [4, 2, 0],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 7],
        [4, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    if g[s0].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
}

fn simple(
    o: &Base,
    g: &[Setting],
    s0: usize,
    w: &mut dyn Blocks,
    r: &mut JavaRandom,
    clip: &BBox,
    t: i32,
) {
    if g[s0].room / 25 > 0 {
        floor(o, w, clip, 0, 0, g[s0].p[DOWN]);
    }
    if g[s0].n[UP] == NONE {
        water_to(o, w, clip, [1, 4, 1], [6, 4, 6], PRISMARINE);
    }
    let bl = t != 0 && r.next_boolean() && !g[s0].p[DOWN] && !g[s0].p[UP] && g[s0].count() > 1;
    match t {
        0 => simple_0(o, g, s0, w, clip),
        1 => simple_1(o, g, s0, w, clip),
        2 => simple_2(o, g, s0, w, clip),
        _ => {}
    }
    if bl {
        o.fill(
            w,
            clip,
            [3, 1, 3],
            [4, 1, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [3, 2, 3], [4, 2, 4], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [3, 3, 3],
            [4, 3, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
}

/// `SimpleRoom` type 0.
fn simple_0(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [2, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [2, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [0, 2, 0], [0, 2, 2], PRISMARINE, PRISMARINE, false);
    o.fill(w, clip, [1, 2, 0], [2, 2, 0], PRISMARINE, PRISMARINE, false);
    o.set(w, SEA_LANTERN, 1, 2, 1, clip);
    o.fill(
        w,
        clip,
        [5, 1, 0],
        [7, 1, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 3, 0],
        [7, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [7, 2, 0], [7, 2, 2], PRISMARINE, PRISMARINE, false);
    o.fill(w, clip, [5, 2, 0], [6, 2, 0], PRISMARINE, PRISMARINE, false);
    o.set(w, SEA_LANTERN, 6, 2, 1, clip);
    o.fill(
        w,
        clip,
        [0, 1, 5],
        [2, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 3, 5],
        [2, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [0, 2, 5], [0, 2, 7], PRISMARINE, PRISMARINE, false);
    o.fill(w, clip, [1, 2, 7], [2, 2, 7], PRISMARINE, PRISMARINE, false);
    o.set(w, SEA_LANTERN, 1, 2, 6, clip);
    o.fill(
        w,
        clip,
        [5, 1, 5],
        [7, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 3, 5],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(w, clip, [7, 2, 5], [7, 2, 7], PRISMARINE, PRISMARINE, false);
    o.fill(w, clip, [5, 2, 7], [6, 2, 7], PRISMARINE, PRISMARINE, false);
    o.set(w, SEA_LANTERN, 6, 2, 6, clip);
    if g[s0].p[SOUTH] {
        o.fill(
            w,
            clip,
            [3, 3, 0],
            [4, 3, 0],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    } else {
        o.fill(
            w,
            clip,
            [3, 3, 0],
            [4, 3, 1],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [3, 2, 0], [4, 2, 0], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [3, 1, 0],
            [4, 1, 1],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[s0].p[NORTH] {
        o.fill(
            w,
            clip,
            [3, 3, 7],
            [4, 3, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    } else {
        o.fill(
            w,
            clip,
            [3, 3, 6],
            [4, 3, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [3, 2, 7], [4, 2, 7], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [3, 1, 6],
            [4, 1, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[s0].p[WEST] {
        o.fill(
            w,
            clip,
            [0, 3, 3],
            [0, 3, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    } else {
        o.fill(
            w,
            clip,
            [0, 3, 3],
            [1, 3, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [0, 2, 3], [0, 2, 4], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [0, 1, 3],
            [1, 1, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if g[s0].p[EAST] {
        o.fill(
            w,
            clip,
            [7, 3, 3],
            [7, 3, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    } else {
        o.fill(
            w,
            clip,
            [6, 3, 3],
            [7, 3, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [7, 2, 3], [7, 2, 4], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [6, 1, 3],
            [7, 1, 4],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
}

/// `SimpleRoom` type 1.
fn simple_1(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    o.fill(
        w,
        clip,
        [2, 1, 2],
        [2, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [2, 1, 5],
        [2, 3, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 5],
        [5, 3, 5],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [5, 1, 2],
        [5, 3, 2],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, SEA_LANTERN, 2, 2, 2, clip);
    o.set(w, SEA_LANTERN, 2, 2, 5, clip);
    o.set(w, SEA_LANTERN, 5, 2, 5, clip);
    o.set(w, SEA_LANTERN, 5, 2, 2, clip);
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [1, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 1],
        [0, 3, 1],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 7],
        [1, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 6],
        [0, 3, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 7],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 6],
        [7, 3, 6],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [6, 1, 0],
        [7, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 1],
        [7, 3, 1],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.set(w, PRISMARINE, 1, 2, 0, clip);
    o.set(w, PRISMARINE, 0, 2, 1, clip);
    o.set(w, PRISMARINE, 1, 2, 7, clip);
    o.set(w, PRISMARINE, 0, 2, 6, clip);
    o.set(w, PRISMARINE, 6, 2, 7, clip);
    o.set(w, PRISMARINE, 7, 2, 6, clip);
    o.set(w, PRISMARINE, 6, 2, 0, clip);
    o.set(w, PRISMARINE, 7, 2, 1, clip);
    if !g[s0].p[SOUTH] {
        o.fill(
            w,
            clip,
            [1, 3, 0],
            [6, 3, 0],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [1, 2, 0], [6, 2, 0], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [1, 1, 0],
            [6, 1, 0],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if !g[s0].p[NORTH] {
        o.fill(
            w,
            clip,
            [1, 3, 7],
            [6, 3, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [1, 2, 7], [6, 2, 7], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [1, 1, 7],
            [6, 1, 7],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if !g[s0].p[WEST] {
        o.fill(
            w,
            clip,
            [0, 3, 1],
            [0, 3, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [0, 2, 1], [0, 2, 6], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [0, 1, 1],
            [0, 1, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
    if !g[s0].p[EAST] {
        o.fill(
            w,
            clip,
            [7, 3, 1],
            [7, 3, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(w, clip, [7, 2, 1], [7, 2, 6], PRISMARINE, PRISMARINE, false);
        o.fill(
            w,
            clip,
            [7, 1, 1],
            [7, 1, 6],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
    }
}

/// `SimpleRoom` type 2.
fn simple_2(o: &Base, g: &[Setting], s0: usize, w: &mut dyn Blocks, clip: &BBox) {
    o.fill(
        w,
        clip,
        [0, 1, 0],
        [0, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 0],
        [7, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 0],
        [6, 1, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 1, 7],
        [6, 1, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 2, 0],
        [0, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 2, 0],
        [7, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 0],
        [6, 2, 0],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 2, 7],
        [6, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 3, 0],
        [0, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 3, 0],
        [7, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 0],
        [6, 3, 0],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [1, 3, 7],
        [6, 3, 7],
        PRISMARINE_BRICKS,
        PRISMARINE_BRICKS,
        false,
    );
    o.fill(
        w,
        clip,
        [0, 1, 3],
        [0, 2, 4],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [7, 1, 3],
        [7, 2, 4],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 0],
        [4, 2, 0],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    o.fill(
        w,
        clip,
        [3, 1, 7],
        [4, 2, 7],
        DARK_PRISMARINE,
        DARK_PRISMARINE,
        false,
    );
    if g[s0].p[SOUTH] {
        air_water(o, w, clip, [3, 1, 0], [4, 2, 0]);
    }
    if g[s0].p[NORTH] {
        air_water(o, w, clip, [3, 1, 7], [4, 2, 7]);
    }
    if g[s0].p[WEST] {
        air_water(o, w, clip, [0, 1, 3], [0, 2, 4]);
    }
    if g[s0].p[EAST] {
        air_water(o, w, clip, [7, 1, 3], [7, 2, 4]);
    }
}

fn main_wing(o: &Base, w: &mut dyn Blocks, clip: &BBox, bl: bool, n: i32) {
    if reaches(o, clip, n, 0, n + 23, 20) {
        o.fill(
            w,
            clip,
            [n, 0, 0],
            [n + 24, 0, 20],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [n, 1, 0], [n + 24, 10, 20]);
        for n4 in 0..4 {
            o.fill(
                w,
                clip,
                [n + n4, n4 + 1, n4],
                [n + n4, n4 + 1, 20],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n + n4 + 7, n4 + 5, n4 + 7],
                [n + n4 + 7, n4 + 5, 20],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n + 17 - n4, n4 + 5, n4 + 7],
                [n + 17 - n4, n4 + 5, 20],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n + 24 - n4, n4 + 1, n4],
                [n + 24 - n4, n4 + 1, 20],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n + n4 + 1, n4 + 1, n4],
                [n + 23 - n4, n4 + 1, n4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [n + n4 + 8, n4 + 5, n4 + 7],
                [n + 16 - n4, n4 + 5, n4 + 7],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        o.fill(
            w,
            clip,
            [n + 4, 4, 4],
            [n + 6, 4, 20],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [n + 7, 4, 4],
            [n + 17, 4, 6],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [n + 18, 4, 4],
            [n + 20, 4, 20],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [n + 11, 8, 11],
            [n + 13, 8, 20],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.set(w, PRISMARINE2, n + 12, 9, 12, clip);
        o.set(w, PRISMARINE2, n + 12, 9, 15, clip);
        o.set(w, PRISMARINE2, n + 12, 9, 18, clip);
        let n4 = if bl { n + 19 } else { n + 5 };
        let n5 = if bl { n + 5 } else { n + 19 };
        for n3 in (5..=20).rev().step_by(3) {
            o.set(w, PRISMARINE2, n4, 5, n3, clip);
        }
        for n3 in (7..=19).rev().step_by(3) {
            o.set(w, PRISMARINE2, n5, 5, n3, clip);
        }
        for n3 in 0..4 {
            let n6 = if bl {
                n + (24 - (17 - n3 * 3))
            } else {
                n + 17 - n3 * 3
            };
            o.set(w, PRISMARINE2, n6, 5, 5, clip);
        }
        o.set(w, PRISMARINE2, n5, 5, 5, clip);
        o.fill(
            w,
            clip,
            [n + 11, 1, 12],
            [n + 13, 7, 12],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [n + 12, 1, 11],
            [n + 12, 7, 13],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
}

fn main_9245(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 22, 5, 35, 17) {
        air_water(o, w, clip, [25, 0, 0], [32, 8, 20]);
        for i in 0..4 {
            o.fill(
                w,
                clip,
                [24, 2, 5 + i * 4],
                [24, 4, 5 + i * 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [22, 4, 5 + i * 4],
                [23, 4, 5 + i * 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.set(w, PRISMARINE_BRICKS, 25, 5, 5 + i * 4, clip);
            o.set(w, PRISMARINE_BRICKS, 26, 6, 5 + i * 4, clip);
            o.set(w, SEA_LANTERN, 26, 5, 5 + i * 4, clip);
            o.fill(
                w,
                clip,
                [33, 2, 5 + i * 4],
                [33, 4, 5 + i * 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [34, 4, 5 + i * 4],
                [35, 4, 5 + i * 4],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.set(w, PRISMARINE_BRICKS, 32, 5, 5 + i * 4, clip);
            o.set(w, PRISMARINE_BRICKS, 31, 6, 5 + i * 4, clip);
            o.set(w, SEA_LANTERN, 31, 5, 5 + i * 4, clip);
            o.fill(
                w,
                clip,
                [27, 6, 5 + i * 4],
                [30, 6, 5 + i * 4],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
    }
}

fn main_9246(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 15, 20, 42, 21) {
        o.fill(
            w,
            clip,
            [15, 0, 21],
            [42, 0, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [26, 1, 21], [31, 3, 21]);
        o.fill(
            w,
            clip,
            [21, 12, 21],
            [36, 12, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [17, 11, 21],
            [40, 11, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [16, 10, 21],
            [41, 10, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [15, 7, 21],
            [42, 9, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [16, 6, 21],
            [41, 6, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [17, 5, 21],
            [40, 5, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [21, 4, 21],
            [36, 4, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [22, 3, 21],
            [26, 3, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [31, 3, 21],
            [35, 3, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [23, 2, 21],
            [25, 2, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [32, 2, 21],
            [34, 2, 21],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [28, 4, 20],
            [29, 4, 21],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.set(w, PRISMARINE_BRICKS, 27, 3, 21, clip);
        o.set(w, PRISMARINE_BRICKS, 30, 3, 21, clip);
        o.set(w, PRISMARINE_BRICKS, 26, 2, 21, clip);
        o.set(w, PRISMARINE_BRICKS, 31, 2, 21, clip);
        o.set(w, PRISMARINE_BRICKS, 25, 1, 21, clip);
        o.set(w, PRISMARINE_BRICKS, 32, 1, 21, clip);
        for n in 0..7 {
            o.set(w, DARK_PRISMARINE, 28 - n, 6 + n, 21, clip);
            o.set(w, DARK_PRISMARINE, 29 + n, 6 + n, 21, clip);
        }
        for n in 0..4 {
            o.set(w, DARK_PRISMARINE, 28 - n, 9 + n, 21, clip);
            o.set(w, DARK_PRISMARINE, 29 + n, 9 + n, 21, clip);
        }
        o.set(w, DARK_PRISMARINE, 28, 12, 21, clip);
        o.set(w, DARK_PRISMARINE, 29, 12, 21, clip);
        for n in 0..3 {
            o.set(w, DARK_PRISMARINE, 22 - n * 2, 8, 21, clip);
            o.set(w, DARK_PRISMARINE, 22 - n * 2, 9, 21, clip);
            o.set(w, DARK_PRISMARINE, 35 + n * 2, 8, 21, clip);
            o.set(w, DARK_PRISMARINE, 35 + n * 2, 9, 21, clip);
        }
        air_water(o, w, clip, [15, 13, 21], [42, 15, 21]);
        air_water(o, w, clip, [15, 1, 21], [15, 6, 21]);
        air_water(o, w, clip, [16, 1, 21], [16, 5, 21]);
        air_water(o, w, clip, [17, 1, 21], [20, 4, 21]);
        air_water(o, w, clip, [21, 1, 21], [21, 3, 21]);
        air_water(o, w, clip, [22, 1, 21], [22, 2, 21]);
        air_water(o, w, clip, [23, 1, 21], [24, 1, 21]);
        air_water(o, w, clip, [42, 1, 21], [42, 6, 21]);
        air_water(o, w, clip, [41, 1, 21], [41, 5, 21]);
        air_water(o, w, clip, [37, 1, 21], [40, 4, 21]);
        air_water(o, w, clip, [36, 1, 21], [36, 3, 21]);
        air_water(o, w, clip, [33, 1, 21], [34, 1, 21]);
        air_water(o, w, clip, [35, 1, 21], [35, 2, 21]);
    }
}

fn main_9247(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 21, 21, 36, 36) {
        o.fill(
            w,
            clip,
            [21, 0, 22],
            [36, 0, 36],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [21, 1, 22], [36, 23, 36]);
        for i in 0..4 {
            o.fill(
                w,
                clip,
                [21 + i, 13 + i, 21 + i],
                [36 - i, 13 + i, 21 + i],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [21 + i, 13 + i, 36 - i],
                [36 - i, 13 + i, 36 - i],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [21 + i, 13 + i, 22 + i],
                [21 + i, 13 + i, 35 - i],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
            o.fill(
                w,
                clip,
                [36 - i, 13 + i, 22 + i],
                [36 - i, 13 + i, 35 - i],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        o.fill(
            w,
            clip,
            [25, 16, 25],
            [32, 16, 32],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [25, 17, 25],
            [25, 19, 25],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [32, 17, 25],
            [32, 19, 25],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [25, 17, 32],
            [25, 19, 32],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [32, 17, 32],
            [32, 19, 32],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.set(w, PRISMARINE_BRICKS, 26, 20, 26, clip);
        o.set(w, PRISMARINE_BRICKS, 27, 21, 27, clip);
        o.set(w, SEA_LANTERN, 27, 20, 27, clip);
        o.set(w, PRISMARINE_BRICKS, 26, 20, 31, clip);
        o.set(w, PRISMARINE_BRICKS, 27, 21, 30, clip);
        o.set(w, SEA_LANTERN, 27, 20, 30, clip);
        o.set(w, PRISMARINE_BRICKS, 31, 20, 31, clip);
        o.set(w, PRISMARINE_BRICKS, 30, 21, 30, clip);
        o.set(w, SEA_LANTERN, 30, 20, 30, clip);
        o.set(w, PRISMARINE_BRICKS, 31, 20, 26, clip);
        o.set(w, PRISMARINE_BRICKS, 30, 21, 27, clip);
        o.set(w, SEA_LANTERN, 30, 20, 27, clip);
        o.fill(
            w,
            clip,
            [28, 21, 27],
            [29, 21, 27],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [27, 21, 28],
            [27, 21, 29],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [28, 21, 30],
            [29, 21, 30],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [30, 21, 28],
            [30, 21, 29],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
}

fn main_9248(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 0, 21, 6, 58) {
        o.fill(
            w,
            clip,
            [0, 0, 21],
            [6, 0, 57],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [0, 1, 21], [6, 7, 57]);
        o.fill(
            w,
            clip,
            [4, 4, 21],
            [6, 4, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [n, n + 1, 21],
                [n, n + 1, 57 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (23..53).step_by(3) {
            o.set(w, PRISMARINE2, 5, 5, n, clip);
        }
        o.set(w, PRISMARINE2, 5, 5, 52, clip);
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [n, n + 1, 21],
                [n, n + 1, 57 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        o.fill(
            w,
            clip,
            [4, 1, 52],
            [6, 3, 52],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [5, 1, 51],
            [5, 3, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
    if reaches(o, clip, 51, 21, 58, 58) {
        o.fill(
            w,
            clip,
            [51, 0, 21],
            [57, 0, 57],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [51, 1, 21], [57, 7, 57]);
        o.fill(
            w,
            clip,
            [51, 4, 21],
            [53, 4, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [57 - n, n + 1, 21],
                [57 - n, n + 1, 57 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (23..53).step_by(3) {
            o.set(w, PRISMARINE2, 52, 5, n, clip);
        }
        o.set(w, PRISMARINE2, 52, 5, 52, clip);
        o.fill(
            w,
            clip,
            [51, 1, 52],
            [53, 3, 52],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [52, 1, 51],
            [52, 3, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
    if reaches(o, clip, 0, 51, 57, 57) {
        o.fill(
            w,
            clip,
            [7, 0, 51],
            [50, 0, 57],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [7, 1, 51], [50, 10, 57]);
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [n + 1, n + 1, 57 - n],
                [56 - n, n + 1, 57 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
    }
}

fn main_9249(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    main_9249_west(o, w, clip);
    main_9249_east(o, w, clip);
    main_9249_north(o, w, clip);
}

fn main_9249_west(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 7, 21, 13, 50) {
        o.fill(
            w,
            clip,
            [7, 0, 21],
            [13, 0, 50],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [7, 1, 21], [13, 10, 50]);
        o.fill(
            w,
            clip,
            [11, 8, 21],
            [13, 8, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [n + 7, n + 5, 21],
                [n + 7, n + 5, 54],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (21..=45).step_by(3) {
            o.set(w, PRISMARINE2, 12, 9, n, clip);
        }
    }
}

fn main_9249_east(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 44, 21, 50, 54) {
        o.fill(
            w,
            clip,
            [44, 0, 21],
            [50, 0, 50],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [44, 1, 21], [50, 10, 50]);
        o.fill(
            w,
            clip,
            [44, 8, 21],
            [46, 8, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [50 - n, n + 5, 21],
                [50 - n, n + 5, 54],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (21..=45).step_by(3) {
            o.set(w, PRISMARINE2, 45, 9, n, clip);
        }
    }
}

fn main_9249_north(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 8, 44, 49, 54) {
        o.fill(
            w,
            clip,
            [14, 0, 44],
            [43, 0, 50],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [14, 1, 44], [43, 10, 50]);
        for n in (12..=45).step_by(3) {
            o.set(w, PRISMARINE2, n, 9, 45, clip);
            o.set(w, PRISMARINE2, n, 9, 52, clip);
            if n != 12 && n != 18 && n != 24 && n != 33 && n != 39 && n != 45 {
                continue;
            }
            o.set(w, PRISMARINE2, n, 9, 47, clip);
            o.set(w, PRISMARINE2, n, 9, 50, clip);
            o.set(w, PRISMARINE2, n, 10, 45, clip);
            o.set(w, PRISMARINE2, n, 10, 46, clip);
            o.set(w, PRISMARINE2, n, 10, 51, clip);
            o.set(w, PRISMARINE2, n, 10, 52, clip);
            o.set(w, PRISMARINE2, n, 11, 47, clip);
            o.set(w, PRISMARINE2, n, 11, 50, clip);
            o.set(w, PRISMARINE2, n, 12, 48, clip);
            o.set(w, PRISMARINE2, n, 12, 49, clip);
        }
        for n in 0..3 {
            o.fill(
                w,
                clip,
                [8 + n, 5 + n, 54],
                [49 - n, 5 + n, 54],
                PRISMARINE,
                PRISMARINE,
                false,
            );
        }
        o.fill(
            w,
            clip,
            [11, 8, 54],
            [46, 8, 54],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        o.fill(
            w,
            clip,
            [14, 8, 44],
            [43, 8, 53],
            PRISMARINE,
            PRISMARINE,
            false,
        );
    }
}

fn main_9250(o: &Base, w: &mut dyn Blocks, clip: &BBox) {
    if reaches(o, clip, 14, 21, 20, 43) {
        o.fill(
            w,
            clip,
            [14, 0, 21],
            [20, 0, 43],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [14, 1, 22], [20, 14, 43]);
        o.fill(
            w,
            clip,
            [18, 12, 22],
            [20, 12, 39],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [18, 12, 21],
            [20, 12, 21],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [n + 14, n + 9, 21],
                [n + 14, n + 9, 43 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (23..=39).step_by(3) {
            o.set(w, PRISMARINE2, 19, 13, n, clip);
        }
    }
    if reaches(o, clip, 37, 21, 43, 43) {
        o.fill(
            w,
            clip,
            [37, 0, 21],
            [43, 0, 43],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [37, 1, 22], [43, 14, 43]);
        o.fill(
            w,
            clip,
            [37, 12, 22],
            [39, 12, 39],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        o.fill(
            w,
            clip,
            [37, 12, 21],
            [39, 12, 21],
            PRISMARINE_BRICKS,
            PRISMARINE_BRICKS,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [43 - n, n + 9, 21],
                [43 - n, n + 9, 43 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (23..=39).step_by(3) {
            o.set(w, PRISMARINE2, 38, 13, n, clip);
        }
    }
    if reaches(o, clip, 15, 37, 42, 43) {
        o.fill(
            w,
            clip,
            [21, 0, 37],
            [36, 0, 43],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        air_water(o, w, clip, [21, 1, 37], [36, 14, 43]);
        o.fill(
            w,
            clip,
            [21, 12, 37],
            [36, 12, 39],
            PRISMARINE,
            PRISMARINE,
            false,
        );
        for n in 0..4 {
            o.fill(
                w,
                clip,
                [15 + n, n + 9, 43 - n],
                [42 - n, n + 9, 43 - n],
                PRISMARINE_BRICKS,
                PRISMARINE_BRICKS,
                false,
            );
        }
        for n in (21..=36).step_by(3) {
            o.set(w, PRISMARINE2, n, 13, 38, clip);
        }
    }
}

#[cfg(test)]
mod tests {
    //! Values printed by the vanilla 1.8.9 harness `/tmp/fc-w1081/monument/H.java` (real
    //! `StructureOceanMonument` and `StartMonument` on the shared `FakeWorld`).

    use super::super::{tests::FakeWorld, Ctx, Start as _};
    use super::*;
    use crate::server::gen::WorldType;
    use ferrocraft_protocol::nbt::Tag;

    fn ctx(seed: i64) -> Ctx {
        Ctx {
            seed,
            world_type: WorldType::Default,
        }
    }

    /// The vanilla test loop: every chunk around the start, populated once, then the next long.
    fn run(seed: i64, cx: i32, cz: i32) -> (Vec<i64>, FakeWorld) {
        let mut s = Start::new(&ctx(seed), cx, cz);
        let bb = s.bb();
        let mut w = FakeWorld::default();
        let mut longs = Vec::new();
        for x in (bb.min_x >> 4) - 1..=bb.max_x >> 4 {
            for z in (bb.min_z >> 4) - 1..=bb.max_z >> 4 {
                let mut r = JavaRandom::new(seed as u64);
                let (k, l) = (r.next_long() / 2 * 2 + 1, r.next_long() / 2 * 2 + 1);
                let mut r = JavaRandom::new(
                    (i64::from(x)
                        .wrapping_mul(k)
                        .wrapping_add(i64::from(z).wrapping_mul(l))
                        ^ seed) as u64,
                );
                let (bx, bz) = (x * 16 + 8, z * 16 + 8);
                if s.bb().intersects_xz(bx, bz, bx + 15, bz + 15) {
                    s.generate(&mut w, &mut r, &BBox::xz(bx, bz, bx + 15, bz + 15), (x, z));
                }
                longs.push(r.next_long());
            }
        }
        (longs, w)
    }

    fn spawned(w: &FakeWorld) -> Vec<[f64; 3]> {
        w.spawned
            .iter()
            .filter_map(|e| match e.iter().find(|(k, _)| k == "Pos") {
                Some((_, Tag::List(p))) => match p.as_slice() {
                    [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => Some([*x, *y, *z]),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    fn check(seed: i64, cx: i32, cz: i32, longs: &[i64], hash: u64, guardians: &[[f64; 3]]) {
        let (l, w) = run(seed, cx, cz);
        assert_eq!(l, longs);
        assert_eq!(w.block_hash(), hash);
        assert_eq!(w.tile_dump(), "");
        assert_eq!(spawned(&w), guardians);
        // A second pass over the same chunks draws nothing: each chunk is done once.
        let mut s = Start::new(&ctx(seed), cx, cz);
        let mut w = FakeWorld::default();
        let clip = BBox::xz(cx * 16 + 8, cz * 16 + 8, cx * 16 + 23, cz * 16 + 23);
        assert!(s.generate(&mut w, &mut JavaRandom::new(0), &clip, (cx, cz)));
        let n = w.set.len();
        assert!(!s.generate(&mut w, &mut JavaRandom::new(0), &clip, (cx, cz)));
        assert_eq!(w.set.len(), n);
    }

    #[test]
    fn monument_seed_0() {
        check(
            0,
            -314,
            -57,
            &[
                656621974012176309,
                -369650784619802956,
                6434975238330115639,
                6949644316808179316,
                3731526740173915342,
                9050184389775087634,
                8378741005820659239,
                -2750506530776413013,
                -8993433282864905538,
                -8666531634159216063,
                3108922281529219974,
                -3193936077893771624,
                4305741698455192564,
                -3949252191628871119,
                4489313044861081698,
                6435381217893644201,
                451510094123984695,
                2570235711727067549,
                6206857477704099098,
                -3924149137358148611,
                -3086594867192448199,
                -4767967934887341924,
                -1294954834611145112,
                -7498766361546062503,
                7537168614174795886,
                -1292063577063402271,
                5242718824263780426,
                3972841601685407237,
                -7766211764734987352,
                -7568650771226245484,
                -2667524055790723501,
                7483321841373034039,
                -7044074798753550390,
                2359102293699745002,
                4883951709828709894,
                -7894662800004327584,
            ],
            6882918561796446758,
            &[
                [-5030.5, 45.0, -920.5],
                [-5016.5, 53.0, -904.5],
                [-5027.5, 42.0, -887.5],
            ],
        );
    }

    #[test]
    fn monument_seed_12345() {
        check(
            12345,
            -283,
            81,
            &[
                5184681976271952801,
                -8489026345517199217,
                556849242321529218,
                4548277779757030409,
                8599508538398326113,
                -646108511826401718,
                -480546281032243335,
                1158904226512962803,
                -7240459334873139124,
                -4712018418970096565,
                -2165878622015393416,
                -6871993007327811232,
                -7501267224654893061,
                -8458667119279467268,
                5487872451150017788,
                -4783800943937965702,
                6879997733735257811,
                5100939811581720253,
                4088176902302141404,
                -3797660653680187594,
                -1157959716709710866,
                8497131150131335490,
                -405257463614356243,
                -8873788467371662911,
                1732939805271509824,
                3587500915196785380,
                8225941570593553315,
                3051554934769224332,
                -4453594149766489643,
                -6149421421839836604,
                -7249487836898892990,
                -5397984657278351597,
                8373502156150075110,
                191238459501701516,
                -4165711080481554648,
                999169053331485390,
            ],
            11377125423351065078,
            &[
                [-4536.5, 45.0, 1289.5],
                [-4520.5, 53.0, 1303.5],
                [-4503.5, 42.0, 1292.5],
            ],
        );
    }

    #[test]
    fn monument_seed_m4172144997902289642() {
        check(
            -4172144997902289642,
            -269,
            -310,
            &[
                5765183069432830918,
                -7946833278426345888,
                2201746710155359019,
                7501229047716523383,
                6712929953593057039,
                1845505677533158502,
                5942859677206353462,
                -3879927118168064234,
                -7168167074916340534,
                -4442699026364332919,
                5731292078246273691,
                7342593913241473682,
                -7938120981610102194,
                -4452787653932787433,
                6755406392145974529,
                -1457121505897789231,
                2428547226749125428,
                4558011370429746207,
                -5651152056504919590,
                8287666774935615700,
                -6547002819108773810,
                1766121350492720183,
                -7102258667964723369,
                -7040068480069887177,
                1691913734095729159,
                3546620651069764247,
                -8347946926282917566,
                -7249138850689960158,
                4841630149471418809,
                5515442108484378640,
                -513686402064566560,
                -209990682921876800,
                4537956912956938331,
                -6419393999012456169,
                6243269022353421019,
                1601500157868644403,
            ],
            16124351941087046057,
            &[
                [-4312.5, 42.0, -4940.5],
                [-4296.5, 53.0, -4951.5],
                [-4279.5, 45.0, -4937.5],
            ],
        );
    }

    /// `canSpawnStructureAtCoords` over chunks -320..320 on both axes against the real class.
    #[test]
    fn can_spawn_matches_vanilla() {
        let want: &[(i32, i32)] = &[
            (-314, -57),
            (-313, 87),
            (-310, 103),
            (-306, -26),
            (-287, -85),
            (-284, 178),
            (-279, -56),
            (-279, 299),
            (-276, 135),
            (-273, -21),
            (-254, -17),
            (-254, 301),
            (-251, -55),
            (-245, 269),
            (-237, 199),
            (-212, 168),
            (-207, 146),
            (-206, 295),
            (-203, 209),
            (-188, 148),
            (-186, 165),
            (-180, -25),
            (-179, 203),
            (-176, 17),
            (-176, 50),
            (-172, 107),
            (-146, 204),
            (-145, 112),
            (-137, 144),
            (-126, 174),
            (-116, 143),
            (-88, -110),
            (-88, 178),
            (-88, 310),
            (-87, 216),
            (21, -24),
            (47, -48),
            (53, 17),
            (77, -50),
            (86, -12),
            (138, 265),
            (143, 298),
            (199, -304),
            (205, -46),
            (249, -83),
            (268, -84),
            (269, -235),
        ];
        let c = ctx(0);
        let got: Vec<(i32, i32)> = (-320..320)
            .flat_map(|x| (-320..320).map(move |z| (x, z)))
            .filter(|&(x, z)| can_spawn(&c, x, z))
            .collect();
        assert_eq!(got, want);
        let want: &[(i32, i32)] = &[
            (-283, 81),
            (-282, -248),
            (-278, -211),
            (-275, 206),
            (-243, -203),
            (-237, -244),
            (-216, -242),
            (-211, -55),
            (-209, -158),
            (-174, -236),
            (-153, 198),
            (-136, -236),
            (-114, -168),
            (-111, 211),
            (-87, -181),
            (-50, -212),
            (43, -210),
            (45, -185),
            (85, 175),
            (142, 206),
            (168, 303),
            (199, -96),
            (199, -53),
            (201, -143),
            (202, -122),
            (207, 274),
            (209, 51),
            (211, 229),
            (229, -53),
            (231, -217),
            (263, -209),
            (270, -237),
            (294, 80),
            (309, -174),
        ];
        let c = ctx(12345);
        let got: Vec<(i32, i32)> = (-320..320)
            .flat_map(|x| (-320..320).map(move |z| (x, z)))
            .filter(|&(x, z)| can_spawn(&c, x, z))
            .collect();
        assert_eq!(got, want);
        let want: &[(i32, i32)] = &[
            (-269, -310),
            (-247, 235),
            (-218, -145),
            (-216, -309),
            (-186, -179),
            (-184, -308),
            (-183, -116),
            (-177, 297),
            (-170, -154),
            (-160, 237),
            (-148, -300),
            (-147, -180),
            (-146, -45),
            (-120, 264),
            (-113, 206),
            (-72, -83),
            (-49, -284),
            (106, 264),
            (171, 259),
            (194, 258),
            (194, 310),
            (230, 273),
            (239, -22),
            (260, -179),
            (270, 13),
            (296, -22),
            (300, -59),
            (309, -243),
        ];
        let c = ctx(-4172144997902289642);
        let got: Vec<(i32, i32)> = (-320..320)
            .flat_map(|x| (-320..320).map(move |z| (x, z)))
            .filter(|&(x, z)| can_spawn(&c, x, z))
            .collect();
        assert_eq!(got, want);
    }
}
