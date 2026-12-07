//! Shot and thrown objects: the arrow model, item sprites that face the camera, the fishing bobber
//! and its line. Object ids are the 1.8.9 spawn-object types.

use super::{skin::Skin, Class, EntityDraw, Skins, V3};
use crate::mesh::{MeshData, Vertex};
use std::f32::consts::PI;

pub const ARROW: i8 = 60;
pub const SNOWBALL: i8 = 61;
pub const EGG: i8 = 62;
pub const FIREBALL: i8 = 63;
pub const SMALL_FIREBALL: i8 = 64;
pub const ENDER_PEARL: i8 = 65;
pub const ENDER_EYE: i8 = 72;
pub const POTION: i8 = 73;
pub const XP_BOTTLE: i8 = 75;
pub const FIREWORK: i8 = 76;
pub const FISHING_BOBBER: i8 = 90;

/// Whether `build` draws this object type itself.
pub fn handles(id: i8) -> bool {
    matches!(
        id,
        ARROW
            | SNOWBALL
            | EGG
            | FIREBALL
            | SMALL_FIREBALL
            | ENDER_PEARL
            | ENDER_EYE
            | POTION
            | XP_BOTTLE
            | FIREWORK
            | FISHING_BOBBER
    )
}

/// Meshes of one projectile at its world position.
pub fn build(out: &mut MeshData, id: i8, d: &EntityDraw, skins: &Skins) {
    // (sprite, width in blocks, rise above the feet)
    let (skin, size, rise) = match id {
        ARROW => return arrow(out, d, skins),
        SNOWBALL => (Skin::Snowball, 0.5, 0.0),
        EGG => (Skin::Egg, 0.5, 0.0),
        ENDER_PEARL => (Skin::EnderPearl, 0.5, 0.0),
        ENDER_EYE => (Skin::EnderEye, 0.5, 0.0),
        POTION => (Skin::SplashPotion, 0.5, 0.0),
        XP_BOTTLE => (Skin::XpBottle, 0.5, 0.0),
        // `RenderSnowball` with `Items.fireworks`: scale 0.5 of a 1-block item sprite (the models set no ground transform).
        FIREWORK => (Skin::Firework, 0.5, 0.0),
        // `ProjectileRenderer`: a 1x1 sprite scaled by 2 (large) or 0.5 (small), raised a quarter.
        FIREBALL => (Skin::FireCharge, 2.0, 0.5),
        SMALL_FIREBALL => (Skin::FireCharge, 0.5, 0.125),
        // `FishingBobberRenderer`: scale 0.5 of a unit quad.
        _ => (Skin::Bobber, 0.5, 0.0),
    };
    billboard(out, d, skins, skin, size, rise);
}

/// One light-independent vertex; the caller sets the light afterwards.
fn vertex(pos: V3, uv: [f32; 2]) -> Vertex {
    Vertex {
        pos,
        uv,
        color: [1.0, 1.0, 1.0, 1.0],
        light: [1.0, 1.0],
    }
}

