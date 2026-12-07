//! The `GenLayer` subclasses. Each `getInts(x, z, w, h)` returns `w * h` ids, row-major by z.

use super::biome::{class, equal_or_mesa_plateau, exists, mesa, oceanic, snowy, temp, Temp};
use std::rc::Rc;

const M: i64 = 6364136223846793005;
const A: i64 = 1442695040888963407;

fn mix(s: i64) -> i64 {
    s.wrapping_mul(s.wrapping_mul(M).wrapping_add(A))
}

/// `GenLayer.worldGenSeed` after `GenLayer(baseSeed)` and `initWorldGenSeed(seed)`.
fn world_gen_seed(seed: i64, base: i64) -> i64 {
    let mut b = base;
    for _ in 0..3 {
        b = mix(b).wrapping_add(base);
    }
    let mut w = seed;
    for _ in 0..3 {
        w = mix(w).wrapping_add(b);
    }
    w
}

/// `GenLayer.chunkSeed` and its `nextInt`.
struct Rng {
    world: i64,
    chunk: i64,
}

impl Rng {
    fn at(world: i64, x: i64, z: i64) -> Self {
        let mut c = world;
        for v in [x, z, x, z] {
            c = mix(c).wrapping_add(v);
        }
        Rng { world, chunk: c }
    }

    fn next(&mut self, n: i32) -> i32 {
        let mut r = ((self.chunk >> 24) % n as i64) as i32;
        if r < 0 {
            r += n;
        }
        self.chunk = mix(self.chunk).wrapping_add(self.world);
        r
    }

    fn pick(&mut self, v: &[i32]) -> i32 {
        v[self.next(v.len() as i32) as usize]
    }

