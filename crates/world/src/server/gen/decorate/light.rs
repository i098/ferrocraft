//! The vanilla 1.8.9 light engine as it runs while chunks populate: the column sky light of a
//! new chunk (`Chunk.generateSkylightMap`), the height map and column updates of
//! `Chunk.setBlockState`, and `World.checkLight`. Population reads this light (mushrooms, lake
//! grass, ice and snow), so it must match vanilla block for block.

use super::{
    area::{Area, Raw},
    block,
};

/// `EnumSkyBlock`: the sky light (default 15) or the block light (default 0).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Sky,
    Block,
}

impl Kind {
    fn default(self) -> i32 {
        match self {
            Kind::Sky => 15,
            Kind::Block => 0,
        }
    }
}

/// `World.lightUpdateBlockList` length.
const QUEUE: usize = 32768;
/// `World.getSeaLevel()`.
const SEA_LEVEL: i32 = 63;

/// `EnumFacing.values()`: down, up, north, south, west, east.
const FACES: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// `EnumFacing.Plane.HORIZONTAL`: north, east, south, west.
const SIDES: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

fn index(x: i32, y: i32, z: i32) -> usize {
    ((x & 15) << 12 | (z & 15) << 8 | y) as usize
}

fn column(x: i32, z: i32) -> usize {
    ((z & 15) << 4 | (x & 15)) as usize
}

impl Raw {
    fn opacity(&self, x: i32, y: i32, z: i32) -> i32 {
        block::opacity(self.blocks[index(x, y, z)])
    }

    /// Whether the 16-block section at `y` exists (`Chunk.storageArrays[y >> 4] != null`).
    pub(super) fn has_section(&self, y: i32) -> bool {
        self.sections & 1 << (y >> 4) != 0
    }

    /// The sections that the generated blocks fill (`new Chunk(world, primer, x, z)`).
    pub(super) fn fill_sections(&mut self) {
        for y in 0..256 {
            if (0..256).any(|c| block::material(self.blocks[c << 8 | y]) != block::Mat::Air) {
                self.sections |= 1 << (y >> 4);
            }
        }
    }

    /// `Chunk.generateSkylightMap`: the height map and the sky light down each column.
    pub(super) fn sky_map(&mut self) {
        let top = (0..16)
            .rev()
            .find(|&s| self.sections & 1 << s != 0)
            .unwrap_or(0)
            * 16;
        self.lowest = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                if let Some(h) = (1..=top + 16)
                    .rev()
                    .find(|&y| self.opacity(x, y - 1, z) != 0)
                {
                    self.height[column(x, z)] = h;
                    self.lowest = self.lowest.min(h);
                }
                let mut l = 15;
                let mut y = top + 15;
                loop {
                    let mut k = self.opacity(x, y, z);
                    if k == 0 && l != 15 {
                        k = 1;
                    }
                    l -= k;
                    if l > 0 && self.has_section(y) {
                        self.sky[index(x, y, z)] = l as u8;
                    }
                    y -= 1;
                    if y <= 0 || l <= 0 {
                        break;
                    }
                }
            }
        }
    }

    /// `Chunk.getLightFor`.
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        if !self.has_section(y) {
            return if y >= self.height[column(x, z)] {
                kind.default()
            } else {
                0
            };
        }
        let i = index(x, y, z);
        i32::from(match kind {
            Kind::Sky => self.sky[i],
            Kind::Block => self.glow[i],
        })
    }
}

