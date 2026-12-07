//! First-person hand and held item, ported from vanilla 1.8.9 `ItemRenderer.renderItemInFirstPerson`
//! (`transformFirstPersonItem`, the empty-hand arm of `RenderPlayer.renderRightArm`, and
//! `ItemModelGenerator` for the extruded sprite of flat items).

use crate::assets::{Atlas, Image};
use crate::mesh::{mesh_chunk, mesh_chunk_flat, MeshData, Neighborhood, Vertex, HEIGHT};
use serde_json::Value;
use std::f32::consts::PI;

mod map;
pub use map::{parts as map_parts, MapIcon, MapTex, BACKGROUND_TEXTURE, ICONS_TEXTURE};

pub type Mat = [[f32; 4]; 4];

/// What the hand holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldKind {
    /// Block state id (`id << 4 | meta`) drawn as a cube.
    Block(u16),
    /// An item stack: `builtin/generated` models (tools, food, torches, saplings...) draw as the
    /// extruded sprite, other ids below 256 as the block `id << 4 | damage & 15`. `dye` is the
    /// `display.color` of leather armor.
    Item {
        id: i16,
        damage: i16,
        dye: Option<i32>,
    },
}

/// What the engine tells the renderer about the player's hand for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    /// `None` draws the bare arm.
    pub held: Option<HeldKind>,
    /// `getSwingProgress(partial)`, `0..1`.
    pub swing: f32,
    /// `1 - equippedProgress`: 0 with the item fully raised, 1 fully lowered.
    pub lowered: f32,
    /// A timed use in progress (`getItemUseTimer() > 0`).
    pub using: Option<Using>,
    /// `ItemStack.hasEffect` of the held item: draws the enchantment glint over it.
    pub glint: bool,
    /// The local skin's arm model and sleeve parts.
    pub arm: ArmSkin,
    /// The view and the eased arm look, for the sway and the item lights.
    pub look: HandLook,
}

/// `EntityPlayerSP` rotation and `renderArmPitch`/`renderArmYaw`, in degrees. The arm angles
/// follow the look by half the gap each tick (`LocalClientPlayerEntity`), interpolated by the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandLook {
    pub pitch: f32,
    pub yaw: f32,
    pub arm_pitch: f32,
    pub arm_yaw: f32,
}

impl HandLook {
    /// `ItemInHandRenderer.applyHandSway`: rotate by a tenth of the gap between look and eased look.
    pub(crate) fn sway(&self) -> Mat {
        chain(&[
            rotate((self.pitch - self.arm_pitch) * 0.1, 0),
            rotate((self.yaw - self.arm_yaw) * 0.1, 1),
        ])
    }

    /// `ItemInHandRenderer.rotate`: the item lights are set under `rotate(pitch, x)`, `rotate(yaw, y)`.
    fn light_view(&self) -> Mat {
        chain(&[rotate(self.pitch, 0), rotate(self.yaw, 1)])
    }
}

/// `EnumAction` of the item being used, as far as the first-person pose differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseAction {
    /// `EAT` and `DRINK`.
    Consume,
    /// `BLOCK`: swords.
    Block,
    Bow,
}

