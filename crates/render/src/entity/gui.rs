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

/// One projected corner: eye-space position, window position, texture coordinate and ARGB tint as
/// floats, so [`split`] can cut a face between two corners.
#[derive(Clone, Copy)]
struct Vert {
    p: V3,
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

/// One convex face (a projected quad, or a piece of one) with its unit normal toward the viewer.
struct Face {
    n: V3,
    v: Vec<Vert>,
    tex: Cow<'static, str>,
    blend: Blend,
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

/// Back to front without a depth buffer, exact where boxes pass into each other (the neck, body and
/// legs of `ModelHorse`): a BSP tree cuts each face that crosses the plane of another, so no order
/// question is left. Faces on one plane keep their input order: the glint draws over its armor.
fn paint_order(faces: Vec<Face>) -> Vec<Quad> {
    let mut root = None;
    for f in faces {
        insert(&mut root, f);
    }
    let mut out = Vec::new();
    walk(root.as_deref(), &mut out);
    out
}

/// Plane slack, in blocks: well under a model pixel (1/16).
const EPS: f32 = 1e-4;

/// A plane (`n . p = d`) with the faces on it and the subtrees behind and in front of it.
struct Node {
    n: V3,
    d: f32,
    on: Vec<Face>,
    back: Option<Box<Node>>,
    front: Option<Box<Node>>,
}

fn insert(node: &mut Option<Box<Node>>, f: Face) {
    let Some(nd) = node else {
        *node = Some(Box::new(Node {
            n: f.n,
            d: dot(f.n, f.v[0].p),
            on: vec![f],
            back: None,
            front: None,
        }));
        return;
    };
    let s: Vec<f32> = f.v.iter().map(|v| dot(nd.n, v.p) - nd.d).collect();
    match (s.iter().any(|&x| x < -EPS), s.iter().any(|&x| x > EPS)) {
        (false, false) => nd.on.push(f),
        (true, false) => insert(&mut nd.back, f),
        (false, true) => insert(&mut nd.front, f),
        (true, true) => {
            let (back, front) = split(f, &s);
            insert(&mut nd.back, back);
            insert(&mut nd.front, front);
        }
    }
}

/// The pieces of `f` behind and in front of a plane, for the signed distances `s` of its corners.
fn split(f: Face, s: &[f32]) -> (Face, Face) {
    let (mut back, mut front) = (Vec::new(), Vec::new());
    for i in 0..f.v.len() {
        let j = (i + 1) % f.v.len();
        let (a, sa, sb) = (f.v[i], s[i], s[j]);
        if sa <= EPS {
            back.push(a);
        }
        if sa >= -EPS {
            front.push(a);
        }
        if (sa < -EPS && sb > EPS) || (sa > EPS && sb < -EPS) {
            let c = lerp(a, f.v[j], sa / (sa - sb));
            back.push(c);
            front.push(c);
        }
    }
    let piece = |v| Face {
        n: f.n,
        v,
        tex: f.tex.clone(),
        blend: f.blend,
    };
    (piece(back), piece(front))
}

fn lerp(a: Vert, b: Vert, t: f32) -> Vert {
    let mix = |x: f32, y: f32| x + (y - x) * t;
    Vert {
        p: [0, 1, 2].map(|i| mix(a.p[i], b.p[i])),
        pos: [0, 1].map(|i| mix(a.pos[i], b.pos[i])),
        uv: [0, 1].map(|i| mix(a.uv[i], b.uv[i])),
        color: [0, 1, 2, 3].map(|i| mix(a.color[i], b.color[i])),
    }
}

/// Every plane normal points to the viewer (+z), so the back subtree draws first.
fn walk(node: Option<&Node>, out: &mut Vec<Quad>) {
    let Some(nd) = node else { return };
    walk(nd.back.as_deref(), out);
    for f in &nd.on {
        // A fan of quads; an odd last piece is a triangle with its last corner twice.
        let k = f.v.len();
        let mut i = 1;
        while i + 1 < k {
            let c = (i + 2).min(k - 1);
            let v = [0, i, i + 1, c].map(|x| f.v[x]);
            out.push(Quad {
                tex: f.tex.clone(),
                blend: f.blend,
                pos: v.map(|x| x.pos),
                uv: v.map(|x| x.uv),
                color: v.map(|x| pack(x.color)),
            });
            i += 2;
        }
    }
    walk(nd.front.as_deref(), out);
}

fn unpack(c: u32) -> [f32; 4] {
    [24, 16, 8, 0].map(|s| ((c >> s) & 0xFF) as f32)
}

fn pack(c: [f32; 4]) -> u32 {
    c.iter()
        .fold(0, |acc, &x| acc << 8 | (x.round().clamp(0.0, 255.0) as u32))
}

/// Projects every quad of `mesh` that faces the viewer (or, `two_sided`, every quad).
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
        let pos = p.map(|q| [e.origin[0] + e.scale * q[0], e.origin[1] - e.scale * q[1]]);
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
            n: unit,
            v: (0..4)
                .map(|i| Vert {
                    p: p[i],
                    pos: pos[i],
                    uv: v[i].uv,
                    color: unpack(argb(
                        [v[i].color[0], v[i].color[1], v[i].color[2]].map(|c| c * alpha(i)),
                        light,
                    )),
                })
                .collect(),
            tex: pass.tex.clone(),
            blend: pass.blend,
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
            n: n.map(|c| c / len),
            v: p.iter()
                .map(|&p| Vert {
                    p,
                    pos: [p[0], p[1]],
                    uv: [0.0; 2],
                    color: [255.0; 4],
                })
                .collect(),
            tex: Cow::Borrowed(name),
            blend: Blend::Alpha,
        }
    }

    fn order(faces: Vec<Face>) -> Vec<Cow<'static, str>> {
        paint_order(faces).into_iter().map(|q| q.tex).collect()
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
        assert_eq!(order(vec![seat, top]), ["top", "seat"]);
    }

    #[test]
    fn crossing_faces_are_cut_at_the_crossing() {
        // `flat` lies in z = 0; `tilt` lies in z = x and passes through it at x = 0. No whole-face
        // order is correct: the half of `tilt` at x < 0 is behind `flat`, the half at x > 0 in front.
        let flat = face(
            "flat",
            [
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
        );
        let tilt = face(
            "tilt",
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        );
        let quads = paint_order(vec![flat, tilt]);
        let texes: Vec<_> = quads.iter().map(|q| q.tex.clone()).collect();
        assert_eq!(texes, ["tilt", "flat", "tilt"]);
        // The cut runs along x = 0, and the halves keep the corner tints.
        assert!(quads[0].pos.iter().all(|p| p[0] <= 0.0));
        assert!(quads[2].pos.iter().all(|p| p[0] >= 0.0));
        assert!(quads.iter().all(|q| q.color == [u32::MAX; 4]));
    }
}
