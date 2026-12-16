//! Occlusion culling of opaque sections on the CPU: a small depth buffer of solid terrain boxes, drawn near
//! to far, hides a section only when every buffer pixel its box touches is nearer than the box. Occluders
//! cover only pixels that lie fully inside them, and a section tests every pixel its box touches, so a
//! section with one visible pixel at full size is never hidden.

/// Buffer size: one pixel per 4 x 4 pixels at 1280 x 720.
const W: usize = 320;
const H: usize = 180;
/// Horizontal bands of the buffer, each drawn on its own thread.
const BANDS: usize = 4;
/// Box corners nearer than this along the view direction are not tested (`projection` near plane: 0.05).
const NEAR: f32 = 0.1;

/// One step of [`cull`], in near to far order.
pub enum Op {
    /// Is the box `min..max` hidden by the solids so far?
    Test([f32; 3], [f32; 3]),
    /// A box `min..max` of view-opaque blocks whose faces all draw where the view can reach them.
    Solid([f32; 3], [f32; 3]),
}

/// For each [`Op::Test`] of `ops`, in order, whether the solids before it hide it. `m` is the world
/// view-projection and `eye` the camera position.
pub fn cull(m: [[f32; 4]; 4], eye: [f32; 3], ops: &[Op]) -> Vec<bool> {
    let bands: Vec<Vec<bool>> = std::thread::scope(|s| {
        let run = |b: usize| {
            let mut o = Band::new(m, b);
            ops.iter()
                .filter_map(|op| match *op {
                    Op::Test(min, max) => Some(o.hidden(min, max)),
                    Op::Solid(min, max) => {
                        o.add_box(min, max, eye);
                        None
                    }
                })
                .collect()
        };
        let threads: Vec<_> = (1..BANDS).map(|b| s.spawn(move || run(b))).collect();
        let mut all = vec![run(0)];
        all.extend(threads.into_iter().map(|t| t.join().unwrap_or_default()));
        all
    });
    (0..bands[0].len())
        .map(|i| bands.iter().all(|b| b.get(i) == Some(&true)))
        .collect()
}

/// The buffer rows `y` with `y % BANDS == band`; row `y` is stored at `y / BANDS`.
struct Band {
    m: [[f32; 4]; 4],
    band: usize,
    depth: Vec<f32>,
}

impl Band {
    fn new(m: [[f32; 4]; 4], band: usize) -> Self {
        let depth = vec![f32::INFINITY; W * H.div_ceil(BANDS)];
        Band { m, band, depth }
    }

    /// Buffer position and view depth of `p`, or `None` when it is behind the near plane.
    fn project(&self, p: [f32; 3]) -> Option<[f32; 3]> {
        let c = |r: usize| {
            self.m[0][r] * p[0] + self.m[1][r] * p[1] + self.m[2][r] * p[2] + self.m[3][r]
        };
        let w = c(3);
        (w > NEAR).then(|| {
            [
                (c(0) / w + 1.0) * 0.5 * W as f32,
                (1.0 - c(1) / w) * 0.5 * H as f32,
                w,
            ]
        })
    }

    /// The 8 projected corners of `min..max`; corner `i` takes `max` on the axes of its set bits.
    fn corners(&self, min: [f32; 3], max: [f32; 3]) -> Option<[[f32; 3]; 8]> {
        let mut s = [[0.0; 3]; 8];
        for (i, s) in s.iter_mut().enumerate() {
            let c = |a: usize| if i >> a & 1 == 0 { min[a] } else { max[a] };
            *s = self.project([c(0), c(1), c(2)])?;
        }
        Some(s)
    }

