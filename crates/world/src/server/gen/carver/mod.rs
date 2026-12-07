//! Cave and ravine carving, ported from vanilla 1.8.9 `MapGenBase`, `MapGenCaves` and
//! `MapGenRavine`. `ChunkProviderGenerate.provideChunk` runs both on the noise terrain of a chunk.
//!
//! Blocks are `ChunkPrimer` states (`id << 4 | meta`) at index `x << 12 | z << 8 | y`.

mod caves;
mod ravine;

use crate::server::JavaRandom;

/// `MapGenBase.range`: the chunk radius whose tunnels can reach the carved chunk.
const RANGE: i32 = 8;

const AIR: u16 = 0;
const STONE: u16 = 1;
const GRASS: u16 = 2;
const DIRT: u16 = 3;
const FLOWING_WATER: u16 = 8;
const WATER: u16 = 9;
const FLOWING_LAVA: u16 = 10;
const LAVA: u16 = 11;
const SAND: u16 = 12;
const GRAVEL: u16 = 13;
const SANDSTONE: u16 = 24;
const SNOW_LAYER: u16 = 78;
const MYCELIUM: u16 = 110;
const STAINED_HARDENED_CLAY: u16 = 159;
const HARDENED_CLAY: u16 = 172;
const RED_SANDSTONE: u16 = 179;

/// Carves the caves, then the ravines, of chunk (`cx`, `cz`) for world `seed`.
/// `top_block(x, z)` is the biome `topBlock` state at that world column: vanilla puts it back
/// where a carve opens dirt that was under grass or mycelium.
pub fn carve(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u16; 65536],
    top_block: &dyn Fn(i32, i32) -> u16,
) {
    let mut c = Ctx {
        cx,
        cz,
        blocks,
        top_block,
    };
    for_each_source(seed, cx, cz, |rng, x, z| {
        caves::recursive_generate(&mut c, rng, x, z)
    });
    for_each_source(seed, cx, cz, |rng, x, z| {
        ravine::recursive_generate(&mut c, rng, x, z)
    });
}

/// `MapGenBase.generate`: seeds the random per source chunk in range and calls `generate` on it.
fn for_each_source(
    seed: i64,
    cx: i32,
    cz: i32,
    mut generate: impl FnMut(&mut JavaRandom, i32, i32),
) {
    let mut rng = JavaRandom::new(seed as u64);
    let a = rng.next_long();
    let b = rng.next_long();
    for x in cx - RANGE..=cx + RANGE {
        for z in cz - RANGE..=cz + RANGE {
            let s = (i64::from(x).wrapping_mul(a)) ^ (i64::from(z).wrapping_mul(b)) ^ seed;
            let mut rng = JavaRandom::new(s as u64);
            generate(&mut rng, x, z);
        }
    }
}

/// The chunk being carved.
struct Ctx<'a> {
    cx: i32,
    cz: i32,
    blocks: &'a mut [u16; 65536],
    top_block: &'a dyn Fn(i32, i32) -> u16,
}

impl Ctx<'_> {
    fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        self.blocks[(x << 12 | z << 8 | y) as usize]
    }

    fn set(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.blocks[(x << 12 | z << 8 | y) as usize] = state;
    }

    /// Puts the biome top block on the dirt at (`x`, `y`, `z`), as vanilla does after a carve
    /// opened grass or mycelium above it. Caves use the block's default state (`meta 0`).
    fn restore_top(&mut self, x: i32, y: i32, z: i32, default_state: bool) {
        if self.get(x, y, z) >> 4 == DIRT {
            let top = (self.top_block)(x + self.cx * 16, z + self.cz * 16);
            self.set(x, y, z, if default_state { top & !15 } else { top });
        }
    }

    /// The local box a tunnel step at `pos` with half widths `h` and `v` reaches, or `None` when
    /// the box wall touches water: the shared part of both carvers' step bodies.
    fn dry_box(&self, pos: [f64; 3], h: f64, v: f64) -> Option<Box3> {
        let b = Box3 {
            x0: (crate::floor(pos[0] - h) - self.cx * 16 - 1).max(0),
            x1: (crate::floor(pos[0] + h) - self.cx * 16 + 1).min(16),
            y0: (crate::floor(pos[1] - v) - 1).max(1),
            y1: (crate::floor(pos[1] + v) + 1).min(248),
            z0: (crate::floor(pos[2] - h) - self.cz * 16 - 1).max(0),
            z1: (crate::floor(pos[2] + h) - self.cz * 16 + 1).min(16),
        };
        for x in b.x0..b.x1 {
            for z in b.z0..b.z1 {
                let mut y = b.y1 + 1;
                while y >= b.y0 - 1 {
                    if (0..256).contains(&y) {
                        if matches!(self.get(x, y, z) >> 4, FLOWING_WATER | WATER) {
                            return None;
                        }
                        // Inside the wall only the bottom layer is checked.
                        if y != b.y0 - 1 && x != b.x0 && x != b.x1 - 1 && z != b.z0 && z != b.z1 - 1
                        {
                            y = b.y0;
                        }
                    }
                    y -= 1;
                }
            }
        }
        Some(b)
    }
}

/// Local carve bounds: x and z in 0..=16, y in 1..=248, upper ends exclusive.
struct Box3 {
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    z0: i32,
    z1: i32,
}

/// Whether a tunnel step centred at `pos` with horizontal radius `h` reaches the chunk at all.
fn near_chunk(cx: i32, cz: i32, pos: [f64; 3], h: f64) -> bool {
    let (ox, oz) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
    pos[0] >= ox - 16.0 - h * 2.0
        && pos[2] >= oz - 16.0 - h * 2.0
        && pos[0] <= ox + 16.0 + h * 2.0
        && pos[2] <= oz + 16.0 + h * 2.0
}

/// Whether a tunnel at `pos` with `left` steps to go can no longer reach the chunk.
fn out_of_reach(cx: i32, cz: i32, pos: [f64; 3], left: i32, size: f32) -> bool {
    let dx = pos[0] - f64::from(cx * 16 + 8);
    let dz = pos[2] - f64::from(cz * 16 + 8);
    let d6 = f64::from(left);
    let d7 = f64::from(size + 2.0 + 16.0);
    dx * dx + dz * dz - d6 * d6 > d7 * d7
}

#[cfg(test)]
mod tests;