impl UseAction {
    /// `Item.getMaxItemUseDuration`.
    fn duration(self) -> f32 {
        match self {
            UseAction::Consume => 32.0,
            UseAction::Block | UseAction::Bow => 72_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Using {
    pub action: UseAction,
    /// `getItemUseTimer() - partialTicks + 1`.
    pub timer: f32,
}

/// One frame of hand geometry: vertices in model space and the matrix that places them in eye space.
pub struct Draw {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub model: Mat,
}

pub(crate) fn ident() -> Mat {
    let mut m = [[0.0; 4]; 4];
    for (i, c) in m.iter_mut().enumerate() {
        c[i] = 1.0;
    }
    m
}

pub(crate) fn mul(a: Mat, b: Mat) -> Mat {
    let mut o = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            o[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    o
}

pub(crate) fn translate(x: f32, y: f32, z: f32) -> Mat {
    let mut m = ident();
    m[3] = [x, y, z, 1.0];
    m
}

pub(crate) fn scale(s: f32) -> Mat {
    scale3([s; 3])
}

pub(crate) fn scale3(s: [f32; 3]) -> Mat {
    let mut m = ident();
    for (i, c) in m.iter_mut().enumerate().take(3) {
        c[i] = s[i];
    }
    m
}

/// `glRotatef(deg, axis)` for `axis` 0, 1 or 2.
pub(crate) fn rotate(deg: f32, axis: usize) -> Mat {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = ident();
    let (a, b) = [(1, 2), (2, 0), (0, 1)][axis];
    m[a][a] = c;
    m[b][b] = c;
    m[a][b] = s;
    m[b][a] = -s;
    m
}

/// `p` through `m`, a column-major affine matrix.
pub(crate) fn point(m: &Mat, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}

pub(crate) fn chain(ms: &[Mat]) -> Mat {
    ms.iter().fold(ident(), |acc, m| mul(acc, *m))
}

/// `ItemRenderer.transformFirstPersonItem`, after `applyHandSway`.
fn item_transform(swing: f32, lowered: f32) -> Mat {
    let root = swing.sqrt();
    chain(&[
        translate(
            -0.4 * (root * PI).sin(),
            0.2 * (root * 2.0 * PI).sin(),
            -0.2 * (swing * PI).sin(),
        ),
        translate(0.56, -0.52, -0.72),
        translate(0.0, lowered * -0.6, 0.0),
        rotate(45.0, 1),
        rotate((swing * swing * PI).sin() * -20.0, 1),
        rotate((root * PI).sin() * -20.0, 2),
        rotate((root * PI).sin() * -80.0, 0),
        scale(0.4),
    ])
}

/// `ItemRenderer.renderItemInFirstPerson`: the pose of the held item. The hand sway comes first
/// (`rotateWithPlayerRotations`), the action's transform next. While the item is in use the swing
/// is skipped.
fn held_transform(hand: &Hand) -> Mat {
    let sway = hand.look.sway();
    let Some(Using { action, timer }) = hand.using else {
        return mul(sway, item_transform(hand.swing, hand.lowered));
    };
    let base = item_transform(0.0, hand.lowered);
    let pose = match action {
        UseAction::Consume => {
            let progress = timer / action.duration();
            let bob = if progress >= 0.8 {
                0.0
            } else {
                (timer / 4.0 * PI).cos().abs() * 0.1
            };
            let c = 1.0 - progress.powi(27);
            chain(&[
                translate(0.0, bob, 0.0),
                translate(c * 0.6, c * -0.5, 0.0),
                rotate(c * 90.0, 1),
                rotate(c * 10.0, 0),
                rotate(c * 30.0, 2),
                base,
            ])
        }
        UseAction::Block => chain(&[
            base,
            translate(-0.5, 0.2, 0.0),
            rotate(30.0, 1),
            rotate(-80.0, 0),
            rotate(60.0, 1),
        ]),
        UseAction::Bow => {
            let ticks = action.duration() - timer;
            let t = ticks / 20.0;
            let draw = ((t * t + t * 2.0) / 3.0).min(1.0);
            let lift = if draw > 0.1 {
                ((ticks - 0.1) * 1.3).sin() * (draw - 0.1) * 0.01
            } else {
                0.0
            };
            chain(&[
                base,
                rotate(-18.0, 2),
                rotate(-12.0, 1),
                rotate(-8.0, 0),
                translate(-0.9, 0.2, 0.0),
                translate(0.0, lift, 0.0),
                translate(0.0, 0.0, draw * 0.1),
                scale3([1.0, 1.0, 1.0 + draw * 0.2]),
            ])
        }
    };
    mul(sway, pose)
}

/// A single block centred on the origin, as `RenderItem.renderItem` draws it (`scale(0.5)` follows in the model matrix).
pub fn held_mesh(state: u16, atlas: &Atlas, flat: bool) -> MeshData {
    let mut blocks = vec![0u16; 16 * HEIGHT * 16];
    blocks[crate::mesh::index(8, 128, 8)] = state;
    let hood = Neighborhood {
        origin: (0, 0),
        center: &blocks,
        neighbors: [None; 8],
        biomes: [None; 9],
        lights: [None; 9],
    };
    let m = if flat {
        mesh_chunk_flat(&hood, atlas, true, true)
    } else {
        mesh_chunk(&hood, atlas, true, true)
    };
    let mut out = m.opaque;
    let base = out.vertices.len() as u32;
    out.vertices.extend(m.water.vertices);
    out.indices.extend(m.water.indices.iter().map(|i| i + base));
    for v in &mut out.vertices {
        v.pos = [v.pos[0] - 8.5, v.pos[1] - 128.5, v.pos[2] - 8.5];
    }
    out
}

/// `ItemRenderer.renderItem` (bfn 26-35) scales a 3D model by 2, then `applyTransform(FIRST_PERSON)`
/// with the model's `firstperson` display `display`, then `RenderItem.renderItem` scales by 0.5.
pub fn block(hand: &Hand, mesh: &MeshData, display: Mat) -> Draw {
    Draw {
        vertices: mesh.vertices.clone(),
        indices: mesh.indices.clone(),
        model: chain(&[held_transform(hand), scale(2.0), display, scale(0.5)]),
    }
}

/// [`block`] for a `builtin/entity` model (chest, skull, banner): `TileEntityItemStackRenderer`
/// draws it under `enableStandardItemLighting`, so each quad takes the item light of its face.
pub fn built_in(hand: &Hand, mesh: &MeshData, display: Mat) -> Draw {
    let mut draw = block(hand, mesh, display);
    for quad in draw.vertices.chunks_mut(4) {
        let [a, b, c] = [0, 1, 2].map(|i| quad.get(i).map_or([0.0; 3], |v| v.pos));
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let shade = item_light(&draw.model, n, &hand.look);
        for v in quad {
            v.color = [shade, shade, shade, 1.0];
        }
    }
    draw
}

/// `TextureCompass` and `TextureClock` turn the needle once per client tick; the frame of the
/// vertical sprite strip is `(int)((turns + 1.0) * frames) % frames`.
pub fn dial_frame(turns: f64, frames: usize) -> usize {
    let n = frames as i64;
    ((((turns + 1.0) * frames as f64) as i64 % n + n) % n) as usize
}

/// The needle positions of the compass and the clock, in turns (see `gui::inventory::dials::Dials`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DialTurns {
    pub compass: f64,
    pub clock: f64,
    /// `World.getSpawnPoint`, x and z.
    pub spawn: [i32; 2],
}

/// `TextureCompass.updateCompass`: the needle target in radians of a viewer at `pos` looking
/// along `yaw`.
pub fn compass_target(spawn: [i32; 2], pos: [f64; 2], yaw: f64) -> f64 {
    let dx = f64::from(spawn[0]) - pos[0];
    let dz = f64::from(spawn[1]) - pos[1];
    -((yaw % 360.0 - 90.0) * std::f64::consts::PI / 180.0 - dz.atan2(dx))
}

impl DialTurns {
    pub(crate) const COMPASS: i16 = 345;
    const CLOCK: i16 = 347;

    pub fn is_dial(id: i16) -> bool {
        matches!(id, Self::COMPASS | Self::CLOCK)
    }

    /// `RenderItemFrame.renderDisplayItem`: the compass of a frame at `pos` looks along
    /// `180 + facing * 90` instead of along the player's yaw; the clock is the player's.
    pub fn framed(&self, pos: [f64; 2], facing: u8) -> DialTurns {
        let yaw = 180.0 + f64::from(facing) * 90.0;
        DialTurns {
            compass: compass_target(self.spawn, pos, yaw) / (2.0 * std::f64::consts::PI),
            ..*self
        }
    }

    /// The frame item `id` shows in a strip of `frames` sprites; 0 for items that are no dial.
    pub fn frame(&self, id: i16, frames: usize) -> usize {
        match id {
            Self::COMPASS => dial_frame(self.compass, frames),
            Self::CLOCK => dial_frame(self.clock, frames),
            _ => 0,
        }
    }
}

/// The number of square sprites stacked in `img`.
pub fn strip_frames(img: &Image) -> usize {
    (img.height / img.width.max(1)).max(1)
}

/// A flat item: the extruded sprite with one normal per quad, and its `firstperson` display transform.
pub struct Flat {
    /// The strip frame the mesh was built from.
    pub(crate) frame: usize,
    pub(crate) mesh: MeshData,
    pub(crate) normals: Vec<[f32; 3]>,
    display: Mat,
}

/// `ItemTransformVec3f.Deserializer` and `ItemCameraTransforms.applyTransform` of one display entry:
/// translation in 1/16 clamped to 1.5, scale clamped to 4, then translate, rotate y, x, z, scale.
/// Also returns the scale, which `RenderEntityItem` reads for the ground transform.
fn transform(d: &Value) -> (Mat, [f32; 3]) {
    let v3 = |key: &str, default: f32| -> [f32; 3] {
        let a = d.get(key).and_then(Value::as_array);
        [0, 1, 2].map(|i| {
            a.and_then(|a| a.get(i))
                .and_then(Value::as_f64)
                .map_or(default, |c| c as f32)
        })
    };
    let [t0, t1, t2] = v3("translation", 0.0).map(|c| (c / 16.0).clamp(-1.5, 1.5));
    let r = v3("rotation", 0.0);
    let s = v3("scale", 1.0).map(|c| c.clamp(-4.0, 4.0));
    let mat = chain(&[
        translate(t0, t1, t2),
        rotate(r[1], 1),
        rotate(r[0], 0),
        rotate(r[2], 2),
        scale3(s),
    ]);
    (mat, s)
}

/// The `display` entry `key` (`thirdperson`, `ground`, `fixed`...) of `models/item/<name>.json` or
/// its nearest parent that has one; absent entries are `ItemTransformVec3f.DEFAULT` (identity).
pub(crate) fn display(
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    name: &str,
    key: &str,
) -> (Mat, [f32; 3]) {
    let mut next = format!("item/{name}");
    for _ in 0..16 {
        if next.starts_with("builtin/") {
            break;
        }
        let Some(v) = read(&format!("models/{next}.json"))
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            break;
        };
        if let Some(d) = v["display"].get(key) {
            return transform(d);
        }
        let Some(parent) = v["parent"].as_str() else {
            break;
        };
        next = parent.to_string();
    }
    (ident(), [1.0; 3])
}

/// Reads `models/item/<name>.json` and its parents through `read` (paths below `assets/minecraft/`).
/// Returns the `layer0`, `layer1`... texture paths (`ItemModelGenerator` takes at most five) and
/// the `firstperson` display transform when the chain ends in a `builtin/generated` (or
/// clock/compass) model; `None` for block and entity models.
pub fn flat_model(
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    name: &str,
) -> Option<(Vec<String>, Mat)> {
    let mut models = Vec::new();
    let mut next = format!("item/{name}");
    loop {
        if matches!(
            next.as_str(),
            "builtin/generated" | "builtin/compass" | "builtin/clock"
        ) {
            break;
        }
        if next.starts_with("builtin/") || models.len() > 16 {
            return None;
        }
        let v: Value = serde_json::from_slice(&read(&format!("models/{next}.json"))?).ok()?;
        next = v["parent"].as_str()?.to_string();
        models.push(v);
    }
    let layers: Vec<String> = (0..5)
        .map_while(|i| {
            let key = format!("layer{i}");
            models.iter().find_map(|v| v["textures"][&key].as_str())
        })
        .map(|layer| format!("textures/{layer}.png"))
        .collect();
    if layers.is_empty() {
        return None;
    }
    let display = models
        .iter()
        .find_map(|v| v["display"].get("firstperson"))
        .map_or(ident(), |d| transform(d).0);
    Some((layers, display))
}

/// The `firstperson` display transform of a block item: `models/item/<name>.json` and its parents
/// (`block/...`, ending in `block/block`); the identity when none sets one.
pub fn block_display(read: &mut dyn FnMut(&str) -> Option<Vec<u8>>, name: &str) -> Mat {
    let mut next = format!("item/{name}");
    for _ in 0..16 {
        if next.starts_with("builtin/") {
            break;
        }
        let Some(v) = read(&format!("models/{next}.json"))
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            break;
        };
        if let Some(d) = v["display"].get("firstperson") {
            return transform(d).0;
        }
        let Some(parent) = v["parent"].as_str() else {
            break;
        };
        next = parent.to_string();
    }
    ident()
}

/// The layers of a flat item drawn over each other, layer `i` multiplied by the `0xRRGGBB` color
/// `i`: what the sprite's front face shows when the layers' quads share one plane. Layers of
/// another size than the first are skipped.
pub fn composite(layers: &[(Image, u32)]) -> Option<Image> {
    let (first, _) = layers.first()?;
    let mut out = Image {
        width: first.width,
        height: first.height,
        rgba: vec![0; first.rgba.len()],
    };
    let len = first.rgba.len();
    for (img, color) in layers.iter().filter(|(i, _)| i.rgba.len() == len) {
        let tint = [16, 8, 0].map(|s| ((color >> s) & 0xFF) as f32 / 255.0);
        for (dst, src) in out.rgba.chunks_mut(4).zip(img.rgba.chunks(4)) {
            let (sa, da) = (f32::from(src[3]) / 255.0, f32::from(dst[3]) / 255.0);
            let a = sa + da * (1.0 - sa);
            if a > 0.0 {
                for c in 0..3 {
                    let s = f32::from(src[c]) * tint[c];
                    dst[c] = ((s * sa + f32::from(dst[c]) * da * (1.0 - sa)) / a).round() as u8;
                }
                dst[3] = (a * 255.0).round() as u8;
            }
        }
    }
    Some(out)
}

impl Flat {
    /// `ItemModelGenerator`: front and back faces 1/16 apart plus a side face on every opaque
    /// pixel edge that borders a transparent pixel, in `0..1` model units. Animated strips show `frame`.
    /// Every quad winds counter-clockwise seen from outside, as the culling entity pipeline needs.
    pub fn new(img: &Image, display: Mat, frame: usize) -> Flat {
        let (w, th) = (img.width, img.height);
        let h = w.min(th);
        let row0 = (frame % strip_frames(img)) * h;
        let opaque = |x: isize, y: isize| {
            (0..w as isize).contains(&x)
                && (0..h as isize).contains(&y)
                && img.rgba[((row0 as isize + y) as usize * w + x as usize) * 4 + 3] != 0
        };
        let (z0, z1) = (7.5 / 16.0, 8.5 / 16.0);
        let (vmin, vmax) = (row0 as f32 / th as f32, (row0 + h) as f32 / th as f32);
        let mut mesh = MeshData::default();
        let mut normals = Vec::new();
        let mut quad = |corners: [[f32; 3]; 4], uv: [[f32; 2]; 4], normal: [f32; 3]| {
            let base = mesh.vertices.len() as u32;
            for (pos, uv) in corners.into_iter().zip(uv) {
                mesh.vertices.push(Vertex {
                    pos,
                    uv,
                    color: [1.0; 4],
                    light: [1.0, 0.0],
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
            normals.push(normal);
        };
        let full = [[0.0, vmin], [1.0, vmin], [1.0, vmax], [0.0, vmax]];
        let front = [
            [0.0, 0.0, z1],
            [1.0, 0.0, z1],
            [1.0, 1.0, z1],
            [0.0, 1.0, z1],
        ];
        let back = [
            [0.0, 1.0, z0],
            [1.0, 1.0, z0],
            [1.0, 0.0, z0],
            [0.0, 0.0, z0],
        ];
        let front_uv = [[0.0, vmax], [1.0, vmax], [1.0, vmin], [0.0, vmin]];
        quad(front, front_uv, [0.0, 0.0, 1.0]);
        quad(back, full, [0.0, 0.0, -1.0]);
        let (fw, fh) = (w as f32, h as f32);
        for y in 0..h as isize {
            for x in 0..w as isize {
                if !opaque(x, y) {
                    continue;
                }
                let uv = [[
                    (x as f32 + 0.5) / fw,
                    (row0 as f32 + y as f32 + 0.5) / th as f32,
                ]; 4];
                let (x0, x1) = (x as f32 / fw, (x + 1) as f32 / fw);
                let (y1, y0) = (1.0 - y as f32 / fh, 1.0 - (y + 1) as f32 / fh);
                if !opaque(x - 1, y) {
                    let c = [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]];
                    quad(c, uv, [-1.0, 0.0, 0.0]);
                }
                if !opaque(x + 1, y) {
                    let c = [[x1, y1, z0], [x1, y1, z1], [x1, y0, z1], [x1, y0, z0]];
                    quad(c, uv, [1.0, 0.0, 0.0]);
                }
                if !opaque(x, y - 1) {
                    let c = [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]];
                    quad(c, uv, [0.0, 1.0, 0.0]);
                }
                if !opaque(x, y + 1) {
                    let c = [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]];
                    quad(c, uv, [0.0, -1.0, 0.0]);
                }
            }
        }
        Flat {
            frame,
            mesh,
            normals,
            display,
        }
    }
}

/// `transformFirstPersonItem`, `RenderItem.preTransform` (`scale(2)` for a flat model, bjh 409-416),
/// the model's `firstperson` transform, then `RenderItem.renderItem` (`scale(0.5)`, `translate(-0.5)`),
/// lit per face like the arm.
pub fn flat(hand: &Hand, f: &Flat) -> Draw {
    let model = chain(&[
        held_transform(hand),
        scale(2.0),
        f.display,
        scale(0.5),
        translate(-0.5, -0.5, -0.5),
    ]);
    let mut vertices = f.mesh.vertices.clone();
    for (quad, n) in vertices.chunks_mut(4).zip(&f.normals) {
        let shade = item_light(&model, *n, &hand.look);
        for v in quad {
            v.color = [shade, shade, shade, 1.0];
        }
    }
    Draw {
        vertices,
        indices: f.mesh.indices.clone(),
        model,
    }
}

/// What `ModelPlayer` of the local player shows on the arms: `smallArms` (Alex) and the skin
/// part byte of `EnumPlayerModelParts` (left sleeve 4, right sleeve 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmSkin {
    pub slim: bool,
    pub parts: u8,
}

