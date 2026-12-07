//! `GuiInventory.drawEntityOnScreen`: one entity drawn into a GUI rectangle. The model is the world
//! mesh of [`entity::build`], projected on the CPU with the vanilla matrix
//! `translate(x, y, 50) scale(-s, s, s) rotateZ(180) rotateX(tilt)` and lit with the two lights of
//! `enableStandardItemLighting`, so it joins the overlay quad list in draw order.

use super::item::{brightness, dot};
use super::{build_items_unshaded, build_unshaded, item, EntityDraw, Skins};
use crate::entity;
use crate::mesh::MeshData;
use crate::{Blend, Quad};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Name under which the renderer registers the entity texture atlas as an overlay texture.
pub(crate) const ATLAS: &str = "<entity atlas>";
/// Name of the block atlas at level 0, which held blocks sample (`RenderItem` binds it unblurred).
pub(crate) const BLOCK_ATLAS: &str = "<block atlas>";

/// One `drawEntityOnScreen` call, in window pixels.
#[derive(Clone, Debug)]
pub(crate) struct GuiEntity {
    /// Feet position of the model (`posX`, `posY`).
    pub origin: [f32; 2],
    /// Pixels per block (`scale`, times the GUI scale factor).
    pub scale: f32,
    /// `mouseX` and `mouseY` of the call: the offset of the cursor from the model, in GUI units.
    pub mouse: [f32; 2],
    /// The entity; only its look (skin, armor, limbs, skin parts) is read, not its position or turn.
    pub draw: EntityDraw,
}

/// Turns of the model for a cursor offset, in degrees: body yaw, head yaw and pitch.
/// `drawEntityOnScreen` sets `renderYawOffset`, `rotationYaw` (and the head) and `rotationPitch`.
pub fn turns(mouse: [f32; 2]) -> (f32, f32, f32) {
    let yaw = (f64::from(mouse[0] / 40.0).atan() as f32) * 20.0;
    let pitch = -(f64::from(mouse[1] / 40.0).atan() as f32) * 20.0;
    (yaw, yaw * 2.0, pitch)
}

type V3 = [f32; 3];

/// One projected quad with its eye-space corners and unit normal toward the viewer, for [`paint_order`].
struct Face {
    depth: f32,
    p: [V3; 4],
    n: V3,
    quad: Quad,
}

fn argb(rgb: [f32; 3], light: f32) -> u32 {
    let ch = |v: f32| ((v * light).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    0xFF00_0000 | ch(rgb[0]) << 16 | ch(rgb[1]) << 8 | ch(rgb[2])
}

impl crate::Renderer {
    /// Overlay quads of one `drawEntityOnScreen` call, to splice into the quad list in draw order.
    /// Resolves the model of the held item first, so it takes the renderer mutably.
    pub fn gui_entity(
        &mut self,
        origin: [f32; 2],
        scale: f32,
        mouse: [f32; 2],
        draw: &EntityDraw,
    ) -> Vec<Quad> {
        let draw = draw.clone();
        let e = GuiEntity {
            origin,
            scale,
            mouse,
            draw,
        };
        let posed = posed(&e);
        self.resolve_items(std::slice::from_ref(&posed));
        quads(&e, &self.entity_skins, &self.item_models)
    }
}

/// The entity of `e` at the origin, turned by the cursor offset.
fn posed(e: &GuiEntity) -> EntityDraw {
    let (yaw, head_yaw, pitch) = turns(e.mouse);
    let mut draw = e.draw.clone();
    draw.pos = [0.0; 3];
    (draw.yaw, draw.head_yaw, draw.pitch) = (yaw, head_yaw, pitch);
    draw
}

/// How [`project`] draws one mesh.
struct Pass {
    tex: Cow<'static, str>,
    blend: Blend,
    /// Every quad faces the viewer: a sprite is a slab seen from either side.
    two_sided: bool,
    /// Takes the two lights of `enableStandardItemLighting`; glint and flash draw with lighting off.
    lit: bool,
}

/// The overlay quads of `e`, back to front: the body, then the held item (`LayerHeldItem`) in the
/// same transform and lighting, then the glint and flash over them. Quads that face away are culled.
pub(crate) fn quads(e: &GuiEntity, skins: &Skins, models: &item::Models) -> Vec<Quad> {
    let draw = posed(e);
    let body = build_unshaded(std::slice::from_ref(&draw), skins);
    let items = build_items_unshaded(&draw, models);
    // `rotate(-atan(mouseY / 40) * 20, 1, 0, 0)` is the pitch turn above.
    let (st, ct) = draw.pitch.to_radians().sin_cos();
    let tilt = |p: V3| [p[0], p[1] * ct - p[2] * st, p[1] * st + p[2] * ct];
    let mut out: Vec<Face> = Vec::new();
    let mut put = |mesh: &MeshData, tex: Cow<'static, str>, blend, two_sided, lit| {
        let pass = Pass {
            tex,
            blend,
            two_sided,
            lit,
        };
        project(&mut out, mesh, &pass, e, &tilt);
    };
    put(&body, Cow::Borrowed(ATLAS), Blend::Alpha, false, true);
    put(
        &items.atlas,
        Cow::Borrowed(BLOCK_ATLAS),
        Blend::Alpha,
        false,
        true,
    );
    for ((_, path), mesh) in &items.sprites {
        // `item::held` already lit the sprite with the normals vanilla gives it.
        put(mesh, Cow::Owned(path.clone()), Blend::Alpha, true, false);
    }
    // Vanilla draws the glint with an equal depth test: it shows on opaque texels only. The glint
    // meshes are cut to those texels, see `glint_mask`.
    let glint = Cow::Borrowed(entity::GLINT_TEXTURE);
    let armor = entity::build_glint(std::slice::from_ref(&draw), Some(skins));
    for mesh in [&armor, &items.glint, &items.glint_flat] {
        put(mesh, glint.clone(), Blend::Add, false, false);
    }
    put(&items.flash, Cow::Borrowed(""), Blend::Add, false, false);
    paint_order(out)
}

