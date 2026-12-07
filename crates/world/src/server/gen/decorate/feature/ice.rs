//! `WorldGenIceSpike` and `WorldGenIcePath` of the ice plains spikes.

use super::down;
use crate::server::{
    gen::decorate::{area::Area, block},
    JavaRandom,
};

const PACKED_ICE: u16 = 174 << 4;

/// Walks down through air to `y = 2` and returns the block there if it is a snow block.
fn on_snow(a: &Area, mut p: [i32; 3]) -> Option<[i32; 3]> {
    while a.air(p) && p[1] > 2 {
        p = down(p);
    }
    (block::id(a.block(p)) == 80).then_some(p)
}

/// Air, dirt, snow block or ice: what a spike replaces.
fn soft(a: &Area, p: [i32; 3]) -> bool {
    let s = a.block(p);
    a.air(p) || matches!(block::id(s), 3 | 80 | 79)
}

/// `WorldGenIceSpike.generate`.
pub(in crate::server::gen::decorate) fn ice_spike(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    let Some([x, y, z]) = on_snow(a, p) else {
        return;
    };
    let mut p = [x, y + r.next_int(4), z];
    let height = r.next_int(4) + 7;
    let width = height / 4 + r.next_int(2);
    if width > 1 && r.next_int(60) == 0 {
        p[1] += 10 + r.next_int(30);
    }
    for h in 0..height {
        layer(a, r, p, h, (1.0 - h as f32 / height as f32) * width as f32);
    }
    let w = (width - 1).clamp(0, 1);
    for i in -w..=w {
        for j in -w..=w {
            let mut n = if i.abs() == 1 && j.abs() == 1 {
                r.next_int(5)
            } else {
                50
            };
            let mut q = [p[0] + i, p[1] - 1, p[2] + j];
            while q[1] > 50 && (soft(a, q) || a.block(q) == PACKED_ICE) {
                a.put(q, PACKED_ICE);
                q = down(q);
                n -= 1;
                if n <= 0 {
                    q[1] -= r.next_int(5) + 1;
                    n = r.next_int(5);
                }
            }
        }
    }
}

/// One layer `h` of the spike body with radius `f`, mirrored below the base when wide.
fn layer(a: &mut Area, r: &mut JavaRandom, [x, y, z]: [i32; 3], h: i32, f: f32) {
    let k = f.ceil() as i32;
    for i in -k..=k {
        let fi = i.abs() as f32 - 0.25;
        for j in -k..=k {
            let fj = j.abs() as f32 - 0.25;
            let inside = i == 0 && j == 0 || fi * fi + fj * fj <= f * f;
            let edge = i == -k || i == k || j == -k || j == k;
            if inside && (!edge || r.next_float() <= 0.75) {
                if soft(a, [x + i, y + h, z + j]) {
                    a.put([x + i, y + h, z + j], PACKED_ICE);
                }
                if h != 0 && k > 1 && soft(a, [x + i, y - h, z + j]) {
                    a.put([x + i, y - h, z + j], PACKED_ICE);
                }
            }
        }
    }
}

/// `WorldGenIcePath(4).generate`: a packed ice disk on snow.
pub(in crate::server::gen::decorate) fn ice_disk(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) {
    let Some([x, y, z]) = on_snow(a, p) else {
        return;
    };
    let k = r.next_int(2) + 2;
    for i in x - k..=x + k {
        for j in z - k..=z + k {
            if (i - x) * (i - x) + (j - z) * (j - z) <= k * k {
                for h in y - 1..=y + 1 {
                    if matches!(block::id(a.block([i, h, j])), 3 | 80 | 79) {
                        a.put([i, h, j], PACKED_ICE);
                    }
                }
            }
        }
    }
}