impl ArmSkin {
    /// The wide arm with every skin part on, as the default Steve.
    pub const STEVE: ArmSkin = ArmSkin {
        slim: false,
        parts: 0x7F,
    };

    /// `ModelPlayer` puts the arm pivot at y 2.5 for `smallArms` and 2 otherwise.
    pub(crate) fn pivot_y(self) -> f32 {
        if self.slim {
            2.5 / 16.0
        } else {
            2.0 / 16.0
        }
    }
}

impl Default for ArmSkin {
    fn default() -> Self {
        Self::STEVE
    }
}

/// `ModelBiped.setRotationAngles` rolls the arms about z by `cos(age * 0.09) * 0.05 + 0.05`;
/// `RenderPlayer.renderRightArm` passes age 0.
pub(crate) fn idle_arm_roll(age: f32) -> f32 {
    (age * 0.09).cos() * 0.05 + 0.05
}

/// Eye-space placement of the right arm: `ItemRenderer` swing, `ModelRenderer` rotation point and z rotation.
fn arm_model(hand: &Hand) -> Mat {
    let (swing, root) = (hand.swing, hand.swing.sqrt());
    let place = chain(&[
        hand.look.sway(),
        translate(
            -0.3 * (root * PI).sin(),
            0.4 * (root * 2.0 * PI).sin(),
            -0.4 * (swing * PI).sin(),
        ),
        translate(0.64, -0.6 + hand.lowered * -0.6, -0.72),
        rotate(45.0, 1),
        rotate((root * PI).sin() * 70.0, 1),
        rotate((swing * swing * PI).sin() * -20.0, 2),
        translate(-1.0, 3.6, 3.5),
        rotate(120.0, 2),
        rotate(200.0, 0),
        rotate(-135.0, 1),
        translate(5.6, 0.0, 0.0),
    ]);
    chain(&[
        place,
        translate(-5.0 / 16.0, hand.arm.pivot_y(), 0.0),
        rotate(idle_arm_roll(0.0).to_degrees(), 2),
    ])
}

