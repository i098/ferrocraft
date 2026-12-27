/// Buffer size: one pixel per 4 x 4 pixels at 1280 x 720.
const W: usize = 320;
const H: usize = 180;
/// Horizontal bands of the buffer, each drawn on its own thread.
const BANDS: usize = 4;
/// Box corners nearer than this along the view direction are not tested (`projection` near plane: 0.05).
const NEAR: f32 = 0.1;
pub const NEAR_PLANE: f32 = 0.05;
pub const FAR_PLANE: f32 = 1024.0;

/// One step of [`cull`], in near to far order.
pub enum Op {
    /// Is the box `min..max` hidden by the solids so far?
    Test([f32; 3], [f32; 3]),
    /// A box `min..max` of view-opaque blocks whose faces all draw where the view can reach them.
    Solid([f32; 3], [f32; 3]),
}

pub struct PrevDepth {
    view_proj: [[f32; 4]; 4],
    inverse: [[f64; 4]; 4],
    depth: Vec<f32>,
}

impl PrevDepth {
    #[cfg(test)]
    pub fn from_depth(view_proj: [[f32; 4]; 4], depth: &[f32], width: u32, height: u32) -> Self {
        Self::from_area(
            view_proj,
            (width, height),
            [0, 0, width, height],
            width as usize,
            depth,
        )
    }

    pub fn from_area(
        view_proj: [[f32; 4]; 4],
        (width, height): (u32, u32),
        area: [u32; 4],
        stride: usize,
        depth: &[f32],
    ) -> Self {
        let inverse = invert(&view_proj);
        let mut out = vec![f32::INFINITY; W * H];
        if let Some((w, h)) = area_shape((width, height), area, stride, depth) {
            fill_prev_depth(&mut out, depth, stride, (w, h), area.map(|v| v as usize));
        }
        PrevDepth {
            view_proj,
            inverse,
            depth: out,
        }
    }
}

fn area_shape(
    (width, height): (u32, u32),
    area: [u32; 4],
    stride: usize,
    depth: &[f32],
) -> Option<(usize, usize)> {
    if width == 0 || height == 0 || area[0] >= area[2] || area[1] >= area[3] {
        return None;
    }
    let rows = (area[3] - area[1]) as usize;
    if stride == 0 || depth.len() < stride.saturating_mul(rows) {
        return None;
    }
    Some((width as usize, height as usize))
}

fn fill_prev_depth(
    out: &mut [f32],
    depth: &[f32],
    stride: usize,
    (w, h): (usize, usize),
    area: [usize; 4],
) {
    for ty in 0..H {
        let (y0, y1) = tile_span(ty, h, H);
        if y0 < area[1] || y1 > area[3] {
            continue;
        }
        fill_tile_row(out, depth, stride, w, area, ty, (y0, y1));
    }
}

fn fill_tile_row(
    out: &mut [f32],
    depth: &[f32],
    stride: usize,
    w: usize,
    area: [usize; 4],
    ty: usize,
    (y0, y1): (usize, usize),
) {
    for tx in 0..W {
        let (x0, x1) = tile_span(tx, w, W);
        if x0 < area[0] || x1 > area[2] {
            continue;
        }
        if let Some(far) = tile_far_depth(depth, stride, area[1], (x0, x1), (y0, y1)) {
            out[ty * W + tx] =
                FAR_PLANE * NEAR_PLANE / (FAR_PLANE - far * (FAR_PLANE - NEAR_PLANE));
        }
    }
}

fn tile_span(i: usize, size: usize, samples: usize) -> (usize, usize) {
    let lo = i * size / samples;
    let mut hi = (i + 1) * size / samples;
    if hi <= lo {
        hi = (lo + 1).min(size);
    }
    (lo, hi)
}

fn tile_far_depth(
    depth: &[f32],
    stride: usize,
    area_y0: usize,
    (x0, x1): (usize, usize),
    (y0, y1): (usize, usize),
) -> Option<f32> {
    let mut far = 0.0f32;
    for y in y0..y1 {
        let row = (y - area_y0) * stride;
        for &z in &depth[row + x0..row + x1] {
            if z >= 1.0 || !z.is_finite() {
                return None;
            }
            if z > far {
                far = z;
            }
        }
    }
    Some(far)
}