impl Area<'_> {
    /// `World.getLightFor(kind, p)`.
    pub(crate) fn light_for(&self, kind: Kind, [x, y, z]: [i32; 3]) -> i32 {
        let y = y.max(0);
        if y >= 256 {
            return kind.default();
        }
        self.peek(x >> 4, z >> 4)
            .map_or(kind.default(), |c| c.light(kind, x, y, z))
    }

    /// `World.getLight(p)` as `BlockMushroom.canBlockStay` reads it (`Chunk.getLightSubtracted`
    /// with no darkness): 15 in a missing section, else the larger of the sky and block light.
    /// shortcut: a chunk that is not there reads as a missing section; vanilla would generate it.
    pub(crate) fn light(&self, [x, y, z]: [i32; 3]) -> i32 {
        if y < 0 {
            return 0;
        }
        let y = y.min(255);
        match self.peek(x >> 4, z >> 4) {
            Some(c) if c.has_section(y) => {
                let i = index(x, y, z);
                i32::from(c.sky[i].max(c.glow[i]))
            }
            _ => 15,
        }
    }

    /// `World.setLightFor`: a missing section is made, and that reruns the chunk sky map.
    fn set_light(&mut self, kind: Kind, [x, y, z]: [i32; 3], l: i32) {
        if !(0..256).contains(&y) {
            return;
        }
        let Some(c) = self.chunks.get_mut(&(x >> 4, z >> 4)) else {
            return;
        };
        if !c.has_section(y) {
            c.sections |= 1 << (y >> 4);
            c.sky_map();
        }
        let i = index(x, y, z);
        match kind {
            Kind::Sky => c.sky[i] = l as u8,
            Kind::Block => c.glow[i] = l as u8,
        }
    }

    fn sky_access(&self, [x, y, z]: [i32; 3]) -> bool {
        self.peek(x >> 4, z >> 4)
            .is_some_and(|c| y >= c.height[column(x, z)])
    }

    /// `World.getRawLight`: the light that `p` gets from its own block and its six neighbours.
    fn find_light(&self, p: [i32; 3], kind: Kind) -> i32 {
        if kind == Kind::Sky && self.sky_access(p) {
            return 15;
        }
        let s = self.block(p);
        let mut l = match kind {
            Kind::Sky => 0,
            Kind::Block => block::light(s),
        };
        let mut k = block::opacity(s);
        if k >= 15 && block::light(s) > 0 {
            k = 1;
        }
        let k = k.max(1);
        if k >= 15 {
            return 0;
        }
        if l >= 14 {
            return l;
        }
        for d in FACES {
            l = l.max(self.light_for(kind, add(p, d)) - k);
            if l >= 14 {
                return l;
            }
        }
        l
    }

    /// `World.checkLight`: false when the chunks within 17 blocks are not there.
    pub(super) fn check_light(&mut self, p: [i32; 3]) -> bool {
        let sky = self.update_light(Kind::Sky, p);
        self.update_light(Kind::Block, p) | sky
    }

    /// `Chunk.func_150809_p`, which `ChunkProviderServer.populate` runs before the
    /// decoration of chunk `cx`, `cz`: it checks the light of every column, then of the
    /// facing border of each populated neighbour, then rechecks the sky light gaps.
    pub(crate) fn populate_light(&mut self, cx: i32, cz: i32) {
        let (x0, z0) = (cx * 16, cz * 16);
        if !(cx - 1..=cx + 1).all(|x| (cz - 1..=cz + 1).all(|z| self.peek(x, z).is_some())) {
            return;
        }
        for x in 0..16 {
            for z in 0..16 {
                if !self.light_at(x0 + x, z0 + z) {
                    return;
                }
            }
        }
        self.light_borders(cx, cz);
        if self.loaded([x0 + 8, 0, z0 + 8], 16) {
            self.recheck_gaps(x0, z0);
        }
    }

    /// The light of the side of each populated neighbour that faces chunk `cx`, `cz`.
    fn light_borders(&mut self, cx: i32, cz: i32) {
        for [dx, dz] in SIDES {
            if !self.chunk(cx + dx, cz + dz).populated {
                continue;
            }
            for i in 0..16 {
                let (x, z) = match (dx, dz) {
                    (1, _) => (0, i),
                    (-1, _) => (15, i),
                    (_, 1) => (i, 0),
                    _ => (i, 15),
                };
                self.light_at((cx + dx) * 16 + x, (cz + dz) * 16 + z);
            }
        }
    }

    /// `Chunk.recheckGaps(false)` with every column of the chunk at `x0`, `z0` marked.
    fn recheck_gaps(&mut self, x0: i32, z0: i32) {
        for lx in 0..16 {
            for lz in 0..16 {
                let (x, z) = (x0 + lx, z0 + lz);
                let h = self.height(x, z);
                let low = SIDES
                    .iter()
                    .map(|[dx, dz]| {
                        self.peek((x + dx) >> 4, (z + dz) >> 4)
                            .map_or(0, |c| c.lowest)
                    })
                    .min()
                    .unwrap_or(0);
                self.light_gap(x, z, low);
                for [dx, dz] in SIDES {
                    self.light_gap(x + dx, z + dz, h);
                }
            }
        }
    }

    /// `Chunk.checkSkylightNeighborHeight`.
    fn light_gap(&mut self, x: i32, z: i32, y: i32) {
        let t = self.height(x, z);
        if t > y {
            self.sky_column(x, z, y, t + 1);
        } else if t < y {
            self.sky_column(x, z, t, y + 1);
        }
    }

    /// `Chunk.func_150811_f` (`checkLightAt`): down the column from the top section, checks
    /// the light of each open cell under a cover, then of each light source further down.
    fn light_at(&mut self, x: i32, z: i32) -> bool {
        let c = self.chunk(x >> 4, z >> 4);
        let top = (0..16)
            .rev()
            .find(|&s| c.sections & 1 << s != 0)
            .unwrap_or(0)
            * 16;
        let (mut covered, mut bedrock) = (false, false);
        let mut last = 0;
        let mut y = top + 15;
        while y > SEA_LEVEL || y > 0 && !bedrock {
            last = y;
            let k = self.chunk(x >> 4, z >> 4).opacity(x, y, z);
            if k == 255 && y < SEA_LEVEL {
                bedrock = true;
            }
            if !covered && k > 0 {
                covered = true;
            } else if covered && k == 0 && !self.check_light([x, y, z]) {
                return false;
            }
            y -= 1;
        }
        for y in (1..=last).rev() {
            if block::light(self.block([x, y, z])) > 0 {
                self.check_light([x, y, z]);
            }
        }
        true
    }

    /// `World.checkLightFor`: darkens what `p` lit, then spreads the new light, both within 17
    /// blocks, when the chunks within 17 blocks are there (else false).
    fn update_light(&mut self, kind: Kind, o @ [ox, oy, oz]: [i32; 3]) -> bool {
        if !self.loaded(o, 17) {
            return false;
        }
        let pack =
            |[x, y, z]: [i32; 3]| (x - ox + 32) | ((y - oy + 32) << 6) | ((z - oz + 32) << 12);
        let unpack = |v: i32| {
            [
                (v & 63) - 32 + ox,
                (v >> 6 & 63) - 32 + oy,
                (v >> 12 & 63) - 32 + oz,
            ]
        };
        let near = |[x, y, z]: [i32; 3]| (x - ox).abs() + (y - oy).abs() + (z - oz).abs() < 17;
        let mut queue: Vec<i32> = Vec::new();
        let now = self.light_for(kind, o);
        let found = self.find_light(o, kind);
        if found > now {
            queue.push(133152);
        } else if found < now {
            queue.push(133152 | now << 18);
            self.darken(kind, &mut queue, pack, unpack, near);
        }
        self.brighten(kind, queue, pack, unpack, near);
        true
    }

    /// The darken pass of `World.checkLightFor`: clears the light that the old value lit and
    /// leaves the cleared cells in `queue` for the brighten pass.
    fn darken(
        &mut self,
        kind: Kind,
        queue: &mut Vec<i32>,
        pack: impl Fn([i32; 3]) -> i32,
        unpack: impl Fn(i32) -> [i32; 3],
        near: impl Fn([i32; 3]) -> bool,
    ) {
        let mut i = 0;
        while i < queue.len() {
            let v = queue[i];
            i += 1;
            let q = unpack(v);
            let l = v >> 18 & 15;
            if self.light_for(kind, q) != l {
                continue;
            }
            self.set_light(kind, q, 0);
            if l > 0 && near(q) {
                for d in FACES {
                    let n = add(q, d);
                    let k = block::opacity(self.block(n)).max(1);
                    if self.light_for(kind, n) == l - k && queue.len() < QUEUE {
                        queue.push(pack(n) | (l - k) << 18);
                    }
                }
            }
        }
    }

    /// The brighten pass of `World.checkLightFor`: sets each queued cell to its found light
    /// and queues the darker neighbours of each cell that got brighter.
    fn brighten(
        &mut self,
        kind: Kind,
        mut queue: Vec<i32>,
        pack: impl Fn([i32; 3]) -> i32,
        unpack: impl Fn(i32) -> [i32; 3],
        near: impl Fn([i32; 3]) -> bool,
    ) {
        let mut i = 0;
        while i < queue.len() {
            let q = unpack(queue[i]);
            i += 1;
            let l = self.light_for(kind, q);
            let f = self.find_light(q, kind);
            if f == l {
                continue;
            }
            self.set_light(kind, q, f);
            if f > l && near(q) && queue.len() < QUEUE - 6 {
                for d in [
                    [-1, 0, 0],
                    [1, 0, 0],
                    [0, -1, 0],
                    [0, 1, 0],
                    [0, 0, -1],
                    [0, 0, 1],
                ] {
                    let n = add(q, d);
                    if self.light_for(kind, n) < f {
                        queue.push(pack(n));
                    }
                }
            }
        }
    }

    /// The light part of `Chunk.setBlockState` after `new` was put at `p`; `fresh` when the
    /// write made the section at or above the height map.
    pub(super) fn chunk_light(&mut self, [x, y, z]: [i32; 3], new: u16, fresh: bool) {
        let c = self.chunk(x >> 4, z >> 4);
        if fresh {
            c.sky_map();
            return;
        }
        let h = c.height[column(x, z)];
        if block::opacity(new) > 0 {
            if y >= h {
                self.update_height(x, y + 1, z);
            }
        } else if y == h - 1 {
            self.update_height(x, y, z);
        }
    }

    /// `Chunk.relightBlock`: moves the height map of column `x`, `z` to the top opaque block
    /// at or under `y`, relights the column and checks the sky light of it and its neighbours.
    fn update_height(&mut self, x: i32, y: i32, z: i32) {
        let c = self.chunk(x >> 4, z >> 4);
        let old = c.height[column(x, z)] & 255;
        let mut new = old.max(y);
        while new > 0 && c.opacity(x, new - 1, z) == 0 {
            new -= 1;
        }
        if new == old {
            return;
        }
        c.height[column(x, z)] = new;
        c.lowest = c.lowest.min(new);
        let fill = if new < old { 15 } else { 0 };
        for b in new.min(old)..new.max(old) {
            if c.has_section(b) {
                c.sky[index(x, b, z)] = fill;
            }
        }
        let mut l = 15;
        let mut b = new;
        while b > 0 && l > 0 {
            b -= 1;
            l = (l - c.opacity(x, b, z).max(1)).max(0);
            if c.has_section(b) {
                c.sky[index(x, b, z)] = l as u8;
            }
        }
        let (lo, hi) = (new.min(old), new.max(old));
        for [dx, dz] in SIDES {
            self.sky_column(x + dx, z + dz, lo, hi);
        }
        self.sky_column(x, z, lo, hi);
    }

    /// `Chunk.updateSkylightNeighborHeight`.
    fn sky_column(&mut self, x: i32, z: i32, lo: i32, hi: i32) {
        if hi > lo && self.loaded([x, 0, z], 16) {
            for y in lo..hi {
                self.update_light(Kind::Sky, [x, y, z]);
            }
        }
    }
}

fn add(p: [i32; 3], d: [i32; 3]) -> [i32; 3] {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}
