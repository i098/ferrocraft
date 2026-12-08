//! The block updates that `World.setBlockState` runs on the server while a chunk populates:
//! `Block.onBlockAdded` of a new block and, for flag 3 writes, `Block.onNeighborBlockChange`
//! of the six blocks around. Only the blocks that population places and that change in them
//! are here: torches (`BlockTorch`), rails (`BlockRailBase`), chests (`BlockChest`), sand and
//! gravel, and liquids while a spring ticks at once.

use super::{area::Area, block};
use std::sync::atomic::{AtomicU64, Ordering};

const TORCH: u16 = 50;
const CHEST: u16 = 54;

/// `Block.onBlockAdded` of `state`, just placed at `p`.
pub(super) fn added(a: &mut Area, p: [i32; 3], state: u16) {
    match block::id(state) {
        TORCH => {
            torch_check(a, p);
        }
        CHEST => {
            nearby_chest(a, p);
            for d in HORIZONTAL {
                let q = add(p, d);
                if block::id(a.block(q)) == CHEST {
                    nearby_chest(a, q);
                }
            }
        }
        id if is_rail_id(id) => {
            Rail::new(a, p).realign(a, true);
        }
        id @ (12 | 13) => {
            // `NextTickListEntry.nextTickEntryID`: one count for the whole server, taken
            // also by a tick that runs at once.
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let tick = NEXT.fetch_add(1, Ordering::Relaxed);
            if a.immediate {
                super::decorator::feature::spring::added(a, p, id);
            } else {
                // `WorldServer.pendingTickListEntriesHashSet`: a tick for the same block and
                // place that waits already is not added again.
                let falls = &mut a.chunk(p[0] >> 4, p[2] >> 4).falls;
                if !falls.iter().any(|&(_, q, b)| q == p && b == id) {
                    falls.push((tick, p, id));
                }
            }
        }
        id @ 8..=11 if a.immediate => super::decorator::feature::spring::added(a, p, id),
        _ => {}
    }
}

/// `World.setBlockState(p, state, 3)`: the write, then `notifyNeighborsOfStateChange`.
fn set_notify(a: &mut Area, p: [i32; 3], state: u16) {
    a.put(p, state);
    for d in [
        [-1, 0, 0],
        [1, 0, 0],
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
    ] {
        neighbor_changed(a, add(p, d));
    }
}

/// `Block.onNeighborBlockChange` of the block at `q`.
fn neighbor_changed(a: &mut Area, q: [i32; 3]) {
    let state = a.block(q);
    match block::id(state) {
        TORCH => {
            torch_check(a, q);
        }
        id if is_rail_id(id) => {
            let side = match shape(state) {
                2 => Some([1, 0, 0]),
                3 => Some([-1, 0, 0]),
                4 => Some([0, 0, -1]),
                5 => Some([0, 0, 1]),
                _ => None,
            };
            let drop = !solid_top(a.block(add(q, [0, -1, 0])))
                || side.is_some_and(|d| !solid_top(a.block(add(q, d))));
            if drop {
                set_notify(a, q, 0);
            }
        }
        _ => {}
    }
}

