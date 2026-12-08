//! Noise terrain, ported from vanilla 1.8.9 `ChunkProviderGenerate` with the default
//! `ChunkProviderSettings`: `setBlocksInChunk` (stone and water from 3D noise and the biome
//! heights), `replaceBlocksForBiome` (bedrock and biome surface blocks), then the carvers.
//!
//! Blocks are `ChunkPrimer` states (`id << 4 | meta`) at index `x << 12 | z << 8 | y`.

mod perlin;
pub(crate) mod simplex;
mod surface;
#[cfg(test)]
mod tests;

use super::{carver, layer, WorldType};
use crate::server::JavaRandom;
use perlin::Octaves;
use simplex::Perlin;
use surface::{Col, Surface};

pub use surface::NULL;

/// `ChunkProviderSettings` defaults.
const COORD_SCALE: f32 = 684.412;
const HEIGHT_SCALE: f32 = 684.412;
const LIMIT_SCALE: f64 = 512.0;
const BASE_SIZE: f64 = 8.5;
const STRETCH_Y: f64 = 12.0;
const SEA_LEVEL: usize = 63;
const STONE: u16 = 1 << 4;
const WATER: u16 = 9 << 4;

/// `(minHeight, maxHeight)` of the biome ids; an id with no biome reads as ocean `(-1.0, 0.1)`.
const HEIGHTS: [(&[u8], (f32, f32)); 22] = [
    (&[1, 2, 12, 35, 129], (0.125, 0.05)),
    (&[3, 34, 131, 162], (1.0, 0.5)),
    (&[4, 8, 9, 21, 23, 27, 29, 37, 165], (0.1, 0.2)),
    (&[132], (0.1, 0.4)),
    (&[5, 30, 32, 160, 161], (0.2, 0.2)),
    (&[6], (-0.2, 0.1)),
    (&[7, 11], (-0.5, 0.0)),
    (&[13, 17, 18, 19, 22, 28, 31, 33, 166, 167], (0.45, 0.3)),
    (&[14], (0.2, 0.3)),
    (&[15, 16, 26], (0.0, 0.025)),
    (&[20], (0.8, 0.3)),
    (&[24], (-1.8, 0.1)),
    (&[25], (0.1, 0.8)),
    (&[36, 38, 39], (1.5, 0.025)),
    (&[130], (0.225, 0.25)),
    (&[133, 158], (0.3, 0.4)),
    (&[134], (-0.1, 0.3)),
    (&[140], (0.425, 0.450_000_02)),
    (&[149, 151, 155, 157], (0.2, 0.4)),
    (&[156], (0.55, 0.5)),
    (&[163], (0.3625, 1.225)),
    (&[164], (1.05, 1.212_500_1)),
];

fn heights(id: u8) -> (f32, f32) {
    HEIGHTS
        .iter()
        .find(|(ids, _)| ids.contains(&id))
        .map_or((-1.0, 0.1), |&(_, h)| h)
}

/// The noise generators of one world, seeded like `ChunkProviderGenerate`'s constructor.
pub struct Generator {
    seed: i64,
    world_type: WorldType,
    lower: Octaves,
    upper: Octaves,
    main: Octaves,
    surface_noise: Perlin,
    depth: Octaves,
    surface: Surface,
}

