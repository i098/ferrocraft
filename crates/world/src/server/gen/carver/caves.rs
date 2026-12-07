//! `MapGenCaves`: rooms and branching tunnels.

use std::f32::consts::PI;

use super::{Box3, Ctx, Damping, Heading, JavaRandom, RANGE};
use super::{
    AIR, DIRT, GRASS, GRAVEL, HARDENED_CLAY, LAVA, MYCELIUM, RED_SANDSTONE, SAND, SANDSTONE,
    SNOW_LAYER, STAINED_HARDENED_CLAY, STONE,
};
use crate::sin;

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
        start_tunnels(c, rng, pos);
    }
}

/// The room (one in four) and the tunnels that start at `pos`.
fn start_tunnels(c: &mut Ctx, rng: &mut JavaRandom, pos: [f64; 3]) {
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

/// The two side branches at the split step.
fn split(c: &mut Ctx, r: &mut JavaRandom, pos: [f64; 3], hd: &Heading, [step, max_step]: [i32; 2]) {
    for side in [-PI / 2.0, PI / 2.0] {
        let seed = r.next_long();
        let size = r.next_float() * 0.5 + 0.5;
        let (yaw, pitch) = (hd.yaw + side, hd.pitch / 3.0);
        tunnel(c, seed, pos, size, yaw, pitch, step, max_step, 1.0);
    }
}

/// `MapGenCaves.func_180702_a`: one tunnel; `step == -1` makes a room (one wide step).
#[allow(clippy::too_many_arguments)] // shortcut: mirrors the vanilla signature; group into a struct if a third carver needs it
fn tunnel(
    c: &mut Ctx,
    seed: i64,
    mut pos: [f64; 3],
    size: f32,
    yaw: f32,
    pitch: f32,
    mut step: i32,
    mut max_step: i32,
    v_scale: f64,
) {
    let mut hd = Heading::new(yaw, pitch);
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
        let damping = Damping(if steep { 0.92 } else { 0.7 }, 0.1, 0.1, 0.9, 0.75);
        hd.advance(&mut pos, &mut r, &damping);
        if !room && step == branch_at && size > 1.0 && max_step > 0 {
            split(c, &mut r, pos, &hd, [step, max_step]);
            return;
        }
        if room || r.next_int(4) != 0 {
            match carve_step(c, pos, [h, v], max_step - step, size) {
                None => return,
                Some(true) if room => break,
                Some(_) => {}
            }
        }
        step += 1;
    }
}

/// Carves one step: `None` when the tunnel left reach, else whether it filled anything.
fn carve_step(c: &mut Ctx, pos: [f64; 3], hv: [f64; 2], left: i32, size: f32) -> Option<bool> {
    let [h, v] = hv;
    if super::out_of_reach(c.cx, c.cz, pos, left, size) {
        return None;
    }
    let b = if super::near_chunk(c.cx, c.cz, pos, h) {
        c.dry_box(pos, h, v)
    } else {
        None
    };
    Some(b.is_some_and(|b| {
        fill(c, &b, pos, h, v);
        true
    }))
}

/// The ellipsoid fill of one cave step: air above y 10, lava below.
fn fill(c: &mut Ctx, b: &Box3, pos: [f64; 3], h: f64, v: f64) {
    for x in b.x0..b.x1 {
        let dx = (f64::from(x + c.cx * 16) + 0.5 - pos[0]) / h;
        for z in b.z0..b.z1 {
            let dz = (f64::from(z + c.cz * 16) + 0.5 - pos[2]) / h;
            if dx * dx + dz * dz < 1.0 {
                fill_column(c, b, [x, z], [dx, dz], pos[1], v);
            }
        }
    }
}

fn fill_column(c: &mut Ctx, b: &Box3, [x, z]: [i32; 2], [dx, dz]: [f64; 2], py: f64, v: f64) {
    let mut opened_grass = false;
    for y in (b.y0 + 1..=b.y1).rev() {
        let dy = (f64::from(y - 1) + 0.5 - py) / v;
        if dy <= -0.7 || dx * dx + dy * dy + dz * dz >= 1.0 {
            continue;
        }
        let here = c.get(x, y, z);
        let above = c.get(x, y + 1, z);
        opened_grass |= matches!(here >> 4, GRASS | MYCELIUM);
        if carvable(here, above) {
            carve_cell(c, [x, y, z], above, opened_grass);
        }
    }
}

fn carve_cell(c: &mut Ctx, [x, y, z]: [i32; 3], above: u16, opened_grass: bool) {
    if y - 1 < 10 {
        c.set(x, y, z, LAVA << 4);
        return;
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

/// `MapGenCaves.func_175793_a`: sand and gravel stay when water lies on them.
fn carvable(here: u16, above: u16) -> bool {
    const SOLID: [u16; 9] = [
        STONE,
        DIRT,
        GRASS,
        HARDENED_CLAY,
        STAINED_HARDENED_CLAY,
        SANDSTONE,
        RED_SANDSTONE,
        MYCELIUM,
        SNOW_LAYER,
    ];
    let id = here >> 4;
    SOLID.contains(&id)
        || (matches!(id, SAND | GRAVEL)
            && !matches!(above >> 4, super::FLOWING_WATER | super::WATER))
}
