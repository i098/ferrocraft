//! `WorldGenBigTree`: the big oak with branches and leaf clusters.

use super::{replaceable, Area, JavaRandom, LEAVES, LOG};
use crate::server::gen::decorate::block::{self, Mat};

/// `WorldGenBigTree.leafDistanceLimit` after `setDecorationDefaults`.
const LEAF_DISTANCE: i32 = 5;

/// One run of `WorldGenBigTree.generate`.
struct Big<'w, 'a> {
    a: &'w mut Area<'a>,
    origin: [i32; 3],
    /// `heightLimit`.
    limit: i32,
    /// `height`: the trunk height.
    height: i32,
    /// `field_175948_j`: the leaf cluster centres with the height their branch starts at.
    clusters: Vec<([i32; 3], i32)>,
}

/// `WorldGenBigTree.generate` with `limit` the kept `heightLimit` (0 when not set yet).
pub(super) fn generate(a: &mut Area, r: &mut JavaRandom, p: [i32; 3], limit: &mut i32) -> bool {
    let mut r = JavaRandom::new(r.next_long() as u64);
    if *limit == 0 {
        *limit = 5 + r.next_int(12);
    }
    let mut big = Big {
        a,
        origin: p,
        limit: *limit,
        height: 0,
        clusters: Vec::new(),
    };
    let ok = big.valid();
    *limit = big.limit;
    if !ok {
        return false;
    }
    big.clusters(&mut r);
    for i in 0..big.clusters.len() {
        big.leaf_node(big.clusters[i].0);
    }
    let [x, y, z] = p;
    big.limb(p, [x, y + big.height, z]);
    big.branches();
    true
}

/// `BlockPos.add(double, double, double)`: each coordinate floored.
fn offset(p: [i32; 3], d: [f64; 3]) -> [i32; 3] {
    [0, 1, 2].map(|i| (f64::from(p[i]) + d[i]).floor() as i32)
}

/// The points of the line from `start` to `end`, as `func_175937_a` and `checkBlockLine` walk it.
fn line(start: [i32; 3], end: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    let d = [0, 1, 2].map(|i| end[i] - start[i]);
    let [ax, ay, az] = d.map(i32::abs);
    let n = if az > ax && az > ay {
        az
    } else if ay > ax {
        ay
    } else {
        ax
    };
    let step = d.map(|v| v as f32 / n as f32);
    (0..=n).map(move |i| offset(start, step.map(|s| f64::from(0.5 + i as f32 * s))))
}

impl Big<'_, '_> {
    /// `WorldGenBigTree.validTreeLocation`: soil below and room for the trunk, shortening
    /// `limit` to the first obstacle.
    fn valid(&mut self) -> bool {
        let [x, y, z] = self.origin;
        if !matches!(block::id(self.a.block([x, y - 1, z])), 2 | 3 | 60) {
            return false;
        }
        match self.check_line(self.origin, [x, y + self.limit - 1, z]) {
            -1 => true,
            j if j < 6 => false,
            j => {
                self.limit = j;
                true
            }
        }
    }

    /// `WorldGenBigTree.checkBlockLine`: the index of the first block on the line a tree
    /// cannot grow into, or -1.
    fn check_line(&self, start: [i32; 3], end: [i32; 3]) -> i32 {
        if start == end {
            return -1;
        }
        line(start, end)
            .position(|q| !replaceable(self.a.block(q)))
            .map_or(-1, |i| i as i32)
    }

    /// `WorldGenBigTree.generateLeafNodeList`.
    fn clusters(&mut self, r: &mut JavaRandom) {
        let [x, y, z] = self.origin;
        self.height = ((f64::from(self.limit) * 0.618) as i32).min(self.limit - 1);
        let per_layer = ((1.382 + (f64::from(self.limit) / 13.0).powi(2)) as i32).max(1);
        let top = y + self.height;
        let mut k = self.limit - LEAF_DISTANCE;
        self.clusters.push(([x, y + k, z], top));
        while k >= 0 {
            let size = self.layer_size(k);
            if size >= 0.0 {
                for _ in 0..per_layer {
                    self.try_cluster(r, k, size, top);
                }
            }
            k -= 1;
        }
    }