fn push_quad(out: &mut MeshData, quad: [Vertex; 4]) {
    let base = out.vertices.len() as u32;
    out.vertices.extend_from_slice(&quad);
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// A unit-square sprite (`size` blocks wide) centred `rise` above the feet, turned to the viewer as
/// `rotatef(180 - cameraYaw, y)` then `rotatef(-cameraPitch, x)` do.
fn billboard(out: &mut MeshData, d: &EntityDraw, skins: &Skins, skin: Skin, size: f32, rise: f32) {
    let at = Skins::uv_offset(skins.v_offset(skin));
    let texels = match skin {
        Skin::Bobber => 8.0,
        _ => 16.0,
    };
    let (yaw, pitch): (f32, f32) = (d.view[0], d.view[1]);
    let tex = [Skins::width() as f32, Skins::height() as f32];
    let corner = |x: f32, y: f32, u: f32, v: f32| {
        let p = rot_y(
            rot_x([x * size, y * size + rise, 0.0], (-pitch).to_radians()),
            (180.0 - yaw).to_radians(),
        );
        vertex(
            [
                (d.pos[0] + f64::from(p[0])) as f32,
                (d.pos[1] + f64::from(p[1])) as f32,
                (d.pos[2] + f64::from(p[2])) as f32,
            ],
            [u * texels / tex[0] + at[0], v * texels / tex[1] + at[1]],
        )
    };
    push_quad(
        out,
        [
            corner(-0.5, -0.5, 0.0, 1.0),
            corner(0.5, -0.5, 1.0, 1.0),
            corner(0.5, 0.5, 1.0, 0.0),
            corner(-0.5, 0.5, 0.0, 0.0),
        ],
    );
}

/// `RenderXPOrb.doRender`: the icon cell of `EntityXPOrb.getTextureByXP` in the 64x64 texture, as a
/// 0.3-scaled quad from y -0.25 to 0.75 that faces the viewer, tinted by the pulse of `xpColor`.
pub(super) fn orb(out: &mut MeshData, d: &EntityDraw, skins: &Skins) {
    let icon = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3, 0]
        .iter()
        .position(|&t| i32::from(d.look.xp) >= t)
        .map_or(0, |i| 10 - i);
    let (cell_u, cell_v) = ((icon % 4 * 16) as f32, (icon / 4 * 16) as f32);
    let at = Skins::uv_offset(skins.v_offset(Skin::XpOrb));
    let tex = [Skins::width() as f32, Skins::height() as f32];
    let pulse = d.age / 2.0;
    let red = (((pulse.sin() + 1.0) * 0.5 * 255.0) as i32) as f32 / 255.0;
    let blue = (((pulse + 4.188_790_3).sin() + 1.0) * 0.1 * 255.0) as i32 as f32 / 255.0;
    let (yaw, pitch): (f32, f32) = (d.view[0], d.view[1]);
    let corner = |x: f32, y: f32, u: f32, v: f32| {
        let p = rot_y(
            rot_x([x * 0.3, y * 0.3, 0.0], (-pitch).to_radians()),
            (180.0 - yaw).to_radians(),
        );
        let mut vx = vertex(
            [
                (d.pos[0] + f64::from(p[0])) as f32,
                (d.pos[1] + f64::from(p[1])) as f32,
                (d.pos[2] + f64::from(p[2])) as f32,
            ],
            [
                (cell_u + u * 16.0) / tex[0] + at[0],
                (cell_v + v * 16.0) / tex[1] + at[1],
            ],
        );
        vx.color = [red, 1.0, blue, 1.0];
        vx
    };
    push_quad(
        out,
        [
            corner(-0.5, -0.25, 0.0, 1.0),
            corner(0.5, -0.25, 1.0, 1.0),
            corner(0.5, 0.75, 1.0, 0.0),
            corner(-0.5, 0.75, 0.0, 0.0),
        ],
    );
}

fn rot_x(p: V3, a: f32) -> V3 {
    let (s, c) = a.sin_cos();
    [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c]
}

fn rot_y(p: V3, a: f32) -> V3 {
    let (s, c) = a.sin_cos();
    [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c]
}

