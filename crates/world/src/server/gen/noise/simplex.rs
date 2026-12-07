//! `NoiseGeneratorSimplex` and `NoiseGeneratorPerlin` (octaves of 2D simplex noise): the surface
//! depth noise, the swamp water noise and the mesa noise.

use super::perlin::permutation;
use crate::server::JavaRandom;

const GRAD: [[f64; 2]; 12] = [
    [1., 1.],
    [-1., 1.],
    [1., -1.],
    [-1., -1.],
    [1., 0.],
    [-1., 0.],
    [1., 0.],
    [-1., 0.],
    [0., 1.],
    [0., -1.],
    [0., 1.],
    [0., -1.],
];

/// `NoiseGeneratorSimplex`.
struct Simplex {
    perm: [usize; 512],
    offset: [f64; 3],
}

fn floor(v: f64) -> i32 {
    if v > 0.0 {
        v as i32
    } else {
        v as i32 - 1
    }
}

fn corner(g: usize, x: f64, y: f64) -> f64 {
    let t = 0.5 - x * x - y * y;
    if t < 0.0 {
        0.0
    } else {
        let t = t * t;
        t * t * (GRAD[g][0] * x + GRAD[g][1] * y)
    }
}

impl Simplex {
    /// `func_151605_a`: the noise at (`x`, `y`), times 70.
    fn at(&self, x: f64, y: f64) -> f64 {
        let s = 3f64.sqrt();
        let (f2, g2) = (0.5 * (s - 1.0), (3.0 - s) / 6.0);
        let d = (x + y) * f2;
        let (i, j) = (floor(x + d), floor(y + d));
        let t = f64::from(i + j) * g2;
        let (x0, y0) = (x - (f64::from(i) - t), y - (f64::from(j) - t));
        let (k, l) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let (x1, y1) = (x0 - k as f64 + g2, y0 - l as f64 + g2);
        let (x2, y2) = (x0 - 1.0 + 2.0 * g2, y0 - 1.0 + 2.0 * g2);
        let p = &self.perm;
        let (ii, jj) = ((i & 255) as usize, (j & 255) as usize);
        let g0 = p[ii + p[jj]] % 12;
        let g1 = p[ii + k + p[jj + l]] % 12;
        let g2i = p[ii + 1 + p[jj + 1]] % 12;
        70.0 * (corner(g0, x0, y0) + corner(g1, x1, y1) + corner(g2i, x2, y2))
    }
}

/// `NoiseGeneratorPerlin`: octaves of simplex noise.
pub(crate) struct Perlin(Vec<Simplex>);

impl Perlin {
    pub(in crate::server) fn new(r: &mut JavaRandom, n: usize) -> Self {
        Self(
            (0..n)
                .map(|_| {
                    let (perm, offset) = permutation(r);
                    Simplex { perm, offset }
                })
                .collect(),
        )
    }

    /// `func_151601_a`: the noise at one point.
    pub(crate) fn at(&self, x: f64, z: f64) -> f64 {
        let mut sum = 0.0;
        let mut d = 1.0;
        for o in &self.0 {
            sum += o.at(x * d, z * d) / d;
            d /= 2.0;
        }
        sum
    }

    /// `func_151599_a`: a `w * h` grid at (`x`, `z`), indexed `z * w + x`.
    pub(super) fn grid(&self, x: f64, z: f64, [w, h]: [usize; 2], scale: f64) -> Vec<f64> {
        let mut out = vec![0.0; w * h];
        let mut d1 = 1.0;
        for o in &self.0 {
            let s = scale * d1;
            let amp = 0.55 / d1;
            for j in 0..h {
                let zz = (z + j as f64) * s + o.offset[1];
                for k in 0..w {
                    let xx = (x + k as f64) * s + o.offset[0];
                    out[j * w + k] += o.at(xx, zz) * amp;
                }
            }
            d1 *= 0.5;
        }
        out
    }
}