/// `RenderPlayer.renderRightArm` seen through `ItemRenderer`: the arm and its sleeve of the local skin.
pub fn arm(hand: &Hand, skin_height: u32) -> Draw {
    arm_draw(
        arm_model(hand),
        &hand.look,
        skin_height,
        Side::Right,
        hand.arm,
    )
}

/// One arm of `ModelPlayer` (64x64 skin): which box and which skin pixel it unfolds from.
#[derive(Clone, Copy)]
pub(crate) enum Side {
    Right,
    Left,
}

impl Side {
    /// The box as `[[x0, x1], [y0, y1], [z0, z1]]` (model y points down), the skin pixel `(u, v)`
    /// of the arm and the one of its sleeve.
    fn arm_box(self, slim: bool) -> ([[f32; 2]; 3], [f32; 2], [f32; 2]) {
        let w = if slim { 3.0 } else { 4.0 };
        match self {
            Side::Right => (
                [[1.0 - w, 1.0], [-2.0, 10.0], [-2.0, 2.0]],
                [40.0, 16.0],
                [40.0, 32.0],
            ),
            Side::Left => (
                [[-1.0, w - 1.0], [-2.0, 10.0], [-2.0, 2.0]],
                [32.0, 48.0],
                [48.0, 48.0],
            ),
        }
    }

