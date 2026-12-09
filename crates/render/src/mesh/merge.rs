//! Coplanar cube faces with one uniform colour and light merge into one larger quad per section, so the GPU shades
//! and sets up fewer vertices. A merged quad repeats its sprite once per block (`fs_world` decodes
//! [`crate::assets::tiled_uv`]), so it shows the same texels, colour and light as the faces it replaces.

use super::variants::Orient;
use super::{Mesher, Pass, Vertex, CORNERS};

pub(super) struct Face {
    f: usize,
    at: [i32; 3],
    orient: Orient,
    cell: u32,
    /// Sprite coordinates of the four corners: faces merge only when these match, so the sprite repeats unturned.
    local: [[f32; 2]; 4],
    verts: [Vertex; 4],
}

impl Face {
    fn same(&self, o: &Face) -> bool {
        self.cell == o.cell
            && self.local == o.local
            && self.verts[0].color == o.verts[0].color
            && self.verts[0].light == o.verts[0].light
    }
}

/// Normal axis, then the two in-plane axes (`a`, `b`) of each face direction.
const AXES: [[usize; 3]; 6] = [
    [1, 0, 2],
    [1, 0, 2],
    [2, 0, 1],
    [2, 0, 1],
    [0, 2, 1],
    [0, 2, 1],
];

impl Mesher<'_> {
    /// Keeps an opaque cube face for [`Self::flush_merge`] when its four corners share one colour and light (so a
    /// larger quad interpolates the same values everywhere); returns false when the face must be drawn as is.
    pub(super) fn defer_face(
        &mut self,
        f: usize,
        at: [i32; 3],
        orient: Orient,
        tex: &str,
        verts: [Vertex; 4],
    ) -> bool {
        let uniform = verts[1..]
            .iter()
            .all(|v| v.color == verts[0].color && v.light == verts[0].light);
        let cell = match self.atlas.cell(tex) {
            Some(cell) if uniform && !self.flat && !self.unmipped && verts[0].color[3] == 1.0 => {
                cell
            }
            _ => return false,
        };
        let local = CORNERS[f].map(|c| orient.uv(f, c));
        self.merge.push(Face {
            f,
            at,
            orient,
            cell,
            local,
            verts,
        });
        true
    }

    /// Merges the deferred faces of one section, one face direction and plane at a time.
    pub(super) fn flush_merge(&mut self) {
        // Deferred faces are never `CUTOUT`; the flag still holds the last block meshed.
        self.unmipped = false;
        let mut faces = std::mem::take(&mut self.merge);
        let plane = |x: &Face| (x.f, x.at[AXES[x.f][0]]);
        faces.sort_unstable_by_key(plane);
        for group in faces.chunk_by(|x, y| plane(x) == plane(y)) {
            self.merge_plane(group);
        }
        faces.clear();
        self.merge = faces;
    }

    /// Greedy merge of the faces of one plane: from each free face in row order, a run of equal faces grows along
    /// `a`, then along `b` while every face of the next row matches.
    fn merge_plane(&mut self, faces: &[Face]) {
        let [_, a, b] = AXES[faces[0].f];
        let mut grid = [usize::MAX; 256];
        for (i, x) in faces.iter().enumerate() {
            grid[(x.at[b].rem_euclid(16) * 16 + x.at[a].rem_euclid(16)) as usize] = i;
        }
        let mut used = vec![false; faces.len()];
        for cell in 0..256 {
            let i = grid[cell];
            if i == usize::MAX || used[i] {
                continue;
            }
            let (w, h) = grow(&grid, &used, faces, cell);
            let (ca, cb) = (cell % 16, cell / 16);
            for pb in cb..cb + h {
                for pa in ca..ca + w {
                    used[grid[pb * 16 + pa]] = true;
                }
            }
            let quad = self.merged(&faces[i], (a, w), (b, h));
            self.push_quad(Pass::Opaque, quad, false);
        }
    }

    /// The face `x` stretched over `w` blocks along axis `a` and `h` along `b`; one block keeps its own vertices.
    fn merged(&self, x: &Face, (a, w): (usize, usize), (b, h): (usize, usize)) -> [Vertex; 4] {
        if w == 1 && h == 1 {
            return x.verts;
        }
        std::array::from_fn(|k| {
            let mut c = CORNERS[x.f][k];
            c[a] *= w as f32;
            c[b] *= h as f32;
            Vertex {
                pos: std::array::from_fn(|i| x.at[i] as f32 + c[i]),
                uv: crate::assets::tiled_uv(x.cell, x.orient.uv(x.f, c)),
                ..x.verts[0]
            }
        })
    }
}