    /// Whether every pixel of this band that the box `min..max` touches holds a nearer occluder.
    /// A box off the whole screen is not hidden; a box on the screen but on no row of this band is.
    fn hidden(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        let Some(s) = self.corners(min, max) else {
            return false;
        };
        let (lo, hi) = bounds(&s);
        let near = s.iter().fold(f32::MAX, |n, p| n.min(p[2]));
        let x0 = (lo[0].floor().max(0.0) as usize).min(W);
        let x1 = (hi[0].ceil().max(0.0) as usize).min(W);
        let y0 = (lo[1].floor().max(0.0) as usize).min(H);
        let y1 = (hi[1].ceil().max(0.0) as usize).min(H);
        if x0 >= x1 || y0 >= y1 {
            return false;
        }
        let first = y0.div_ceil(BANDS) * BANDS + self.band;
        let first = if first >= y0 + BANDS {
            first - BANDS
        } else {
            first
        };
        (first..y1).step_by(BANDS).all(|y| {
            let row = y / BANDS * W;
            self.depth[row + x0..row + x1].iter().all(|&d| d < near)
        })
    }

    /// Draws the faces of the solid box `min..max` that face `eye`.
    fn add_box(&mut self, min: [f32; 3], max: [f32; 3], eye: [f32; 3]) {
        let Some(s) = self.corners(min, max) else {
            return;
        };
        // No pixel lies fully inside a box narrower than one pixel.
        let (lo, hi) = bounds(&s);
        if hi[0] - lo[0] < 1.0 || hi[1] - lo[1] < 1.0 {
            return;
        }
        for axis in 0..3 {
            let side = if eye[axis] > max[axis] {
                1 << axis
            } else if eye[axis] < min[axis] {
                0
            } else {
                continue;
            };
            let (u, v) = (1 << ((axis + 1) % 3), 1 << ((axis + 2) % 3));
            self.add_quad([side, side | u, side | u | v, side | v].map(|i| s[i]));
        }
    }

