//! `NoiseGeneratorImproved` and `NoiseGeneratorOctaves`: the 3D noise of the terrain heights.

use crate::server::JavaRandom;

/// `NoiseGeneratorImproved`: one octave of improved Perlin noise.
pub(super) struct Improved {
    perm: [usize; 512],
    offset: [f64; 3],
}

const GX: [f64; 16] = [
    1., -1., 1., -1., 1., -1., 1., -1., 0., 0., 0., 0., 1., 0., -1., 0.,
];
const GY: [f64; 16] = [
    1., 1., -1., -1., 0., 0., 0., 0., 1., -1., 1., -1., 1., -1., 1., -1.,
];
const GZ: [f64; 16] = [
    0., 0., 0., 0., 1., 1., -1., -1., 1., 1., -1., -1., 0., 1., 0., -1.,
];

fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

fn grad(h: usize, x: f64, y: f64, z: f64) -> f64 {
    let i = h & 15;
    GX[i] * x + GY[i] * y + GZ[i] * z
}

/// `func_76309_a`: the 2D gradient (its x table equals `GX`, its z table equals `GZ`).
fn grad2(h: usize, x: f64, z: f64) -> f64 {
    let i = h & 15;
    GX[i] * x + GZ[i] * z
}

/// The cell of `v` (Java `(int)` then a step down below zero) and the fade of its fraction.
fn cell(v: f64) -> (usize, f64, f64) {
    let mut i = v as i32;
    if v < f64::from(i) {
        i -= 1;
    }
    let f = v - f64::from(i);
    (
        (i & 255) as usize,
        f,
        f * f * f * (f * (f * 6.0 - 15.0) + 10.0),
    )
}

/// `java.util.Random` shuffle of 0..256 shared by both noise kinds.
pub(super) fn permutation(r: &mut JavaRandom) -> ([usize; 512], [f64; 3]) {
    let offset = [
        r.next_double() * 256.0,
        r.next_double() * 256.0,
        r.next_double() * 256.0,
    ];
    let mut p = [0usize; 512];
    for (i, v) in p.iter_mut().take(256).enumerate() {
        *v = i;
    }
    for l in 0..256 {
        let j = r.next_int(256 - l as i32) as usize + l;
        p.swap(l, j);
        p[l + 256] = p[l];
    }
    (p, offset)
}

impl Improved {
    fn new(r: &mut JavaRandom) -> Self {
        let (perm, offset) = permutation(r);
        Self { perm, offset }
    }

    /// `populateNoiseArray` with `ySize == 1`: x outer, z inner.
    fn flat(&self, out: &mut [f64], x: f64, z: f64, size: [usize; 2], scale: [f64; 2], amp: f64) {
        let p = &self.perm;
        let mut n = 0;
        for i in 0..size[0] {
            let (xi, fx, ux) = cell(x + i as f64 * scale[0] + self.offset[0]);
            for k in 0..size[1] {
                let (zi, fz, uz) = cell(z + k as f64 * scale[1] + self.offset[2]);
                let a = p[p[xi]] + zi;
                let b = p[p[xi + 1]] + zi;
                let lo = lerp(ux, grad2(p[a], fx, fz), grad(p[b], fx - 1.0, 0.0, fz));
                let hi = lerp(
                    ux,
                    grad(p[a + 1], fx, 0.0, fz - 1.0),
                    grad(p[b + 1], fx - 1.0, 0.0, fz - 1.0),
                );
                out[n] += lerp(uz, lo, hi) * (1.0 / amp);
                n += 1;
            }
        }
    }

    /// `populateNoiseArray` in 3D: x outer, z, then y inner. The corner gradients are kept while
    /// the y cell stays the same, like vanilla.
    fn solid(&self, out: &mut [f64], pos: [f64; 3], size: [usize; 3], scale: [f64; 3], amp: f64) {
        let p = &self.perm;
        let mut n = 0;
        let mut last = usize::MAX;
        let mut g = [0.0; 4];
        for i in 0..size[0] {
            let (xi, fx, ux) = cell(pos[0] + i as f64 * scale[0] + self.offset[0]);
            for k in 0..size[2] {
                let (zi, fz, uz) = cell(pos[2] + k as f64 * scale[2] + self.offset[2]);
                for j in 0..size[1] {
                    let (yi, fy, uy) = cell(pos[1] + j as f64 * scale[1] + self.offset[1]);
                    if j == 0 || yi != last {
                        last = yi;
                        g = corners(p, [xi, yi, zi], [fx, fy, fz], ux);
                    }
                    let a = lerp(uy, g[0], g[1]);
                    let b = lerp(uy, g[2], g[3]);
                    out[n] += lerp(uz, a, b) * (1.0 / amp);
                    n += 1;
                }
            }
        }
    }
}

/// The four x-lerped corner pairs of a cell: (y0 z0, y1 z0, y0 z1, y1 z1).
fn corners(p: &[usize; 512], [xi, yi, zi]: [usize; 3], [x, y, z]: [f64; 3], u: f64) -> [f64; 4] {
    let l = p[xi] + yi;
    let (i1, j1) = (p[l] + zi, p[l + 1] + zi);
    let k1 = p[xi + 1] + yi;
    let (l1, i2) = (p[k1] + zi, p[k1 + 1] + zi);
    [
        lerp(u, grad(p[i1], x, y, z), grad(p[l1], x - 1.0, y, z)),
        lerp(
            u,
            grad(p[j1], x, y - 1.0, z),
            grad(p[i2], x - 1.0, y - 1.0, z),
        ),
        lerp(
            u,
            grad(p[i1 + 1], x, y, z - 1.0),
            grad(p[l1 + 1], x - 1.0, y, z - 1.0),
        ),
        lerp(
            u,
            grad(p[j1 + 1], x, y - 1.0, z - 1.0),
            grad(p[i2 + 1], x - 1.0, y - 1.0, z - 1.0),
        ),
    ]
}

/// `NoiseGeneratorOctaves`.
pub(super) struct Octaves(Vec<Improved>);

/// `MathHelper.floor_double_long`, then the `% 16777216` wrap that keeps far coordinates exact.
fn wrap(v: f64) -> f64 {
    let mut i = v as i64;
    if v < i as f64 {
        i -= 1;
    }
    (v - i as f64) + (i % 16_777_216) as f64
}

impl Octaves {
    pub(super) fn new(r: &mut JavaRandom, n: usize) -> Self {
        Self((0..n).map(|_| Improved::new(r)).collect())
    }

    /// `generateNoiseOctaves` for a `size` box at integer `pos`, indexed `(x * zs + z) * ys + y`.
    pub(super) fn solid(&self, pos: [i32; 3], size: [usize; 3], scale: [f64; 3]) -> Vec<f64> {
        let mut out = vec![0.0; size[0] * size[1] * size[2]];
        let mut d = 1.0;
        for o in &self.0 {
            let x = wrap(f64::from(pos[0]) * d * scale[0]);
            let y = f64::from(pos[1]) * d * scale[1];
            let z = wrap(f64::from(pos[2]) * d * scale[2]);
            let s = [scale[0] * d, scale[1] * d, scale[2] * d];
            if size[1] == 1 {
                o.flat(&mut out, x, z, [size[0], size[2]], [s[0], s[2]], d);
            } else {
                o.solid(&mut out, [x, y, z], size, s, d);
            }
            d /= 2.0;
        }
        out
    }
}