    /// The `EnumPlayerModelParts` bit of this arm's sleeve.
    fn sleeve_bit(self) -> u8 {
        match self {
            Side::Right => 8,
            Side::Left => 4,
        }
    }
}

/// The six faces of an arm box and, when the skin part is on and the skin has the second layer
/// (64x64), its sleeve box grown by 0.25 (`bipedRightArmwear`), placed by `model` and lit per face.
pub(crate) fn arm_draw(
    model: Mat,
    look: &HandLook,
    skin_height: u32,
    side: Side,
    arm: ArmSkin,
) -> Draw {
    let mut out = Draw {
        vertices: Vec::new(),
        indices: Vec::new(),
        model,
    };
    let (bounds, arm_uv, sleeve_uv) = side.arm_box(arm.slim);
    arm_box_faces(&mut out, bounds, arm_uv, 0.0, skin_height, look);
    if skin_height >= 64 && arm.parts & side.sleeve_bit() != 0 {
        arm_box_faces(&mut out, bounds, sleeve_uv, 0.25, skin_height, look);
    }
    out
}

/// The faces of `ModelBox` `bounds` with skin origin `uv`, vertices pushed out by `grow`; the
/// skin coordinates follow the box before growing.
fn arm_box_faces(
    out: &mut Draw,
    bounds: [[f32; 2]; 3],
    [tx, ty]: [f32; 2],
    grow: f32,
    skin_height: u32,
    look: &HandLook,
) {
    let [[x0, x1], [y0, y1], [z0, z1]] = bounds;
    let w = x1 - x0;
    let (tw, th) = (64.0, skin_height.max(32) as f32);
    // Each face: normal, then four corners as (position, u, v) in skin pixels.
    type Corner = ([f32; 3], f32, f32);
    let face = |normal: [f32; 3], axes: [[f32; 2]; 2], f: &dyn Fn(f32, f32) -> Corner| {
        let [[a0, a1], [b0, b1]] = axes;
        (
            normal,
            [(a0, b0), (a1, b0), (a1, b1), (a0, b1)].map(|(a, b)| f(a, b)),
        )
    };
    let faces = [
        // front (z min), back (z max)
        face([0.0, 0.0, -1.0], [[x0, x1], [y0, y1]], &|x, y| {
            ([x, y, z0], tx + 4.0 + (x - x0), ty + 4.0 + (y - y0))
        }),
        face([0.0, 0.0, 1.0], [[x0, x1], [y0, y1]], &|x, y| {
            (
                [x, y, z1],
                tx + 8.0 + 2.0 * w - (x - x0),
                ty + 4.0 + (y - y0),
            )
        }),
        // outer (x min), inner (x max)
        face([-1.0, 0.0, 0.0], [[z0, z1], [y0, y1]], &|z, y| {
            ([x0, y, z], tx + 4.0 - (z - z0), ty + 4.0 + (y - y0))
        }),
        face([1.0, 0.0, 0.0], [[z0, z1], [y0, y1]], &|z, y| {
            ([x1, y, z], tx + 4.0 + w + (z - z0), ty + 4.0 + (y - y0))
        }),
        // top (y min), bottom (y max)
        face([0.0, -1.0, 0.0], [[x0, x1], [z0, z1]], &|x, z| {
            ([x, y0, z], tx + 4.0 + (x - x0), ty + 4.0 - (z - z0))
        }),
        // `ModelBox` flips the bottom v: the front edge (z min) takes row v + d.
        face([0.0, 1.0, 0.0], [[x0, x1], [z0, z1]], &|x, z| {
            ([x, y1, z], tx + 4.0 + w + (x - x0), ty + 4.0 - (z - z0))
        }),
    ];
    // A grown box moves each corner away from the box centre.
    let outward = |c: f32, lo: f32, hi: f32| c + grow * (c - (lo + hi) / 2.0).signum();
    for (normal, corners) in faces {
        let shade = item_light(&out.model, normal, look);
        let base = out.vertices.len() as u32;
        for ([x, y, z], u, v) in corners {
            out.vertices.push(Vertex {
                pos: [
                    outward(x, x0, x1) / 16.0,
                    outward(y, y0, y1) / 16.0,
                    outward(z, z0, z1) / 16.0,
                ],
                uv: [u / tw, v / th],
                color: [shade, shade, shade, 1.0],
                light: [1.0, 0.0],
            });
        }
        out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }
}

