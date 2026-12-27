//! The open book of the enchanting table window: `GuiEnchantment.tickBook` and the `ModelBook`
//! draw of `drawGuiContainerBackgroundLayer`, projected on the CPU with the vanilla matrices.

use super::Canvas;
use render::JavaRandom;
use world::inventory::Slot;

const TEXTURE: &str = "textures/entity/enchanting_table_book.png";
type V3 = [f32; 3];
type Placed = ([[f32; 2]; 4], [[f32; 2]; 4], u32);

/// Page flip and spread state of the window's book (`field_147071_v` and friends).
pub struct Book {
    page_flip: f32,
    page_flip_prev: f32,
    flip_t: f32,
    flip_a: f32,
    spread: f32,
    spread_prev: f32,
    /// Slot 0 at the last tick; a new stack turns the pages.
    seen: Slot,
    rng: JavaRandom,
}

impl Book {
    pub fn new() -> Self {
        // `new Random()`: vanilla seeds it from the clock.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        Book {
            page_flip: 0.0,
            page_flip_prev: 0.0,
            flip_t: 0.0,
            flip_a: 0.0,
            spread: 0.0,
            spread_prev: 0.0,
            seen: None,
            rng: JavaRandom::new(seed),
        }
    }

    /// `GuiEnchantment.tickBook`: `slot0` is the item slot, `open` whether any option has a level.
    pub fn tick(&mut self, slot0: &Slot, open: bool) {
        if *slot0 != self.seen {
            self.seen = slot0.clone();
            loop {
                self.flip_t += (self.rng.next_int(4) - self.rng.next_int(4)) as f32;
                if !(self.page_flip <= self.flip_t + 1.0 && self.page_flip >= self.flip_t - 1.0) {
                    break;
                }
            }
        }
        self.page_flip_prev = self.page_flip;
        self.spread_prev = self.spread;
        self.spread += if open { 0.2 } else { -0.2 };
        self.spread = self.spread.clamp(0.0, 1.0);
        let step = ((self.flip_t - self.page_flip) * 0.4).clamp(-0.2, 0.2);
        self.flip_a += (step - self.flip_a) * 0.9;
        self.page_flip += self.flip_a;
    }

    /// The model as `drawGuiContainerBackgroundLayer` draws it into the centred 320x240 viewport
    /// of a screen `size` in GUI units.
    pub fn draw(&self, c: &mut dyn Canvas, partial: f32, size: (i32, i32)) {
        for (pts, uv, argb) in self.placed(partial, size) {
            c.quad(TEXTURE, pts, uv, [argb; 4]);
        }
    }

    /// The screen quads of the model, back to front: corners, texture coordinates, light.
    fn placed(&self, partial: f32, size: (i32, i32)) -> Vec<Placed> {
        let spread = self.spread_prev + (self.spread - self.spread_prev) * partial;
        let flip = self.page_flip_prev + (self.page_flip - self.page_flip_prev) * partial;
        let angle = |off: f32| {
            let f = flip + off;
            ((f - f.trunc()) * 1.6 - 0.3).clamp(0.0, 1.0)
        };
        let quads = render::book_quads(angle(0.25), angle(0.75), spread);
        let open = 1.0 - spread;
        let mut drawn: Vec<Drawn> = quads
            .iter()
            .filter_map(|(pts, uv)| {
                let p = pts.map(|q| eye_point(q, open));
                let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                // Culling is still on from the world pass: a face turned away is not drawn.
                if n[0] * p[0][0] + n[1] * p[0][1] + n[2] * p[0][2] >= 0.0 {
                    return None;
                }
                let depth = p.iter().map(|q| q[2]).sum::<f32>();
                Some(Drawn {
                    depth,
                    screen: p.map(|q| screen_point(q, size)),
                    uv: *uv,
                    camera: p,
                    color: shade(n),
                })
            })
            .collect();
        let shown = visible(
            &drawn
                .iter()
                .map(|d| (d.screen, d.camera.map(|q| -q[2])))
                .collect::<Vec<_>>(),
        );
        let mut shown = shown.into_iter();
        drawn.retain(|_| shown.next() == Some(true));
        // Canvas has no depth buffer: far quads first, equal depth keeps draw order (`GL_LEQUAL`).
        drawn.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        drawn
            .into_iter()
            .flat_map(|d| subdivide(d.camera, d.uv, size, d.color))
            .collect()
    }
}

