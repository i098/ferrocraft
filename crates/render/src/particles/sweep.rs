//! `Entity.moveEntity` for a particle: each axis moves until its box meets a solid cell face
//! (`AxisAlignedBB.calculate{X,Y,Z}Offset`), so a falling particle rests flush on the surface.
//! `Entity.resetPositionToBB` puts `posX` and `posZ` mid-box but `posY` on the box floor, so the
//! box spans `pos.y .. pos.y + 2 * half`: a landed particle has `posY` on the surface itself.

use super::Particle;

/// Edge noise below which a box face counts as lying on a cell face.
const EPS: f64 = 1e-7;

/// Moves by `vel` one axis at a time (y, x, z); an axis that meets a solid cell zeroes its velocity.
pub(super) fn step(p: &mut Particle, solid: &impl Fn(i32, i32, i32) -> bool) {
    let want = p.vel;
    for axis in [1, 0, 2] {
        let d = clip(solid, p.pos, p.half, axis, want[axis]);
        p.pos[axis] += d;
        if d != want[axis] {
            p.vel[axis] = 0.0;
        }
        if axis == 1 {
            p.on_ground = d != want[1] && want[1] < 0.0;
        }
    }
}

/// The box's low and high edge along `axis`.
fn bounds(pos: [f64; 3], h: f64, axis: usize) -> (f64, f64) {
    if axis == 1 {
        (pos[1], pos[1] + 2.0 * h)
    } else {
        (pos[axis] - h, pos[axis] + h)
    }
}

/// How far a particle box of half-width `h` at `pos` can move by `d` along `axis` before a solid cell stops it.
fn clip(solid: &impl Fn(i32, i32, i32) -> bool, pos: [f64; 3], h: f64, axis: usize, d: f64) -> f64 {
    if d == 0.0 {
        return 0.0;
    }
    let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
    let span = |i: usize| {
        let (min, max) = bounds(pos, h, i);
        let lo = (min + EPS).floor() as i32;
        (lo, ((max - EPS).ceil() as i32 - 1).max(lo))
    };
    let (spans_a, spans_b) = (span(a), span(b));
    let blocks_at = |cell: i32| {
        (spans_a.0..=spans_a.1).any(|i| {
            (spans_b.0..=spans_b.1).any(|j| {
                let mut c = [0; 3];
                c[axis] = cell;
                c[a] = i;
                c[b] = j;
                solid(c[0], c[1], c[2])
            })
        })
    };
    let (min, max) = bounds(pos, h, axis);
    if d < 0.0 {
        let edge = min;
        let first = (edge + EPS).floor() as i32;
        let last = (edge + d).ceil() as i32;
        (last..=first)
            .rev()
            .find(|&face| blocks_at(face - 1))
            .map_or(d, |face| f64::from(face) - edge)
    } else {
        let edge = max;
        let first = (edge - EPS).ceil() as i32;
        let last = (edge + d).floor() as i32;
        (first..=last)
            .find(|&face| blocks_at(face))
            .map_or(d, |face| f64::from(face) - edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::{Kind, Particles};

    /// Stone for every cell below `y = 0`.
    fn floor(_: i32, y: i32, _: i32) -> bool {
        y < 0
    }

    #[test]
    fn a_fast_fall_lands_flush_on_the_floor_and_stays_there() {
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [0.5, 1.45, 0.5], [0.0; 3], 0);
        for _ in 0..100 {
            ps.tick(|x, y, z| u16::from(floor(x, y, z)) << 4);
        }
        let p = ps.list[0];
        assert!(p.on_ground);
        assert!(p.pos[1].abs() < 1e-6, "rests at {}", p.pos[1]);
    }

    /// The audit scene of issue 853: vanilla removes the landed drip, because `posY` ends a hair below the
    /// stone top and `EntityDropParticleFX.onUpdate` kills a particle whose cell is solid under `posY`.
    #[test]
    fn a_lava_drip_landing_on_a_stone_floor_is_removed_before_its_max_age() {
        let stone = |_: i32, y: i32, _: i32| u16::from(y < 4) << 4;
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [2.2, 5.45, 3.5], [0.0; 3], 0);
        for _ in 0..63 {
            ps.tick(stone);
        }
        assert!(ps.list.is_empty(), "still at {:?}", ps.list[0].pos);
    }
}
