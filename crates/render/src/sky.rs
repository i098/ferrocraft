//! Day/night sky, fog, sun, moon, stars and clouds, ported from vanilla 1.8.9
//! (`World.getSkyColor`, `RenderGlobal.renderSky`, `RenderGlobal.renderClouds`).

pub(crate) mod fog_light;

use crate::assets::{decode_png, AssetSource, Image};
use crate::jrandom::JavaRandom;
use crate::mesh::Vertex;
use std::f32::consts::PI;

/// The liquid the camera is in (`Camera.getBlockInside` material).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fluid {
    Water,
    Lava,
}

/// The `Dimension` (`WorldProvider`) of the world, from the `dimension` of Join Game and Respawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dimension {
    /// `Dimension.fromId`; the server sends only -1, 0 and 1.
    pub fn from_id(id: i32) -> Dimension {
        match id {
            -1 => Dimension::Nether,
            1 => Dimension::End,
            _ => Dimension::Overworld,
        }
    }

    /// `Dimension.getTimeOfDay`: the Nether is always at 0.5 and the End at 0, whatever the world time.
    pub fn celestial_angle(self, time: i64, partial: f32) -> f32 {
        match self {
            Dimension::Overworld => celestial_angle(time, partial),
            Dimension::Nether => 0.5,
            Dimension::End => 0.0,
        }
    }

    /// `Dimension.isNatural`: only the overworld has a sky dome, a sun, a moon and clouds.
    pub fn is_natural(self) -> bool {
        self == Dimension::Overworld
    }

    pub(crate) fn has_skylight(self) -> bool {
        self == Dimension::Overworld
    }

    /// `Dimension.isFogThick`: true in the Nether and the End.
    pub fn is_fog_thick(self) -> bool {
        !self.is_natural()
    }

    /// `Dimension.initBrightnessTable`: the lowest value of the light table, 0.1 in the Nether.
    pub fn light_floor(self) -> f32 {
        if self == Dimension::Nether {
            0.1
        } else {
            0.0
        }
    }

    /// `Dimension.getBrightnessTable` at a light level `0..=15`.
    pub fn light_brightness(self, level: u8) -> f32 {
        let f1 = 1.0 - f32::from(level.min(15)) / 15.0;
        let floor = self.light_floor();
        (1.0 - f1) / (f1 * 3.0 + 1.0) * (1.0 - floor) + floor
    }

    /// `Dimension.getFogColor` before the render distance and weather terms; `day` is the overworld day factor.
    fn fog_color(self, day: f32) -> [f32; 3] {
        match self {
            Dimension::Overworld => [
                0.752_941_2 * (day * 0.94 + 0.06),
                0.847_058_83 * (day * 0.94 + 0.06),
                day * 0.91 + 0.09,
            ],
            Dimension::Nether => [0.2, 0.03, 0.03],
            // 10518688 = 0xA08CA0 scaled by `f * 0.0 + 0.15`.
            Dimension::End => [
                160.0 / 255.0 * 0.15,
                128.0 / 255.0 * 0.15,
                160.0 / 255.0 * 0.15,
            ],
        }
    }
}

/// What the world tells the renderer about time and weather.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    pub dimension: Dimension,
    /// Time of day in ticks (Time Update packet, `world_time % 24000` is used).
    pub world_time: i64,
    /// Ticks since the world loaded, for cloud drift.
    pub ticks: u64,
    /// Fraction of the current tick, `0..1`.
    pub partial: f32,
    pub rain: f32,
    pub thunder: f32,
    /// Lightning flash `0..=1` (`World.lightningCooldown - partialTick`, capped at 1).
    pub flash: f32,
    pub render_distance_chunks: u32,
    /// Brightness option `gameSettings.gammaSetting`, `0..1`.
    pub gamma: f32,
    /// The liquid around the camera: its own fog color and density.
    pub fluid: Option<Fluid>,
    /// `gameSettings.clouds`: 0 off, 1 fast, 2 fancy.
    pub clouds: u8,
    /// Remaining ticks of Blindness, `None` without the effect.
    pub blindness: Option<i32>,
    /// Night Vision light boost `getNightVisionBrightness`, 0 without the effect.
    pub night_vision: f32,
    /// Feet height of the viewer, for the void fog color.
    pub view_y: f32,
    /// Light at the viewer `0..=1`, smoothed over ticks (`fogColor2 + (fogColor1 - fogColor2) * partial`).
    pub fog_light: f32,
    /// Respiration level of the worn helmet.
    pub respiration: i32,
    /// Water Breathing is active.
    pub water_breathing: bool,
    /// Superflat level type: no void darkening above y 1.
    pub flat_world: bool,
    /// `GameRenderer.skyDarkness` at the partial tick: a Wither dims the lightmap and the fog.
    pub sky_darkness: f32,
}

impl Default for Environment {
    /// Noon, clear weather, 8 chunks.
    fn default() -> Self {
        Environment {
            dimension: Dimension::Overworld,
            world_time: 6000,
            ticks: 0,
            partial: 0.0,
            rain: 0.0,
            thunder: 0.0,
            flash: 0.0,
            render_distance_chunks: 8,
            gamma: 0.0,
            fluid: None,
            clouds: 2,
            blindness: None,
            night_vision: 0.0,
            view_y: 64.0,
            fog_light: 1.0,
            respiration: 0,
            water_breathing: false,
            flat_world: false,
            sky_darkness: 0.0,
        }
    }
}

/// Blindness: `setupFog` closes the fog to 5 blocks, opening over the last second.
/// Returns fog start and fog end.
fn blind_fog(far: f32, ticks: i32) -> (f32, f32) {
    let k = if ticks < 20 {
        1.0 - ticks as f32 / 20.0
    } else {
        0.0
    };
    let end = 5.0 + (far - 5.0) * k;
    (end * 0.25, end)
}

/// Everything derived from `Environment` for one frame.
#[derive(Clone, Copy, Debug)]
pub struct SkyState {
    pub angle: f32,
    pub sky: [f32; 3],
    pub fog: [f32; 3],
    pub cloud: [f32; 3],
    pub sun_brightness: f32,
    pub star_alpha: f32,
    pub fog_start: f32,
    pub fog_end: f32,
    /// `GL_EXP` density in a liquid; the linear `fog_start`..`fog_end` applies otherwise.
    pub fog_density: Option<f32>,
}

