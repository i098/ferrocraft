//! `MapGenCaves`: rooms and branching tunnels.

use std::f32::consts::PI;

use super::{Box3, Ctx, JavaRandom, RANGE};
use super::{
    AIR, DIRT, GRASS, GRAVEL, HARDENED_CLAY, LAVA, MYCELIUM, RED_SANDSTONE, SAND, SANDSTONE,
    SNOW_LAYER, STAINED_HARDENED_CLAY, STONE,
};
use crate::{cos, sin};

/// `MapGenCaves.recursiveGenerate`: the cave systems that start in source chunk (`x`, `z`).
pub(super) fn recursive_generate(c: &mut Ctx, rng: &mut JavaRandom, x: i32, z: i32) {
    let a = rng.next_int(15) + 1;
    let b = rng.next_int(a) + 1;
    let mut count = rng.next_int(b);
    if rng.next_int(7) != 0 {
        count = 0;
    }
    for _ in 0..count {
        let px = f64::from(x * 16 + rng.next_int(16));
        let a = rng.next_int(120) + 8;
        let py = f64::from(rng.next_int(a));
        let pz = f64::from(z * 16 + rng.next_int(16));
        let pos = [px, py, pz];
        let mut tunnels = 1;
        if rng.next_int(4) == 0 {
            let seed = rng.next_long();
            let size = 1.0 + rng.next_float() * 6.0;
            tunnel(c, seed, pos, size, 0.0, 0.0, -1, -1, 0.5);
            tunnels += rng.next_int(4);
        }
        for _ in 0..tunnels {
            let yaw = rng.next_float() * PI * 2.0;
            let pitch = (rng.next_float() - 0.5) * 2.0 / 8.0;
            let mut size = rng.next_float() * 2.0 + rng.next_float();
            if rng.next_int(10) == 0 {
                size *= rng.next_float() * rng.next_float() * 3.0 + 1.0;
            }
            tunnel(c, rng.next_long(), pos, size, yaw, pitch, 0, 0, 1.0);
        }
    }
}

/// `MapGenCaves.func_180702_a`: one tunnel; `step == -1` makes a room (one wide step).
#[allow(clippy::too_many_arguments)] // shortcut: mirrors the vanilla signature; group into a struct if a third carver needs it
fn tunnel(
    c: &mut Ctx,
    seed: i64,
    mut pos: [f64; 3],
    size: f32,
    mut yaw: f32,
    mut pitch: f32,
    mut step: i32,
    mut max_step: i32,
    v_scale: f64,
) {
    let (mut d_yaw, mut d_pitch) = (0.0_f32, 0.0_f32);
    let mut r = JavaRandom::new(seed as u64);
    if max_step <= 0 {
        let i = RANGE * 16 - 16;
        max_step = i - r.next_int(i / 4);
    }
    let room = step == -1;
    if room {
        step = max_step / 2;
    }
    let branch_at = r.next_int(max_step / 2) + max_step / 4;
    let steep = r.next_int(6) == 0;
    while step < max_step {
        let h = 1.5 + f64::from(sin(step as f32 * PI / max_step as f32) * size * 1.0);
        let v = h * v_scale;
        let (pc, ps) = (cos(pitch), sin(pitch));
        pos[0] += f64::from(cos(yaw) * pc);
        pos[1] += f64::from(ps);
        pos[2] += f64::from(sin(yaw) * pc);
        pitch *= if steep { 0.92 } else { 0.7 };
        pitch += d_pitch * 0.1;
        yaw += d_yaw * 0.1;
        d_pitch *= 0.9;
        d_yaw *= 0.75;
        d_pitch += (r.next_float() - r.next_float()) * r.next_float() * 2.0;
        d_yaw += (r.next_float() - r.next_float()) * r.next_float() * 4.0;
        if !room && step == branch_at && size > 1.0 && max_step > 0 {
            for side in [-PI / 2.0, PI / 2.0] {
                let seed = r.next_long();
                let size = r.next_float() * 0.5 + 0.5;
                tunnel(
                    c,
                    seed,
                    pos,
                    size,
                    yaw + side,
                    pitch / 3.0,
                    step,
                    max_step,
                    1.0,
                );
            }
            return;
        }
        if room || r.next_int(4) != 0 {
            if super::out_of_reach(c.cx, c.cz, pos, max_step - step, size) {
                return;
            }
            if super::near_chunk(c.cx, c.cz, pos, h) {
                if let Some(b) = c.dry_box(pos, h, v) {
                    fill(c, &b, pos, h, v);
                    if room {
                        break;
                    }
                }
            }
        }
        step += 1;
    }
}

/// The ellipsoid fill of one cave step: air above y 10, lava below.
fn fill(c: &mut Ctx, b: &Box3, pos: [f64; 3], h: f64, v: f64) {
    for x in b.x0..b.x1 {
        let dx = (f64::from(x + c.cx * 16) + 0.5 - pos[0]) / h;
        for z in b.z0..b.z1 {
            let dz = (f64::from(z + c.cz * 16) + 0.5 - pos[2]) / h;
            if dx * dx + dz * dz >= 1.0 {
                continue;
            }
            let mut opened_grass = false;
            for y in (b.y0 + 1..=b.y1).rev() {
                let dy = (f64::from(y - 1) + 0.5 - pos[1]) / v;
                if dy <= -0.7 || dx * dx + dy * dy + dz * dz >= 1.0 {
                    continue;
                }
                let here = c.get(x, y, z);
                let above = c.get(x, y + 1, z);
                if matches!(here >> 4, GRASS | MYCELIUM) {
                    opened_grass = true;
                }
                if !carvable(here, above) {
                    continue;
                }
                if y - 1 < 10 {
                    c.set(x, y, z, LAVA << 4);
                    continue;
                }
                c.set(x, y, z, AIR);
                if above >> 4 == SAND {
                    // Meta 1 is red sand.
                    let stone = if above & 15 == 1 {
                        RED_SANDSTONE
                    } else {
                        SANDSTONE
                    };
                    c.set(x, y + 1, z, stone << 4);
                }
                if opened_grass {
                    c.restore_top(x, y - 1, z, true);
                }
            }
        }
    }
}

/// `MapGenCaves.func_175793_a`: sand and gravel stay when water lies on them.
fn carvable(here: u16, above: u16) -> bool {
    match here >> 4 {
        STONE
        | DIRT
        | GRASS
        | HARDENED_CLAY
        | STAINED_HARDENED_CLAY
        | SANDSTONE
        | RED_SANDSTONE
        | MYCELIUM
        | SNOW_LAYER => true,
        SAND | GRAVEL => !matches!(above >> 4, super::FLOWING_WATER | super::WATER),
        _ => false,
    }
}