/// Width and height of the largest run of free faces equal to the one at `cell` that starts there.
fn grow(grid: &[usize; 256], used: &[bool], faces: &[Face], cell: usize) -> (usize, usize) {
    let (ca, cb) = (cell % 16, cell / 16);
    let first = &faces[grid[cell]];
    let fits = |pa: usize, pb: usize| {
        let j = grid[pb * 16 + pa];
        j != usize::MAX && !used[j] && faces[j].same(first)
    };
    let mut w = 1;
    while ca + w < 16 && fits(ca + w, cb) {
        w += 1;
    }
    let mut h = 1;
    while cb + h < 16 && (0..w).all(|k| fits(ca + k, cb + h)) {
        h += 1;
    }
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::super::{face_uv, mesh_chunk, Neighborhood, HEIGHT};
    use crate::assets::Atlas;
    use crate::blocks::UP;

    /// A layer of cobblestone at `y` 0, except dirt at `(5, 5)`.
    fn floor() -> Vec<u16> {
        let mut v = vec![0u16; 16 * 16 * HEIGHT];
        for (i, b) in v.iter_mut().take(256).enumerate() {
            *b = if i == 5 * 16 + 5 { 3 << 4 } else { 4 << 4 };
        }
        v
    }

    /// Sprite coordinates of the point `(x, z)` on a top quad: the decoded corner values, interpolated.
    fn local_at(quad: &[super::Vertex], x: f32, z: f32) -> [f32; 2] {
        let decode = |v: &super::Vertex| v.uv.map(|e| (e.fract()) * 33.0 - 16.0);
        let (x0, z0) = (quad[0].pos[0], quad[0].pos[2]);
        let along = |axis: usize| {
            let o = quad.iter().find(|v| {
                v.pos[axis] != quad[0].pos[axis] && v.pos[2 - axis] == quad[0].pos[2 - axis]
            });
            let o = o.expect("an edge along the axis");
            let (a, b) = (decode(&quad[0]), decode(o));
            [0, 1].map(|i| (b[i] - a[i]) / (o.pos[axis] - quad[0].pos[axis]))
        };
        let (base, dx, dz) = (decode(&quad[0]), along(0), along(2));
        [0, 1].map(|i| base[i] + dx[i] * (x - x0) + dz[i] * (z - z0))
    }

    #[test]
    fn equal_top_faces_merge_and_repeat_the_sprite_per_block() {
        let mut atlas = Atlas::flat();
        atlas.textured = true;
        atlas.cells = [("cobblestone".to_string(), 1), ("dirt".to_string(), 2)].into();
        let blocks = floor();
        let hood = Neighborhood {
            origin: (0, 0),
            center: &blocks,
            neighbors: [None; 8],
            biomes: [None; 9],
            lights: [None; 9],
        };
        let m = mesh_chunk(&hood, &atlas, true, true);
        let tops: Vec<_> = m
            .opaque
            .vertices
            .chunks(4)
            .filter(|q| q.iter().all(|v| v.pos[1] == 1.0))
            .collect();
        // The dirt splits the cobblestone into a few rectangles; it keeps its own face.
        assert!(tops.len() <= 5, "{} top quads", tops.len());
        let covered: f32 = tops
            .iter()
            .map(|q| (q[2].pos[0] - q[0].pos[0]).abs() * (q[2].pos[2] - q[0].pos[2]).abs())
            .sum();
        assert_eq!(covered, 256.0);
        for q in tops.iter().filter(|q| q[0].uv[0] >= 16.0) {
            let (lo, hi) = (
                q.iter()
                    .map(|v| v.pos)
                    .fold([f32::MAX; 3], |a, p| [0, 1, 2].map(|i| a[i].min(p[i]))),
                q.iter()
                    .map(|v| v.pos)
                    .fold([f32::MIN; 3], |a, p| [0, 1, 2].map(|i| a[i].max(p[i]))),
            );
            for bx in lo[0] as i32..hi[0] as i32 {
                for bz in lo[2] as i32..hi[2] as i32 {
                    let p = [0.25, 1.0, 0.625];
                    let got =
                        local_at(q, bx as f32 + p[0], bz as f32 + p[2]).map(|l| l.rem_euclid(1.0));
                    let want = face_uv(UP, p);
                    assert!(
                        (got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4,
                        "{got:?} {want:?} at {bx} {bz}"
                    );
                }
            }
        }
    }
}
