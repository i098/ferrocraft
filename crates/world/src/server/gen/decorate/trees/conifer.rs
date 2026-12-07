//! The small conifers: `WorldGenTaiga2` (spruce) and `WorldGenTaiga1` (pine).

use super::{clear, on_soil, replaceable, set_dirt, soft, Area, JavaRandom, LEAVES, LOG};
use crate::server::gen::decorate::block;

const SPRUCE_LOG: u16 = LOG | 1;
const SPRUCE_LEAVES: u16 = LEAVES | 1;

/// One square leaf layer of radius `radius` without its corners, over blocks that are not
/// full.
fn layer(a: &mut Area, [x, y, z]: [i32; 3], radius: i32) {
    for lx in x - radius..=x + radius {
        for lz in z - radius..=z + radius {
            let corner = (lx - x).abs() == radius && (lz - z).abs() == radius;
            if (!corner || radius <= 0) && !block::opaque_cube(a.block([lx, y, lz])) {
                a.put([lx, y, lz], SPRUCE_LEAVES);
            }
        }
    }
}

/// The trunk: `n` logs up from `p` through air and leaves.
fn trunk(a: &mut Area, [x, y, z]: [i32; 3], n: i32) {
    for dy in 0..n {
        if soft(a.block([x, y + dy, z])) {
            a.put([x, y + dy, z], SPRUCE_LOG);
        }
    }
}

/// `WorldGenTaiga2.generate`: a spruce of stacked leaf rings.
pub(super) fn spruce(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3]) -> bool {
    let h = r.next_int(4) + 6;
    let bare = 1 + r.next_int(2);
    let leafy = h - bare;
    let widest = 2 + r.next_int(2);
    let radius = |dy| if dy < bare { 0 } else { widest };
    if y < 1 || y + h >= 256 || !clear(a, p, h, radius, |s, _| soft(s)) {
        return false;
    }
    if !on_soil(a, p, true) || y >= 256 - h - 1 {
        return false;
    }
    set_dirt(a, [x, y - 1, z]);
    let mut radius = r.next_int(2);
    let mut limit = 1;
    let mut restart = 0;
    for i in 0..=leafy {
        layer(a, [x, y + h - i, z], radius);
        if radius >= limit {
            radius = restart;
            restart = 1;
            limit = (limit + 1).min(widest);
        } else {
            radius += 1;
        }
    }
    let short = r.next_int(3);
    trunk(a, p, h - short);
    true
}

/// `WorldGenTaiga1.generate`: a pine, a cone of leaves on a bare trunk.
pub(super) fn pine(a: &mut Area, r: &mut JavaRandom, p @ [x, y, z]: [i32; 3]) -> bool {
    let h = r.next_int(5) + 7;
    let bare = h - r.next_int(2) - 3;
    let widest = 1 + r.next_int(h - bare + 1);
    let radius = |dy| if dy < bare { 0 } else { widest };
    if y < 1 || y + h >= 256 || !clear(a, p, h, radius, |s, _| replaceable(s)) {
        return false;
    }
    if !on_soil(a, p, false) || y >= 256 - h - 1 {
        return false;
    }
    set_dirt(a, [x, y - 1, z]);
    let mut radius = 0;
    for ly in (y + bare..=y + h).rev() {
        layer(a, [x, ly, z], radius);
        if radius >= 1 && ly == y + bare + 1 {
            radius -= 1;
        } else if radius < widest {
            radius += 1;
        }
    }
    trunk(a, p, h - 1);
    true
}