struct Drawn {
    depth: f32,
    screen: [[f32; 2]; 4],
    uv: [[f32; 2]; 4],
    camera: [V3; 4],
    color: u32,
}

const SUBDIVISIONS: usize = 8;

fn eye_point(p: V3, open: f32) -> V3 {
    let p = rot_x(p, 180.0);
    let p = rot_y(p, -open * 90.0 - 90.0);
    let p = [p[0] + open * 0.2, p[1] + open * 0.1, p[2] + open * 0.25];
    let p = rot_z(rot_x(p, 20.0), 180.0);
    [p[0] * 5.0, p[1] * 5.0 + 3.3, p[2] * 5.0 - 16.0]
}

fn screen_point(p: V3, size: (i32, i32)) -> [f32; 2] {
    // `glViewport` counts from the bottom: the integer half goes below, the rest above.
    let (vx, vy) = (
        ((size.0 - 320) / 2) as f32,
        (size.1 - 240 - (size.1 - 240) / 2) as f32,
    );
    let w = -p[2];
    let (nx, ny) = (p[0] / 1.333_333_4 / w - 0.34, p[1] / w + 0.23);
    [vx + (nx + 1.0) * 160.0, vy + (1.0 - ny) * 120.0]
}

fn subdivide(camera: [V3; 4], uv: [[f32; 2]; 4], size: (i32, i32), color: u32) -> Vec<Placed> {
    let steps = SUBDIVISIONS;
    let bilerp = |c: [f32; 4], s: f32, t: f32| {
        let a = c[0] + (c[1] - c[0]) * s;
        let b = c[3] + (c[2] - c[3]) * s;
        a + (b - a) * t
    };
    let mut out = Vec::with_capacity(steps * steps);
    for j in 0..steps {
        let (t0, t1) = (j as f32 / steps as f32, (j + 1) as f32 / steps as f32);
        for i in 0..steps {
            let (s0, s1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
            let at = |s: f32, t: f32| {
                let p = std::array::from_fn(|k| {
                    bilerp(
                        [camera[0][k], camera[1][k], camera[2][k], camera[3][k]],
                        s,
                        t,
                    )
                });
                let uv =
                    std::array::from_fn(|k| bilerp([uv[0][k], uv[1][k], uv[2][k], uv[3][k]], s, t));
                (p, uv)
            };
            let corners = [at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)];
            out.push((
                corners.map(|(p, _)| screen_point(p, size)),
                corners.map(|(_, uv)| uv),
                color,
            ));
        }
    }
    out
}

/// Samples per GUI unit of the visibility buffer.
const SAMPLES: f32 = 4.0;

/// Sorting by centre depth cannot order the faces inside the closed book. Vanilla's depth test
/// hides a face that is behind another one at every pixel, so this finds the quads (screen corners
/// and eye depth `w` of each corner) that win a sample of a depth buffer and keeps only those.
fn visible(quads: &[([[f32; 2]; 4], [f32; 4])]) -> Vec<bool> {
    let all = || quads.iter().flat_map(|q| q.0);
    let lo = |k: usize| all().map(|p| p[k]).fold(f32::MAX, f32::min).floor();
    let hi = |k: usize| all().map(|p| p[k]).fold(f32::MIN, f32::max).ceil();
    let origin = [lo(0), lo(1)];
    let width = ((hi(0) - origin[0]) * SAMPLES) as usize + 1;
    let height = ((hi(1) - origin[1]) * SAMPLES) as usize + 1;
    let mut nearest = vec![f32::MAX; width * height];
    // Every sample of a quad: its buffer index and eye depth.
    let samples = |(pts, w): &([[f32; 2]; 4], [f32; 4])| {
        let to_buffer = |i: usize| {
            [
                (pts[i][0] - origin[0]) * SAMPLES,
                (pts[i][1] - origin[1]) * SAMPLES,
            ]
        };
        let mut out = Vec::new();
        for t in [[0, 1, 2], [0, 2, 3]] {
            let [a, b, c] = t.map(to_buffer);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            if area.abs() < 1e-6 {
                continue;
            }
            let span = |k: usize| {
                let (l, h) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
                ((l - 0.5).ceil() as usize)..=((h - 0.5).floor() as usize)
            };
            for y in span(1) {
                for x in span(0).filter(|&x| x < width && y < height) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let l1 = ((px - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (py - a[1])) / area;
                    let l2 = ((b[0] - a[0]) * (py - a[1]) - (px - a[0]) * (b[1] - a[1])) / area;
                    let l0 = 1.0 - l1 - l2;
                    if l0 >= 0.0 && l1 >= 0.0 && l2 >= 0.0 {
                        // Perspective: 1/w is linear on the screen.
                        let inv = l0 / w[t[0]] + l1 / w[t[1]] + l2 / w[t[2]];
                        out.push((y * width + x, 1.0 / inv));
                    }
                }
            }
        }
        out
    };
    for (i, w) in quads.iter().flat_map(samples) {
        nearest[i] = nearest[i].min(w);
    }
    quads
        .iter()
        .map(|q| samples(q).iter().any(|&(i, w)| w <= nearest[i] + 1e-3))
        .collect()
}