    /// One random leaf cluster at layer `k`, kept if its leaves and its branch are free.
    fn try_cluster(&mut self, r: &mut JavaRandom, k: i32, size: f32, top: i32) {
        let [x, _, z] = self.origin;
        let d = f64::from(size) * (f64::from(r.next_float()) + 0.328);
        let angle = f64::from(r.next_float() * 2.0) * std::f64::consts::PI;
        let c = offset(
            self.origin,
            [
                d * angle.sin() + 0.5,
                f64::from(k - 1),
                d * angle.cos() + 0.5,
            ],
        );
        if self.check_line(c, [c[0], c[1] + LEAF_DISTANCE, c[2]]) != -1 {
            return;
        }
        let (dx, dz) = (x - c[0], z - c[2]);
        let b = f64::from(c[1]) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
        let by = if b > f64::from(top) { top } else { b as i32 };
        if self.check_line([x, by, z], c) == -1 {
            self.clusters.push((c, by));
        }
    }

    /// `WorldGenBigTree.layerSize`: the cluster distance at layer `k`, negative for none.
    fn layer_size(&self, k: i32) -> f32 {
        if (k as f32) < self.limit as f32 * 0.3 {
            return -1.0;
        }
        let half = self.limit as f32 / 2.0;
        let d = half - k as f32;
        let mut s = (half * half - d * d).sqrt();
        if d == 0.0 {
            s = half;
        } else if d.abs() >= half {
            return 0.0;
        }
        s * 0.5
    }

    /// `WorldGenBigTree.generateLeafNode`: five discs, of radius 2, 3, 3, 3 and 2.
    fn leaf_node(&mut self, [x, y, z]: [i32; 3]) {
        for dy in 0..LEAF_DISTANCE {
            let size = if dy == 0 || dy == LEAF_DISTANCE - 1 {
                2.0
            } else {
                3.0
            };
            self.cross_section([x, y + dy, z], size);
        }
    }

    /// `WorldGenBigTree.func_181631_a` (`crossSection`): a leaf disc over air and leaves.
    fn cross_section(&mut self, [x, y, z]: [i32; 3], size: f32) {
        let n = (f64::from(size) + 0.618) as i32;
        for dx in -n..=n {
            for dz in -n..=n {
                let fx = f64::from(dx.abs()) + 0.5;
                let fz = f64::from(dz.abs()) + 0.5;
                if fx * fx + fz * fz > f64::from(size * size) {
                    continue;
                }
                let q = [x + dx, y, z + dz];
                if matches!(block::material(self.a.block(q)), Mat::Air | Mat::Foliage) {
                    self.a.put(q, LEAVES);
                }
            }
        }
    }

    /// `WorldGenBigTree.func_175937_a` (`limb`): logs along the line, turned along its axis.
    fn limb(&mut self, start: [i32; 3], end: [i32; 3]) {
        for q in line(start, end) {
            let ax = (q[0] - start[0]).abs();
            let az = (q[2] - start[2]).abs();
            let m = ax.max(az);
            let axis = if m > 0 && ax == m {
                4
            } else if m > 0 && az == m {
                8
            } else {
                0
            };
            self.a.put(q, LOG | axis);
        }
    }

    /// `WorldGenBigTree.generateLeafNodeBases`: a branch from the trunk to each cluster that
    /// starts high enough.
    fn branches(&mut self) {
        let [x, y, z] = self.origin;
        for i in 0..self.clusters.len() {
            let (c, by) = self.clusters[i];
            let base = [x, by, z];
            if base != c && f64::from(by - y) >= f64::from(self.limit) * 0.2 {
                self.limb(base, c);
            }
        }
    }
}
