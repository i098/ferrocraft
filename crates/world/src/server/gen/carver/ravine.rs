//! `MapGenRavine`: one tall, narrow tunnel per 50 source chunks.

use std::f32::consts::PI;

use super::{Box3, Ctx, JavaRandom, DIRT, FLOWING_LAVA, GRASS, RANGE, STONE};
use crate::{cos, sin};

/// `MapGenRavine.recursiveGenerate`.
pub(super) fn recursive_generate(c: &mut Ctx, rng: &mut JavaRandom, x: i32, z: i32) {
    if rng.next_int(50) != 0 {
        return;
    }
    let px = f64::from(x * 16 + rng.next_int(16));
    let a = rng.next_int(40) + 8;
    let py = f64::from(rng.next_int(a) + 20);
    let pz = f64::from(z * 16 + rng.next_int(16));
    let yaw = rng.next_float() * PI * 2.0;
    let pitch = (rng.next_float() - 0.5) * 2.0 / 8.0;
    let size = (rng.next_float() * 2.0 + rng.next_float()) * 2.0;
    tunnel(c, rng.next_long(), [px, py, pz], size, yaw, pitch);
}

/// `MapGenRavine.func_180707_a`, as `recursiveGenerate` calls it (step 0, vertical scale 3).
fn tunnel(c: &mut Ctx, seed: i64, mut pos: [f64; 3], size: f32, mut yaw: f32, mut pitch: f32) {
    let (mut d_yaw, mut d_pitch) = (0.0_f32, 0.0_f32);
    let mut r = JavaRandom::new(seed as u64);
    let i = RANGE * 16 - 16;
    let max_step = i - r.next_int(i / 4);
    // `field_75046_d`: squared width scale per layer, so the walls are rough.
    let mut widths = [0.0_f32; 256];
    let mut w = 1.0_f32;
    for (j, slot) in widths.iter_mut().enumerate() {
        if j == 0 || r.next_int(3) == 0 {
            w = 1.0 + r.next_float() * r.next_float() * 1.0;
        }
        *slot = w * w;
    }
    for step in 0..max_step {
        let mut h = 1.5 + f64::from(sin(step as f32 * PI / max_step as f32) * size * 1.0);
        let mut v = h * 3.0;
        h *= f64::from(r.next_float()) * 0.25 + 0.75;
        v *= f64::from(r.next_float()) * 0.25 + 0.75;
        let (pc, ps) = (cos(pitch), sin(pitch));
        pos[0] += f64::from(cos(yaw) * pc);
        pos[1] += f64::from(ps);
        pos[2] += f64::from(sin(yaw) * pc);
        pitch *= 0.7;
        pitch += d_pitch * 0.05;
        yaw += d_yaw * 0.05;
        d_pitch *= 0.8;
        d_yaw *= 0.5;
        d_pitch += (r.next_float() - r.next_float()) * r.next_float() * 2.0;
        d_yaw += (r.next_float() - r.next_float()) * r.next_float() * 4.0;
        if r.next_int(4) == 0 {
            continue;
        }
        if super::out_of_reach(c.cx, c.cz, pos, max_step - step, size) {
            return;
        }
        if super::near_chunk(c.cx, c.cz, pos, h) {
            if let Some(b) = c.dry_box(pos, h, v) {
                fill(c, &b, pos, h, v, &widths);
            }
        }
    }
}

/// The fill of one ravine step: stone, dirt and grass only; flowing lava below y 10.
fn fill(c: &mut Ctx, b: &Box3, pos: [f64; 3], h: f64, v: f64, widths: &[f32; 256]) {
    for x in b.x0..b.x1 {
        let dx = (f64::from(x + c.cx * 16) + 0.5 - pos[0]) / h;
        for z in b.z0..b.z1 {
            let dz = (f64::from(z + c.cz * 16) + 0.5 - pos[2]) / h;
            let r2 = dx * dx + dz * dz;
            if r2 >= 1.0 {
                continue;
            }
            let mut opened_grass = false;
            for y in (b.y0 + 1..=b.y1).rev() {
                let dy = (f64::from(y - 1) + 0.5 - pos[1]) / v;
                if r2 * f64::from(widths[(y - 1) as usize]) + dy * dy / 6.0 >= 1.0 {
                    continue;
                }
                let here = c.get(x, y, z) >> 4;
                if here == GRASS {
                    opened_grass = true;
                }
                if !matches!(here, STONE | DIRT | GRASS) {
                    continue;
                }
                if y - 1 < 10 {
                    c.set(x, y, z, FLOWING_LAVA << 4);
                } else {
                    c.set(x, y, z, super::AIR);
                    if opened_grass {
                        c.restore_top(x, y - 1, z, false);
                    }
                }
            }
        }
    }
}