/// `WorldProvider.calculateCelestialAngle`: 0 at noon, 0.5 at midnight.
pub fn celestial_angle(time: i64, partial: f32) -> f32 {
    let t = time.rem_euclid(24000) as f32;
    let mut f = (t + partial) / 24000.0 - 0.25;
    if f < 0.0 {
        f += 1.0;
    }
    if f > 1.0 {
        f -= 1.0;
    }
    let f1 = f;
    let f = 1.0 - ((f * PI).cos() + 1.0) / 2.0;
    f1 + (f - f1) / 3.0
}

/// `java.awt.Color.HSBtoRGB` before the 0..255 rounding.
pub fn hsb_to_rgb(h: f32, s: f32, b: f32) -> [f32; 3] {
    let h6 = (h - h.floor()) * 6.0;
    let f = h6 - h6.floor();
    let (p, q, t) = (b * (1.0 - s), b * (1.0 - s * f), b * (1.0 - s * (1.0 - f)));
    match h6 as i32 {
        0 => [b, t, p],
        1 => [q, b, p],
        2 => [p, b, t],
        3 => [p, q, b],
        4 => [t, p, b],
        _ => [b, p, q],
    }
}

fn gray(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

/// Blend `c` toward its gray value by `1 - keep`, as the vanilla weather code does.
fn desaturate(c: [f32; 3], gray_scale: f32, keep: f32) -> [f32; 3] {
    let g = gray(c) * gray_scale;
    c.map(|v| v * keep + g * (1.0 - keep))
}

/// `WorldProvider.calcSunriseSunsetColors`: the glow RGBA, or `None` away from sunrise and sunset.
fn sunrise_glow(angle: f32) -> Option<[f32; 4]> {
    let c = (angle * PI * 2.0).cos();
    if !(-0.4..=0.4).contains(&c) {
        return None;
    }
    let f3 = c / 0.4 * 0.5 + 0.5;
    let mut a = 1.0 - (1.0 - (f3 * PI).sin()) * 0.99;
    a *= a;
    Some([f3 * 0.3 + 0.7, f3 * f3 * 0.7 + 0.2, 0.2, a])
}

/// `updateFogColor`: the sunrise glow tints the fog toward the sun, weighted by the look component.
fn glow_fog(fog: [f32; 3], angle: f32, look_x: f32) -> [f32; 3] {
    let toward_sun = if (angle * PI * 2.0).sin() > 0.0 {
        -1.0
    } else {
        1.0
    };
    let weight = (look_x * toward_sun).max(0.0);
    match sunrise_glow(angle) {
        Some(glow) if weight > 0.0 => {
            let w = weight * glow[3];
            [0, 1, 2].map(|i| fog[i] * (1.0 - w) + glow[i] * w)
        }
        _ => fog,
    }
}

impl Environment {
    /// Sky, fog and light for this frame; `temperature` is the biome temperature at the camera
    /// and `look` the camera look vector (`Entity.getLook`).
    pub fn sky_state(&self, temperature: f32, look: [f32; 3]) -> SkyState {
        let angle = self
            .dimension
            .celestial_angle(self.world_time, self.partial);
        let day = ((angle * PI * 2.0).cos() * 2.0 + 0.5).clamp(0.0, 1.0);

        // `BiomeGenBase.getSkyColorByTemp`.
        let t = (temperature / 3.0).clamp(-1.0, 1.0);
        let mut sky = hsb_to_rgb(0.622_222_24 - t * 0.05, 0.5 + t * 0.1, 1.0).map(|c| c * day);
        if self.dimension == Dimension::End {
            // Measured against vanilla 1.8.9: the End fog takes no blue from the day sky colour.
            sky = [0.0; 3];
        }
        if self.rain > 0.0 {
            sky = desaturate(sky, 0.6, 1.0 - self.rain * 0.75);
        }
        if self.thunder > 0.0 {
            sky = desaturate(sky, 0.2, 1.0 - self.thunder * 0.75);
        }
        if self.flash > 0.0 {
            let f = self.flash * 0.45;
            sky = [
                sky[0] * (1.0 - f) + 0.8 * f,
                sky[1] * (1.0 - f) + 0.8 * f,
                sky[2] * (1.0 - f) + f,
            ];
        }

        let mut fog = self.dimension.fog_color(day);
        if self.render_distance_chunks >= 4 {
            fog = glow_fog(fog, angle, look[0]);
        }
        let f = 1.0 - (0.25 + 0.75 * self.render_distance_chunks as f32 / 32.0).powf(0.25);
        fog = [0, 1, 2].map(|i| fog[i] + (sky[i] - fog[i]) * f);
        if self.rain > 0.0 {
            let (a, b) = (1.0 - self.rain * 0.5, 1.0 - self.rain * 0.4);
            fog = [fog[0] * a, fog[1] * a, fog[2] * b];
        }
        if self.thunder > 0.0 {
            fog = fog.map(|c| c * (1.0 - self.thunder * 0.5));
        }

        let (fog, fog_start, fog_end, fog_density) = self.final_fog(fog);
        // The sky dome sits in that fog.
        if fog_density.is_some() || self.blindness.is_some() {
            sky = fog;
        }

        // `World.getCloudColor`: rain grays the white `cloudColor` before the daylight scaling.
        let mut cloud = [1.0; 3];
        if self.rain > 0.0 {
            cloud = desaturate(cloud, 0.6, 1.0 - self.rain * 0.95);
        }
        cloud = [
            cloud[0] * (day * 0.9 + 0.1),
            cloud[1] * (day * 0.9 + 0.1),
            cloud[2] * (day * 0.85 + 0.15),
        ];
        if self.thunder > 0.0 {
            cloud = desaturate(cloud, 0.2, 1.0 - self.thunder * 0.95);
        }

        // `World.getSunBrightness`
        let mut sun = 1.0 - (1.0 - ((angle * PI * 2.0).cos() * 2.0 + 0.2)).clamp(0.0, 1.0);
        sun *= 1.0 - self.rain * 5.0 / 16.0;
        sun *= 1.0 - self.thunder * 5.0 / 16.0;
        if self.flash > 0.0 {
            // `updateLightmap`: the lightning flash skips the ambient scaling of sky light.
            sun = 1.0;
        }

        // `World.getStarBrightness`
        let s = (1.0 - ((angle * PI * 2.0).cos() * 2.0 + 0.25)).clamp(0.0, 1.0);
        let star_alpha = s * s * 0.5 * (1.0 - self.rain);

        SkyState {
            angle,
            sky,
            fog,
            cloud,
            sun_brightness: sun * 0.8 + 0.2,
            star_alpha,
            fog_start,
            fog_end,
            fog_density,
        }
    }

    /// `updateFogColor` and `setupFog`: the liquid replaces the fog color and uses exponential fog;
    /// then the camera light, the void and Night Vision scale the color. Blindness replaces the
    /// fog distances with a short linear fog. Returns color, start, end and density.
    fn final_fog(&self, fog: [f32; 3]) -> ([f32; 3], f32, f32, Option<f32>) {
        let (fog, density) =
            fog_light::fluid_fog(self.fluid, self.respiration, self.water_breathing, fog);
        let dark =
            self.fog_light * fog_light::void_darkness(self.view_y, self.blindness, self.flat_world);
        let fog = fog.map(|c| c * dark);
        let fog = fog_light::boss_fog(fog, self.sky_darkness);
        let fog = fog_light::night_vision_fog(fog, self.night_vision);
        let far = (self.render_distance_chunks * 16) as f32;
        match self.blindness {
            Some(ticks) => {
                let (start, end) = blind_fog(far, ticks);
                (fog, start, end, None)
            }
            // `setupFog`: a thick-fog dimension closes the fog in.
            None if self.dimension.is_fog_thick() => {
                (fog, far * 0.05, far.min(192.0) * 0.5, density)
            }
            None => (fog, far * 0.75, far, density),
        }
    }

    pub fn moon_phase(&self) -> u32 {
        (self.world_time.div_euclid(24000).rem_euclid(8)) as u32
    }
}

/// Environment texture: clouds on top, then sun, moon phases and one white tile.
pub const ENV_W: u32 = 256;
pub const ENV_H: u32 = 360;
const SUN_Y: f32 = 256.0;
const MOON_Y: f32 = 288.0;
const WHITE_Y: f32 = 352.0;

pub struct EnvTexture {
    pub rgba: Vec<u8>,
    /// Whether `clouds.png` was found (clouds are not drawn otherwise).
    pub has_clouds: bool,
    /// `true` where a cloud texel passes the default `alphaFunc(GREATER, 0.1)`, row-major 256x256.
    /// The empty texels of the vanilla `clouds.png` have alpha 1, not 0.
    pub clouds: Vec<bool>,
}

fn paste(dst: &mut [u8], x0: usize, y0: usize, img: &Image) {
    for y in 0..img.height.min(ENV_H as usize - y0) {
        for x in 0..img.width.min(ENV_W as usize - x0) {
            let s = (y * img.width + x) * 4;
            let d = ((y0 + y) * ENV_W as usize + x0 + x) * 4;
            dst[d..d + 4].copy_from_slice(&img.rgba[s..s + 4]);
        }
    }
}

impl EnvTexture {
    pub fn load(source: Option<&mut AssetSource>) -> EnvTexture {
        let mut rgba = vec![255u8; (ENV_W * ENV_H * 4) as usize];
        // Everything but the white tile starts transparent so missing textures draw nothing.
        for px in rgba[..(WHITE_Y as usize * ENV_W as usize * 4)]
            .as_chunks_mut::<4>()
            .0
        {
            px.copy_from_slice(&[255, 255, 255, 0]);
        }
        let mut clouds = vec![false; 256 * 256];
        let mut has_clouds = false;
        if let Some(src) = source {
            let mut load = |name: &str| {
                src.read(&format!("assets/minecraft/textures/environment/{name}.png"))
                    .and_then(|b| decode_png(&b))
            };
            if let Some(img) = load("clouds").filter(|i| i.width == 256 && i.height == 256) {
                for (c, px) in clouds.iter_mut().zip(img.rgba.as_chunks::<4>().0) {
                    *c = f32::from(px[3]) / 255.0 > 0.1;
                }
                has_clouds = true;
            }
            if let Some(img) = load("sun") {
                paste(&mut rgba, 0, SUN_Y as usize, &img);
            }
            if let Some(img) = load("moon_phases") {
                paste(&mut rgba, 0, MOON_Y as usize, &img);
            }
        }
        EnvTexture {
            rgba,
            has_clouds,
            clouds,
        }
    }
}

fn env_uv(x: f32, y: f32) -> [f32; 2] {
    [x / ENV_W as f32, y / ENV_H as f32]
}

pub(crate) fn white_uv() -> [f32; 2] {
    env_uv(4.0, WHITE_Y + 4.0)
}

#[derive(Default)]
pub struct SkyGeometry {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl SkyGeometry {
    pub(crate) fn quad(&mut self, v: [([f32; 3], [f32; 2], [f32; 4]); 4]) {
        let base = self.vertices.len() as u32;
        for (pos, uv, color) in v {
            self.vertices.push(Vertex {
                pos,
                uv,
                color,
                light: [1.0, 1.0],
            });
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    fn tri_fan(&mut self, center: ([f32; 3], [f32; 4]), rim: &[([f32; 3], [f32; 4])]) {
        let uv = white_uv();
        let base = self.vertices.len() as u32;
        let mk = |p: ([f32; 3], [f32; 4])| Vertex {
            pos: p.0,
            uv,
            color: p.1,
            light: [1.0, 1.0],
        };
        self.vertices.push(mk(center));
        self.vertices.extend(rim.iter().map(|p| mk(*p)));
        for i in 1..rim.len() as u32 {
            self.indices.extend([base, base + i, base + i + 1]);
        }
    }

    fn solid_quad(&mut self, corners: [[f32; 3]; 4], color: [f32; 4]) {
        let uv = white_uv();
        self.quad(corners.map(|p| (p, uv, color)));
    }
}

/// `glRotatef(deg, axis)` applied to a vertex; `axis` is 0 (x), 1 (y) or 2 (z).
fn rot(v: [f32; 3], deg: f32, axis: usize) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    }
}

fn add(a: [f32; 3], b: [f64; 3]) -> [f32; 3] {
    [a[0] + b[0] as f32, a[1] + b[1] as f32, a[2] + b[2] as f32]
}

/// `World.getHorizon`: 63 in a default world, 0 in a superflat one.
fn horizon(env: &Environment) -> f64 {
    if env.flat_world {
        0.0
    } else {
        63.0
    }
}

/// `EntityPlayer.getEyeHeight` standing: the height of the camera above the sky center.
const EYE_HEIGHT: f64 = 1.62;

/// Sky plane, sunrise glow, stars, sun, moon and the dark discs, with the camera at `eye`;
/// the sky is centered on the feet, one eye height below it.
/// `solid` (the sky plane) and `dark` are drawn in the world fog, `dark` last; `blend` is alpha
/// blended and `additive` adds, both unfogged.
#[derive(Default)]
pub struct SkyLayers {
    pub solid: SkyGeometry,
    pub blend: SkyGeometry,
    pub additive: SkyGeometry,
    pub dark: SkyGeometry,
}

/// `renderSkyHemisphere`: the 13x13 grid of 64-block tiles over -384..448 at height `y`.
/// GL fogs per vertex and interpolates, so the tiling shapes the fog (#844).
fn sky_plane(g: &mut SkyGeometry, y: f32, eye: [f64; 3], color: [f32; 4]) {
    for (i, j) in (-6..=6).flat_map(|i| (-6..=6).map(move |j| (i, j))) {
        let (a, b) = (i as f32 * 64.0, j as f32 * 64.0);
        let (a1, b1) = (a + 64.0, b + 64.0);
        g.solid_quad(
            [[a, y, b], [a, y, b1], [a1, y, b1], [a1, y, b]].map(|p| add(p, eye)),
            color,
        );
    }
}

pub fn build_sky(env: &Environment, s: &SkyState, eye: [f64; 3]) -> SkyLayers {
    // `renderSky`: the End has its own cube ([`build_end_sky`]) and the Nether has no sky.
    if !env.dimension.is_natural() {
        return SkyLayers::default();
    }
    // `orientCamera` ends with `translate(0, -eyeHeight, 0)` and `setupTerrain` places chunks
    // from the feet, so `renderSky` draws around the feet: the sky center sits one eye height
    // under the camera and the sun lands 1.62 / 100 rad below its eye-centered place.
    // shortcut: sneaking (1.54) and spectated entities keep 1.62, an error under 1 px;
    // upgrade by giving the camera its eye height.
    let d0 = eye[1] - horizon(env);
    let eye = [eye[0], eye[1] - EYE_HEIGHT, eye[2]];
    let mut solid = SkyGeometry::default();
    let mut blend = SkyGeometry::default();
    let mut additive = SkyGeometry::default();
    let mut dark = SkyGeometry::default();
    let sky = [s.sky[0], s.sky[1], s.sky[2], 1.0];
    sky_plane(&mut solid, 16.0, eye, sky);

    // `renderSky` after the stars: below the horizon a black plane 4 blocks under the sky center
    // and a black shaft around it, then always the lower disc `d0` under the center.
    if d0 < 0.0 {
        let black = [0.0, 0.0, 0.0, 1.0];
        sky_plane(&mut dark, -4.0, eye, black);
        let bottom = -(d0 + 65.0) as f32;
        let (x0, x1) = (-1.0, 1.0);
        for c in [x0, x1] {
            let walls = [
                [
                    [x0, bottom, c],
                    [x1, bottom, c],
                    [x1, -1.0, c],
                    [x0, -1.0, c],
                ],
                [
                    [c, bottom, x0],
                    [c, bottom, x1],
                    [c, -1.0, x1],
                    [c, -1.0, x0],
                ],
            ];
            for w in walls {
                dark.solid_quad(w.map(|p| add(p, eye)), black);
            }
        }
        for y in [-1.0, bottom] {
            dark.solid_quad(
                [[x0, y, x0], [x0, y, x1], [x1, y, x1], [x1, y, x0]].map(|p| add(p, eye)),
                black,
            );
        }
    }
    // The lower disc sits at the horizon height minus the eye height. Its winding faces down, so
    // back-face culling hides it from a camera under it (`renderSkyHemisphere(-16, true)`).
    let lower = [
        s.sky[0] * 0.2 + 0.04,
        s.sky[1] * 0.2 + 0.04,
        s.sky[2] * 0.6 + 0.1,
        1.0,
    ];
    if d0 > -EYE_HEIGHT {
        sky_plane(&mut dark, -d0 as f32, eye, lower);
    }

    // Sunrise and sunset glow (`WorldProvider.calcSunriseSunsetColors`).
    if let Some(col) = sunrise_glow(s.angle) {
        let a = col[3];
        let flip = (s.angle * PI * 2.0).sin() < 0.0;
        // GL post-multiplies, so the last `glRotatef` of `renderSky` (z 90) hits the vertex first.
        let place = |v: [f32; 3]| {
            let mut v = rot(v, 90.0, 2);
            if flip {
                v = rot(v, 180.0, 2);
            }
            add(rot(v, 90.0, 0), eye)
        };
        let rim: Vec<_> = (0..=16)
            .map(|l| {
                let f6 = l as f32 * PI * 2.0 / 16.0;
                let (f7, f8) = (f6.sin(), f6.cos());
                (
                    place([f7 * 120.0, f8 * 120.0, -f8 * 40.0 * a]),
                    [col[0], col[1], col[2], 0.0],
                )
            })
            .collect();
        blend.tri_fan((place([0.0, 100.0, 0.0]), col), &rim);
    }

    let sky_rot = |v: [f32; 3]| add(rot(rot(v, s.angle * 360.0, 0), -90.0, 1), eye);
    if s.star_alpha > 0.0 {
        stars(&mut additive, s.star_alpha, sky_rot);
    }

    // Sun and moon, additive like vanilla's `SRC_ALPHA, ONE`.
    let white = [1.0, 1.0, 1.0, 1.0 - env.rain];
    let sun = 30.0;
    additive.quad([
        (sky_rot([-sun, 100.0, -sun]), env_uv(0.0, SUN_Y), white),
        (sky_rot([sun, 100.0, -sun]), env_uv(32.0, SUN_Y), white),
        (
            sky_rot([sun, 100.0, sun]),
            env_uv(32.0, SUN_Y + 32.0),
            white,
        ),
        (
            sky_rot([-sun, 100.0, sun]),
            env_uv(0.0, SUN_Y + 32.0),
            white,
        ),
    ]);
    let k = env.moon_phase();
    let (col, row) = ((k % 4) as f32, (k / 4 % 2) as f32);
    let (u0, u1) = (col * 32.0, (col + 1.0) * 32.0);
    let (v0, v1) = (MOON_Y + row * 32.0, MOON_Y + (row + 1.0) * 32.0);
    let moon = 20.0;
    additive.quad([
        (sky_rot([-moon, -100.0, moon]), env_uv(u1, v1), white),
        (sky_rot([moon, -100.0, moon]), env_uv(u0, v1), white),
        (sky_rot([moon, -100.0, -moon]), env_uv(u0, v0), white),
        (sky_rot([-moon, -100.0, -moon]), env_uv(u1, v0), white),
    ]);
    SkyLayers {
        solid,
        blend,
        additive,
        dark,
    }
}

/// `RenderGlobal.renderEndSky`: six faces of a 100-block cube, the `end_sky` texture tiled 16 times on each, in
/// gray 40/255. Drawn alpha blended and unfogged around `eye`.
pub fn build_end_sky(eye: [f64; 3]) -> SkyGeometry {
    let mut g = SkyGeometry::default();
    let c = 40.0 / 255.0;
    let color = [c, c, c, 1.0];
    // (rotation in degrees, axis) of each face, as the `glRotatef` before it.
    let faces = [
        None,
        Some((90.0, 0)),
        Some((-90.0, 0)),
        Some((180.0, 0)),
        Some((90.0, 2)),
        Some((-90.0, 2)),
    ];
    for face in faces {
        let place = |v: [f32; 3]| add(face.map_or(v, |(deg, axis)| rot(v, deg, axis)), eye);
        g.quad([
            (place([-100.0, -100.0, -100.0]), [0.0, 0.0], color),
            (place([-100.0, -100.0, 100.0]), [0.0, 16.0], color),
            (place([100.0, -100.0, 100.0]), [16.0, 16.0], color),
            (place([100.0, -100.0, -100.0]), [16.0, 0.0], color),
        ]);
    }
    g
}

/// `RenderGlobal.renderStars`: 1500 quads on a sphere of radius 100, seeded 10842.
fn stars(g: &mut SkyGeometry, alpha: f32, place: impl Fn([f32; 3]) -> [f32; 3]) {
    let mut rng = JavaRandom::new(10842);
    let uv = white_uv();
    // `color(f, f, f, f)` under `blendFunc(SRC_ALPHA, ONE)`: the sun and moon's additive blend still applies.
    let color = [alpha; 4];
    for _ in 0..1500 {
        let mut d0 = (rng.next_float() * 2.0 - 1.0) as f64;
        let mut d1 = (rng.next_float() * 2.0 - 1.0) as f64;
        let mut d2 = (rng.next_float() * 2.0 - 1.0) as f64;
        let d3 = (0.15 + rng.next_float() * 0.1) as f64;
        let mut d4 = d0 * d0 + d1 * d1 + d2 * d2;
        if d4 >= 1.0 || d4 <= 0.01 {
            continue;
        }
        d4 = 1.0 / d4.sqrt();
        (d0, d1, d2) = (d0 * d4, d1 * d4, d2 * d4);
        let (d5, d6, d7) = (d0 * 100.0, d1 * 100.0, d2 * 100.0);
        let d8 = d0.atan2(d2);
        let (d9, d10) = (d8.sin(), d8.cos());
        let d11 = (d0 * d0 + d2 * d2).sqrt().atan2(d1);
        let (d12, d13) = (d11.sin(), d11.cos());
        let d14 = rng.next_double() * std::f64::consts::PI * 2.0;
        let (d15, d16) = (d14.sin(), d14.cos());
        let mut quad = [(([0.0; 3]), uv, color); 4];
        for (j, q) in quad.iter_mut().enumerate() {
            let d18 = (((j & 2) as f64) - 1.0) * d3;
            let d19 = ((((j + 1) & 2) as f64) - 1.0) * d3;
            let d20 = d18 * d16 - d19 * d15;
            let d21 = d19 * d16 + d18 * d15;
            let d22 = d20 * d12;
            let d23 = -d20 * d13;
            let d24 = d23 * d9 - d21 * d10;
            let d25 = d21 * d9 + d23 * d10;
            q.0 = place([(d5 + d24) as f32, (d6 + d22) as f32, (d7 + d25) as f32]);
        }
        g.quad(quad);
    }
}

/// Cloud texel `(tx, tz)` of the wrapping 256x256 `clouds.png`.
fn cloud_at(texels: &[bool], tx: i64, tz: i64) -> bool {
    texels[(tz.rem_euclid(256) * 256 + tx.rem_euclid(256)) as usize]
}

/// `RenderGlobal.renderClouds` (fast) and `renderCloudsFancy`, in world space around the camera at `eye`.
/// Only opaque texels make geometry, as the alpha test drops the rest.
/// Fancy clouds need a depth-only pass before the color pass, as vanilla draws them twice.
pub fn build_clouds(
    env: &Environment,
    s: &SkyState,
    eye: [f64; 3],
    texels: &[bool],
) -> SkyGeometry {
    // `GameSettings.shouldRenderClouds`: no clouds when off or below 4 chunks of render distance.
    if env.clouds == 0 || env.render_distance_chunks < 4 {
        return SkyGeometry::default();
    }
    // `(ticks + partialTicks) * 0.03F`: the clouds drift toward +x.
    let drift = (env.ticks as f64 + env.partial as f64) * f64::from(0.03f32);
    let cloud = |k: f32| [s.cloud[0] * k, s.cloud[1] * k, s.cloud[2] * k, 0.8];
    if env.clouds == 1 {
        fast_clouds(eye, drift, texels, cloud(1.0))
    } else {
        fancy_clouds(eye, drift, texels, cloud)
    }
}

const CLOUD_Y: f32 = 128.33;

/// Fast: one plane of 8-block texels over the 512x512 square around the camera.
fn fast_clouds(eye: [f64; 3], drift: f64, texels: &[bool], color: [f32; 4]) -> SkyGeometry {
    let mut g = SkyGeometry::default();
    let y0 = CLOUD_Y;
    let (x0, z0) = (eye[0] - 256.0, eye[2] - 256.0);
    let (bx, bz) = (
        ((x0 + drift) / 8.0).floor() as i64,
        (z0 / 8.0).floor() as i64,
    );
    for tz in bz..=bz + 64 {
        for tx in (bx..=bx + 64).filter(|&tx| cloud_at(texels, tx, tz)) {
            let (xa, xb) = ((tx * 8) as f64 - drift, (tx * 8 + 8) as f64 - drift);
            let (xa, xb) = (xa.max(x0) as f32, xb.min(x0 + 512.0) as f32);
            let (za, zb) = (
                ((tz * 8) as f64).max(z0) as f32,
                ((tz * 8 + 8) as f64).min(z0 + 512.0) as f32,
            );
            if xa < xb && za < zb {
                g.solid_quad(
                    [[xa, y0, zb], [xb, y0, zb], [xb, y0, za], [xa, y0, za]],
                    color,
                );
            }
        }
    }
    g
}

/// Fancy: 8x8 groups of 8x8 texels; a group shows only the side faces that can face the camera.
fn fancy_clouds(
    eye: [f64; 3],
    drift: f64,
    texels: &[bool],
    cloud: impl Fn(f32) -> [f32; 4],
) -> SkyGeometry {
    let mut g = SkyGeometry::default();
    let (bx, bz) = (
        ((eye[0] + drift) / 12.0).floor() as i64,
        (eye[2] / 12.0 + f64::from(0.33f32)).floor() as i64,
    );
    let rel = CLOUD_Y - eye[1] as f32;
    for (cx, cz) in (-3i64..=4).flat_map(|cz| (-3i64..=4).map(move |cx| (cx, cz))) {
        // Bottom, top, west, east, north, south.
        let show = [rel > -5.0, rel <= 5.0, cx > -1, cx <= 1, cz > -1, cz <= 1];
        for (i, j) in (0..8).flat_map(|j| (0..8).map(move |i| (i, j))) {
            let (tx, tz) = (bx + cx * 8 + i, bz + cz * 8 + j);
            if cloud_at(texels, tx, tz) {
                let x0 = (tx as f64 * 12.0 - drift) as f32;
                let z0 = ((tz as f64 - f64::from(0.33f32)) * 12.0) as f32;
                cloud_box(&mut g, x0, z0, show, &cloud);
            }
        }
    }
    g
}

/// One 12x4x12 cloud texel box with the faces in `show`, shaded like `renderCloudsFancy`.
fn cloud_box(
    g: &mut SkyGeometry,
    x0: f32,
    z0: f32,
    show: [bool; 6],
    cloud: impl Fn(f32) -> [f32; 4],
) {
    let y0 = CLOUD_Y;
    // Top face 4 - 1/1024 up; the far side faces sit 1/1024 of a texel inside.
    let (y1, y4, inset) = (y0 + 4.0 - 1.0 / 1024.0, y0 + 4.0, 12.0 / 1024.0);
    let (x1, z1) = (x0 + 12.0, z0 + 12.0);
    let (xe, zs) = (x1 - inset, z1 - inset);
    let faces: [(f32, [[f32; 3]; 4]); 6] = [
        (
            0.7,
            [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]],
        ),
        (
            1.0,
            [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        ),
        (
            0.9,
            [[x0, y0, z1], [x0, y4, z1], [x0, y4, z0], [x0, y0, z0]],
        ),
        (
            0.9,
            [[xe, y0, z1], [xe, y4, z1], [xe, y4, z0], [xe, y0, z0]],
        ),
        (
            0.8,
            [[x0, y4, z0], [x1, y4, z0], [x1, y0, z0], [x0, y0, z0]],
        ),
        (
            0.8,
            [[x0, y4, zs], [x1, y4, zs], [x1, y0, zs], [x0, y0, zs]],
        ),
    ];
    for ((k, corners), _) in faces.into_iter().zip(show).filter(|(_, s)| *s) {
        g.solid_quad(corners, cloud(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn celestial_angle_matches_vanilla_at_key_times() {
        assert!(celestial_angle(6000, 0.0).abs() < 1e-6, "noon");
        assert!((celestial_angle(18000, 0.0) - 0.5).abs() < 1e-6, "midnight");
        // Sunrise (tick 0) is a little before 0.75 on the eased curve.
        let sunrise = celestial_angle(0, 0.0);
        assert!(
            (0.75..0.8).contains(&sunrise) || (0.95..1.0).contains(&sunrise),
            "{sunrise}"
        );
    }

    #[test]
    fn midday_sky_is_blue_and_midnight_is_dark() {
        let day = Environment::default().sky_state(0.8, [0.0; 3]);
        assert!(day.sky[2] > day.sky[0] && day.sky[2] > 0.9);
        let night = Environment {
            world_time: 18000,
            ..Environment::default()
        }
        .sky_state(0.8, [0.0; 3]);
        assert!(night.sky.iter().all(|c| *c < 0.05));
        assert!(night.sun_brightness < 0.3 && day.sun_brightness > 0.99);
        assert!(night.star_alpha > 0.4 && day.star_alpha == 0.0);
    }

    /// Fog at tick `time` for a camera that looks along `look`, in clear weather.
    fn fog_at(time: i64, look: [f32; 3]) -> [f32; 3] {
        Environment {
            world_time: time,
            ..Environment::default()
        }
        .sky_state(0.8, look)
        .fog
    }

    #[test]
    fn sunset_fog_turns_orange_toward_the_sun_only() {
        // Tick 12000 is the sunset: the sun sets in -x, so looking at -x is toward it.
        let toward = fog_at(12000, [-1.0, 0.0, 0.0]);
        let away = fog_at(12000, [1.0, 0.0, 0.0]);
        let sideways = fog_at(12000, [0.0, 0.0, 1.0]);
        assert!(toward[0] > toward[2] + 0.05, "{toward:?}");
        assert!(away[2] > away[0], "{away:?}");
        assert_eq!(
            away, sideways,
            "no glow without a look component toward the sun"
        );
        // Sunrise: the sun rises in +x.
        let rise = fog_at(0, [1.0, 0.0, 0.0]);
        assert!(rise[0] > rise[2] + 0.05, "{rise:?}");
    }

    #[test]
    fn fog_glow_is_off_at_noon_and_below_four_chunks() {
        assert_eq!(
            fog_at(6000, [-1.0, 0.0, 0.0]),
            fog_at(6000, [1.0, 0.0, 0.0])
        );
        let near = |look| {
            Environment {
                world_time: 12000,
                render_distance_chunks: 3,
                ..Environment::default()
            }
            .sky_state(0.8, look)
            .fog
        };
        assert_eq!(near([-1.0, 0.0, 0.0]), near([1.0, 0.0, 0.0]));
    }

    #[test]
    fn fog_glow_matches_the_vanilla_blend() {
        // Worked by hand from vanilla 1.8.9 `updateFogColor` at tick 12000, 8 chunks, temperature 0.8:
        // angle 0.21548, glow alpha 0.445, glow-mixed fog (0.8047, 0.7126, 0.6088), then the
        // distance blend toward the sky color.
        let got = fog_at(12000, [-1.0, 0.0, 0.0]);
        let want = [0.736_666, 0.693_448, 0.668_878];
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() < 1e-4,
                "{i}: {} vs {}",
                got[i],
                want[i]
            );
        }
    }

    #[test]
    fn rain_and_thunder_darken_the_glowing_fog() {
        let at = |rain, thunder| {
            Environment {
                world_time: 12000,
                rain,
                thunder,
                ..Environment::default()
            }
            .sky_state(0.8, [-1.0, 0.0, 0.0])
            .fog
        };
        let (clear, rain, storm) = (at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0));
        assert!(rain[0] < clear[0] && storm[0] < rain[0]);
    }

    /// `renderSky` is centered on the feet: at noon the sun is 100 blocks over a point one eye
    /// height under the camera, which is what puts it 8 px under an eye-centered sun at 720p.
    #[test]
    fn sky_is_centered_one_eye_height_under_the_camera() {
        let env = Environment {
            world_time: 6000,
            ..Environment::default()
        };
        let layers = build_sky(&env, &env.sky_state(0.8, [0.0; 3]), [10.0, 100.0, 20.0]);
        let sun = &layers.additive.vertices[..4];
        let mean = |axis: usize| sun.iter().map(|v| v.pos[axis]).sum::<f32>() / 4.0;
        assert!(
            (mean(1) - (100.0 - 1.62 + 100.0)).abs() < 1e-3,
            "{}",
            mean(1)
        );
        assert!((mean(0) - 10.0).abs() < 1e-3 && (mean(2) - 20.0).abs() < 1e-3);
    }

    /// `renderSky` measures the height over the horizon from the eye, but places the dark discs
    /// from the feet: the black plane and shaft show only under the horizon, and the lower disc
    /// sits one eye height under it.
    #[test]
    fn dark_discs_measure_the_horizon_from_the_eye() {
        let env = Environment::default();
        let sky = env.sky_state(0.8, [0.0; 3]);
        // Over the horizon the dark layer holds the lower disc alone; under it the black plane,
        // the four shaft walls and the two caps come first. Both planes are 13x13 tiles.
        let plane = 13 * 13 * 4;
        for (eye_y, n) in [(63.5, plane), (62.5, 2 * plane + 24), (61.0, plane + 24)] {
            let dark = build_sky(&env, &sky, [0.0, eye_y, 0.0]).dark;
            assert_eq!(dark.vertices.len(), n, "eye at {eye_y}");
            if n == plane + 24 {
                continue; // the camera is under the lower disc, which culling hides
            }
            let y = f64::from(dark.vertices[dark.vertices.len() - 4].pos[1]);
            assert!((y - (63.0 - 1.62)).abs() < 1e-3, "eye at {eye_y}: {y}");
        }
    }

    #[test]
    fn sunrise_glow_sits_east_and_sunset_glow_west() {
        // `renderSky` flips the glow with the sun angle; the sun itself rises in +x.
        let glow_x = |world_time| {
            let env = Environment {
                world_time,
                ..Environment::default()
            };
            let layers = build_sky(&env, &env.sky_state(0.8, [0.0; 3]), [0.0; 3]);
            layers.blend.vertices[0].pos[0]
        };
        assert!(glow_x(0) > 90.0, "sunrise {}", glow_x(0));
        assert!(glow_x(12000) < -90.0, "sunset {}", glow_x(12000));
    }

    #[test]
    fn fancy_clouds_show_the_faces_vanilla_draws() {
        let env = Environment::default();
        let s = env.sky_state(0.8, [0.0; 3]);
        // One cloud texel, at the camera's own texel.
        let mut texels = vec![false; 256 * 256];
        texels[0] = true;
        let quads = |eye: [f64; 3], clouds: u8| {
            build_clouds(&Environment { clouds, ..env }, &s, eye, &texels)
                .indices
                .len()
                / 6
        };
        assert_eq!(
            quads([6.0, 70.0, 2.0], 2),
            5,
            "bottom and four sides from below"
        );
        assert_eq!(
            quads([6.0, 200.0, 2.0], 2),
            5,
            "top and four sides from above"
        );
        assert_eq!(quads([6.0, 129.0, 2.0], 2), 6, "both caps inside the layer");
        // Three groups of 8 texels to the west, only the faces toward the camera remain.
        assert_eq!(quads([6.0 + 24.0 * 12.0, 70.0, 2.0], 2), 4);
        assert_eq!(
            quads([6.0, 70.0, 2.0], 1),
            1,
            "fast clouds are one flat quad"
        );
    }

    #[test]
    fn java_random_matches_the_jdk() {
        // new Random(42).nextInt(100) == 0 (first value), a well-known JDK result: next(31) % 100 style; check nextDouble sequence start.
        let mut r = JavaRandom::new(42);
        let d = r.next_double();
        assert!((d - 0.7275636800328681).abs() < 1e-12, "{d}");
    }

    #[test]
    fn blindness_closes_the_fog_to_five_blocks_and_darkens_it() {
        let env = Environment {
            blindness: Some(100),
            fluid: Some(Fluid::Water),
            ..Environment::default()
        };
        let s = env.sky_state(0.8, [0.0; 3]);
        assert_eq!((s.fog_start, s.fog_end), (1.25, 5.0));
        assert!(
            s.fog_density.is_none(),
            "the linear fog replaces the liquid fog"
        );
        assert_eq!(s.fog, [0.0; 3]);
        assert_eq!(s.sky, s.fog);
        let ending = Environment {
            blindness: Some(0),
            ..env
        }
        .sky_state(0.8, [0.0; 3]);
        assert_eq!(
            ending.fog_end, 128.0,
            "the fog reopens over the last second"
        );
    }

    /// Worked by hand from 1.8.9 `World.getSkyColor` at noon in plains (temperature 0.8, 8 chunks):
    /// clear (121, 167, 255), rain 1 (103, 115, 137), then thunder 1 on top (43, 46, 51).
    #[test]
    fn sky_colour_matches_vanilla_in_clear_rain_and_thunder() {
        let sky = |rain, thunder| {
            Environment {
                rain,
                thunder,
                ..Environment::default()
            }
            .sky_state(0.8, [0.0; 3])
            .sky
            .map(|c| (c * 255.0).round() as i32)
        };
        assert_eq!(sky(0.0, 0.0), [121, 167, 255]);
        assert_eq!(sky(1.0, 0.0), [103, 115, 137]);
        assert_eq!(sky(1.0, 1.0), [43, 46, 51]);
    }

    #[test]
    fn superflat_horizon_is_sea_level_zero() {
        let flat = Environment {
            flat_world: true,
            ..Environment::default()
        };
        assert_eq!(horizon(&flat), 0.0);
        assert_eq!(horizon(&Environment::default()), 63.0);
    }

    fn in_dimension(dimension: Dimension, render_distance_chunks: u32) -> SkyState {
        Environment {
            dimension,
            render_distance_chunks,
            view_y: 64.0,
            ..Environment::default()
        }
        .sky_state(0.8, [0.0; 3])
    }

    /// `NetherDimension.getFogColor` and `getTimeOfDay`: the fog is dark red and the sky black, at any world time.
    #[test]
    fn nether_fog_is_dark_red_and_the_sky_black() {
        let s = in_dimension(Dimension::Nether, 16);
        assert_eq!(s.angle, 0.5);
        assert_eq!(s.sky, [0.0; 3]);
        // The fog moves toward the black sky by `1 - (0.25 + 0.75 * 16 / 32) ^ 0.25`.
        let keep = (0.25f32 + 0.75 * 16.0 / 32.0).powf(0.25);
        assert!((s.fog[0] - 0.2 * keep).abs() < 1e-6);
        assert!((s.fog[1] - 0.03 * keep).abs() < 1e-6);
        assert_eq!((s.fog_start, s.fog_end), (16.0 * 16.0 * 0.05, 96.0));
    }

    /// `TheEndDimension.getFogColor`: 0xA08CA0 times 0.15, then the render distance blend toward the day sky colour.
    #[test]
    fn end_fog_is_dark_purple_with_thick_fog_distances() {
        let s = in_dimension(Dimension::End, 8);
        assert_eq!(s.angle, 0.0);
        let base = Dimension::End.fog_color(1.0);
        assert!((base[0] - 0.094_117_65).abs() < 1e-6);
        assert!((base[1] - 0.075_294_12).abs() < 1e-6);
        let f = 1.0 - (0.25f32 + 0.75 * 8.0 / 32.0).powf(0.25);
        assert!((s.fog[0] - (base[0] + (s.sky[0] - base[0]) * f)).abs() < 1e-6);
        assert_eq!((s.fog_start, s.fog_end), (128.0 * 0.05, 64.0));
    }

    #[test]
    fn only_the_overworld_draws_a_sky_and_clouds() {
        for d in [Dimension::Nether, Dimension::End] {
            let env = Environment {
                dimension: d,
                ..Environment::default()
            };
            let layers = build_sky(&env, &env.sky_state(0.8, [0.0; 3]), [0.0; 3]);
            assert!(layers.solid.vertices.is_empty() && layers.additive.vertices.is_empty());
            assert!(layers.blend.vertices.is_empty() && layers.dark.vertices.is_empty());
        }
        let day = Environment::default();
        let layers = build_sky(&day, &day.sky_state(0.8, [0.0; 3]), [0.0; 3]);
        assert!(!layers.solid.vertices.is_empty());
    }

    /// `renderEndSky`: six faces at +-100 around the eye, textured 0..16 in gray 40.
    #[test]
    fn end_sky_is_a_tiled_cube_around_the_eye() {
        let g = build_end_sky([10.0, 20.0, 30.0]);
        assert_eq!(g.vertices.len(), 24);
        for v in &g.vertices {
            let d = [v.pos[0] - 10.0, v.pos[1] - 20.0, v.pos[2] - 30.0];
            assert!(d.iter().all(|c| (c.abs() - 100.0).abs() < 1e-3));
            assert!(v.uv.iter().all(|t| *t == 0.0 || *t == 16.0));
            assert_eq!(v.color, [40.0 / 255.0, 40.0 / 255.0, 40.0 / 255.0, 1.0]);
        }
    }
}
