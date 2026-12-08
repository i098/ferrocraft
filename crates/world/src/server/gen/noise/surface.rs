//! `BiomeGenBase.genTerrainBlocks` and its overrides: bedrock, then the top and filler blocks of
//! each biome over the noise stone.
//!
//! Blocks are `ChunkPrimer` states (`id << 4 | meta`) at index `x << 12 | z << 8 | y`.

use super::simplex::Perlin;
use crate::server::JavaRandom;

const AIR: u16 = 0;
const STONE: u16 = 1 << 4;
const GRASS: u16 = 2 << 4;
const DIRT: u16 = 3 << 4;
const COARSE_DIRT: u16 = 3 << 4 | 1;
const PODZOL: u16 = 3 << 4 | 2;
const BEDROCK: u16 = 7 << 4;
const WATER: u16 = 9 << 4;
const SAND: u16 = 12 << 4;
const RED_SAND: u16 = 12 << 4 | 1;
const GRAVEL: u16 = 13 << 4;
const SANDSTONE: u16 = 24 << 4;
const ICE: u16 = 79 << 4;
const SNOW: u16 = 80 << 4;
const MYCELIUM: u16 = 110 << 4;
const WATERLILY: u16 = 111 << 4;
const STAINED_CLAY: u16 = 159 << 4;
const HARDENED_CLAY: u16 = 172 << 4;
const RED_SANDSTONE: u16 = 179 << 4;
/// `ChunkPrimer.setBlockState(null)` stores `(char) -1`; it reads back as air.
pub const NULL: u16 = 0xffff;
const SEA: i32 = 63;

/// `EnumDyeColor` metas of the mesa bands.
const fn clay(meta: u16) -> u16 {
    STAINED_CLAY | meta
}
const ORANGE: u16 = clay(1);

fn is_air(b: u16) -> bool {
    b == AIR || b == NULL
}

/// `biome.topBlock` of `id` as the carvers read it (`BiomeGenBase` constructor values) before
/// any `genTerrainBlocks` call rewrites it (see [`Surface::generate`]).
pub(super) fn top_block(id: u8) -> u16 {
    blocks(base(id)).0
}

/// The biome object whose `topBlock` field `genTerrainBlocks` of `id` rewrites: hills, mega
/// taigas and mutated savannas. 161 is a `BiomeGenMutated` that calls the method of 33.
fn field_owner(id: u8) -> Option<u8> {
    match id {
        3 | 20 | 34 | 131 | 162 | 32 | 33 | 160 | 163 | 164 => Some(id),
        161 => Some(33),
        _ => None,
    }
}

/// The base biome whose `genTerrainBlocks` a `BiomeGenMutated` calls.
fn base(id: u8) -> u8 {
    match id {
        130 | 133 | 134 | 149 | 151 | 155..=158 => id - 128,
        _ => id,
    }
}

/// `(topBlock, fillerBlock)`.
fn blocks(id: u8) -> (u16, u16) {
    match id {
        2 | 16 | 17 | 26 => (SAND, SAND),
        14 | 15 => (MYCELIUM, DIRT),
        25 => (STONE, STONE),
        37..=39 | 165..=167 => (RED_SAND, STAINED_CLAY),
        140 => (SNOW, DIRT),
        _ => (GRASS, DIRT),
    }
}

/// `getFloatTemperature(pos) < 0.15F` below the sea, where height does not cool it.
fn cold(id: u8) -> bool {
    matches!(id, 10..=13 | 26 | 30 | 31 | 140)
}

/// The per-world state of the surface pass.
pub(super) struct Surface {
    /// `BiomeGenSwamp.GRASS_COLOR_NOISE`.
    swamp: Perlin,
    mesa: Mesa,
}

/// One column of the primer: its index base, world `x`, `z` and surface `noise`.
pub(super) struct Col {
    pub(super) at: usize,
    pub(super) x: i32,
    pub(super) z: i32,
    pub(super) noise: f64,
}

impl Surface {
    pub(super) fn new(seed: i64) -> Self {
        Self {
            swamp: Perlin::new(&mut JavaRandom::new(2345), 1),
            mesa: Mesa::new(seed),
        }
    }