/// `enableStandardItemLighting` under an identity modelview: 0.4 ambient and two 0.6 lights.
fn shade(n: V3) -> u32 {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len == 0.0 {
        return 0xFF00_0000;
    }
    let lit: f32 = [[0.2, 1.0, -0.7], [-0.2, 1.0, 0.7]]
        .iter()
        .map(|l: &V3| {
            let ll = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            ((n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / (len * ll)).max(0.0)
        })
        .sum();
    let g = ((0.4 + 0.6 * lit).min(1.0) * 255.0 + 0.5) as u32;
    0xFF00_0000 | g << 16 | g << 8 | g
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `glRotatef(deg, 1, 0, 0)` on a point.
fn rot_x(p: V3, deg: f32) -> V3 {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c]
}

/// `glRotatef(deg, 0, 1, 0)` on a point.
fn rot_y(p: V3, deg: f32) -> V3 {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c]
}

/// `glRotatef(deg, 0, 0, 1)` on a point.
fn rot_z(p: V3, deg: f32) -> V3 {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The book of an open table lands in the left panel of the 176x166 window.
    #[test]
    fn open_book_sits_in_the_left_panel() {
        let mut book = Book::new();
        for _ in 0..10 {
            book.tick(&None, true);
        }
        let quads = book.placed(0.0, (427, 240));
        let (l, t) = ((427 - 176) / 2, (240 - 166) / 2);
        let pts: Vec<[f32; 2]> = quads.iter().flat_map(|q| q.0).collect();
        assert!(!pts.is_empty());
        let n = pts.len() as f32;
        let (cx, cy) = (
            pts.iter().map(|p| p[0]).sum::<f32>() / n,
            pts.iter().map(|p| p[1]).sum::<f32>() / n,
        );
        assert!((l as f32 + 15.0..l as f32 + 55.0).contains(&cx), "x {cx}");
        assert!((t as f32 + 10.0..t as f32 + 55.0).contains(&cy), "y {cy}");
    }

    #[test]
    fn book_uvs_follow_perspective_projection() {
        let mut book = Book::new();
        for _ in 0..10 {
            book.tick(&None, true);
        }
        let size = (640, 360);
        let quads = book.placed(1.0, size);
        let spread = book.spread;
        let flip = book.page_flip;
        let angle = |off: f32| {
            let f = flip + off;
            ((f - f.trunc()) * 1.6 - 0.3).clamp(0.0, 1.0)
        };
        let open = 1.0 - spread;
        let faces: Vec<_> = render::book_quads(angle(0.25), angle(0.75), spread)
            .into_iter()
            .map(|(pts, uv)| {
                let camera = pts.map(|p| eye_point(p, open));
                (camera.map(|p| screen_point(p, size)), uv, camera)
            })
            .collect();
        let bbox = |uv: &[[f32; 2]; 4]| {
            let u0 = uv.iter().map(|q| q[0]).fold(f32::MAX, f32::min);
            let u1 = uv.iter().map(|q| q[0]).fold(f32::MIN, f32::max);
            let v0 = uv.iter().map(|q| q[1]).fold(f32::MAX, f32::min);
            let v1 = uv.iter().map(|q| q[1]).fold(f32::MIN, f32::max);
            [u0, u1, v0, v1]
        };
        let bilerp = |q: &[[f32; 2]; 4], s: f32, t: f32| {
            let mix = |k: usize| {
                let a = q[0][k] + (q[1][k] - q[0][k]) * s;
                let b = q[3][k] + (q[2][k] - q[3][k]) * s;
                a + (b - a) * t
            };
            [mix(0), mix(1)]
        };
        let bary = |tri: [[f32; 2]; 3], p: [f32; 2]| -> Option<[f32; 3]> {
            let area = (tri[1][0] - tri[0][0]) * (tri[2][1] - tri[0][1])
                - (tri[2][0] - tri[0][0]) * (tri[1][1] - tri[0][1]);
            if area.abs() < 1e-6 {
                return None;
            }
            let l1 = ((p[0] - tri[0][0]) * (tri[2][1] - tri[0][1])
                - (tri[2][0] - tri[0][0]) * (p[1] - tri[0][1]))
                / area;
            let l2 = ((tri[1][0] - tri[0][0]) * (p[1] - tri[0][1])
                - (p[0] - tri[0][0]) * (tri[1][1] - tri[0][1]))
                / area;
            let l0 = 1.0 - l1 - l2;
            (l0 >= -1e-4 && l1 >= -1e-4 && l2 >= -1e-4).then_some([l0, l1, l2])
        };
        let mut checked = 0;
        let mut worst_error = 0.0f32;
        for sample in [0.2f32, 0.5, 0.8] {
            for (pts, uv, _) in &quads {
                let p = bilerp(pts, sample, sample);
                let sampled = bilerp(uv, sample, sample);
                let [u0, u1, v0, v1] = bbox(uv);
                for (face_screen, face_uv, face_camera) in &faces {
                    let [fu0, fu1, fv0, fv1] = bbox(face_uv);
                    if fu0 - 1e-4 > u0 || u1 > fu1 + 1e-4 || fv0 - 1e-4 > v0 || v1 > fv1 + 1e-4 {
                        continue;
                    }
                    for tri in [[0, 1, 2], [0, 2, 3]] {
                        let Some(w) = bary(
                            [
                                face_screen[tri[0]],
                                face_screen[tri[1]],
                                face_screen[tri[2]],
                            ],
                            p,
                        ) else {
                            continue;
                        };
                        let affine: [f32; 2] = std::array::from_fn(|k| {
                            w[0] * face_uv[tri[0]][k]
                                + w[1] * face_uv[tri[1]][k]
                                + w[2] * face_uv[tri[2]][k]
                        });
                        let depth = |i: usize| -face_camera[tri[i]][2];
                        let inv: f32 = w[0] / depth(0) + w[1] / depth(1) + w[2] / depth(2);
                        let perspective: [f32; 2] = std::array::from_fn(|k| {
                            (w[0] * face_uv[tri[0]][k] / depth(0)
                                + w[1] * face_uv[tri[1]][k] / depth(1)
                                + w[2] * face_uv[tri[2]][k] / depth(2))
                                / inv
                        });
                        let gap = affine
                            .iter()
                            .zip(perspective)
                            .map(|(a, b)| (a - b).abs())
                            .fold(0.0, f32::max);
                        if gap > 0.002 {
                            checked += 1;
                            worst_error = worst_error.max(
                                sampled
                                    .iter()
                                    .zip(perspective)
                                    .map(|(a, b)| (a - b).abs())
                                    .fold(0.0, f32::max),
                            );
                            break;
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "no sample saw the perspective gap");
        assert!(
            worst_error < 0.002,
            "sampled UV differs from perspective projection by {worst_error}"
        );
    }
}

#[cfg(test)]
mod hidden_faces {
    use super::*;

    /// Closed book at page flip 0: the dark edge of the page stack lies behind the cover.
    #[test]
    fn closed_book_hides_the_faces_inside() {
        let quads = Book::new().placed(0.0, (427, 241));
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|q| q.2 != 0xFF66_6666), "dark edge shows");
    }
}