    /// `GenLayer.selectModeOrRandom`.
    fn mode_or_random(&mut self, a: i32, b: i32, c: i32, d: i32) -> i32 {
        if b == c && c == d {
            b
        } else if (a == b && (a == c || a == d || c != d))
            || (a == c && (a == d || b != d))
            || (a == d && b != c)
        {
            a
        } else if (b == c && a != d) || (b == d && a != c) {
            b
        } else if c == d && a != b {
            c
        } else {
            self.pick(&[a, b, c, d])
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Op {
    Island,
    Zoom,
    FuzzyZoom,
    AddIsland,
    RemoveTooMuchOcean,
    AddSnow,
    EdgeCoolWarm,
    EdgeHeatIce,
    EdgeSpecial,
    AddMushroomIsland,
    DeepOcean,
    Biome,
    RiverInit,
    BiomeEdge,
    Hills,
    River,
    Smooth,
    RareBiome,
    Shore,
    RiverMix,
    VoronoiZoom,
}

/// The parent layers: `GenLayerIsland` has none, `GenLayerHills` and `GenLayerRiverMix` two.
pub(super) enum Src {
    None,
    One(Rc<Layer>),
    Two(Rc<Layer>, Rc<Layer>),
}

pub(super) struct Layer {
    ws: i64,
    op: Op,
    src: Src,
}

/// A cell of a padded parent area and its eight neighbours.
struct Nbr {
    c: i32,
    n: i32,
    e: i32,
    s: i32,
    w: i32,
    nw: i32,
    ne: i32,
    sw: i32,
    se: i32,
}

impl Nbr {
    fn cross(&self) -> [i32; 4] {
        [self.n, self.e, self.w, self.s]
    }
}

const WARM: [i32; 6] = [2, 2, 2, 35, 35, 1];
const MEDIUM: [i32; 6] = [4, 29, 3, 1, 27, 6];
const COLD: [i32; 4] = [4, 3, 5, 1];
const ICE: [i32; 4] = [12, 12, 12, 30];

impl Layer {
    pub(super) fn new(seed: i64, base: i64, op: Op, src: Src) -> Rc<Self> {
        Rc::new(Layer {
            ws: world_gen_seed(seed, base),
            op,
            src,
        })
    }

    /// A layer that `initWorldGenSeed` never reaches keeps `worldGenSeed` 0.
    pub(super) fn uninit(op: Op, a: Rc<Layer>) -> Rc<Self> {
        Rc::new(Layer {
            ws: 0,
            op,
            src: Src::One(a),
        })
    }

    pub(super) fn get(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        match &self.src {
            Src::None => self.island(x, z, w, h),
            Src::Two(a, b) if matches!(self.op, Op::Hills) => self.hills(a, b, x, z, w, h),
            Src::Two(a, b) => Self::river_mix(a, b, x, z, w, h),
            Src::One(a) => match self.op {
                Op::Zoom | Op::FuzzyZoom => self.zoom(a, x, z, w, h),
                Op::VoronoiZoom => self.voronoi(a, x, z, w, h),
                Op::EdgeSpecial | Op::Biome | Op::RiverInit => self.point(a, x, z, w, h),
                _ => self.padded(a, x, z, w, h),
            },
        }
    }

    fn island(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let mut out = Vec::with_capacity((w * h) as usize);
        for i in 0..h {
            for j in 0..w {
                out.push((Rng::at(self.ws, (x + j) as i64, (z + i) as i64).next(10) == 0) as i32);
            }
        }
        if x > -w && x <= 0 && z > -h && z <= 0 {
            out[(-x - z * w) as usize] = 1;
        }
        out
    }

    /// `GenLayerZoom` and `GenLayerFuzzyZoom`.
    fn zoom(&self, a: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let (px, pz, pw, ph) = (x >> 1, z >> 1, (w >> 1) + 2, (h >> 1) + 2);
        let p = a.get(px, pz, pw, ph);
        let tw = (pw - 1) << 1;
        let mut t = vec![0; (tw * ((ph - 1) << 1)) as usize];
        let fuzzy = matches!(self.op, Op::FuzzyZoom);
        for j in 0..ph - 1 {
            let mut k = ((j << 1) * tw) as usize;
            let mut a = p[(j * pw) as usize];
            let mut c = p[((j + 1) * pw) as usize];
            for i in 0..pw - 1 {
                let mut r = Rng::at(self.ws, ((i + px) << 1) as i64, ((j + pz) << 1) as i64);
                let b = p[(i + 1 + j * pw) as usize];
                let d = p[(i + 1 + (j + 1) * pw) as usize];
                t[k] = a;
                t[k + tw as usize] = r.pick(&[a, c]);
                k += 1;
                t[k] = r.pick(&[a, b]);
                t[k + tw as usize] = if fuzzy {
                    r.pick(&[a, b, c, d])
                } else {
                    r.mode_or_random(a, b, c, d)
                };
                k += 1;
                a = b;
                c = d;
            }
        }
        crop(&t, tw, x & 1, z & 1, w, h)
    }

    fn voronoi(&self, a: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let (x, z) = (x - 2, z - 2);
        let (px, pz, pw, ph) = (x >> 2, z >> 2, (w >> 2) + 2, (h >> 2) + 2);
        let p = a.get(px, pz, pw, ph);
        let tw = (pw - 1) << 2;
        let mut t = vec![0; (tw * ((ph - 1) << 2)) as usize];
        let jitter = |cx: i32, cz: i32, dx: f64, dz: f64| {
            let mut r = Rng::at(self.ws, (cx << 2) as i64, (cz << 2) as i64);
            let mut f = || (r.next(1024) as f64 / 1024.0 - 0.5) * 3.6;
            let fx = f() + dx;
            (fx, f() + dz)
        };
        for l in 0..ph - 1 {
            let mut a = p[(l * pw) as usize] & 255;
            let mut c = p[((l + 1) * pw) as usize] & 255;
            for i in 0..pw - 1 {
                let pts = [
                    jitter(i + px, l + pz, 0.0, 0.0),
                    jitter(i + px + 1, l + pz, 4.0, 0.0),
                    jitter(i + px, l + pz + 1, 0.0, 4.0),
                    jitter(i + px + 1, l + pz + 1, 4.0, 4.0),
                ];
                let b = p[(i + 1 + l * pw) as usize] & 255;
                let d = p[(i + 1 + (l + 1) * pw) as usize] & 255;
                for zz in 0..4 {
                    let row = (((l << 2) + zz) * tw + (i << 2)) as usize;
                    for xx in 0..4 {
                        let dist = pts.map(|(px, pz)| {
                            (zz as f64 - pz) * (zz as f64 - pz)
                                + (xx as f64 - px) * (xx as f64 - px)
                        });
                        let less = |n: usize| (0..4).all(|o| o == n || dist[n] < dist[o]);
                        t[row + xx as usize] = if less(0) {
                            a
                        } else if less(1) {
                            b
                        } else if less(2) {
                            c
                        } else {
                            d
                        };
                    }
                }
                a = b;
                c = d;
            }
        }
        crop(&t, tw, x & 3, z & 3, w, h)
    }

    /// Layers that read only the same cell of the parent.
    fn point(&self, a: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let mut p = a.get(x, z, w, h);
        for i in 0..h {
            for j in 0..w {
                let v = &mut p[(j + i * w) as usize];
                let mut r = Rng::at(self.ws, (x + j) as i64, (z + i) as i64);
                *v = match self.op {
                    Op::EdgeSpecial if *v != 0 && r.next(13) == 0 => {
                        *v | (((1 + r.next(15)) << 8) & 3840)
                    }
                    Op::Biome => biome(&mut r, *v),
                    Op::RiverInit if *v > 0 => r.next(299999) + 2,
                    Op::RiverInit => 0,
                    _ => *v,
                };
            }
        }
        p
    }

    /// Layers that read a cell and its neighbours from a parent area one wider on each side.
    fn padded(&self, a: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let p = a.get(x - 1, z - 1, pw, h + 2);
        let at = |i: i32, j: i32| p[(j + i * pw) as usize];
        let mut out = Vec::with_capacity((w * h) as usize);
        for i in 0..h {
            for j in 0..w {
                let n = Nbr {
                    c: at(i + 1, j + 1),
                    n: at(i, j + 1),
                    e: at(i + 1, j + 2),
                    s: at(i + 2, j + 1),
                    w: at(i + 1, j),
                    nw: at(i, j),
                    ne: at(i, j + 2),
                    sw: at(i + 2, j),
                    se: at(i + 2, j + 2),
                };
                let mut r = Rng::at(self.ws, (x + j) as i64, (z + i) as i64);
                out.push(self.cell(&mut r, &n));
            }
        }
        out
    }

    fn cell(&self, r: &mut Rng, n: &Nbr) -> i32 {
        let k = n.c;
        let cross = n.cross();
        match self.op {
            Op::AddIsland => add_island(r, n),
            Op::RemoveTooMuchOcean => {
                if k == 0 && cross == [0; 4] && r.next(2) == 0 {
                    1
                } else {
                    k
                }
            }
            Op::AddSnow if k == 0 => 0,
            Op::AddSnow => match r.next(6) {
                0 => 4,
                1 => 3,
                _ => 1,
            },
            Op::EdgeCoolWarm if k == 1 && cross.iter().any(|&v| v == 3 || v == 4) => 2,
            Op::EdgeHeatIce if k == 4 && cross.iter().any(|&v| v == 1 || v == 2) => 3,
            Op::AddMushroomIsland
                if k == 0 && [n.nw, n.ne, n.sw, n.se] == [0; 4] && r.next(100) == 0 =>
            {
                14
            }
            Op::DeepOcean if k == 0 && cross == [0; 4] => 24,
            Op::BiomeEdge => biome_edge(n),
            Op::River => {
                let f = |v: i32| if v >= 2 { 2 + (v & 1) } else { v };
                if cross.iter().all(|&v| f(v) == f(k)) {
                    -1
                } else {
                    7
                }
            }
            Op::Smooth => {
                if n.w == n.e && n.n == n.s {
                    if r.next(2) == 0 {
                        n.w
                    } else {
                        n.n
                    }
                } else if n.n == n.s {
                    n.n
                } else if n.w == n.e {
                    n.w
                } else {
                    k
                }
            }
            Op::RareBiome if r.next(57) == 0 && k == 1 => 129,
            Op::Shore => shore(n),
            _ => k,
        }
    }

    fn hills(&self, a: &Layer, b: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let p = a.get(x - 1, z - 1, pw, h + 2);
        let q = b.get(x - 1, z - 1, pw, h + 2);
        let mut out = Vec::with_capacity((w * h) as usize);
        for i in 0..h {
            for j in 0..w {
                let at = |di: i32, dj: i32| p[(j + dj + (i + di) * pw) as usize];
                let k = at(1, 1);
                let l = q[(j + 1 + (i + 1) * pw) as usize];
                let mut r = Rng::at(self.ws, (x + j) as i64, (z + i) as i64);
                let v = if k != 0 && l >= 2 && (l - 2) % 29 == 1 && k < 128 {
                    if exists(k + 128) {
                        k + 128
                    } else {
                        k
                    }
                } else {
                    let flag = (l - 2) % 29 == 0;
                    if r.next(3) != 0 && !flag {
                        k
                    } else {
                        let mut i1 = hill_of(&mut r, k);
                        if flag && i1 != k {
                            i1 = if exists(i1 + 128) { i1 + 128 } else { k };
                        }
                        let same = [at(0, 1), at(1, 2), at(1, 0), at(2, 1)]
                            .iter()
                            .filter(|&&v| equal_or_mesa_plateau(v, k))
                            .count();
                        if i1 != k && same >= 3 {
                            i1
                        } else {
                            k
                        }
                    }
                };
                out.push(v);
            }
        }
        out
    }

    fn river_mix(a: &Layer, b: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let mut a = a.get(x, z, w, h);
        let b = b.get(x, z, w, h);
        for (v, &r) in a.iter_mut().zip(&b) {
            if *v != 0 && *v != 24 && r == 7 {
                *v = match *v {
                    12 => 11,
                    14 | 15 => 15,
                    _ => r & 255,
                };
            }
        }
        a
    }
}

fn crop(t: &[i32], tw: i32, ox: i32, oz: i32, w: i32, h: i32) -> Vec<i32> {
    let mut out = Vec::with_capacity((w * h) as usize);
    for k in 0..h {
        let s = ((k + oz) * tw + ox) as usize;
        out.extend_from_slice(&t[s..s + w as usize]);
    }
    out
}

fn add_island(r: &mut Rng, n: &Nbr) -> i32 {
    let k = n.c;
    let corners = [n.nw, n.ne, n.sw, n.se];
    if k != 0 || corners == [0; 4] {
        if k > 0 && corners.contains(&0) && r.next(5) == 0 {
            if k == 4 {
                4
            } else {
                0
            }
        } else {
            k
        }
    } else {
        let mut bound = 1;
        let mut v = 1;
        for c in corners {
            if c != 0 {
                if r.next(bound) == 0 {
                    v = c;
                }
                bound += 1;
            }
        }
        if r.next(3) == 0 {
            v
        } else if v == 4 {
            4
        } else {
            0
        }
    }
}

/// `GenLayerBiome.getInts` for one cell.
fn biome(r: &mut Rng, v: i32) -> i32 {
    let special = (v & 3840) >> 8;
    let k = v & !3840;
    match k {
        _ if oceanic(k) || k == 14 => k,
        1 if special > 0 => {
            if r.next(3) == 0 {
                39
            } else {
                38
            }
        }
        1 => r.pick(&WARM),
        2 if special > 0 => 21,
        2 => r.pick(&MEDIUM),
        3 if special > 0 => 32,
        3 => r.pick(&COLD),
        4 => r.pick(&ICE),
        _ => 14,
    }
}

/// `GenLayerBiomeEdge.canBiomesBeNeighbors`.
fn can_neighbor(a: i32, b: i32) -> bool {
    if equal_or_mesa_plateau(a, b) {
        return true;
    }
    match (temp(a), temp(b)) {
        (Some(x), Some(y)) => x == y || x == Temp::Medium || y == Temp::Medium,
        _ => false,
    }
}

fn biome_edge(n: &Nbr) -> i32 {
    let k = n.c;
    let cross = n.cross();
    if equal_or_mesa_plateau(k, 3) {
        return if cross.iter().all(|&v| can_neighbor(v, 3)) {
            k
        } else {
            20
        };
    }
    for (target, edge) in [(38, 37), (39, 37), (32, 5)] {
        if k == target {
            return if cross.iter().all(|&v| equal_or_mesa_plateau(v, target)) {
                k
            } else {
                edge
            };
        }
    }
    match k {
        2 if cross.contains(&12) => 34,
        6 if cross.iter().any(|&v| v == 2 || v == 30 || v == 12) => 1,
        6 if cross.contains(&21) => 23,
        _ => k,
    }
}

/// The hill variant that `GenLayerHills` tries for biome `k`.
fn hill_of(r: &mut Rng, k: i32) -> i32 {
    match k {
        2 => 17,
        4 => 18,
        27 => 28,
        29 => 1,
        5 => 19,
        32 => 33,
        30 => 31,
        1 => {
            if r.next(3) == 0 {
                18
            } else {
                4
            }
        }
        12 => 13,
        21 => 22,
        0 => 24,
        3 => 34,
        35 => 36,
        _ if equal_or_mesa_plateau(k, 38) => 37,
        24 if r.next(3) == 0 => {
            if r.next(2) == 0 {
                1
            } else {
                4
            }
        }
        _ => k,
    }
}

fn jungle_compatible(v: i32) -> bool {
    class(v) == Some(21) || matches!(v, 23 | 21 | 22 | 4 | 5) || oceanic(v)
}

fn shore(n: &Nbr) -> i32 {
    let k = n.c;
    let cross = n.cross();
    let near_ocean = cross.iter().any(|&v| oceanic(v));
    match k {
        14 if cross.contains(&0) => 15,
        14 => k,
        _ if class(k) == Some(21) => {
            if !cross.iter().all(|&v| jungle_compatible(v)) {
                23
            } else if near_ocean {
                16
            } else {
                k
            }
        }
        3 | 34 | 20 if near_ocean => 25,
        3 | 34 | 20 => k,
        _ if snowy(k) && near_ocean => 26,
        _ if snowy(k) => k,
        37 | 38 if near_ocean => k,
        37 | 38 if cross.iter().all(|&v| mesa(v)) => k,
        37 | 38 => 2,
        0 | 24 | 7 | 6 => k,
        _ if near_ocean => 16,
        _ => k,
    }
}