impl Generator {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        let mut r = JavaRandom::new(seed as u64);
        let lower = Octaves::new(&mut r, 16);
        let upper = Octaves::new(&mut r, 16);
        let main = Octaves::new(&mut r, 8);
        let surface_noise = Perlin::new(&mut r, 4);
        Octaves::new(&mut r, 10); // noiseGen5: unused, but it takes its numbers from `r`.
        let depth = Octaves::new(&mut r, 16);
        Self {
            seed,
            world_type,
            lower,
            upper,
            main,
            surface_noise,
            depth,
            surface: Surface::new(seed),
        }
    }

    pub fn world_type(&self) -> WorldType {
        self.world_type
    }

    /// The blocks of chunk (`cx`, `cz`) before decoration (`provideChunk` with no structures),
    /// and its biome ids indexed `z << 4 | x`.
    pub fn chunk(&self, cx: i32, cz: i32) -> (Box<[u16; 65536]>, [u8; 256]) {
        let mut p = Box::new([0u16; 65536]);
        let area =
            layer::biomes_for_area(self.seed, self.world_type, cx * 4 - 2, cz * 4 - 2, 10, 10);
        fill(&mut p, &self.density(cx * 4, cz * 4, &area));
        let mut r = JavaRandom::new(
            i64::from(cx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541)) as u64,
        );
        let biomes = layer::biomes_for_chunk(self.seed, self.world_type, cx, cz);
        let (x0, z0) = (cx * 16, cz * 16);
        let noise = self
            .surface_noise
            .grid(f64::from(x0), f64::from(z0), [16, 16], 0.0625);
        // `topBlock` fields that `genTerrainBlocks` rewrites, by biome object.
        let mut fields = [None; 256];
        // Vanilla passes the biome and noise of (j, i) with world column (i, j), and the
        // biome writes to primer column (j, i): the swaps cancel for the blocks.
        for i in 0..16 {
            for j in 0..16 {
                let c = Col {
                    at: j << 12 | i << 8,
                    x: x0 + i as i32,
                    z: z0 + j as i32,
                    noise: noise[j + i * 16],
                };
                if let Some((owner, top)) =
                    self.surface
                        .generate(biomes[j + i * 16], &mut p[..], &mut r, &c)
                {
                    fields[usize::from(owner)] = Some(top);
                }
            }
        }
        // Each biome of the chunk ran its `genTerrainBlocks` above, so the fields its carvers
        // read are the ones the last of its columns left.
        let top = |x: i32, z: i32| {
            let id = biomes[((z & 15) << 4 | (x & 15)) as usize];
            fields[usize::from(id)].unwrap_or_else(|| surface::top_block(id))
        };
        carver::carve(self.seed, cx, cz, &mut p, &top);
        (p, biomes)
    }

    /// `func_147423_a`: the 5x5x33 density grid of the chunk at noise cell (`x`, `z`).
    fn density(&self, x: i32, z: i32, biomes: &[u8]) -> Vec<f64> {
        let depth = self.depth.solid([x, 10, z], [5, 1, 5], [200.0, 1.0, 200.0]);
        let (c, h) = (f64::from(COORD_SCALE), f64::from(HEIGHT_SCALE));
        let main_scale = [
            f64::from(COORD_SCALE / 80.0),
            f64::from(HEIGHT_SCALE / 160.0),
            f64::from(COORD_SCALE / 80.0),
        ];
        let main = self.main.solid([x, 0, z], [5, 33, 5], main_scale);
        let lower = self.lower.solid([x, 0, z], [5, 33, 5], [c, h, c]);
        let upper = self.upper.solid([x, 0, z], [5, 33, 5], [c, h, c]);
        let mut out = vec![0.0; 825];
        for k in 0..5 {
            for l in 0..5 {
                let (scale, base) = self.blend(biomes, k, l);
                let n = k * 5 + l;
                let base = f64::from(base) + depth_noise(depth[n]) * 0.2;
                let base = base * BASE_SIZE / 8.0;
                let center = BASE_SIZE + base * 4.0;
                for y in 0..33 {
                    let i = n * 33 + y;
                    let mut d1 = (y as f64 - center) * STRETCH_Y * 128.0 / 256.0 / f64::from(scale);
                    if d1 < 0.0 {
                        d1 *= 4.0;
                    }
                    let lo = lower[i] / LIMIT_SCALE;
                    let hi = upper[i] / LIMIT_SCALE;
                    let t = (main[i] / 10.0 + 1.0) / 2.0;
                    let mut d = clamp_lerp(lo, hi, t) - d1;
                    if y > 29 {
                        let f = f64::from((y - 29) as f32 / 3.0);
                        d = d * (1.0 - f) + -10.0 * f;
                    }
                    out[i] = d;
                }
            }
        }
        out
    }

    /// The parabolic blend of the 5x5 biome heights around noise column (`k`, `l`):
    /// `(scale, depth)` after vanilla's `* 0.9 + 0.1` and `(* 4 - 1) / 8`.
    fn blend(&self, biomes: &[u8], k: usize, l: usize) -> (f32, f32) {
        let (center, _) = heights(biomes[k + 2 + (l + 2) * 10]);
        let (mut scale, mut depth, mut weight) = (0.0f32, 0.0f32, 0.0f32);
        for j in 0..5 {
            for m in 0..5 {
                let (min, max) = heights(biomes[k + j + (l + m) * 10]);
                let (mut f5, mut f6) = (min, max);
                if self.world_type == WorldType::Amplified && f5 > 0.0 {
                    f5 = 1.0 + f5 * 2.0;
                    f6 = 1.0 + f6 * 4.0;
                }
                let (dj, dm) = (j as i32 - 2, m as i32 - 2);
                let para = 10.0 / (((dj * dj + dm * dm) as f32 + 0.2) as f64).sqrt() as f32;
                let mut f7 = para / (f5 + 2.0);
                if min > center {
                    f7 /= 2.0;
                }
                scale += f6 * f7;
                depth += f5 * f7;
                weight += f7;
            }
        }
        (
            scale / weight * 0.9 + 0.1,
            (depth / weight * 4.0 - 1.0) / 8.0,
        )
    }
}