/// `EnumFacing.Plane.HORIZONTAL`: north, east, south, west.
const HORIZONTAL: [[i32; 3]; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

fn add(p: [i32; 3], d: [i32; 3]) -> [i32; 3] {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

/// `World.doesBlockHaveSolidTopSurface`: opaque full cubes, upper stairs and slabs, hoppers
/// and full snow layers.
fn solid_top(state: u16) -> bool {
    let meta = block::meta(state);
    match block::id(state) {
        53 | 67 | 108 | 109 | 114 | 128 | 134..=136 | 156 | 163 | 164 | 180 => meta & 4 != 0,
        44 | 126 | 182 => meta & 8 != 0,
        154 => true,
        78 => meta == 7,
        _ => block::opaque_cube(state),
    }
}

/// `BlockTorch.canPlaceBlockAt` of the torch at `p` with its facing; a torch that has no
/// support breaks (`checkForDrop`).
fn torch_check(a: &mut Area, p: [i32; 3]) {
    let support = match block::meta(a.block(p)) {
        1 => Some([-1, 0, 0]),
        2 => Some([1, 0, 0]),
        3 => Some([0, 0, -1]),
        4 => Some([0, 0, 1]),
        _ => None,
    };
    let ok = match support {
        Some(d) => block::opaque_cube(a.block(add(p, d))),
        None => {
            let below = a.block(add(p, [0, -1, 0]));
            solid_top(below) || matches!(block::id(below), 85 | 113 | 188..=192 | 20 | 139 | 95)
        }
    };
    if !ok {
        set_notify(a, p, 0);
    }
}

/// `BlockChest.checkForSurroundingChests`: a chest beside another turns to match it.
fn nearby_chest(a: &mut Area, p: [i32; 3]) {
    let chest = |d: [i32; 3]| block::id(a.block(add(p, d))) == CHEST;
    // The other chest along one axis, and the two sides across it (`lo` facing first).
    let pair = [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]]
        .into_iter()
        .find(|&d| chest(d));
    let facing = match pair {
        Some(d) => {
            let (side, lo, hi) = if d[0] == 0 {
                ([-1, 0, 0], 4, 5)
            } else {
                ([0, 0, -1], 2, 3)
            };
            let back = [-side[0], 0, -side[2]];
            let full = |s: [i32; 3]| {
                block::opaque_cube(a.block(add(p, s)))
                    || block::opaque_cube(a.block(add(add(p, d), s)))
            };
            let (low, high) = (full(side), full(back));
            match (low, high) {
                (true, false) => hi,
                (false, true) => lo,
                _ if block::meta(a.block(add(p, d))) == lo => lo,
                _ => hi,
            }
        }
        None => block::meta(a.block(p)),
    };
    set_notify(a, p, CHEST << 4 | facing);
}

fn is_rail_id(id: u16) -> bool {
    matches!(id, 27 | 28 | 66 | 157)
}

fn is_rail(a: &Area, p: [i32; 3]) -> bool {
    is_rail_id(block::id(a.block(p)))
}

/// The `EnumRailDirection` meta of a rail state; powered rails keep bit 8 for power.
fn shape(state: u16) -> u16 {
    if block::id(state) == 66 {
        block::meta(state)
    } else {
        block::meta(state) & 7
    }
}

/// `BlockRailBase.Rail`: a rail and the positions it connects to.
struct Rail {
    pos: [i32; 3],
    state: u16,
    /// `isPowered` of the block: straight rails only, no curves.
    straight: bool,
    neighbors: Vec<[i32; 3]>,
}

impl Rail {
    fn new(a: &Area, pos: [i32; 3]) -> Self {
        let state = a.block(pos);
        let mut r = Self {
            pos,
            state,
            straight: block::id(state) != 66,
            neighbors: Vec::new(),
        };
        r.compute(shape(state));
        r
    }

    fn compute(&mut self, shape: u16) {
        let p = self.pos;
        let (n, s, w, e) = (
            add(p, [0, 0, -1]),
            add(p, [0, 0, 1]),
            add(p, [-1, 0, 0]),
            add(p, [1, 0, 0]),
        );
        let up = |q: [i32; 3]| add(q, [0, 1, 0]);
        self.neighbors = match shape {
            0 => vec![n, s],
            1 => vec![w, e],
            2 => vec![w, up(e)],
            3 => vec![up(w), e],
            4 => vec![up(n), s],
            5 => vec![n, up(s)],
            6 => vec![e, s],
            7 => vec![w, s],
            8 => vec![w, n],
            9 => vec![e, n],
            _ => Vec::new(),
        };
    }

    /// `findRailAt`: the rail at `p`, or one block above or below it.
    fn at(a: &Area, p: [i32; 3]) -> Option<Self> {
        [p, add(p, [0, 1, 0]), add(p, [0, -1, 0])]
            .into_iter()
            .find(|&q| is_rail(a, q))
            .map(|q| Self::new(a, q))
    }

    /// `func_150651_b`: drops the neighbours that are not rails connecting back.
    fn correct(&mut self, a: &Area) {
        let mut i = 0;
        while i < self.neighbors.len() {
            match Self::at(a, self.neighbors[i]) {
                Some(r) if r.connects(self.pos) => {
                    self.neighbors[i] = r.pos;
                    i += 1;
                }
                _ => {
                    self.neighbors.remove(i);
                }
            }
        }
    }

    fn connects(&self, p: [i32; 3]) -> bool {
        self.neighbors.iter().any(|q| q[0] == p[0] && q[2] == p[2])
    }

    /// `func_150649_b`.
    fn accepts(&self, other: [i32; 3]) -> bool {
        self.connects(other) || self.neighbors.len() != 2
    }

    /// `func_180361_d`: the rail at `p` would turn toward this one.
    fn wants(&self, a: &Area, p: [i32; 3]) -> bool {
        Self::at(a, p).is_some_and(|mut r| {
            r.correct(a);
            r.accepts(self.pos)
        })
    }

    /// The shape from the four sides that connect; `curve` picks the corner when two sides do.
    fn pick(&self, a: &Area, sides: [bool; 4], exclusive: bool) -> u16 {
        let [n, s, w, e] = sides;
        let line = if exclusive {
            match (n || s, w || e) {
                (true, false) => Some(0),
                (false, true) => Some(1),
                _ => None,
            }
        } else {
            axis(sides)
        };
        let corner = if self.straight { None } else { corner(sides) };
        let mut shape = corner.or(line);
        if exclusive && shape.is_none() {
            let any = if self.straight {
                None
            } else {
                any_corner(sides)
            };
            shape = any.or(axis(sides));
        }
        self.slope(a, shape.unwrap_or(0))
    }

    /// A straight shape rises toward a rail one block up at its end.
    fn slope(&self, a: &Area, shape: u16) -> u16 {
        let up = |d: [i32; 3]| is_rail(a, add(self.pos, [d[0], 1, d[2]]));
        match shape {
            0 if up([0, 0, 1]) => 5,
            0 if up([0, 0, -1]) => 4,
            1 if up([-1, 0, 0]) => 3,
            1 if up([1, 0, 0]) => 2,
            v => v,
        }
    }

    fn with_shape(&self, shape: u16) -> u16 {
        let keep = if block::id(self.state) == 66 {
            0
        } else {
            block::meta(self.state) & 8
        };
        block::id(self.state) << 4 | keep | shape
    }

    /// `func_150645_c`: this rail turns to connect to `other`.
    fn turn_to(&mut self, a: &mut Area, other: [i32; 3]) {
        self.neighbors.push(other);
        let p = self.pos;
        let sides =
            [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]].map(|d| self.connects(add(p, d)));
        let shape = self.pick(a, sides, false);
        self.state = self.with_shape(shape);
        set_notify(a, p, self.state);
    }

    /// `func_180364_a(powered = false, force)`: the rail turns toward the rails around and
    /// those turn back to it.
    fn realign(mut self, a: &mut Area, force: bool) {
        let p = self.pos;
        let sides =
            [[0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]].map(|d| self.wants(a, add(p, d)));
        let shape = self.pick(a, sides, true);
        self.compute(shape);
        self.state = self.with_shape(shape);
        if force || a.block(p) != self.state {
            set_notify(a, p, self.state);
            for q in self.neighbors.clone() {
                if let Some(mut r) = Self::at(a, q) {
                    r.correct(a);
                    if r.accepts(p) {
                        r.turn_to(a, p);
                    }
                }
            }
        }
    }
}

/// East-west wins over north-south when sides on both axes connect.
fn axis([n, s, w, e]: [bool; 4]) -> Option<u16> {
    if w || e {
        Some(1)
    } else if n || s {
        Some(0)
    } else {
        None
    }
}

/// The curve when exactly two sides at a corner connect.
fn corner(sides: [bool; 4]) -> Option<u16> {
    match sides {
        [false, true, false, true] => Some(6),
        [false, true, true, false] => Some(7),
        [true, false, true, false] => Some(8),
        [true, false, false, true] => Some(9),
        _ => None,
    }
}

/// `isPowered` false: north-west, north-east, south-west, south-east, the last that connects.
fn any_corner([n, s, w, e]: [bool; 4]) -> Option<u16> {
    [(s && e, 6), (w && s, 7), (e && n, 9), (n && w, 8)]
        .into_iter()
        .find_map(|(c, v)| c.then_some(v))
}