/// `RenderHelper.enableStandardItemLighting`: two directional lights of 0.6 plus 0.4 ambient. The
/// lights are placed under the view rotation of `ItemInHandRenderer.rotate`, so they turn with the look.
fn item_light(model: &Mat, normal: [f32; 3], look: &HandLook) -> f32 {
    let n: [f32; 3] = std::array::from_fn(|r| (0..3).map(|c| model[c][r] * normal[c]).sum());
    let len = n.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    let view = look.light_view();
    let diffuse = |l: [f32; 3]| {
        let l = point(&view, l);
        let ll = l.iter().map(|v| v * v).sum::<f32>().sqrt();
        ((0..3).map(|i| n[i] * l[i]).sum::<f32>() / (len * ll)).max(0.0)
    };
    (0.4 + 0.6 * (diffuse([0.2, 1.0, -0.7]) + diffuse([-0.2, 1.0, 0.7]))).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no swing and the arm fully raised the hand sits at the lower right of the view, in front of the camera.
    #[test]
    fn resting_arm_is_lower_right_in_front_of_the_camera() {
        let d = arm(
            &Hand {
                held: None,
                swing: 0.0,
                lowered: 0.0,
                using: None,
                glint: false,
                arm: Default::default(),
                look: HandLook::default(),
            },
            64,
        );
        let eye: Vec<[f32; 3]> = d
            .vertices
            .iter()
            .map(|v| {
                std::array::from_fn(|r| {
                    (0..3).map(|c| d.model[c][r] * v.pos[c]).sum::<f32>() + d.model[3][r]
                })
            })
            .collect();
        let n = eye.len() as f32;
        let mean: [f32; 3] = std::array::from_fn(|i| eye.iter().map(|p| p[i]).sum::<f32>() / n);
        assert!(mean[0] > 0.2 && mean[1] < 0.0 && mean[2] < -0.2, "{mean:?}");
    }

    /// One opaque pixel in a 2x2 sprite: front, back and its four edges.
    #[test]
    fn flat_sprite_extrudes_opaque_pixel_edges() {
        let mut rgba = vec![0u8; 16];
        rgba[3] = 255;
        let f = Flat::new(
            &Image {
                width: 2,
                height: 2,
                rgba,
            },
            ident(),
            0,
        );
        assert_eq!(f.normals.len(), 6);
        assert_eq!(f.mesh.vertices.len(), 24);
        assert_eq!(f.mesh.indices.len(), 36);
    }

    /// A 1x2 strip: frame 0 is clear, frame 1 has one opaque pixel; the frame picks the pixels and the uv rows.
    #[test]
    fn flat_sprite_follows_the_strip_frame() {
        let img = Image {
            width: 1,
            height: 2,
            rgba: vec![0, 0, 0, 0, 1, 1, 1, 255],
        };
        assert_eq!(Flat::new(&img, ident(), 0).normals.len(), 2);
        let f = Flat::new(&img, ident(), 1);
        assert_eq!(f.normals.len(), 6);
        assert_eq!(f.mesh.vertices[3].uv[1], 0.5);
        assert_eq!(f.mesh.vertices[0].uv[1], 1.0);
    }

    /// Compass frames of 1.8.9: a needle at 0 turns shows frame 0, half a turn frame 16 of 32.
    #[test]
    fn dial_frame_wraps_like_the_texture_classes() {
        assert_eq!(dial_frame(0.0, 32), 0);
        assert_eq!(dial_frame(0.5, 32), 16);
        assert_eq!(dial_frame(-0.25, 32), 24);
        let t = DialTurns {
            compass: 0.5,
            clock: 0.25,
            spawn: [0, 0],
        };
        assert_eq!(
            (t.frame(345, 32), t.frame(347, 64), t.frame(1, 32)),
            (16, 16, 0)
        );
    }

    /// A tinted base layer under an opaque overlay pixel: the tint shows only where the overlay is clear.
    #[test]
    fn composite_tints_each_layer_and_stacks_them() {
        let image = |px: [[u8; 4]; 2]| Image {
            width: 2,
            height: 1,
            rgba: px.concat(),
        };
        let base = image([[200, 200, 200, 255], [200, 200, 200, 255]]);
        let overlay = image([[10, 20, 30, 255], [0, 0, 0, 0]]);
        let out = composite(&[(base, 0xFF_0000), (overlay, 0xFF_FFFF)]).unwrap();
        assert_eq!(out.rgba, [10, 20, 30, 255, 200, 0, 0, 255]);
    }

    /// A framed compass looks along the facing of its frame, not along the player. A frame standing
    /// on the spawn point with the player facing the same way gives `180 + facing * 90`: frame 0
    /// (yaw 180) puts the needle at 24 of 32, the opposite facing at 8, the two side facings at 16
    /// and 0. The player's own needle does not move it.
    #[test]
    fn framed_compass_follows_the_facing_not_the_player() {
        let turns = |compass: f64| DialTurns {
            compass,
            clock: 0.0,
            spawn: [0, 0],
        };
        let at = |t: DialTurns, facing: u8| dial_frame(t.framed([0.0, 0.0], facing).compass, 32);
        let t = turns(0.0);
        assert_eq!((at(t, 0), at(t, 1), at(t, 2), at(t, 3)), (24, 16, 8, 0));
        let t = turns(0.5);
        assert_eq!((at(t, 0), at(t, 1), at(t, 2), at(t, 3)), (24, 16, 8, 0));
    }

    /// Eating drives the item toward the mouth: at the start of a use it matches the plain pose,
    /// near its end the translation and rotation of `applyConsuming` are in full effect.
    #[test]
    fn consuming_pose_starts_at_rest_and_moves_the_item_toward_the_mouth() {
        let at = |timer| {
            held_transform(&Hand {
                held: None,
                swing: 0.0,
                lowered: 0.0,
                using: Some(Using {
                    action: UseAction::Consume,
                    timer,
                }),
                glint: false,
                arm: Default::default(),
                look: HandLook::default(),
            })
        };
        let rest = item_transform(0.0, 0.0);
        assert!((at(32.0)[3][1] - rest[3][1]).abs() < 0.1);
        assert!(at(8.0)[3][0] < rest[3][0] + 0.6 * 0.4 + 1e-3 && at(8.0)[3] != rest[3]);
    }

    /// `applyHandSway`: a pitch change of 20 degrees against the eased pitch turns the hand by
    /// 2 degrees about x and nothing about y.
    #[test]
    fn sway_turns_a_tenth_of_the_look_change() {
        let look = HandLook {
            pitch: 30.0,
            arm_pitch: 10.0,
            yaw: 5.0,
            arm_yaw: 5.0,
        };
        let want = rotate(2.0, 0);
        let got = look.sway();
        for c in 0..4 {
            for r in 0..4 {
                assert!((got[c][r] - want[c][r]).abs() < 1e-6, "{got:?}");
            }
        }
        assert_eq!(HandLook::default().sway(), ident());
    }

    /// The item lights turn with the view: the same arm shades differently looking up and straight ahead.
    #[test]
    fn item_light_follows_the_view() {
        let shades = |pitch| {
            let hand = Hand {
                held: None,
                swing: 0.0,
                lowered: 0.0,
                using: None,
                glint: false,
                arm: Default::default(),
                look: HandLook {
                    pitch,
                    arm_pitch: pitch,
                    ..HandLook::default()
                },
            };
            arm(&hand, 64)
                .vertices
                .iter()
                .map(|v| v.color[0])
                .collect::<Vec<_>>()
        };
        assert_ne!(shades(0.0), shades(-60.0));
    }
}