pub fn cull(m: [[f32; 4]; 4], eye: [f32; 3], prev: Option<&PrevDepth>, ops: &[Op]) -> Vec<bool> {
    let tiles = prev.map_or_else(Vec::new, |p| project_tiles(&m, p));
    let prev_tests: Vec<Option<PrevTest>> = match prev {
        Some(p) => ops
            .iter()
            .filter_map(|op| match *op {
                Op::Test(min, max) => Some(prev_test(&p.view_proj, min, max)),
                Op::Solid(..) => None,
            })
            .collect(),
        None => Vec::new(),
    };
    let bands: Vec<Vec<bool>> = std::thread::scope(|s| {
        let run = |b: usize| {
            let mut o = Band::new(m, b, &tiles);
            let mut test = 0usize;
            ops.iter()
                .filter_map(|op| match *op {
                    Op::Test(min, max) => {
                        let p = prev_tests.get(test).copied().flatten();
                        test += 1;
                        Some(o.hidden(min, max, p))
                    }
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

#[derive(Clone, Copy)]
struct Sample {
    cur: f32,
    then: f32,
    origin: u32,
}

impl Sample {
    const NONE: Sample = Sample {
        cur: f32::INFINITY,
        then: f32::INFINITY,
        origin: u32::MAX,
    };
}

#[derive(Clone, Copy)]
struct PrevTest {
    near: f32,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

struct Tile {
    s: [[f32; 2]; 4],
    cur: f32,
    then: f32,
    origin: u32,
}

/// The buffer rows `y` with `y % BANDS == band`; row `y` is stored at `y / BANDS`.
struct Band {
    m: [[f32; 4]; 4],
    band: usize,
    depth: Vec<f32>,
    prev: Vec<Sample>,
}

impl Band {
    fn new(m: [[f32; 4]; 4], band: usize, tiles: &[Tile]) -> Self {
        let len = W * H.div_ceil(BANDS);
        let mut o = Band {
            m,
            band,
            depth: vec![f32::INFINITY; len],
            prev: vec![Sample::NONE; len],
        };
        for tile in tiles {
            o.add_tile(tile);
        }
        o
    }

    /// The 8 projected corners of `min..max`; corner `i` takes `max` on the axes of its set bits.
    fn corners(&self, min: [f32; 3], max: [f32; 3]) -> Option<[[f32; 3]; 8]> {
        corners_of(&self.m, min, max)
    }

    /// Whether every pixel of this band that the box `min..max` touches holds a nearer occluder.
    /// A box off the whole screen is not hidden; a box on the screen but on no row of this band is.
    fn hidden(&self, min: [f32; 3], max: [f32; 3], prev: Option<PrevTest>) -> bool {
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
            self.depth[row + x0..row + x1]
                .iter()
                .zip(&self.prev[row + x0..row + x1])
                .all(|(&d, p)| {
                    d < near
                        || prev.is_some_and(|t| {
                            p.cur < near && p.then < t.near && {
                                let u = (p.origin % W as u32) as usize;
                                let v = (p.origin / W as u32) as usize;
                                u >= t.x0 && u < t.x1 && v >= t.y0 && v < t.y1
                            }
                        })
                })
        })
    }

    /// Draws the faces of the solid box `min..max` that face `eye`.
    fn add_box(&mut self, min: [f32; 3], max: [f32; 3], eye: [f32; 3]) {
        let Some(s) = self.corners(min, max) else {
            return;
        };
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
        let far = s.iter().fold(0.0f32, |f, p| f.max(p[2]));
        quad_rows(&s, self.band, 0.5, |y, x0, x1| {
            let row = y / BANDS * W;
            for d in &mut self.depth[row + x0..row + x1] {
                *d = if far < *d { far } else { *d };
            }
        });
    }

    fn add_tile(&mut self, tile: &Tile) {
        let s = [
            [tile.s[0][0], tile.s[0][1], tile.cur],
            [tile.s[1][0], tile.s[1][1], tile.cur],
            [tile.s[2][0], tile.s[2][1], tile.cur],
            [tile.s[3][0], tile.s[3][1], tile.cur],
        ];
        let (cur, then, origin) = (tile.cur, tile.then, tile.origin);
        quad_rows(&s, self.band, 0.1, |y, x0, x1| {
            let row = y / BANDS * W;
            for p in &mut self.prev[row + x0..row + x1] {
                if cur < p.cur {
                    *p = Sample { cur, then, origin };
                }
            }
        });
    }
}

fn quad_rows(
    s: &[[f32; 3]; 4],
    band: usize,
    min_ratio: f32,
    mut row: impl FnMut(usize, usize, usize),
) {
    let (lo, hi) = bounds(s);
    if hi[0] - lo[0] < 1.0 || hi[1] - lo[1] < 1.0 {
        return;
    }
    let (x0, y0) = (s[0][0], s[0][1]);
    let area: f32 = (0..4)
        .map(|i| {
            let a = [s[i][0] - x0, s[i][1] - y0];
            let b = [s[(i + 1) % 4][0] - x0, s[(i + 1) % 4][1] - y0];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let perimeter: f32 = (0..4)
        .map(|i| (s[i][0] - s[(i + 1) % 4][0]).hypot(s[i][1] - s[(i + 1) % 4][1]))
        .sum();
    if area.abs() < min_ratio * perimeter {
        return;
    }
    let sign = area.signum();
    let (left, right, [top, bottom]) = edges(s, sign, [lo[1].max(0.0), hi[1].min(H as f32)]);
    let first = top.max(0.0).ceil() as usize;
    let first = first + (band + BANDS - first % BANDS) % BANDS;
    let last = (bottom.floor().max(0.0) as usize).min(H);
    for y in (first..last).step_by(BANDS) {
        let cy = y as f32 + 0.5;
        let from = left.iter().fold(0.0f32, |f, &(p, q)| f.max(p + q * cy));
        let to = right.iter().fold(W as f32, |t, &(p, q)| t.min(p + q * cy));
        let x0 = (from - 0.5).ceil().max(0.0) as usize;
        let x1 = ((to - 0.5).floor() + 1.0).clamp(0.0, W as f32) as usize;
        if x0 < x1 {
            row(y, x0, x1);
        }
    }
}

fn project_point(m: &[[f32; 4]; 4], p: [f32; 3]) -> Option<[f32; 3]> {
    let clip = transform(m, [p[0], p[1], p[2], 1.0]);
    let w = clip[3];
    (w > NEAR).then(|| {
        [
            (clip[0] / w + 1.0) * 0.5 * W as f32,
            (1.0 - clip[1] / w) * 0.5 * H as f32,
            w,
        ]
    })
}

fn corners_of(m: &[[f32; 4]; 4], min: [f32; 3], max: [f32; 3]) -> Option<[[f32; 3]; 8]> {
    let mut s = [[0.0; 3]; 8];
    for (i, s) in s.iter_mut().enumerate() {
        let c = |a: usize| if i >> a & 1 == 0 { min[a] } else { max[a] };
        *s = project_point(m, [c(0), c(1), c(2)])?;
    }
    Some(s)
}

fn prev_test(m: &[[f32; 4]; 4], min: [f32; 3], max: [f32; 3]) -> Option<PrevTest> {
    let s = corners_of(m, min, max)?;
    let (lo, hi) = bounds(&s);
    let near = s.iter().fold(f32::MAX, |n, p| n.min(p[2]));
    Some(PrevTest {
        near,
        x0: (lo[0].floor().max(0.0) as usize).min(W),
        x1: (hi[0].ceil().max(0.0) as usize).min(W),
        y0: (lo[1].floor().max(0.0) as usize).min(H),
        y1: (hi[1].ceil().max(0.0) as usize).min(H),
    })
}

fn project_tiles(m: &[[f32; 4]; 4], prev: &PrevDepth) -> Vec<Tile> {
    let m64: [[f64; 4]; 4] = m.map(|c| c.map(f64::from));
    let r = mul64(m64, prev.inverse);
    let mut tiles = Vec::new();
    let (wf, hf) = (W as f32, H as f32);
    for y in 0..H {
        let yt = 1.0 - 2.0 * y as f32 / hf;
        let yb = 1.0 - 2.0 * (y + 1) as f32 / hf;
        for x in 0..W {
            let w = prev.depth[y * W + x];
            if !w.is_finite() || w <= NEAR || w >= FAR_PLANE {
                continue;
            }
            let xl = 2.0 * x as f32 / wf - 1.0;
            let xr = 2.0 * (x + 1) as f32 / wf - 1.0;
            let z = FAR_PLANE * (w - NEAR_PLANE) / (FAR_PLANE - NEAR_PLANE);
            let mut s = [[0.0f32; 2]; 4];
            let mut cur = 0.0f32;
            let mut ok = true;
            for (i, &(xn, yn)) in [(xl, yt), (xr, yt), (xr, yb), (xl, yb)].iter().enumerate() {
                let wd = f64::from(w);
                let clip = transform64(
                    &r,
                    [f64::from(xn) * wd, f64::from(yn) * wd, f64::from(z), wd],
                );
                let wc = clip[3];
                if wc <= f64::from(NEAR) {
                    ok = false;
                    break;
                }
                s[i] = [
                    ((clip[0] / wc + 1.0) * 0.5 * f64::from(wf)) as f32,
                    ((1.0 - clip[1] / wc) * 0.5 * f64::from(hf)) as f32,
                ];
                if wc > f64::from(cur) {
                    cur = wc as f32;
                }
            }
            if !ok {
                continue;
            }
            let (lo, hi) = bounds2(&s);
            if hi[0] < 0.0 || hi[1] < 0.0 || lo[0] > wf || lo[1] > hf {
                continue;
            }
            let cx = s.iter().map(|p| p[0]).sum::<f32>() / 4.0;
            let cy = s.iter().map(|p| p[1]).sum::<f32>() / 4.0;
            for p in &mut s {
                p[0] = cx + (p[0] - cx) * 1.001;
                p[1] = cy + (p[1] - cy) * 1.001;
            }
            tiles.push(Tile {
                s,
                cur,
                then: w,
                origin: (y * W + x) as u32,
            });
        }
    }
    tiles
}

fn transform(m: &[[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2] + m[3][r] * v[3])
}

fn transform64(m: &[[f64; 4]; 4], v: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2] + m[3][r] * v[3])
}

fn mul64(a: [[f64; 4]; 4], b: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut o = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            o[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    o
}

fn invert(m: &[[f32; 4]; 4]) -> [[f64; 4]; 4] {
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[c][r] as f64;
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut pivot = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[pivot][col].abs() {
                pivot = r;
            }
        }
        a.swap(col, pivot);
        let d = a[col][col];
        if d != 0.0 {
            for value in &mut a[col] {
                *value /= d;
            }
        }
        let pivot_row = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            if r == col {
                continue;
            }
            let f = row[col];
            if f != 0.0 {
                for (value, p) in row.iter_mut().zip(pivot_row) {
                    *value -= f * p;
                }
            }
        }
    }
    let mut inv = [[0.0f64; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            inv[c][r] = a[r][4 + c];
        }
    }
    inv
}

fn bounds2(s: &[[f32; 2]; 4]) -> ([f32; 2], [f32; 2]) {
    s.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(l, h), p| {
        (
            [l[0].min(p[0]), l[1].min(p[1])],
            [h[0].max(p[0]), h[1].max(p[1])],
        )
    })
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
        let (n, f) = (NEAR_PLANE, FAR_PLANE);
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
        cull(M, [0.0; 3], None, &ops)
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

    fn depth_of(m: &[[f32; 4]; 4], distance: f32) -> f32 {
        let clip = transform(m, [0.0, 0.0, -distance, 1.0]);
        clip[2] / clip[3]
    }

    #[test]
    fn reduction_keeps_the_farthest_depth_of_each_4_by_4_tile() {
        let (width, height) = (W * 4, H * 4);
        let near = depth_of(&M, 10.0);
        let far = depth_of(&M, 25.0);
        let mut depth = vec![near; width * height];
        depth[0] = far;
        depth[5 * width + 5] = 1.0;
        let p = PrevDepth::from_depth(M, &depth, width as u32, height as u32);
        assert!((p.depth[0] - 25.0).abs() < 0.01);
        assert_eq!(p.depth[W + 1], f32::INFINITY);
        assert!((p.depth[1] - 10.0).abs() < 0.01);
    }

    #[test]
    fn reduction_ignores_tiles_outside_the_merged_area() {
        let (width, height) = (W * 4, H * 4);
        let z = depth_of(&M, 10.0);
        let depth = vec![z; width * height];
        let p = PrevDepth::from_area(
            M,
            (width as u32, height as u32),
            [4, 4, 8, 8],
            width,
            &depth,
        );
        assert!((p.depth[W + 1] - 10.0).abs() < 0.01);
        assert_eq!(p.depth[0], f32::INFINITY);
    }

    fn all_prev(view_proj: [[f32; 4]; 4]) -> PrevDepth {
        PrevDepth {
            view_proj,
            inverse: invert(&view_proj),
            depth: vec![10.0; W * H],
        }
    }

    #[test]
    fn reduced_depth_hides_a_box_behind_it() {
        let (width, height) = (W * 4, H * 4);
        let depth = vec![depth_of(&M, 10.0); width * height];
        let prev = PrevDepth::from_depth(M, &depth, width as u32, height as u32);
        let ops = [Op::Test([-1.0, -1.0, -31.0], [1.0, 1.0, -30.0])];
        assert_eq!(cull(M, [0.0; 3], Some(&prev), &ops), [true]);
    }

    #[test]
    fn previous_depth_hides_a_box_behind_it_only() {
        let prev = all_prev(M);
        let tests = [
            ([-1.0, -1.0, -31.0], [1.0, 1.0, -30.0]),
            ([-1.0, -1.0, -9.0], [1.0, 1.0, -8.0]),
        ];
        let ops: Vec<_> = tests.iter().map(|&(a, b)| Op::Test(a, b)).collect();
        assert_eq!(cull(M, [0.0; 3], Some(&prev), &ops), [true, false]);
    }

    #[test]
    fn previous_depth_is_dropped_when_a_turn_reveals_the_box() {
        use crate::{view_proj, Camera};
        let prev_cam = Camera {
            pos: [0.0, 0.0, 0.0],
            yaw: 0.0,
            ..Camera::default()
        };
        let pm = view_proj(&prev_cam, 16.0 / 9.0);
        let prev = PrevDepth {
            view_proj: pm,
            inverse: invert(&pm),
            depth: (0..W * H)
                .map(|i| if i % W < W / 2 { 10.0 } else { f32::INFINITY })
                .collect(),
        };
        let box_behind = ([8.0, -9.0, 30.0], [10.0, -7.0, 31.0]);
        let cur_cam = Camera {
            pos: [0.0, 0.0, 0.0],
            yaw: 0.0,
            ..Camera::default()
        };
        let cm = view_proj(&cur_cam, 16.0 / 9.0);
        let ops = [Op::Test(box_behind.0, box_behind.1)];
        assert_eq!(cull(cm, [0.0; 3], Some(&prev), &ops), [true]);
        let turned = Camera {
            pos: [0.0, 0.0, 0.0],
            yaw: 25.0,
            ..Camera::default()
        };
        let tm = view_proj(&turned, 16.0 / 9.0);
        let clipped = cull(tm, [0.0; 3], Some(&prev), &ops);
        assert_eq!(clipped, [false]);
    }

    #[test]
    fn previous_depth_must_be_in_front_in_both_views() {
        use crate::{view_proj, Camera};
        let prev_cam = Camera {
            pos: [0.0, 0.0, 0.0],
            yaw: 0.0,
            ..Camera::default()
        };
        let pm = view_proj(&prev_cam, 16.0 / 9.0);
        let prev = PrevDepth {
            view_proj: pm,
            inverse: invert(&pm),
            depth: vec![10.0; W * H],
        };
        let wall_point = 10.0f64;
        let past = Camera {
            pos: [0.0, 0.0, wall_point + 2.0],
            yaw: 0.0,
            ..Camera::default()
        };
        let cm = view_proj(&past, 16.0 / 9.0);
        let box_ahead = ([0.0, 0.0, 30.0], [1.0, 1.0, 31.0]);
        let ops = [Op::Test(box_ahead.0, box_ahead.1)];
        assert_eq!(
            cull(cm, [0.0, 0.0, wall_point as f32 + 2.0], Some(&prev), &ops),
            [false]
        );
    }
}