    /// `biome.genTerrainBlocks(world, rand, primer, x, z, noise)`; returns the biome object
    /// whose `topBlock` field it rewrote and the new value, which the carvers then read.
    pub(super) fn generate(
        &self,
        id: u8,
        p: &mut [u16],
        r: &mut JavaRandom,
        c: &Col,
    ) -> Option<(u8, u16)> {
        let id = base(id);
        let (top, filler) = blocks(id);
        let n = c.noise;
        let (top, filler) = match id {
            3 | 20 | 34 | 131 | 162 => hills(id, n),
            32 | 33 | 160 | 161 if n > 1.75 => (COARSE_DIRT, DIRT),
            32 | 33 | 160 | 161 if n > -0.95 => (PODZOL, DIRT),
            163 | 164 if n > 1.75 => (STONE, STONE),
            163 | 164 if n > -0.5 => (COARSE_DIRT, DIRT),
            37..=39 | 165..=167 => {
                self.mesa.generate(id, p, r, c);
                return None;
            }
            6 => {
                self.swamp_water(p, c);
                (top, filler)
            }
            _ => (top, filler),
        };
        terrain(p, r, c, top, filler, cold(id));
        field_owner(id).map(|o| (o, top))
    }

    /// `BiomeGenSwamp`: water at y 62 (with lily pads) where its noise is positive.
    fn swamp_water(&self, p: &mut [u16], c: &Col) {
        let d = self.swamp.at(f64::from(c.x) * 0.25, f64::from(c.z) * 0.25);
        if d <= 0.0 {
            return;
        }
        if let Some(y) = (0..256).rev().find(|&y| !is_air(p[c.at | y])) {
            if y == 62 && p[c.at | y] >> 4 != WATER >> 4 {
                p[c.at | y] = WATER;
                if d < 0.12 {
                    p[c.at | (y + 1)] = WATERLILY;
                }
            }
        }
    }
}

/// `BiomeGenHills`: plain hills turn stone over noise 1; mutated ones also gravel past -1 or 2.
fn hills(id: u8, n: f64) -> (u16, u16) {
    let trees = matches!(id, 20 | 34);
    let mutated = matches!(id, 131 | 162);
    if mutated && !(-1.0..=2.0).contains(&n) {
        (GRAVEL, GRAVEL)
    } else if n > 1.0 && !trees {
        (STONE, STONE)
    } else {
        (GRASS, DIRT)
    }
}

/// `BiomeGenBase.generateBiomeTerrain`.
fn terrain(p: &mut [u16], r: &mut JavaRandom, c: &Col, top: u16, filler: u16, cold: bool) {
    let (mut cur_top, mut fill) = (Some(top), filler);
    let mut depth = -1;
    let k = (c.noise / 3.0 + 3.0 + r.next_double() * 0.25) as i32;
    for y in (0..256).rev() {
        let i = c.at | y as usize;
        if y <= r.next_int(5) {
            p[i] = BEDROCK;
            continue;
        }
        let b = p[i];
        if is_air(b) {
            depth = -1;
        } else if b >> 4 != STONE >> 4 {
            continue;
        } else if depth == -1 {
            depth = k;
            p[i] = first_solid(y, k, (top, filler, cold), &mut cur_top, &mut fill);
        } else if depth > 0 {
            depth -= 1;
            p[i] = fill;
            if depth == 0 && fill >> 4 == SAND >> 4 {
                depth = r.next_int(4) + (y - 63).max(0);
                fill = if fill == RED_SAND {
                    RED_SANDSTONE
                } else {
                    SANDSTONE
                };
            }
        }
    }
}

/// The first solid block below air in `generateBiomeTerrain`; it also resets the top and filler.
fn first_solid(
    y: i32,
    k: i32,
    (top, filler, cold): (u16, u16, bool),
    cur_top: &mut Option<u16>,
    fill: &mut u16,
) -> u16 {
    if k <= 0 {
        (*cur_top, *fill) = (None, STONE);
    } else if (SEA - 4..=SEA + 1).contains(&y) {
        (*cur_top, *fill) = (Some(top), filler);
    }
    if y < SEA && cur_top.is_none() {
        *cur_top = Some(if cold { ICE } else { WATER });
    }
    if y >= SEA - 1 {
        cur_top.unwrap_or(NULL)
    } else if y < SEA - 7 - k {
        (*cur_top, *fill) = (None, STONE);
        GRAVEL
    } else {
        *fill
    }
}

/// `BiomeGenMesa`: the clay bands of the world seed and its pillar noise.
struct Mesa {
    bands: [u16; 64],
    band_noise: Perlin,
    /// Seeded with the previous world seed of the biome object, 0 after a game start: vanilla
    /// builds it before it stores the new seed.
    pillar: Perlin,
    pillar_top: Perlin,
}

impl Mesa {
    fn new(seed: i64) -> Self {
        let mut r = JavaRandom::new(seed as u64);
        let band_noise = Perlin::new(&mut r, 1);
        let bands = bands(&mut r);
        let mut r = JavaRandom::new(0);
        Self {
            bands,
            band_noise,
            pillar: Perlin::new(&mut r, 4),
            pillar_top: Perlin::new(&mut r, 1),
        }
    }