fn rot_z(p: V3, a: f32) -> V3 {
    let (s, c) = a.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

/// `ArrowRenderer`: two end caps and four 16x4 long faces of the 32x32 texture, in 1/16 blocks.
fn arrow(out: &mut MeshData, d: &EntityDraw, skins: &Skins) {
    arrow_model(out, skins, d.yaw, d.pitch, |p| {
        [
            (d.pos[0] + f64::from(p[0])) as f32,
            (d.pos[1] + f64::from(p[1])) as f32,
            (d.pos[2] + f64::from(p[2])) as f32,
        ]
    });
}

/// The arrow model turned by `yaw` and `pitch`; `at` maps a block offset from the arrow origin to
/// world space.
pub(super) fn arrow_model(
    out: &mut MeshData,
    skins: &Skins,
    yaw: f32,
    pitch: f32,
    at: impl Fn(V3) -> V3,
) {
    let base = Skins::uv_offset(skins.v_offset(Skin::Arrow));
    let tex = [Skins::width() as f32, Skins::height() as f32];
    let uv = |u: f32, v: f32| [u * 32.0 / tex[0] + base[0], v * 32.0 / tex[1] + base[1]];
    let place = |p: V3, spin: f32| -> V3 {
        let s = 0.056_25;
        let p = [(p[0] - 4.0) * s, p[1] * s, p[2] * s];
        let p = rot_x(p, spin);
        let p = rot_z(p, pitch.to_radians());
        at(rot_y(p, (yaw - 90.0).to_radians()))
    };
    // `RenderArrow` calls `glNormal3f` with length 0.05625 after its `scale(0.05625)` under `GL_RESCALE_NORMAL`:
    // the normal keeps that length, so the two diffuse lights add almost nothing to the ambient 0.4.
    let lit = |mut quad: [Vertex; 4], n: V3, spin: f32| {
        if !super::UNSHADED.get() {
            let (a, b) = (place([0.0; 3], spin), place(n, spin));
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let g = 0.4 + (super::mooshroom::gl_light_raw(d) - 0.4) * 0.056_25;
            for v in &mut quad {
                v.color = [g, g, g, 1.0];
            }
        }
        quad
    };
    let spin = 45.0_f32.to_radians();
    let (u0, u1, v0, v1) = (0.0, 0.156_25, 5.0 / 32.0, 10.0 / 32.0);
    push_quad(
        out,
        lit(
            [
                vertex(place([-7.0, -2.0, -2.0], spin), uv(u0, v0)),
                vertex(place([-7.0, -2.0, 2.0], spin), uv(u1, v0)),
                vertex(place([-7.0, 2.0, 2.0], spin), uv(u1, v1)),
                vertex(place([-7.0, 2.0, -2.0], spin), uv(u0, v1)),
            ],
            [1.0, 0.0, 0.0],
            spin,
        ),
    );
    push_quad(
        out,
        lit(
            [
                vertex(place([-7.0, 2.0, -2.0], spin), uv(u0, v0)),
                vertex(place([-7.0, 2.0, 2.0], spin), uv(u1, v0)),
                vertex(place([-7.0, -2.0, 2.0], spin), uv(u1, v1)),
                vertex(place([-7.0, -2.0, -2.0], spin), uv(u0, v1)),
            ],
            [-1.0, 0.0, 0.0],
            spin,
        ),
    );
    for i in 1..=4 {
        let spin = spin + i as f32 * PI / 2.0;
        push_quad(
            out,
            lit(
                [
                    vertex(place([-8.0, -2.0, 0.0], spin), uv(0.0, 0.0)),
                    vertex(place([8.0, -2.0, 0.0], spin), uv(0.5, 0.0)),
                    vertex(place([8.0, 2.0, 0.0], spin), uv(0.5, 5.0 / 32.0)),
                    vertex(place([-8.0, 2.0, 0.0], spin), uv(0.0, 5.0 / 32.0)),
                ],
                [0.0, 0.0, 1.0],
                spin,
            ),
        );
    }
}

/// `FishingBobberRenderer`: the 16 segments of the sagging line from the rod tip to the bobber, as
/// world-space `(from, to, argb)` for the 1 px `GL_LINE_STRIP` it draws in black. Empty for any
/// other entity.
pub fn bobber_line(d: &EntityDraw) -> Vec<([f64; 3], [f64; 3], u32)> {
    let (Class::Object(FISHING_BOBBER), Some((hand, eye))) = (d.class, d.line) else {
        return Vec::new();
    };
    let dx = (hand[0] - d.pos[0]) as f32;
    let dy = (hand[1] - d.pos[1]) as f32 - 0.25 + eye;
    let dz = (hand[2] - d.pos[2]) as f32;
    let at = |i: u32| -> [f64; 3] {
        let f = i as f32 / 16.0;
        [
            d.pos[0] + f64::from(dx * f),
            d.pos[1] + f64::from(dy * (f * f + f) * 0.5 + 0.25),
            d.pos[2] + f64::from(dz * f),
        ]
    };
    (0..16).map(|i| (at(i), at(i + 1), 0xFF00_0000)).collect()
}

/// `FishingBobberRenderer`: where the line leaves the rod, in world space. `first_person` is the
/// local player in the first-person view; every other thrower is drawn from the body instead.
pub struct Thrower {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub body_yaw: f32,
    pub eye_height: f32,
    pub sneaking: bool,
    /// Arm swing progress `0..1`.
    pub swing: f32,
    pub first_person: bool,
}

impl Thrower {
    /// The line start and the extra eye offset the vanilla code adds to the vertical delta.
    pub fn rod_tip(&self) -> ([f64; 3], f32) {
        if self.first_person {
            let s = (self.swing.sqrt() * PI).sin();
            // `Vec3d.rotateX` turns the other way round from `glRotatef`.
            let v = rot_x([-0.36, 0.03, 0.35], self.pitch.to_radians());
            let v = rot_y(v, -self.yaw.to_radians());
            let v = rot_y(v, s * 0.5);
            let v = rot_x(v, s * 0.7);
            (
                [
                    self.pos[0] + f64::from(v[0]),
                    self.pos[1] + f64::from(v[1]),
                    self.pos[2] + f64::from(v[2]),
                ],
                self.eye_height,
            )
        } else {
            let (sin, cos) = self.body_yaw.to_radians().sin_cos();
            (
                [
                    self.pos[0] - f64::from(cos * 0.35 + sin * 0.8),
                    self.pos[1] + f64::from(self.eye_height) - 0.45,
                    self.pos[2] - f64::from(sin * 0.35) + f64::from(cos * 0.8),
                ],
                if self.sneaking { -0.1875 } else { 0.0 },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{build as build_all, Class};

    fn draw(id: i8, line: Option<([f64; 3], f32)>) -> EntityDraw {
        let mut d = super::super::tests::steve();
        d.class = Class::Object(id);
        d.line = line;
        d
    }

    fn count(d: EntityDraw) -> usize {
        build_all(&[d], &Skins::flat(), |_| [1.0, 1.0])
            .vertices
            .len()
    }

    #[test]
    fn the_arrow_is_a_model() {
        assert!(count(draw(FISHING_BOBBER, None)) > 0);
        assert!(count(draw(ARROW, None)) > count(draw(SNOWBALL, None)));
    }

    /// 16 segments from the bobber to the rod tip; the line sags below the straight path by
    /// `(f * f + f) * 0.5` of the drop, so the middle sits lower than the chord.
    #[test]
    fn the_bobber_line_has_16_segments_ending_at_the_rod_tip() {
        assert!(bobber_line(&draw(ARROW, Some(([1.0, 2.0, 3.0], 0.0)))).is_empty());
        assert!(bobber_line(&draw(FISHING_BOBBER, None)).is_empty());
        let mut d = draw(FISHING_BOBBER, Some(([4.0, 70.0, 0.0], 0.0)));
        d.pos = [0.0, 64.0, 0.0];
        let line = bobber_line(&d);
        assert_eq!(line.len(), 16);
        assert_eq!(line[0].0, [0.0, 64.25, 0.0]);
        let end = line[15].1;
        assert!((end[0] - 4.0).abs() < 1e-5 && (end[1] - 70.0).abs() < 1e-5);
        let mid = line[7].1;
        assert!(mid[1] < 64.25 + (70.0 - 64.25) * 0.5, "{mid:?}");
    }

    #[test]
    fn eye_of_ender_and_xp_bottle_draw_the_snowball_sprite_quad() {
        let sprite = count(draw(SNOWBALL, None));
        assert!(sprite > 0);
        assert_eq!(count(draw(ENDER_EYE, None)), sprite);
        assert_eq!(count(draw(XP_BOTTLE, None)), sprite);
    }

    #[test]
    fn the_first_person_rod_tip_sits_to_the_right_of_the_eye() {
        let t = Thrower {
            pos: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            body_yaw: 0.0,
            eye_height: 1.62,
            sneaking: false,
            swing: 0.0,
            first_person: true,
        };
        let (tip, _) = t.rod_tip();
        assert!(
            (tip[0] + 0.36).abs() < 1e-6 && (tip[2] - 0.35).abs() < 1e-6,
            "{tip:?}"
        );
    }
}