/// Back to front without a depth buffer. Where two faces overlap on screen, a face entirely behind
/// the plane of the other, or with the other entirely in front of its own plane, draws first
/// (Newell's tests): a summed depth alone lets the big top of the horse body hide the small saddle
/// seat on it. Faces that no test orders keep the summed-depth order; a cycle breaks at the farthest.
fn paint_order(mut faces: Vec<Face>) -> Vec<Quad> {
    faces.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let n = faces.len();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut need = vec![0_usize; n];
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&faces[i], &faces[j]);
            if !overlap(a, b) {
                continue;
            }
            let (first, then) = match (before(a, b), before(b, a)) {
                (true, false) => (i, j),
                (false, true) => (j, i),
                _ => continue,
            };
            next[first].push(then);
            need[then] += 1;
        }
    }
    let mut ready: BinaryHeap<Reverse<usize>> =
        (0..n).filter(|&i| need[i] == 0).map(Reverse).collect();
    let mut rank = vec![usize::MAX; n];
    let mut placed = 0;
    while placed < n {
        let Some(i) = ready
            .pop()
            .map(|r| r.0)
            .or_else(|| (0..n).find(|&i| rank[i] == usize::MAX))
        else {
            break;
        };
        if rank[i] != usize::MAX {
            continue;
        }
        rank[i] = placed;
        placed += 1;
        for &j in &next[i] {
            need[j] = need[j].saturating_sub(1);
            if need[j] == 0 && rank[j] == usize::MAX {
                ready.push(Reverse(j));
            }
        }
    }
    let mut ranked: Vec<(usize, Quad)> = rank
        .into_iter()
        .zip(faces)
        .map(|(r, f)| (r, f.quad))
        .collect();
    ranked.sort_unstable_by_key(|t| t.0);
    ranked.into_iter().map(|(_, q)| q).collect()
}

/// The screen shapes of `a` and `b` (convex quads) share more than an edge, and neither face is
/// seen edge-on. Box overlap alone links faces that never cover each other, and those false
/// links form cycles.
fn overlap(a: &Face, b: &Face) -> bool {
    let edge_on = |f: &Face| f.n[2].abs() < 1e-6;
    let span = |f: &Face, axis: [f32; 2]| {
        f.p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| {
            let s = q[0] * axis[0] + q[1] * axis[1];
            (lo.min(s), hi.max(s))
        })
    };
    let separated = |f: &Face| {
        (0..4).any(|i| {
            let (p, q) = (f.p[i], f.p[(i + 1) % 4]);
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let len = dx.hypot(dy);
            if len < 1e-6 {
                return false;
            }
            let axis = [-dy / len, dx / len];
            let ((alo, ahi), (blo, bhi)) = (span(a, axis), span(b, axis));
            ahi <= blo + EPS || bhi <= alo + EPS
        })
    };
    !edge_on(a) && !edge_on(b) && !separated(a) && !separated(b)
}

/// Plane slack, in blocks: well under a model pixel (1/16).
const EPS: f32 = 1e-4;

/// `a` must draw before `b`: `a` lies behind the plane of `b`, or `b` in front of the plane of `a`.
fn before(a: &Face, b: &Face) -> bool {
    let side = |f: &Face, q: V3| dot(f.n, sub(q, f.p[0]));
    a.p.iter().all(|&q| side(b, q) <= EPS) || b.p.iter().all(|&q| side(a, q) >= -EPS)
}