    /// `func_180629_a`: the band at `y`, shifted by noise of `x` (vanilla passes `x` twice).
    fn band(&self, x: i32, y: i32) -> u16 {
        let v = f64::from(x) / 512.0;
        let i = (self.band_noise.at(v, v) * 2.0 + 0.5).floor() as i32;
        self.bands[((y + i + 64) % 64) as usize]
    }

    /// The bryce pillar height of the column, 0 for none.
    fn pillar(&self, c: &Col) -> f64 {
        let i = (c.x & -16) + (c.z & 15);
        let j = (c.z & -16) + (c.x & 15);
        let d0 = c
            .noise
            .abs()
            .min(self.pillar.at(f64::from(i) * 0.25, f64::from(j) * 0.25));
        if d0 <= 0.0 {
            return 0.0;
        }
        let d = 0.001953125;
        let d2 = self.pillar_top.at(f64::from(i) * d, f64::from(j) * d).abs();
        (d0 * d0 * 2.5).min((d2 * 50.0).ceil() + 14.0) + 64.0
    }

    fn generate(&self, id: u8, p: &mut [u16], r: &mut JavaRandom, c: &Col) {
        let bryce = id == 165;
        let forest = matches!(id, 38 | 166);
        let pillar = if bryce { self.pillar(c) } else { 0.0 };
        let mut fill = STAINED_CLAY;
        let k = (c.noise / 3.0 + 3.0 + r.next_double() * 0.25) as i32;
        let plain = (c.noise / 3.0 * std::f64::consts::PI).cos() > 0.0;
        let mut depth = -1;
        let mut on_top = false;
        for y in (0..256).rev() {
            let i = c.at | y as usize;
            if pillar_or_bedrock(&mut p[i], y, pillar, r) {
                continue;
            }
            let b = p[i];
            if is_air(b) {
                depth = -1;
            } else if b >> 4 != STONE >> 4 {
                continue;
            } else if depth == -1 {
                fill = mesa_fill(k, y, fill);
                depth = k + (y - SEA).max(0);
                (p[i], on_top) = self.first_solid(y, k, fill, (plain, forest), c.x);
            } else if depth > 0 {
                depth -= 1;
                p[i] = if on_top { ORANGE } else { self.band(c.x, y) };
            }
        }
    }

    /// The first solid block below air, and whether it is the red sand top.
    fn first_solid(
        &self,
        y: i32,
        k: i32,
        fill: u16,
        (plain, forest): (bool, bool),
        x: i32,
    ) -> (u16, bool) {
        if y < SEA - 1 {
            (if fill == STAINED_CLAY { ORANGE } else { fill }, false)
        } else if forest && y > 86 + k * 2 {
            (if plain { COARSE_DIRT } else { GRASS }, false)
        } else if y > SEA + 3 + k {
            let b = match (64..=127).contains(&y) {
                true if plain => HARDENED_CLAY,
                true => self.band(x, y),
                false => ORANGE,
            };
            (b, false)
        } else {
            (RED_SAND, true)
        }
    }
}

/// Fills the bryce pillar with stone below `pillar`, then puts bedrock at the floor; true for
/// bedrock.
fn pillar_or_bedrock(b: &mut u16, y: i32, pillar: f64, r: &mut JavaRandom) -> bool {
    if is_air(*b) && y < pillar as i32 {
        *b = STONE;
    }
    let bedrock = y <= r.next_int(5);
    if bedrock {
        *b = BEDROCK;
    }
    bedrock
}

/// The Mesa filler at the first solid block below air: stone for a thin top, clay near sea.
fn mesa_fill(k: i32, y: i32, fill: u16) -> u16 {
    if k <= 0 {
        STONE
    } else if (SEA - 4..=SEA + 1).contains(&y) {
        STAINED_CLAY
    } else {
        fill
    }
}

/// `func_150619_a`: the 64 clay bands from the world seed.
fn bands(r: &mut JavaRandom) -> [u16; 64] {
    let mut b = [HARDENED_CLAY; 64];
    let mut l = 0;
    while l < 64 {
        l += r.next_int(5) as usize + 1;
        if l < 64 {
            b[l] = ORANGE;
        }
        l += 1;
    }
    for (color, min) in [(4, 1), (12, 2), (14, 1)] {
        for _ in 0..r.next_int(4) + 2 {
            let len = (r.next_int(3) + min) as usize;
            let at = r.next_int(64) as usize;
            for v in b.iter_mut().skip(at).take(len) {
                *v = clay(color);
            }
        }
    }
    let mut at = 0;
    for _ in 0..r.next_int(3) + 3 {
        at += r.next_int(16) as usize + 4;
        if at < 64 {
            b[at] = clay(0);
            if at > 1 && r.next_boolean() {
                b[at - 1] = clay(8);
            }
            if at < 63 && r.next_boolean() {
                b[at + 1] = clay(8);
            }
        }
    }
    b
}