/// The depth noise of one column, mapped into [-1/2.8, 1/8] like vanilla.
fn depth_noise(v: f64) -> f64 {
    let mut d = v / 8000.0;
    if d < 0.0 {
        d = -d * 0.3;
    }
    d = d * 3.0 - 2.0;
    if d < 0.0 {
        d /= 2.0;
        if d < -1.0 {
            d = -1.0;
        }
        d / 1.4 / 2.0
    } else {
        d.min(1.0) / 8.0
    }
}

/// `MathHelper.denormalizeClamp`.
fn clamp_lerp(a: f64, b: f64, t: f64) -> f64 {
    if t < 0.0 {
        a
    } else if t > 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

/// `setBlocksInChunk`: trilinear interpolation of the density grid; stone where it is positive,
/// water below the sea elsewhere.
fn fill(p: &mut [u16; 65536], d: &[f64]) {
    for i in 0..4 {
        for l in 0..4 {
            let at = |a: usize, b: usize| ((i + a) * 5 + l + b) * 33;
            let c = [at(0, 0), at(0, 1), at(1, 0), at(1, 1)];
            for y in 0..32 {
                let mut v = c.map(|c| d[c + y]);
                let dv = [0, 1, 2, 3].map(|n| (d[c[n] + y + 1] - v[n]) * 0.125);
                for j in 0..8 {
                    fill_slice(p, [i * 4, y * 8 + j, l * 4], v);
                    for n in 0..4 {
                        v[n] += dv[n];
                    }
                }
            }
        }
    }
}

/// One 4x4 horizontal slice of a cell, from its corner densities `(x0z0, x0z1, x1z0, x1z1)`.
fn fill_slice(p: &mut [u16; 65536], [x, y, z]: [usize; 3], [d1, d2, d3, d4]: [f64; 4]) {
    let (mut a, mut b) = (d1, d2);
    let (da, db) = ((d3 - d1) * 0.25, (d4 - d2) * 0.25);
    for k in 0..4 {
        let step = (b - a) * 0.25;
        let mut v = a - step;
        for m in 0..4 {
            v += step;
            let i = (x + k) << 12 | (z + m) << 8 | y;
            if v > 0.0 {
                p[i] = STONE;
            } else if y < SEA_LEVEL {
                p[i] = WATER;
            }
        }
        a += da;
        b += db;
    }
}