/// Projects every quad of `mesh` that faces the viewer (or, `two_sided`, every quad), with its depth.
fn project(
    out: &mut Vec<Face>,
    mesh: &MeshData,
    pass: &Pass,
    e: &GuiEntity,
    tilt: &dyn Fn(V3) -> V3,
) {
    for tri in mesh.indices.as_chunks::<6>().0 {
        let base = tri[0] as usize;
        let v = &mesh.vertices[base..base + 4];
        let p = [0, 1, 2, 3].map(|i| tilt(v[i].pos));
        let mut n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        // A sprite is a thin slab drawn as both faces and its edges; each takes the lit side toward the viewer.
        if pass.two_sided && n[2] < 0.0 {
            n = n.map(|c| -c);
        }
        let len = dot(n, n).sqrt();
        // Eye z is the tilted z; eye y is the tilted y turned upside down by `rotateZ(180)`.
        // `RendererLivingEntity` calls `disableCull`. A closed box hides its back faces, but a box
        // with no thickness (the horse reins) shows the texels of its back face through the front.
        if len == 0.0 || (n[2] <= 0.0 && !has_twin(mesh, base)) {
            continue;
        }
        let light = if pass.lit {
            brightness([n[0] / len, -n[1] / len, n[2] / len])
        } else {
            1.0
        };
        let depth = p.iter().map(|q| q[2]).sum::<f32>();
        let facing = if n[2] < 0.0 { -1.0 } else { 1.0 };
        let unit = n.map(|c| c * facing / len);
        // `SRC_ALPHA, ONE` of the flash is `SRC_COLOR, ONE` with the alpha folded into the color.
        let alpha = |i: usize| {
            if pass.blend == Blend::Add {
                v[i].color[3]
            } else {
                1.0
            }
        };
        out.push(Face {
            depth,
            p,
            n: unit,
            quad: Quad {
                tex: pass.tex.clone(),
                blend: pass.blend,
                pos: p.map(|q| [e.origin[0] + e.scale * q[0], e.origin[1] - e.scale * q[1]]),
                uv: [0, 1, 2, 3].map(|i| v[i].uv),
                color: [0, 1, 2, 3].map(|i| {
                    argb(
                        [v[i].color[0], v[i].color[1], v[i].color[2]].map(|c| c * alpha(i)),
                        light,
                    )
                }),
            },
        });
    }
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

/// Another quad of `mesh` has the same four corners: the two faces of a box with no thickness.
fn has_twin(mesh: &MeshData, base: usize) -> bool {
    let v = &mesh.vertices[base..base + 4];
    mesh.indices.as_chunks::<6>().0.iter().any(|t| {
        let o = t[0] as usize;
        o != base
            && mesh.vertices[o..o + 4]
                .iter()
                .all(|a| v.iter().any(|b| a.pos == b.pos))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_offset_turns_body_head_and_pitch() {
        // atan(1) = 45 degrees, times 20 for the body, 40 for the head.
        let (body, head, pitch) = turns([40.0, 40.0]);
        let quarter = std::f32::consts::FRAC_PI_4;
        assert!((body - quarter * 20.0).abs() < 1e-4);
        assert!((head - quarter * 40.0).abs() < 1e-4);
        assert!((pitch + quarter * 20.0).abs() < 1e-4);
        assert_eq!(turns([0.0, 0.0]), (0.0, 0.0, -0.0));
    }

    #[test]
    fn offsets_saturate_like_atan() {
        let (body, _, pitch) = turns([1.0e9, -1.0e9]);
        assert!((body - 90f32.to_radians() * 20.0).abs() < 1e-3);
        assert!((pitch - 90f32.to_radians() * 20.0).abs() < 1e-3);
    }

    fn face(name: &'static str, p: [V3; 4]) -> Face {
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let len = dot(n, n).sqrt();
        Face {
            depth: p.iter().map(|q| q[2]).sum(),
            p,
            n: n.map(|c| c / len),
            quad: Quad {
                tex: Cow::Borrowed(name),
                blend: Blend::Alpha,
                pos: [[0.0; 2]; 4],
                uv: [[0.0; 2]; 4],
                color: [0; 4],
            },
        }
    }

    #[test]
    fn small_face_on_a_large_face_draws_over_it() {
        // A large top tilted toward the viewer (plane z = y) and a small seat just in front of its far
        // end: the summed depth of the seat is farther, but it lies in front of the top's plane.
        let top = face(
            "top",
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        );
        let (y0, y1, dz) = (-0.9, -0.7, 0.1);
        let seat = face(
            "seat",
            [
                [-0.2, y0, y0 + dz],
                [0.2, y0, y0 + dz],
                [0.2, y1, y1 + dz],
                [-0.2, y1, y1 + dz],
            ],
        );
        assert!(
            seat.depth < top.depth,
            "the summed depth alone would hide the seat"
        );
        let order: Vec<_> = paint_order(vec![seat, top])
            .into_iter()
            .map(|q| q.tex)
            .collect();
        assert_eq!(order, ["top", "seat"]);
    }
}