    /// Writes the farthest corner depth into each pixel that lies fully inside the projected planar quad `s`.
    fn add_quad(&mut self, s: [[f32; 3]; 4]) {
        let (lo, hi) = bounds(&s);
        if hi[0] - lo[0] < 1.0 || hi[1] - lo[1] < 1.0 {
            return;
        }
        let far = s.iter().fold(0.0f32, |f, p| f.max(p[2]));
        // Edge functions oriented so that the inside is positive, whatever the winding on screen.
        let area: f32 = (0..4)
            .map(|i| {
                let (a, b) = (s[i], s[(i + 1) % 4]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        // A pixel inside holds a circle of radius 0.5, and the inner circle of a convex quad is at most
        // `2 * area / perimeter` (`area` is twice the area here).
        let perimeter: f32 = (0..4)
            .map(|i| (s[i][0] - s[(i + 1) % 4][0]).hypot(s[i][1] - s[(i + 1) % 4][1]))
            .sum();
        if area.abs() < 0.5 * perimeter {
            return;
        }
        let sign = area.signum();
        let (left, right, [top, bottom]) = edges(&s, sign, [lo[1].max(0.0), hi[1].min(H as f32)]);
        // A level edge gives a fractional row bound: the row that holds it is covered only in part, so skip it.
        let first = top.max(0.0).ceil() as usize;
        let first = first + (self.band + BANDS - first % BANDS) % BANDS;
        let last = (bottom.floor().max(0.0) as usize).min(H);
        for y in (first..last).step_by(BANDS) {
            let cy = y as f32 + 0.5;
            let from = left.iter().fold(0.0f32, |f, &(p, q)| f.max(p + q * cy));
            let to = right.iter().fold(W as f32, |t, &(p, q)| t.min(p + q * cy));
            // Centers are at `x + 0.5`: the first is `ceil(from - 0.5)`, the last `floor(to - 0.5)`.
            let x0 = (from - 0.5).ceil().max(0.0) as usize;
            let x1 = ((to - 0.5).floor() + 1.0).clamp(0.0, W as f32) as usize;
            if x0 < x1 {
                let row = y / BANDS * W;
                for d in &mut self.depth[row + x0..row + x1] {
                    *d = if far < *d { far } else { *d };
                }
            }
        }
    }
}

/// The edges of the quad `s` (inside where `sign` times the edge function is positive). Pixel centers
/// `(cx, cy)` inside an edge satisfy `ex * cx + ey * cy + c >= 0`; a pixel lies fully inside when that holds
/// with half its extent to spare. Edges with `ex != 0` bound `cx` by `p + q * cy` from the left or the right;
/// level edges cut the rows `rows`.
#[allow(
    clippy::type_complexity,
    reason = "return both edge tables and their shared row bounds together"
)]
fn edges(
    s: &[[f32; 3]; 4],
    sign: f32,
    mut rows: [f32; 2],
) -> ([(f32, f32); 4], [(f32, f32); 4], [f32; 2]) {
    let (mut left, mut right) = ([(0.0f32, 0.0f32); 4], [(W as f32, 0.0f32); 4]);
    for i in 0..4 {
        let (a, b) = (s[i], s[(i + 1) % 4]);
        let (ex, ey) = ((a[1] - b[1]) * sign, (b[0] - a[0]) * sign);
        let c = -(ex * a[0] + ey * a[1]) - 0.5 * (ex.abs() + ey.abs());
        if ex > 0.0 {
            left[i] = (-c / ex, -ey / ex);
        } else if ex < 0.0 {
            right[i] = (-c / ex, -ey / ex);
        } else if ey > 0.0 {
            rows[0] = rows[0].max(-c / ey - 0.5);
        } else if ey < 0.0 {
            rows[1] = rows[1].min(-c / ey + 0.5);
        }
    }
    (left, right, rows)
}

/// The screen box of projected points.
fn bounds(s: &[[f32; 3]]) -> ([f32; 2], [f32; 2]) {
    s.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(l, h), p| {
        (
            [l[0].min(p[0]), l[1].min(p[1])],
            [h[0].max(p[0]), h[1].max(p[1])],
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at the origin looking along -z with a 90 degree square view.
    const M: [[f32; 4]; 4] = {
        let (n, f) = (0.05f32, 1000.0f32);
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, f / (n - f), -1.0],
            [0.0, 0.0, n * f / (n - f), 0.0],
        ]
    };

    fn hidden(solids: &[([f32; 3], [f32; 3])], tests: &[([f32; 3], [f32; 3])]) -> Vec<bool> {
        let ops: Vec<_> = solids
            .iter()
            .map(|&(a, b)| Op::Solid(a, b))
            .chain(tests.iter().map(|&(a, b)| Op::Test(a, b)))
            .collect();
        cull(M, [0.0; 3], &ops)
    }

    #[test]
    fn a_wall_hides_what_is_behind_it_only() {
        let wall = ([-5.0, -5.0, -11.0], [5.0, 5.0, -10.0]);
        let tests = [
            ([-1.0, -1.0, -31.0], [1.0, 1.0, -30.0]),
            ([-1.0, -1.0, -9.0], [1.0, 1.0, -8.0]),
            ([-1.0, 20.0, -31.0], [1.0, 21.0, -30.0]),
            ([-1.0, -1.0, 1.0], [1.0, 1.0, 2.0]),
        ];
        // Behind the wall; in front of it; above its edge; behind the eye.
        assert_eq!(hidden(&[wall], &tests), [true, false, false, false]);
    }

    #[test]
    fn a_gap_between_two_walls_keeps_what_shows_through_it() {
        let walls = [
            ([-20.0, -20.0, -11.0], [-0.02, 20.0, -10.0]),
            ([0.02, -20.0, -11.0], [20.0, 20.0, -10.0]),
        ];
        let tests = [
            ([-0.2, -0.2, -31.0], [0.2, 0.2, -30.0]),
            ([-15.0, -1.0, -31.0], [-10.0, 1.0, -30.0]),
        ];
        assert_eq!(hidden(&walls, &tests), [false, true]);
    }
}
