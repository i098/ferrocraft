//! Particle system ported from 1.8.9 `EntityFX`/`EntityDiggingFX`/`EffectRenderer`: simulation plus billboard quads.
//!
//! Integration (owner of `lib.rs`/`gpu.rs`): keep a `Particles`, call `spawn_packet` for each Particle 0x2A,
//! `break_block`/`dig_hit` for local events, `tick` at 20 Hz, then `vertices` each frame. Block-crack quads
//! sample the block atlas and draw with the world pipeline; sheet quads sample `textures/particle/particles.png`
//! (16x16 tiles of 8 px) and need that image bound with the same pipeline.

use crate::assets::Atlas;
use crate::entity::guardian::{self, Curse};
use crate::mesh::Vertex;
use sweep::step;
use world::entities::FireworkExplosion;

mod fx;
mod shard;
mod sweep;

const MAX_PARTICLES: usize = 4000;

/// Particle types of the 1.8.9 `EnumParticleTypes` ids carried by Particle 0x2A.
const BARRIER: i16 = 166;
const SNOWBALL: i16 = 332;
const SLIME_BALL: i16 = 341;
const POTION: i16 = 373;
const ENDER_EYE: i16 = 381;
const FOOTPRINT_LIFE: u32 = 200;

/// `Items.egg` id, the shard texture of a broken egg.
const EGG_ITEM: i32 = 344;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Explode,
    LargeExplode,
    HugeExplode,
    Bubble,
    Splash,
    Crit,
    MagicCrit,
    Smoke,
    LargeSmoke,
    /// `spell` (13), `instantSpell` (14), `mobSpell` (15), `mobSpellAmbient` (16), `witchMagic` (17).
    Spell,
    InstantSpell,
    MobSpell,
    MobSpellAmbient,
    WitchMagic,
    Flame,
    Lava,
    Cloud,
    RedDust,
    Heart,
    Note,
    Portal,
    Droplet,
    AngryVillager,
    HappyVillager,
    /// `fireworksSpark` (3).
    FireworksSpark,
    /// `suspended` (7).
    Suspended,
    /// `depthsuspend` (8) and `townaura` (22).
    DepthSuspend,
    DripWater,
    DripLava,
    Enchant,
    SnowShovel,
    /// `blockcrack` (37): `id | meta << 12` in the packet data.
    BlockCrack,
    /// `blockdust` (38): the same data, but the packet motion is the exact start motion (`EntityBlockDustFX`).
    BlockDust,
    /// `footstep` (28).
    Footstep,
    /// `snowballpoof` (31), `slime` (33), `barrier` (35).
    Snowball,
    Slime,
    Barrier,
    /// `wake` (6): `EntityFishWakeFX`.
    Wake,
    /// `iconcrack_` (36): the packet data is the item id and its damage.
    ItemCrack,
    /// `mobappearance` (41): the elder guardian curse.
    MobAppearance,
}

impl Kind {
    pub fn from_id(id: i32) -> Option<Kind> {
        const IDS: [(i32, i32, Kind); 41] = [
            (0, 0, Kind::Explode),
            (2, 2, Kind::HugeExplode),
            (1, 1, Kind::LargeExplode),
            (4, 4, Kind::Bubble),
            (5, 5, Kind::Splash),
            (6, 6, Kind::Wake),
            (9, 9, Kind::Crit),
            (10, 10, Kind::MagicCrit),
            (11, 11, Kind::Smoke),
            (12, 12, Kind::LargeSmoke),
            (13, 13, Kind::Spell),
            (14, 14, Kind::InstantSpell),
            (15, 15, Kind::MobSpell),
            (16, 16, Kind::MobSpellAmbient),
            (17, 17, Kind::WitchMagic),
            (20, 20, Kind::AngryVillager),
            (21, 21, Kind::HappyVillager),
            (23, 23, Kind::Note),
            (24, 24, Kind::Portal),
            (26, 26, Kind::Flame),
            (27, 27, Kind::Lava),
            (29, 29, Kind::Cloud),
            (30, 30, Kind::RedDust),
            (34, 34, Kind::Heart),
            (37, 37, Kind::BlockCrack),
            (38, 38, Kind::BlockDust),
            (39, 39, Kind::Droplet),
            (3, 3, Kind::FireworksSpark),
            (7, 7, Kind::Suspended),
            (8, 8, Kind::DepthSuspend),
            (18, 18, Kind::DripWater),
            (19, 19, Kind::DripLava),
            (22, 22, Kind::DepthSuspend),
            (25, 25, Kind::Enchant),
            (32, 32, Kind::SnowShovel),
            (28, 28, Kind::Footstep),
            (31, 31, Kind::Snowball),
            (33, 33, Kind::Slime),
            (35, 35, Kind::Barrier),
            (36, 36, Kind::ItemCrack),
            (41, 41, Kind::MobAppearance),
        ];
        IDS.iter()
            .find(|(lo, hi, _)| (*lo..=*hi).contains(&id))
            .map(|e| e.2)
    }
}

#[derive(Clone, Copy)]
enum Sprite {
    /// Block-atlas texture with the 4x4 sub-square picked by the jitter (vanilla `EntityDiggingFX`).
    Block {
        state: u16,
        jitter: [f32; 2],
        /// Where the block stood, for the biome colour of a broken or hit block; `None` for a packet shard.
        site: Option<shard::Site>,
    },
    /// Sheet tile `base`; `anim` picks `base + 7 - age*8/max_age` like vanilla's generic particles.
    Sheet { base: u32, anim: bool },
    /// 4x4 frames of `textures/entity/explosion.png`, picked by age (`LargeExplosionParticle`).
    Explosion,
    /// Texture of item `(id, damage)`; `quarter` picks a 4x4 sub-square like `ItemParticle`, `None` the
    /// whole icon (`BarrierParticle`).
    Item {
        id: i16,
        damage: i16,
        quarter: Option<[f32; 2]>,
    },
    /// `textures/particle/footprint.png`, a flat quad (`FootstepParticle`).
    Footprint,
    /// `MobAppearanceParticle`: no quad; the elder guardian model, with its random tail phase.
    Appearance { tail: f32 },
    /// The 32x32 flash of `FireworksParticles.Overlay` at (32, 16) of `particles.png`.
    Flash,
}

/// Which vanilla `onUpdate` and size rule a particle follows; `Generic` is `EntityFX.onUpdate`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Behavior {
    Generic,
    Smoke,
    Cloud,
    Explosion,
    RedDust,
    Crit,
    Portal,
    Rain,
    Spell,
    HugeEmitter,
    LargeExplosion,
    Suspend,
    SuspendWater,
    Enchant,
    DripWater,
    DripLava,
    Snow,
    Spark,
    /// `FireworksParticles.Overlay`: a flash whose size and alpha follow its age.
    Overlay,
    /// `EntityFlameFX`: no collision, shrinks to half size.
    Flame,
    /// `EntityLavaFX`: shrinks to nothing and leaves smoke.
    Lava,
    /// `EntityNoteFX` and `EntityHeartFX`: grow in, creep on a floor, drag only.
    Drift,
    /// `EntityBubbleFX`: rises, dies outside water.
    Bubble,
    /// `EntityFishWakeFX`: no gravity, a box that grows.
    Wake,
}

#[derive(Clone, Copy)]
struct Particle {
    pos: [f64; 3],
    prev: [f64; 3],
    vel: [f64; 3],
    color: [f32; 3],
    alpha: f32,
    scale: f32,
    gravity: f64,
    drag: f64,
    age: u32,
    max_age: u32,
    on_ground: bool,
    sprite: Sprite,
    behavior: Behavior,
    /// Size before the grow-in or fade rule of `behavior` applies.
    init_scale: f32,
    /// Spawn point; portal particles move along a curve from it.
    origin: [f64; 3],
    /// Half the width of the collision box (`setSize(0.2)` is 0.1).
    half: f64,
    /// Firework sparks: the color they move to (`Spark.setFade`), and the trail and flicker flags.
    fade: Option<[f32; 3]>,
    trail: bool,
    flicker: bool,
    /// Whether the particle writes depth: its alpha was 1 when it was added.
    depth: bool,
}

/// `FireworksParticles.Starter`: draws nothing; every other tick it makes one explosion of the rocket.
struct Starter {
    pos: [f64; 3],
    vel: [f64; 3],
    explosions: Vec<FireworkExplosion>,
    age: usize,
    lifetime: usize,
    flicker: bool,
}

/// A sound a firework asks for; the engine plays it with `World.playSound(.., distanceDelay)` rules.
#[derive(Clone, Debug, PartialEq)]
pub struct FireworkSound {
    pub name: &'static str,
    pub pos: [f64; 3],
    pub volume: f32,
    pub pitch: f32,
}

/// `ItemDye.COLORS[0]`, the color of an explosion that lists none.
const DEFAULT_FIREWORK_COLOR: i32 = 1_973_019;

#[derive(Default)]
pub struct Particles {
    list: Vec<Particle>,
    rng: u64,
    starters: Vec<Starter>,
    /// Sparks made while the list is being ticked; they join it afterwards.
    born: Vec<Particle>,
    sounds: Vec<FireworkSound>,
    /// Position of the camera entity, for the far firework sounds.
    viewer: Option<[f64; 3]>,
    /// Vertical motion of the camera entity, for the `Cloud` pull.
    viewer_vy: f64,
}

/// Quads split by texture: `block` samples the block atlas, `sheet` samples `particles.png`,
/// `explosion` samples `textures/entity/explosion.png`.
#[derive(Default)]
pub struct Layers {
    pub block: Vec<Vertex>,
    pub sheet: Vec<Vertex>,
    pub explosion: Vec<Vertex>,
    /// Quads of `textures/particle/footprint.png`.
    pub footprint: Vec<Vertex>,
    /// Quads per item `(id, damage)` whose icon texture they sample.
    pub items: Vec<((i16, i16), Vec<Vertex>)>,
}

impl Layers {
    /// The quads a particle of `layer` goes to.
    fn target(&mut self, layer: Layer) -> &mut Vec<Vertex> {
        match layer {
            Layer::Block => &mut self.block,
            Layer::Sheet => &mut self.sheet,
            Layer::Explosion => &mut self.explosion,
            Layer::Footprint => &mut self.footprint,
            Layer::Item(key) => item_quads(&mut self.items, key),
        }
    }
}

/// The particle quads of one frame. `EffectRenderer` draws a layer in two passes: first the particles added with
/// alpha below 1 (`depthMask(false)`), then those added with alpha 1 (`depthMask(true)`).
#[derive(Default)]
pub struct Quads {
    pub blend: Layers,
    pub solid: Layers,
    /// Elder guardians of the curse effect, drawn last (`MobAppearanceParticle` is layer 3).
    pub curses: Vec<Curse>,
}

impl Quads {
    /// The pass a particle goes to: the depth-writing one when it was added with alpha 1.
    fn layers(&mut self, depth: bool) -> &mut Layers {
        if depth {
            &mut self.solid
        } else {
            &mut self.blend
        }
    }
}

impl Particles {
    pub fn new() -> Particles {
        Particles {
            list: Vec::new(),
            rng: 0x9E37_79B9_7F4A_7C15,
            starters: Vec::new(),
            born: Vec::new(),
            sounds: Vec::new(),
            viewer: None,
            viewer_vy: 0.0,
        }
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn positions(&self) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.list.iter().map(|p| p.pos)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.starters.clear();
    }

    fn rand(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    fn gaussian(&mut self) -> f64 {
        let (a, b) = (self.rand().max(1e-12), self.rand());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }

    /// `EntityFX` constructor: randomized, normalized start motion and a random lifetime.
    fn base(&mut self, pos: [f64; 3], motion: [f64; 3], sprite: Sprite) -> Particle {
        let mut v = [0.0; 3];
        for (o, m) in v.iter_mut().zip(motion) {
            *o = m + (self.rand() * 2.0 - 1.0) * 0.4;
        }
        let speed = (self.rand() + self.rand() + 1.0) * 0.15;
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        let vel = [
            v[0] / len * speed * 0.4,
            v[1] / len * speed * 0.4 + 0.1,
            v[2] / len * speed * 0.4,
        ];
        let scale = ((self.rand() * 0.5 + 0.5) * 2.0) as f32;
        Particle {
            pos,
            prev: pos,
            vel,
            color: [1.0; 3],
            alpha: 1.0,
            scale,
            gravity: 0.0,
            drag: 0.98,
            age: 0,
            max_age: (4.0 / (self.rand() * 0.9 + 0.1)) as u32,
            on_ground: false,
            sprite,
            behavior: Behavior::Generic,
            init_scale: scale,
            origin: pos,
            half: 0.1,
            fade: None,
            trail: false,
            flicker: false,
            depth: false,
        }
    }

    /// `EffectRenderer.addEffect`: a particle added with alpha 1 is drawn with depth writes, any other without.
    fn push(&mut self, mut p: Particle) {
        p.depth = p.alpha == 1.0;
        if self.list.len() >= MAX_PARTICLES {
            self.list.remove(0);
        }
        self.list.push(p);
    }

    /// One particle of `kind` with `motion` (already scaled by the packet speed).
    pub fn spawn(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3], data: i32) {
        if let Some(p) = self.make(kind, pos, motion, data) {
            self.push(p);
        }
    }

    fn make(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3], data: i32) -> Option<Particle> {
        self.spawn_motion(kind, pos, motion, data)
            .or_else(|| self.spawn_timed(kind, pos, motion))
            .or_else(|| self.spawn_misc(kind, pos, motion))
            .or_else(|| self.spawn_icon(kind, pos, motion))
            .or_else(|| self.spawn_item(kind, pos, motion, data))
    }

    /// `ItemParticle`, `BarrierParticle`, `FootstepParticle` and `MobAppearanceParticle`. `data` is `id | damage << 16` for item crack.
    fn spawn_item(
        &mut self,
        kind: Kind,
        pos: [f64; 3],
        motion: [f64; 3],
        data: i32,
    ) -> Option<Particle> {
        let item = |id, damage| Sprite::Item {
            id,
            damage,
            quarter: None,
        };
        let mut p = match kind {
            Kind::Footstep => {
                let mut p = self.base(pos, [0.0; 3], Sprite::Footprint);
                // `FootstepParticle.tick` removes it at the 200th tick; the generic rule one tick later.
                p.max_age = FOOTPRINT_LIFE - 1;
                p
            }
            Kind::Barrier => {
                let mut p = self.base(pos, [0.0; 3], item(BARRIER, 0));
                p.scale = 5.0;
                p.max_age = 80;
                p
            }
            Kind::MobAppearance => {
                let tail = self.rand() as f32;
                let mut p = self.base(pos, [0.0; 3], Sprite::Appearance { tail });
                p.max_age = guardian::LIFETIME;
                p
            }
            Kind::Snowball => self.base(pos, [0.0; 3], item(SNOWBALL, 0)),
            Kind::Slime => self.base(pos, [0.0; 3], item(SLIME_BALL, 0)),
            Kind::ItemCrack => {
                let (id, damage) = ((data & 0xFFFF) as i16, (data >> 16) as i16);
                let mut p = self.base(pos, [0.0; 3], item(id, damage));
                p.vel = [0, 1, 2].map(|i| p.vel[i] * f64::from(0.1_f32) + motion[i]);
                p
            }
            _ => return None,
        };
        match kind {
            Kind::Footstep | Kind::Barrier | Kind::MobAppearance => {
                p.vel = [0.0; 3];
                p.gravity = 0.0;
            }
            _ => {
                let quarter = [(self.rand() * 3.0) as f32, (self.rand() * 3.0) as f32];
                if let Sprite::Item { id, damage, .. } = p.sprite {
                    p.sprite = Sprite::Item {
                        id,
                        damage,
                        quarter: Some(quarter),
                    };
                }
                p.gravity = 1.0;
                p.scale /= 2.0;
            }
        }
        Some(p)
    }

    /// `Particle(world, x, y, z, 0, 0, 0)` with its motion scaled by 0.1 and `motion * factor` added: the
    /// shared constructor start of `SmokeParticle`, `RedstoneParticle` and `CriticalHitParticle`.
    fn damped(&mut self, pos: [f64; 3], sprite: Sprite, factor: f64, motion: [f64; 3]) -> Particle {
        let mut p = self.base(pos, [0.0; 3], sprite);
        p.vel = [0, 1, 2].map(|i| p.vel[i] * 0.1 + motion[i] * factor);
        p.scale *= 0.75;
        p.init_scale = p.scale;
        p
    }

    /// `RainSplashParticle(world, x, y, z)`: also the base of `WaterSplashParticle`.
    fn rain(&mut self, pos: [f64; 3], tile: u32) -> Particle {
        let mut p = self.base(
            pos,
            [0.0; 3],
            Sprite::Sheet {
                base: tile,
                anim: false,
            },
        );
        p.vel[0] *= 0.3;
        p.vel[1] = self.rand() * 0.2 + 0.1;
        p.vel[2] *= 0.3;
        p.half = 0.005;
        p.gravity = 0.06;
        p.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
        p.behavior = Behavior::Rain;
        p
    }

    fn spawn_motion(
        &mut self,
        kind: Kind,
        pos: [f64; 3],
        motion: [f64; 3],
        data: i32,
    ) -> Option<Particle> {
        let sheet = |base, anim| Sprite::Sheet { base, anim };
        let mut p;
        match kind {
            Kind::BlockCrack | Kind::BlockDust => p = self.block_shard(kind, pos, motion, data)?,
            Kind::Smoke | Kind::LargeSmoke => {
                // `SmokeParticle`: the lifetime is cut to an int before the scale multiplies it.
                let s = if kind == Kind::LargeSmoke { 2.5 } else { 1.0 };
                p = self.damped(pos, sheet(0, true), 1.0, motion);
                let g = (self.rand() * 0.3) as f32;
                p.color = [g; 3];
                p.scale *= s;
                p.init_scale = p.scale;
                p.max_age = ((8.0 / (self.rand() * 0.8 + 0.2)) as u32 as f32 * s) as u32;
                p.behavior = Behavior::Smoke;
            }
            Kind::Explode => {
                p = self.base(pos, motion, sheet(0, true));
                p.vel = [0, 1, 2].map(|i| motion[i] + (self.rand() * 2.0 - 1.0) * 0.05);
                let g = (self.rand() * 0.3 + 0.7) as f32;
                p.color = [g; 3];
                p.scale = (self.rand() * self.rand() * 6.0 + 1.0) as f32;
                p.max_age = (16.0 / (self.rand() * 0.8 + 0.2)) as u32 + 2;
                p.behavior = Behavior::Explosion;
            }
            Kind::LargeExplode => {
                p = self.base(pos, [0.0; 3], Sprite::Explosion);
                p.vel = [0.0; 3];
                p.max_age = 6 + (self.rand() * 4.0) as u32;
                let g = (self.rand() * 0.6 + 0.4) as f32;
                p.color = [g; 3];
                // The x motion is the emitter's `age / maxAge`; the quad is `2 * scaleFactor` wide each side.
                p.scale = 20.0 * (1.0 - motion[0] as f32 * 0.5);
                p.behavior = Behavior::LargeExplosion;
            }
            Kind::HugeExplode => {
                p = self.base(pos, [0.0; 3], sheet(0, false));
                p.max_age = 8;
                p.behavior = Behavior::HugeEmitter;
            }
            _ => return None,
        }
        Some(p)
    }

    fn spawn_timed(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) -> Option<Particle> {
        let sheet = |base, anim| Sprite::Sheet { base, anim };
        let mut p;
        match kind {
            Kind::Lava => p = self.lava(pos),
            Kind::Droplet => {
                let tile = 19 + (self.rand() * 4.0) as u32;
                p = self.rain(pos, tile);
            }
            Kind::Splash => {
                // `WaterSplashParticle`: the tile right of the rain tile, a slower fall.
                let tile = 20 + (self.rand() * 4.0) as u32;
                p = self.rain(pos, tile);
                p.gravity = 0.04;
                if motion[1] == 0.0 && (motion[0] != 0.0 || motion[2] != 0.0) {
                    p.vel = [motion[0], motion[1] + 0.1, motion[2]];
                }
            }
            Kind::Bubble => p = self.bubble(pos, motion),
            Kind::Wake => p = self.wake(pos, motion),
            Kind::Cloud => {
                // `CloudParticle`: a smoke-like start (motion * 0.1 plus the packet's), size and lifetime times 2.5.
                p = self.damped(pos, sheet(0, true), 1.0, motion);
                let g = 1.0 - (self.rand() * f64::from(0.3_f32)) as f32;
                p.color = [g; 3];
                p.scale *= 2.5;
                p.init_scale = p.scale;
                p.max_age = ((8.0 / (self.rand() * 0.8 + 0.3)) as u32 as f32 * 2.5) as u32;
                p.behavior = Behavior::Cloud;
            }
            Kind::RedDust => {
                // `RedstoneParticle`: the packet motion carries the colour; a zero red channel means 1.
                p = self.damped(pos, sheet(0, true), 0.0, [0.0; 3]);
                let r = if motion[0] == 0.0 {
                    1.0
                } else {
                    motion[0] as f32
                };
                let f = (self.rand() * 0.4 + 0.6) as f32;
                let mut tint = |c: f32| ((self.rand() * 0.2) as f32 + 0.8) * c * f;
                p.color = [tint(r), tint(motion[1] as f32), tint(motion[2] as f32)];
                p.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
                p.behavior = Behavior::RedDust;
            }
            Kind::Spell
            | Kind::InstantSpell
            | Kind::MobSpell
            | Kind::MobSpellAmbient
            | Kind::WitchMagic => {
                p = self.spell(kind, pos, motion);
            }
            _ => return None,
        }
        Some(p)
    }

    /// `SpellParticle` and its colored variants.
    fn spell(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) -> Particle {
        // The horizontal start motion is `0.5 - random`, not the packet's.
        let start = [0.5 - self.rand(), motion[1], 0.5 - self.rand()];
        let tile = if matches!(kind, Kind::Spell | Kind::MobSpell | Kind::MobSpellAmbient) {
            128
        } else {
            144
        };
        let mut p = self.base(
            pos,
            start,
            Sprite::Sheet {
                base: tile,
                anim: true,
            },
        );
        p.vel[1] *= f64::from(0.2_f32);
        if motion[0] == 0.0 && motion[2] == 0.0 {
            p.vel[0] *= f64::from(0.1_f32);
            p.vel[2] *= f64::from(0.1_f32);
        }
        p.scale *= 0.75;
        p.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
        p.behavior = Behavior::Spell;
        match kind {
            Kind::MobSpell | Kind::MobSpellAmbient => {
                p.color = motion.map(|m| m as f32);
                if kind == Kind::MobSpellAmbient {
                    p.alpha = 0.15;
                }
            }
            Kind::WitchMagic => {
                let f = (self.rand() * 0.5 + 0.35) as f32;
                p.color = [f, 0.0, f];
            }
            _ => {}
        }
        p
    }

    /// Drifting, dripping, enchanting, snow and firework particles.
    fn spawn_misc(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) -> Option<Particle> {
        let sheet = |base, anim| Sprite::Sheet { base, anim };
        let p = match kind {
            Kind::DepthSuspend | Kind::HappyVillager | Kind::Suspended => {
                self.suspended(kind, pos, motion)
            }
            Kind::Enchant => self.enchant(pos, motion),
            Kind::DripWater | Kind::DripLava => self.drip(kind, pos),
            Kind::SnowShovel => {
                let mut p = self.damped(pos, sheet(0, true), 1.0, motion);
                p.color = [1.0 - (self.rand() * f64::from(0.3_f32)) as f32; 3];
                p.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
                p.behavior = Behavior::Snow;
                p
            }
            Kind::FireworksSpark => self.spark(pos, motion),
            _ => return None,
        };
        Some(p)
    }

    /// `FireworksParticles.Spark` with the alpha `Factory` and `Starter.create` give it.
    fn spark(&mut self, pos: [f64; 3], motion: [f64; 3]) -> Particle {
        let mut p = self.base(
            pos,
            [0.0; 3],
            Sprite::Sheet {
                base: 160,
                anim: true,
            },
        );
        p.vel = motion;
        p.scale *= 0.75;
        p.init_scale = p.scale;
        p.alpha = 0.99;
        p.max_age = 48 + (self.rand() * 12.0) as u32;
        p.behavior = Behavior::Spark;
        p
    }

    /// `DepthSuspendParticle` (the happy villager variant is tile 82, white) and `SuspendedParticle`.
    fn suspended(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) -> Particle {
        let sheet = |base, anim| Sprite::Sheet { base, anim };
        let mut p;
        if kind == Kind::Suspended {
            p = self.base([pos[0], pos[1] - 0.125, pos[2]], [0.0; 3], sheet(0, false));
            p.vel = [0.0; 3];
            p.color = [0.4, 0.4, 0.7];
            p.half = 0.005;
            p.scale *= (self.rand() * 0.6 + 0.2) as f32;
            p.max_age = (16.0 / (self.rand() * 0.8 + 0.2)) as u32;
        } else {
            p = self.base(pos, motion, sheet(0, false));
            p.color = [(self.rand() * 0.1 + 0.2) as f32; 3];
            p.half = 0.01;
            p.scale *= (self.rand() * 0.6 + 0.5) as f32;
            p.vel = p.vel.map(|v| v * f64::from(0.02_f32));
            p.max_age = (20.0 / (self.rand() * 0.8 + 0.2)) as u32;
            if kind == Kind::HappyVillager {
                p.sprite = sheet(82, false);
                p.color = [1.0; 3];
            }
        }
        p.behavior = if kind == Kind::Suspended {
            Behavior::SuspendWater
        } else {
            Behavior::Suspend
        };
        p
    }

    /// `EnchantingParticle`: a fixed curve from `pos + motion` back to `pos`.
    fn enchant(&mut self, pos: [f64; 3], motion: [f64; 3]) -> Particle {
        let tile = 225 + (self.rand() * 26.0) as u32;
        let mut p = self.base(
            pos,
            [0.0; 3],
            Sprite::Sheet {
                base: tile,
                anim: false,
            },
        );
        p.vel = motion;
        p.origin = pos;
        p.pos = [0, 1, 2].map(|i| pos[i] + motion[i]);
        p.prev = p.pos;
        let f = (self.rand() * 0.6 + 0.4) as f32;
        p.color = [f * 0.9, f * 0.9, f];
        p.scale = (self.rand() * 0.5 + 0.2) as f32;
        p.max_age = (self.rand() * 10.0) as u32 + 30;
        p.behavior = Behavior::Enchant;
        p
    }

    /// `LiquidDripParticle` constructor.
    fn drip(&mut self, kind: Kind, pos: [f64; 3]) -> Particle {
        let mut p = self.base(
            pos,
            [0.0; 3],
            Sprite::Sheet {
                base: 113,
                anim: false,
            },
        );
        p.vel = [0.0; 3];
        let water = kind == Kind::DripWater;
        p.color = if water {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        p.half = 0.005;
        p.gravity = f64::from(0.06_f32);
        p.max_age = (64.0 / (self.rand() * 0.8 + 0.2)) as u32;
        p.behavior = if water {
            Behavior::DripWater
        } else {
            Behavior::DripLava
        };
        p
    }

    fn spawn_icon(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) -> Option<Particle> {
        let sheet = |base, anim| Sprite::Sheet { base, anim };
        let mut p;
        match kind {
            Kind::Crit | Kind::MagicCrit => {
                p = self.damped(pos, sheet(65, false), 0.4, motion);
                let g = (self.rand() * 0.3 + 0.6) as f32;
                p.color = [g; 3];
                p.max_age = (6.0 / (self.rand() * 0.8 + 0.6)) as u32;
                p.behavior = Behavior::Crit;
                // The vanilla constructor ends with one `tick()`; the world is not at hand here.
                self.tick_one(&mut p, &|_, _, _| 0, &mut Vec::new());
                if kind == Kind::MagicCrit {
                    p.color = [p.color[0] * 0.3, p.color[1] * 0.8, p.color[2]];
                    p.sprite = sheet(66, false);
                }
            }
            Kind::Flame => p = self.flame(pos, motion),
            Kind::Heart | Kind::AngryVillager | Kind::Note => {
                p = self.drift_icon(kind, pos, motion)
            }
            Kind::Portal => {
                // `PortalParticle`: a fixed curve from the spawn point along `motion`; tiles 0..8 tinted purple.
                p = self.base(pos, motion, sheet(0, false));
                p.vel = motion;
                let f = (self.rand() * 0.6 + 0.4) as f32;
                p.scale = (self.rand() * 0.2 + 0.5) as f32;
                p.init_scale = p.scale;
                p.color = [f * 0.9, f * 0.3, f];
                p.max_age = (self.rand() * 10.0) as u32 + 40;
                p.sprite = sheet((self.rand() * 8.0) as u32, false);
                p.behavior = Behavior::Portal;
            }
            _ => return None,
        }
        Some(p)
    }

    /// Particle 0x2A: `count == 0` spawns one particle moving by `offset * speed`; otherwise `count`
    /// particles with gaussian position spread `offset` and gaussian velocity `speed`.
    #[allow(
        clippy::too_many_arguments,
        reason = "matches the particle packet fields"
    )]
    pub fn spawn_packet(
        &mut self,
        id: i32,
        pos: [f32; 3],
        offset: [f32; 3],
        speed: f32,
        count: i32,
        data: &[i32],
    ) {
        let Some(kind) = Kind::from_id(id) else {
            return;
        };
        let d = data.first().copied().unwrap_or(0);
        let data0 = match kind {
            Kind::BlockCrack | Kind::BlockDust => ((d & 0xfff) << 4) | ((d >> 12) & 0xf),
            Kind::ItemCrack => (d & 0xFFFF) | (data.get(1).copied().unwrap_or(0) << 16),
            _ => 0,
        };
        let pos = pos.map(f64::from);
        if count == 0 {
            let m = offset.map(|o| f64::from(o * speed));
            self.spawn(kind, pos, m, data0);
            return;
        }
        for _ in 0..count.min(200) {
            let p = [
                pos[0] + self.gaussian() * f64::from(offset[0]),
                pos[1] + self.gaussian() * f64::from(offset[1]),
                pos[2] + self.gaussian() * f64::from(offset[2]),
            ];
            let m = [
                self.gaussian() * f64::from(speed),
                self.gaussian() * f64::from(speed),
                self.gaussian() * f64::from(speed),
            ];
            self.spawn(kind, p, m, data0);
        }
    }

    /// `EntityFireworkRocket.onUpdate`: a spark falls from the tail of a rising rocket every tick.
    pub fn firework_trail(&mut self, pos: [f64; 3], vel: [f64; 3]) {
        let m = [
            self.gaussian() * 0.05,
            -vel[1] * 0.5,
            self.gaussian() * 0.05,
        ];
        self.spawn(Kind::FireworksSpark, [pos[0], pos[1] - 0.3, pos[2]], m, 0);
    }

    /// `EntityFireworkRocket.handleStatusUpdate(17)`: a `Starter` at `pos`, moving at `vel`.
    pub fn firework(&mut self, pos: [f64; 3], vel: [f64; 3], explosions: Vec<FireworkExplosion>) {
        let mut lifetime = 8;
        let mut flicker = false;
        if !explosions.is_empty() {
            lifetime = explosions.len() * 2 - 1;
            if explosions.iter().any(|e| e.flicker) {
                flicker = true;
                lifetime += 15;
            }
        }
        self.starters.push(Starter {
            pos,
            vel,
            explosions,
            age: 0,
            lifetime,
            flicker,
        });
    }

    /// Sets where the camera entity is (`getRenderViewEntity`), for the far sounds.
    pub fn set_viewer(&mut self, pos: [f64; 3], vy: f64) {
        self.viewer = Some(pos);
        self.viewer_vy = vy;
    }

    /// The firework sounds made since the last call.
    pub fn take_sounds(&mut self) -> Vec<FireworkSound> {
        std::mem::take(&mut self.sounds)
    }

    fn far_away(&self, pos: [f64; 3]) -> bool {
        self.viewer
            .is_none_or(|v| (0..3).map(|i| (v[i] - pos[i]).powi(2)).sum::<f64>() >= 256.0)
    }

    fn tick_starters(&mut self) {
        let mut starters = std::mem::take(&mut self.starters);
        starters.retain_mut(|s| self.tick_starter(s));
        starters.append(&mut self.starters);
        self.starters = starters;
    }

    /// `Starter.tick`; false when it is done.
    fn tick_starter(&mut self, s: &mut Starter) -> bool {
        let far = self.far_away(s.pos);
        let rand = self.rand() as f32;
        if s.age == 0 && !s.explosions.is_empty() {
            self.blast_sound(s, far, rand);
        }
        if s.age.is_multiple_of(2) && s.age / 2 < s.explosions.len() {
            self.explode(s, s.age / 2);
        }
        s.age += 1;
        if s.age <= s.lifetime {
            return true;
        }
        if s.flicker {
            let name = if far {
                "fireworks.twinkle_far"
            } else {
                "fireworks.twinkle"
            };
            self.sounds.push(FireworkSound {
                name,
                pos: s.pos,
                volume: 20.0,
                pitch: 0.9 + rand * 0.15,
            });
        }
        false
    }

    fn blast_sound(&mut self, s: &Starter, far: bool, rand: f32) {
        let large = s.explosions.len() >= 3 || s.explosions.iter().any(|e| e.shape == 1);
        let name = match (large, far) {
            (true, false) => "fireworks.largeBlast",
            (true, true) => "fireworks.largeBlast_far",
            (false, false) => "fireworks.blast",
            (false, true) => "fireworks.blast_far",
        };
        self.sounds.push(FireworkSound {
            name,
            pos: s.pos,
            volume: 20.0,
            pitch: 0.95 + rand * 0.1,
        });
    }

    /// One explosion of a `Starter`: its shape of sparks and the flash.
    fn explode(&mut self, s: &Starter, i: usize) {
        let e = &s.explosions[i];
        let default = [DEFAULT_FIREWORK_COLOR];
        let colors = if e.colors.is_empty() {
            &default[..]
        } else {
            &e.colors
        };
        let shell = Shell {
            colors,
            fade: &e.fade,
            trail: e.trail,
            flicker: e.flicker,
            pos: s.pos,
        };
        match e.shape {
            1 => self.ball(&shell, 0.5, 4),
            2 => self.shaped(&shell, 0.5, &STAR, false),
            3 => self.shaped(&shell, 0.5, &CREEPER, true),
            4 => self.burst(&shell, s.vel),
            _ => self.ball(&shell, 0.25, 2),
        }
        let mut flash = self.base(s.pos, [0.0; 3], Sprite::Flash);
        flash.color = rgb(colors[0]);
        flash.alpha = 0.99;
        flash.max_age = 4;
        flash.behavior = Behavior::Overlay;
        self.push(flash);
    }

    /// `Starter.create`: one spark of the explosion.
    fn firework_spark(&mut self, shell: &Shell, motion: [f64; 3]) {
        let mut p = self.spark(shell.pos, motion);
        p.trail = shell.trail;
        p.flicker = shell.flicker;
        p.color = rgb(shell.colors[(self.rand() * shell.colors.len() as f64) as usize]);
        if !shell.fade.is_empty() {
            p.fade = Some(rgb(
                shell.fade[(self.rand() * shell.fade.len() as f64) as usize]
            ));
        }
        self.push(p);
    }

    /// `Starter.createBall`: the shell of a cube of side `2 * size + 1`, pushed out to a sphere.
    fn ball(&mut self, shell: &Shell, speed: f64, size: i32) {
        for i in -size..=size {
            for j in -size..=size {
                let mut k = -size;
                while k <= size {
                    let mut jitter = |n: i32| f64::from(n) + (self.rand() - self.rand()) * 0.5;
                    let (x, y, z) = (jitter(j), jitter(i), jitter(k));
                    let len = f64::from((x * x + y * y + z * z).sqrt() as f32);
                    let d = len / speed + self.gaussian() * 0.05;
                    self.firework_spark(shell, [x / d, y / d, z / d]);
                    if i != -size && i != size && j != -size && j != size {
                        k += size * 2 - 1;
                    }
                    k += 1;
                }
            }
        }
    }

    /// `Starter.createShape`: the outline `shape`, turned three times about the vertical axis.
    fn shaped(&mut self, shell: &Shell, speed: f64, shape: &[[f64; 2]], creeper: bool) {
        let [mut x0, mut y0] = shape[0];
        self.firework_spark(shell, [x0 * speed, y0 * speed, 0.0]);
        let f = (self.rand() as f32 * std::f32::consts::PI) as f64;
        let turn = if creeper { 0.034 } else { 0.34 };
        for i in 0..3 {
            let angle = f + f64::from(i as f32 * std::f32::consts::PI) * turn;
            (x0, y0) = (shape[0][0], shape[0][1]);
            for &[x1, y1] in &shape[1..] {
                let mut t = 0.25;
                while t <= 1.0 {
                    let x = (x0 + (x1 - x0) * t) * speed;
                    let y = (y0 + (y1 - y0) * t) * speed;
                    let z = x * angle.sin();
                    let x = x * angle.cos();
                    let mut side = -1.0;
                    while side <= 1.0 {
                        self.firework_spark(shell, [x * side, y, z * side]);
                        side += 2.0;
                    }
                    t += 0.25;
                }
                (x0, y0) = (x1, y1);
            }
        }
    }

    /// `Starter.createBurst`: 70 sparks that keep half the rocket's motion.
    fn burst(&mut self, shell: &Shell, vel: [f64; 3]) {
        let (a, b) = (self.gaussian() * 0.05, self.gaussian() * 0.05);
        for _ in 0..70 {
            let x = vel[0] * 0.5 + self.gaussian() * 0.15 + a;
            let z = vel[2] * 0.5 + self.gaussian() * 0.15 + b;
            let y = vel[1] * 0.5 + self.rand() * 0.5;
            self.firework_spark(shell, [x, y, z]);
        }
    }

    /// `EntityLivingBase.onEntityUpdate`, the potion part: about every other tick an entity with
    /// active effects (`color` from metadata index 7, `ambient` from index 8) sheds one swirl.
    pub fn potion_swirl(
        &mut self,
        pos: [f64; 3],
        (width, height): (f32, f32),
        color: i32,
        ambient: bool,
        invisible: bool,
    ) {
        if color <= 0 {
            return;
        }
        let mut shed = if invisible {
            (self.rand() * 15.0) as u32 == 0
        } else {
            self.rand() < 0.5
        };
        if ambient {
            shed &= (self.rand() * 5.0) as u32 == 0;
        }
        if !shed {
            return;
        }
        let at = [
            pos[0] + (self.rand() - 0.5) * f64::from(width),
            pos[1] + self.rand() * f64::from(height),
            pos[2] + (self.rand() - 0.5) * f64::from(width),
        ];
        let rgb = [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0);
        let kind = if ambient {
            Kind::MobSpellAmbient
        } else {
            Kind::MobSpell
        };
        self.spawn(kind, at, rgb, 0);
    }

    /// `Explosion.doExplosionB`: the burst at `pos`, then smoke and puffs from every destroyed block
    /// in `records` (block positions). A radius of 2 or more uses the huge burst.
    pub fn explosion(&mut self, pos: [f64; 3], radius: f32, records: &[[i32; 3]]) {
        let burst = if radius >= 2.0 {
            Kind::HugeExplode
        } else {
            Kind::LargeExplode
        };
        self.spawn(burst, pos, [1.0, 0.0, 0.0], 0);
        for b in records {
            let c = [0, 1, 2].map(|i| f64::from(b[i]) + self.rand());
            let d = [0, 1, 2].map(|i| c[i] - pos[i]);
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-9);
            let k = 0.5 / (len / f64::from(radius) + 0.1) * (self.rand() * self.rand() + 0.3);
            let m = d.map(|v| v / len * k);
            self.spawn(
                Kind::Explode,
                [0, 1, 2].map(|i| (c[i] + pos[i]) / 2.0),
                m,
                0,
            );
            self.spawn(Kind::Smoke, c, m, 0);
        }
    }

    /// The particle cases of `WorldRenderer.doEvent` that need only the particle pass: 2000 dispenser
    /// smoke (`data` is the facing), 2003 ender eye portal ring and 2004 spawner smoke and flames.
    pub fn world_effect(&mut self, id: i32, pos: [i32; 3], data: i32) {
        let b = pos.map(f64::from);
        match id {
            2000 => self.dispenser_smoke(b, data),
            2003 => {
                self.item_shards([b[0] + 0.5, b[1], b[2] + 0.5], i32::from(ENDER_EYE));
                self.eye_portal_ring(b);
            }
            2004 => self.spawner_burst(b),
            _ => {}
        }
    }

    fn dispenser_smoke(&mut self, b: [f64; 3], data: i32) {
        let (dx, dz) = (f64::from(data % 3 - 1), f64::from(data / 3 % 3 - 1));
        let c = [b[0] + dx * 0.6 + 0.5, b[1] + 0.5, b[2] + dz * 0.6 + 0.5];
        for _ in 0..10 {
            let d = self.rand() * 0.2 + 0.01;
            let at = [
                c[0] + dx * 0.01 + (self.rand() - 0.5) * dz * 0.5,
                c[1] + (self.rand() - 0.5) * 0.5,
                c[2] + dz * 0.01 + (self.rand() - 0.5) * dx * 0.5,
            ];
            let m = [
                dx * d + self.gaussian() * 0.01,
                -0.03 + self.gaussian() * 0.01,
                dz * d + self.gaussian() * 0.01,
            ];
            self.spawn(Kind::Smoke, at, m, 0);
        }
    }

    /// Eight item shards flying out of `at` (`data` is `id | damage << 16`).
    fn item_shards(&mut self, at: [f64; 3], data: i32) {
        for _ in 0..8 {
            let m = [
                self.gaussian() * 0.15,
                self.rand() * 0.2,
                self.gaussian() * 0.15,
            ];
            self.spawn(Kind::ItemCrack, at, m, data);
        }
    }

    fn eye_portal_ring(&mut self, b: [f64; 3]) {
        let (x, z) = (b[0] + 0.5, b[2] + 0.5);
        let mut a = 0.0_f64;
        while a < std::f64::consts::TAU {
            for k in [-5.0, -7.0] {
                let at = [x + a.cos() * 5.0, b[1] - 0.4, z + a.sin() * 5.0];
                self.spawn(Kind::Portal, at, [a.cos() * k, 0.0, a.sin() * k], 0);
            }
            a += 0.157_079_632_679_489_66;
        }
    }

    fn spawner_burst(&mut self, b: [f64; 3]) {
        for _ in 0..20 {
            let at = [0, 1, 2].map(|i| b[i] + 0.5 + (self.rand() - 0.5) * 2.0);
            self.spawn(Kind::Smoke, at, [0.0; 3], 0);
            self.spawn(Kind::Flame, at, [0.0; 3], 0);
        }
    }

    /// World effect 2002: a splash potion shatters into 100 swirls tinted by the potion `rgb`.
    pub fn splash_potion(&mut self, pos: [i32; 3], damage: i32, rgb: i32, instant: bool) {
        let b = pos.map(f64::from);
        let kind = if instant {
            Kind::InstantSpell
        } else {
            Kind::Spell
        };
        let tint = [16, 8, 0].map(|shift| (rgb >> shift & 255) as f32 / 255.0);
        self.item_shards(b, i32::from(POTION) | (damage << 16));
        for _ in 0..100 {
            let d = self.rand() * 4.0;
            let a = self.rand() * std::f64::consts::TAU;
            let m = [a.cos() * d, 0.01 + self.rand() * 0.5, a.sin() * d];
            self.spawn(
                kind,
                [b[0] + m[0] * 0.1, b[1] + 0.3, b[2] + m[2] * 0.1],
                m,
                0,
            );
            let f = 0.75 + self.rand() as f32 * 0.25;
            if let Some(p) = self.list.last_mut() {
                p.color = tint.map(|t| t * f);
                p.vel = p.vel.map(|v| v * f64::from(d as f32));
            }
        }
    }

    /// World effect 2005, `ItemDye.spawnBonemealParticles`: `count` (15 when 0) green sparkles over a block
    /// whose top is `max_y` above its base.
    pub fn bone_meal(&mut self, pos: [i32; 3], count: i32, max_y: f64) {
        let b = pos.map(f64::from);
        for _ in 0..if count == 0 { 15 } else { count } {
            let m = [0, 1, 2].map(|_| self.gaussian() * 0.02);
            let at = [
                b[0] + self.rand(),
                b[1] + self.rand() * max_y,
                b[2] + self.rand(),
            ];
            self.spawn(Kind::HappyVillager, at, m, 0);
        }
    }

    /// `EmitterParticle.tick`: 16 tries inside a unit sphere around the middle of the entity, each
    /// flying out along its offset (`magic` spawns enchant crits, else crits).
    pub fn hit_burst(&mut self, magic: bool, pos: [f64; 3], (width, height): (f32, f32)) {
        let (w, h) = (f64::from(width), f64::from(height));
        let kind = if magic { Kind::MagicCrit } else { Kind::Crit };
        for _ in 0..16 {
            let d = [0, 1, 2].map(|_| (self.rand() as f32 * 2.0 - 1.0) as f64);
            if d.iter().map(|v| v * v).sum::<f64>() > 1.0 {
                continue;
            }
            let at = [
                pos[0] + d[0] * w / 4.0,
                pos[1] + h / 2.0 + d[1] * h / 4.0,
                pos[2] + d[2] * w / 4.0,
            ];
            self.spawn(kind, at, [d[0], d[1] + 0.2, d[2]], 0);
        }
    }

    /// `EntityArrow.onUpdate` when critical: 4 crits along this tick's path from `from`, thrown back against the flight `vel`.
    pub fn arrow_crit(&mut self, from: [f64; 3], vel: [f64; 3]) {
        for i in 0..4 {
            let at = [0, 1, 2].map(|k| from[k] + vel[k] * f64::from(i) / 4.0);
            self.spawn(Kind::Crit, at, [-vel[0], -vel[1] + 0.2, -vel[2]], 0);
        }
    }

    /// `PlayerEntity.onConsumeItem` of food: `count` `ITEM_CRACK` crumbs at the mouth of the player at
    /// `feet`. `item` is `id | damage << 16`; the damage counts only for items with subtypes.
    pub fn eat_crumbs(
        &mut self,
        count: u32,
        feet: [f64; 3],
        eye: f32,
        look: (f32, f32),
        item: i32,
    ) {
        let mut rng = crate::JavaRandom::new((self.rand() * 9.0e15) as i64);
        for c in crate::crumbs::crumbs(count, feet, eye, look, &mut rng, || self.rand()) {
            self.spawn(Kind::ItemCrack, c.at, c.motion, item);
        }
    }

    /// Arrows, thrown entities and fireballs in water: 4 bubbles a quarter step behind `pos`, moving with `vel`.
    pub fn bubble_trail(&mut self, pos: [f64; 3], vel: [f64; 3]) {
        for _ in 0..4 {
            let at = [0, 1, 2].map(|k| pos[k] - vel[k] * 0.25);
            self.spawn(Kind::Bubble, at, vel, 0);
        }
    }

    /// Fireballs and primed TNT: one smoke puff half a block above `pos` every tick.
    pub fn smoke_puff(&mut self, pos: [f64; 3]) {
        self.spawn(Kind::Smoke, [pos[0], pos[1] + 0.5, pos[2]], [0.0; 3], 0);
    }

    /// `onImpact` of a snowball (61: 8 poofs), egg (62: 8 egg shards) and ender pearl (65: 32 portal specks).
    pub fn thrown_impact(&mut self, object: i8, pos: [f64; 3]) {
        match object {
            61 => (0..8).for_each(|_| self.spawn(Kind::Snowball, pos, [0.0; 3], 0)),
            62 => (0..8).for_each(|_| {
                let m = [0, 1, 2].map(|_| (self.rand() as f32 as f64 - 0.5) * 0.08);
                self.spawn(Kind::ItemCrack, pos, m, EGG_ITEM);
            }),
            65 => (0..32).for_each(|_| {
                let at = [pos[0], pos[1] + self.rand() * 2.0, pos[2]];
                let m = [self.gaussian(), 0.0, self.gaussian()];
                self.spawn(Kind::Portal, at, m, 0);
            }),
            _ => {}
        }
    }

    /// `EntityLivingBase.onDeathUpdate` at tick 20: 20 explosion puffs inside the hitbox.
    pub fn death_puff(&mut self, pos: [f64; 3], size: (f32, f32)) {
        self.mood(Kind::Explode, 20, 0.0, pos, size);
    }

    /// `EntityAnimal`/`EntityTameable`/`EntityVillager` status particles (also the death puff): `count` of `kind` in the entity box,
    /// `rise` above its feet (0.5 animals and tameables, 1.0 villagers), with gaussian drift of 0.02.
    pub fn mood(&mut self, kind: Kind, count: u32, rise: f64, pos: [f64; 3], (w, h): (f32, f32)) {
        let (w, h) = (f64::from(w), f64::from(h));
        for _ in 0..count {
            let m = [0, 1, 2].map(|_| self.gaussian() * 0.02);
            let at = [
                pos[0] + self.rand() * w * 2.0 - w,
                pos[1] + rise + self.rand() * h,
                pos[2] + self.rand() * w * 2.0 - w,
            ];
            self.spawn(kind, at, m, 0);
        }
    }

    /// `EntityBlaze.onLivingUpdate` (client): two black large smoke puffs a tick inside the hitbox, in water too.
    pub fn blaze_smoke(&mut self, pos: [f64; 3], (w, h): (f32, f32)) {
        for _ in 0..2 {
            let at = [
                pos[0] + (self.rand() - 0.5) * f64::from(w),
                pos[1] + self.rand() * f64::from(h),
                pos[2] + (self.rand() - 0.5) * f64::from(w),
            ];
            self.spawn(Kind::LargeSmoke, at, [0.0; 3], 0);
        }
    }

    /// `EntityEndermite.onLivingUpdate` (client): two portal specks a tick inside the hitbox, each drifting `((r - 0.5) * 2, -r, (r - 0.5) * 2)`.
    pub fn endermite_portal(&mut self, pos: [f64; 3], (w, h): (f32, f32)) {
        for _ in 0..2 {
            let at = [
                pos[0] + (self.rand() - 0.5) * f64::from(w),
                pos[1] + self.rand() * f64::from(h),
                pos[2] + (self.rand() - 0.5) * f64::from(w),
            ];
            let motion = [
                (self.rand() - 0.5) * 2.0,
                -self.rand(),
                (self.rand() - 0.5) * 2.0,
            ];
            self.spawn(Kind::Portal, at, motion, 0);
        }
    }

    /// `EntityWitch.handleStatusUpdate(15)`: 10 to 44 witch specks, gaussian 0.13 around a point half a block above the head.
    pub fn witch_magic(&mut self, pos: [f64; 3], (_, h): (f32, f32)) {
        for _ in 0..(self.rand() * 35.0) as u32 + 10 {
            let at = [
                pos[0] + self.gaussian() * 0.13,
                pos[1] + f64::from(h) + 0.5 + self.gaussian() * 0.13,
                pos[2] + self.gaussian() * 0.13,
            ];
            self.spawn(Kind::WitchMagic, at, [0.0; 3], 0);
        }
    }

    /// `EntityWither.onLivingUpdate`: smoke around each of the three heads, a spell swirl at a head one tick in four
    /// at half health, and three swirls around the body while the spawn charge runs. `World.addParticle` drops
    /// what is more than 16 blocks from the camera.
    pub fn wither(&mut self, pos: [f64; 3], body_yaw: f32, half: bool, invul: bool) {
        for head in 0..3 {
            let at = if head == 0 {
                [pos[0], pos[1] + 3.0, pos[2]]
            } else {
                let f = (body_yaw + (180 * (head - 1)) as f32) / 180.0 * std::f32::consts::PI;
                [
                    pos[0] + f64::from(f.cos()) * 1.3,
                    pos[1] + 2.2,
                    pos[2] + f64::from(f.sin()) * 1.3,
                ]
            };
            let around = |s: &mut Self| at.map(|v| v + s.gaussian() * f64::from(0.3_f32));
            let p = around(self);
            self.spawn_near(Kind::Smoke, p, [0.0; 3]);
            if half && (self.rand() * 4.0) as u32 == 0 {
                let p = around(self);
                self.spawn_near(
                    Kind::MobSpell,
                    p,
                    [f64::from(0.7_f32), f64::from(0.7_f32), 0.5],
                );
            }
        }
        if invul {
            for _ in 0..3 {
                let p = [
                    pos[0] + self.gaussian(),
                    pos[1] + f64::from((self.rand() as f32) * 3.3),
                    pos[2] + self.gaussian(),
                ];
                self.spawn_near(
                    Kind::MobSpell,
                    p,
                    [f64::from(0.7_f32), f64::from(0.7_f32), f64::from(0.9_f32)],
                );
            }
        }
    }

    /// `spawn` unless the camera is more than 16 blocks away (`WorldRenderer.tryAddParticle`).
    fn spawn_near(&mut self, kind: Kind, pos: [f64; 3], motion: [f64; 3]) {
        let far = self
            .viewer
            .is_some_and(|v| (0..3).map(|i| (pos[i] - v[i]).powi(2)).sum::<f64>() > 256.0);
        if !far {
            self.spawn(kind, pos, motion, 0);
        }
    }

    /// `Entity.doSprintingEffect`: one shard of the block `state` under a sprinting entity,
    /// thrown against its motion `vel`.
    pub fn sprint_dust(&mut self, pos: [f64; 3], vel: [f64; 3], width: f32, state: u16) {
        let w = f64::from(width);
        let at = [
            pos[0] + (self.rand() - 0.5) * w,
            pos[1] + 0.1,
            pos[2] + (self.rand() - 0.5) * w,
        ];
        let m = [-vel[0] * 4.0, 1.5, -vel[2] * 4.0];
        self.spawn(Kind::BlockCrack, at, m, i32::from(state));
    }
    /// `EffectRenderer.addBlockDestroyEffects`: 4x4x4 shards flying out of the broken block. `biome_at(x, z)` is the
    /// biome id of a column, for the colour `colorMultiplier` gives the shards.
    pub fn break_block(
        &mut self,
        [x, y, z]: [i32; 3],
        state: u16,
        biome_at: impl Fn(i32, i32) -> u8,
    ) {
        let site = shard::Site::new([x, y, z], biome_at);
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    let c = [
                        f64::from(x) + (f64::from(i) + 0.5) / 4.0,
                        f64::from(y) + (f64::from(j) + 0.5) / 4.0,
                        f64::from(z) + (f64::from(k) + 0.5) / 4.0,
                    ];
                    let m = [
                        c[0] - f64::from(x) - 0.5,
                        c[1] - f64::from(y) - 0.5,
                        c[2] - f64::from(z) - 0.5,
                    ];
                    self.spawn(Kind::BlockCrack, c, m, i32::from(state));
                    self.shade_last(site);
                }
            }
        }
    }

    /// `EffectRenderer.addBlockHitEffects`: one shard on the hit `face` (0 down .. 5 east) while mining.
    /// `bounds` is the block's `[min x, y, z, max x, y, z]` inside its cell, as vanilla `getMinX()`..`getMaxZ()`.
    pub fn dig_hit(
        &mut self,
        [x, y, z]: [i32; 3],
        face: u8,
        state: u16,
        bounds: [f64; 6],
        biome_at: impl Fn(i32, i32) -> u8,
    ) {
        let o = [x, y, z].map(f64::from);
        // Vanilla `float f = 0.1F` widened to double.
        let e = f64::from(0.1_f32);
        let mut c = [0, 1, 2]
            .map(|i| o[i] + self.rand() * (bounds[i + 3] - bounds[i] - e * 2.0) + e + bounds[i]);
        match face {
            0 => c[1] = o[1] + bounds[1] - e,
            1 => c[1] = o[1] + bounds[4] + e,
            2 => c[2] = o[2] + bounds[2] - e,
            3 => c[2] = o[2] + bounds[5] + e,
            4 => c[0] = o[0] + bounds[0] - e,
            _ => c[0] = o[0] + bounds[3] + e,
        }
        self.spawn(Kind::BlockCrack, c, [0.0; 3], i32::from(state));
        self.shade_last(shard::Site::new([x, y, z], biome_at));
        if let Some(p) = self.list.last_mut() {
            // `multiplyVelocity(0.2)` keeps the 0.1 upward offset; `multiplySize(0.6)` also shrinks the box.
            p.vel = [p.vel[0] * 0.2, (p.vel[1] - 0.1) * 0.2 + 0.1, p.vel[2] * 0.2];
            p.scale *= 0.6;
            p.half = 0.06;
        }
    }

    /// One 20 Hz tick (`EntityFX.onUpdate`); `block(x, y, z)` is the block state at that cell.
    pub fn tick(&mut self, block: impl Fn(i32, i32, i32) -> u16) {
        let mut list = std::mem::take(&mut self.list);
        let mut spawned = Vec::new();
        list.retain_mut(|p| self.tick_one(p, &block, &mut spawned));
        self.list = list;
        self.tick_starters();
        for p in std::mem::take(&mut self.born) {
            self.push(p);
        }
        // `EffectRenderer.updateEffectLayer` walks lists that `addEffect` grows, and layer 3 (large explosions) comes
        // after the emitters' layer 0: what a particle emits ticks once in the same pass.
        let mut later = Vec::new();
        for (kind, pos, motion) in spawned {
            if let Some(mut p) = self.make(kind, pos, motion, 0) {
                if self.tick_one(&mut p, &block, &mut later) {
                    self.push(p);
                }
            }
        }
        for (kind, pos, motion) in later {
            self.spawn(kind, pos, motion, 0);
        }
    }

    /// `EntityCloudFX.onUpdate`: within 2 blocks of the player, a cloud above his feet is pulled down to them
    /// and takes on his vertical motion (`getClosestPlayerToEntity(this, 2.0)`).
    fn cloud_pull(&self, p: &mut Particle) {
        let Some(v) = self.viewer else { return };
        if (0..3).map(|i| (v[i] - p.pos[i]).powi(2)).sum::<f64>() < 4.0 && p.pos[1] > v[1] {
            p.pos[1] += (v[1] - p.pos[1]) * 0.2;
            p.vel[1] += (self.viewer_vy - p.vel[1]) * 0.2;
        }
    }

    /// Ticks one particle; false removes it. `spawned` collects what the particle emits.
    fn tick_one(
        &mut self,
        p: &mut Particle,
        block: &impl Fn(i32, i32, i32) -> u16,
        spawned: &mut Vec<(Kind, [f64; 3], [f64; 3])>,
    ) -> bool {
        p.prev = p.pos;
        if let Some(alive) = self.tick_special(p, block, spawned) {
            return alive;
        }
        if p.age >= p.max_age {
            return false;
        }
        p.age += 1;
        move_generic(p, &|x, y, z| crate::is_solid(block(x, y, z)));
        if p.behavior == Behavior::Cloud {
            self.cloud_pull(p);
        }
        if p.on_ground {
            p.vel[0] *= f64::from(0.7_f32);
            p.vel[2] *= f64::from(0.7_f32);
        }
        if p.behavior == Behavior::Spark {
            self.spark_trail(p);
        }
        true
    }

    /// The tail of `Spark.tick`: a trailing spark every other tick of the first half of its life.
    fn spark_trail(&mut self, p: &Particle) {
        if !p.trail || p.age >= p.max_age / 2 || !(p.age + p.max_age).is_multiple_of(2) {
            return;
        }
        let mut t = self.spark(p.pos, [0.0; 3]);
        t.color = p.color;
        t.age = t.max_age / 2;
        t.fade = p.fade;
        t.flicker = p.flicker;
        self.born.push(t);
    }

    /// Behaviors with their own lifetime rule; `None` for those that use the generic age check.
    fn tick_special(
        &mut self,
        p: &mut Particle,
        block: &impl Fn(i32, i32, i32) -> u16,
        spawned: &mut Vec<(Kind, [f64; 3], [f64; 3])>,
    ) -> Option<bool> {
        Some(match p.behavior {
            Behavior::Portal => {
                // No collision: the position follows a curve of age/lifetime and `y` rises by `1 - t`.
                let t = p.age as f32 / p.max_age as f32;
                let f = f64::from(1.0 - (-t + t * t * 2.0));
                p.pos = [
                    p.origin[0] + p.vel[0] * f,
                    p.origin[1] + p.vel[1] * f + f64::from(1.0 - t),
                    p.origin[2] + p.vel[2] * f,
                ];
                let alive = p.age < p.max_age;
                p.age += 1;
                alive
            }
            Behavior::LargeExplosion => {
                p.age += 1;
                p.age < p.max_age
            }
            Behavior::HugeEmitter => {
                if p.age >= p.max_age {
                    return Some(false);
                }
                for _ in 0..6 {
                    let at = [0, 1, 2].map(|i| p.pos[i] + (self.rand() - self.rand()) * 4.0);
                    let t = f64::from(p.age as f32 / p.max_age as f32);
                    spawned.push((Kind::LargeExplode, at, [t, 0.0, 0.0]));
                }
                p.age += 1;
                true
            }
            Behavior::Suspend | Behavior::SuspendWater => {
                p.pos = [0, 1, 2].map(|i| p.pos[i] + p.vel[i]);
                p.vel = p.vel.map(|v| v * 0.99);
                let c = p.pos.map(|v| v.floor() as i32);
                let wet = p.behavior == Behavior::Suspend || is_water(block(c[0], c[1], c[2]));
                let alive = wet && p.age < p.max_age;
                p.age += 1;
                alive
            }
            Behavior::Enchant => {
                let f = 1.0 - p.age as f32 / p.max_age as f32;
                let g = (1.0 - f) * (1.0 - f);
                let g = g * g;
                p.pos = [
                    p.origin[0] + p.vel[0] * f64::from(f),
                    p.origin[1] + p.vel[1] * f64::from(f) - f64::from(g * 1.2),
                    p.origin[2] + p.vel[2] * f64::from(f),
                ];
                let alive = p.age < p.max_age;
                p.age += 1;
                alive
            }
            Behavior::Lava | Behavior::Bubble | Behavior::Wake => self.tick_fx(p, block, spawned),
            Behavior::DripWater | Behavior::DripLava => tick_drip(p, block, spawned),
            Behavior::Rain => self.tick_rain(p, block),
            _ => return None,
        })
    }

    /// `RainSplashParticle.onUpdate`: gravity is subtracted whole, and a landed drop dies half the time.
    fn tick_rain(&mut self, p: &mut Particle, block: &impl Fn(i32, i32, i32) -> u16) -> bool {
        let solid = |x, y, z| crate::is_solid(block(x, y, z));
        p.vel[1] -= p.gravity;
        step(p, &solid);
        p.vel = p.vel.map(|v| v * f64::from(0.98_f32));
        let mut dead = p.age >= p.max_age;
        p.age += 1;
        if p.on_ground {
            dead |= self.rand() < 0.5;
            p.vel[0] *= f64::from(0.7_f32);
            p.vel[2] *= f64::from(0.7_f32);
        }
        !(dead || buried(block, p.pos, true))
    }

    /// Camera-facing quads for all live particles; `partial` is the tick fraction in `0..1`. `light` is
    /// `[sky, block]` (`0..=1`) in the block at a position, 0 when its chunk is not loaded (`Renderer::light_at`).
    #[allow(
        clippy::too_many_arguments,
        reason = "camera yaw, pitch, position, eye and light are all per-frame inputs"
    )]
    pub fn vertices(
        &self,
        atlas: &Atlas,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_pos: [f64; 3],
        viewer: ([f64; 3], [f32; 3]),
        partial: f32,
        light: impl Fn([f64; 3]) -> [f32; 2],
    ) -> Quads {
        let (right, up) = basis(cam_yaw, cam_pitch);
        let mut out = Quads::default();
        for p in &self.list {
            if p.behavior == Behavior::HugeEmitter || hidden_flicker(p) {
                continue;
            }
            // `Overlay.render`: the alpha falls with the age; the size rises and falls like a sine.
            let flash;
            let p = if p.behavior == Behavior::Overlay {
                flash = Particle {
                    alpha: 0.6 - (p.age as f32 + partial - 1.0) * 0.25 * 0.5,
                    ..*p
                };
                &flash
            } else {
                p
            };
            let shaded = shard::shaded(p, &atlas.colormaps);
            let p = shaded.as_ref().unwrap_or(p);
            let t = f64::from(partial);
            let c = [0, 1, 2].map(|i| (p.prev[i] + (p.pos[i] - p.prev[i]) * t - cam_pos[i]) as f32);
            if let Sprite::Appearance { tail } = p.sprite {
                // The entity is made by the first update, so the first frame draws nothing.
                if p.age >= 1 {
                    out.curses.push(Curse {
                        progress: (p.age as f32 + partial) / guardian::LIFETIME as f32,
                        tail,
                        partial,
                        view: [viewer.1[0], viewer.1[1]],
                        eye_height: viewer.1[2],
                        target: viewer.0,
                        origin: [0, 1, 2].map(|i| (viewer.0[i] - cam_pos[i]) as f32),
                    });
                }
                continue;
            }
            let Some((layer, uv)) = sprite_uv(p, atlas, partial) else {
                continue;
            };
            let layers = out.layers(p.depth);
            if let Layer::Footprint = layer {
                push_footprint(&mut layers.footprint, p, partial, c, light(p.pos));
                continue;
            }
            let target = layers.target(layer);
            let scale = render_scale(p, partial);
            if scale <= 0.0 {
                continue;
            }
            push_quad(
                target,
                p,
                scale,
                c,
                uv,
                right,
                up,
                particle_light(p, partial, &light),
            );
        }
        out
    }
}

#[derive(Clone, Copy)]
enum Layer {
    Block,
    Sheet,
    Explosion,
    Footprint,
    Item((i16, i16)),
}

/// The colors, flags and origin shared by the sparks of one explosion.
struct Shell<'a> {
    colors: &'a [i32],
    fade: &'a [i32],
    trail: bool,
    flicker: bool,
    pos: [f64; 3],
}

/// `Spark.setColor(int)`: a packed `0xRRGGBB` as three floats.
fn rgb(c: i32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((c >> shift) & 255) as f32 / 255.0)
}

/// The star outline of `Starter` (type 2).
const STAR: [[f64; 2]; 6] = [
    [0.0, 1.0],
    [0.3455, 0.309],
    [0.9511, 0.309],
    [0.379_591_836_734_693_9, -0.126_530_612_244_897_95],
    [0.612_244_897_959_183_7, -0.804_081_632_653_061_2],
    [0.0, -0.359_183_673_469_387_73],
];

/// The creeper-face outline of `Starter` (type 3).
const CREEPER: [[f64; 2]; 12] = [
    [0.0, 0.2],
    [0.2, 0.2],
    [0.2, 0.6],
    [0.6, 0.6],
    [0.6, 0.2],
    [0.2, 0.2],
    [0.2, 0.0],
    [0.4, 0.0],
    [0.4, -0.6],
    [0.2, -0.6],
    [0.2, -0.4],
    [0.0, -0.4],
];

/// `Spark.render`: a flickering spark skips every other third of the second part of its life.
fn hidden_flicker(p: &Particle) -> bool {
    p.flicker && p.age >= p.max_age / 3 && !((p.age + p.max_age) / 3).is_multiple_of(2)
}

/// Particle size at draw time: smoke, redstone, crit, note and heart grow in over the first 1/32 of their
/// life, portal particles follow `1 - (1 - t)^2`, flames shrink to half and lava pops to nothing.
fn render_scale(p: &Particle, partial: f32) -> f32 {
    let t = (p.age as f32 + partial) / p.max_age.max(1) as f32;
    match p.behavior {
        Behavior::Smoke
        | Behavior::Cloud
        | Behavior::RedDust
        | Behavior::Crit
        | Behavior::Snow
        | Behavior::Drift => p.init_scale * (t * 32.0).clamp(0.0, 1.0),
        Behavior::Flame => p.init_scale * (1.0 - t * t * 0.5),
        Behavior::Lava => p.init_scale * (1.0 - t * t),
        Behavior::Portal => p.init_scale * (1.0 - (1.0 - t) * (1.0 - t)),
        // The flash is `7.1 * sin(..)` blocks from its centre; a quad is `0.1 * scale` from it.
        Behavior::Overlay => {
            71.0 * ((p.age as f32 + partial - 1.0) * 0.25 * std::f32::consts::PI).sin()
        }
        _ => p.scale,
    }
}

/// `getLightLevel` of the particle classes as `[sky, block]` in `0..=1` (a packed lightmap coordinate / 240).
fn particle_light(p: &Particle, partial: f32, light: &impl Fn([f64; 3]) -> [f32; 2]) -> [f32; 2] {
    // `Entity.getLightLevel`: the block at eye height, 0.85 of the box height (particle boxes are square).
    let own = || light([p.pos[0], p.pos[1] + p.half * 1.7, p.pos[2]]);
    match (p.behavior, p.sprite) {
        // `FireworksParticles.Spark`: 0xF000F0.
        (Behavior::Spark, _) => [1.0, 1.0],
        // `LargeExplosionParticle` 0xF0F0 and lava `LiquidDripParticle` 257: full block light, no sky light.
        (Behavior::LargeExplosion | Behavior::DripLava, _) => [0.0, 1.0],
        // `PortalParticle`, `EnchantingParticle`: sky light rises by (age/lifetime)^4.
        (Behavior::Portal | Behavior::Enchant, _) => {
            let t = (p.age as f32 / p.max_age.max(1) as f32).powi(4);
            let [s, b] = own();
            [(s + t).min(1.0), b]
        }
        // `FlameParticle` (tile 48): block light rises over its life.
        (_, Sprite::Sheet { base: 48, .. }) => {
            let t = ((p.age as f32 + partial) / p.max_age.max(1) as f32).clamp(0.0, 1.0);
            let [s, b] = own();
            [s, (b + t).min(1.0)]
        }
        // `LavaParticle` (tile 49): full block light.
        (_, Sprite::Sheet { base: 49, .. }) => [own()[0], 1.0],
        // `BlockParticle`: a dark spot takes the light of the source block.
        // shortcut: the source is the spawn cell; vanilla uses the hit block for `dig_hit`, which only differs when it is lit.
        (_, Sprite::Block { .. }) => match own() {
            [0.0, 0.0] => light(p.origin),
            l => l,
        },
        _ => own(),
    }
}

/// Which texture the sprite samples, and its two corner uvs; `None` when nothing is drawn.
fn sprite_uv(p: &Particle, atlas: &Atlas, partial: f32) -> Option<(Layer, [[f32; 2]; 2])> {
    Some(match p.sprite {
        Sprite::Block { state, jitter, .. } => {
            let name = crate::blocks::particle_tex(state);
            let a = atlas.uv(name, [jitter[0] / 4.0, jitter[1] / 4.0]);
            let b = atlas.uv(name, [(jitter[0] + 1.0) / 4.0, (jitter[1] + 1.0) / 4.0]);
            (Layer::Block, [a, b])
        }
        Sprite::Sheet { base, anim } => {
            let frame = 7u32.saturating_sub(p.age * 8 / p.max_age.max(1));
            let tile = base + if anim { frame } else { 0 };
            let (u, v) = ((tile % 16) as f32 / 16.0, (tile / 16) as f32 / 16.0);
            (Layer::Sheet, [[u, v], [u + 1.0 / 16.0, v + 1.0 / 16.0]])
        }
        Sprite::Item {
            id,
            damage,
            quarter,
        } => {
            let (a, b) = match quarter {
                Some([j, k]) => ([j / 4.0, k / 4.0], [(j + 1.0) / 4.0, (k + 1.0) / 4.0]),
                None => ([0.0, 0.0], [1.0, 1.0]),
            };
            (Layer::Item((id, damage)), [a, b])
        }
        Sprite::Footprint => (Layer::Footprint, [[0.0, 0.0], [1.0, 1.0]]),
        Sprite::Appearance { .. } => return None,
        Sprite::Flash => (Layer::Sheet, [[0.25, 0.125], [0.5, 0.375]]),
        Sprite::Explosion => {
            // `LargeExplosionParticle`: 4x4 frames over its life; the quad is mirrored in u.
            let n = ((p.age as f32 + partial) * 15.0 / p.max_age as f32) as u32;
            if n > 15 {
                return None;
            }
            let (u, v) = ((n % 4) as f32 / 4.0, (n / 4) as f32 / 4.0);
            (Layer::Explosion, [[u + 0.24975, v], [u, v + 0.24975]])
        }
    })
}

/// The quads that sample item `key`'s icon, appended to its group.
fn item_quads(groups: &mut Vec<((i16, i16), Vec<Vertex>)>, key: (i16, i16)) -> &mut Vec<Vertex> {
    let i = groups.iter().position(|g| g.0 == key).unwrap_or_else(|| {
        groups.push((key, Vec::new()));
        groups.len() - 1
    });
    &mut groups[i].1
}

/// `FootstepParticle.render`: a flat 0.25 block square that fades out over its life, shaded by the light at it
/// (`World.getBrightness`).
fn push_footprint(
    target: &mut Vec<Vertex>,
    p: &Particle,
    partial: f32,
    c: [f32; 3],
    light: [f32; 2],
) {
    // The quad faces up and vanilla draws it with back faces culled: from at or below its plane it is not seen.
    if c[1] >= 0.0 {
        return;
    }
    let t = (p.age as f32 + partial) / FOOTPRINT_LIFE as f32;
    let alpha = (2.0 - t * t * 2.0).min(1.0) * 0.2;
    let color = [1.0, 1.0, 1.0, alpha];
    for (dx, dz, u, v) in [
        (-1.0, 1.0, 0.0, 1.0),
        (1.0, 1.0, 1.0, 1.0),
        (1.0, -1.0, 1.0, 0.0),
        (-1.0, -1.0, 0.0, 0.0),
    ] {
        target.push(Vertex {
            pos: [c[0] + dx * 0.125, c[1], c[2] + dz * 0.125],
            uv: [u, v],
            color,
            light,
        });
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the camera axes and particle attributes vary independently"
)]
fn push_quad(
    target: &mut Vec<Vertex>,
    p: &Particle,
    scale: f32,
    c: [f32; 3],
    uv: [[f32; 2]; 2],
    right: [f32; 3],
    up: [f32; 3],
    light: [f32; 2],
) {
    let half = 0.1 * scale;
    // `BufferBuilder.color(float..)` casts each channel to an int and stores its low byte, so a channel
    // outside 0..1 wraps (a tiny negative one becomes almost 255) instead of clamping.
    let wrap = |c: f32| f32::from((c * 255.0) as i32 as u8) / 255.0;
    // Lava drips ask the light map for block light 257 (> 255). The light map texture is `GL_CLAMP` with a black
    // border and linear filtering, so that coordinate blends the lit edge texel half-and-half with the transparent
    // black border: the colour and the alpha both halve (the real client draws a half-clear drop).
    let dim = if p.behavior == Behavior::DripLava {
        0.5
    } else {
        1.0
    };
    let color = [
        wrap(p.color[0]) * dim,
        wrap(p.color[1]) * dim,
        wrap(p.color[2]) * dim,
        wrap(p.alpha) * dim,
    ];
    for (dx, dy, u, v) in [
        (-1.0, -1.0, 0, 1),
        (1.0, -1.0, 1, 1),
        (1.0, 1.0, 1, 0),
        (-1.0, 1.0, 0, 0),
    ] {
        let pos = [0, 1, 2].map(|i| c[i] + (right[i] * dx + up[i] * dy) * half);
        target.push(Vertex {
            pos,
            uv: [uv[u][0], uv[v][1]],
            color,
            light,
        });
    }
}

/// The per-behavior motion of one tick (`onUpdate` after the age check).
fn move_generic(p: &mut Particle, solid: &impl Fn(i32, i32, i32) -> bool) {
    match p.behavior {
        Behavior::Smoke | Behavior::Explosion => {
            p.vel[1] += 0.004;
            step(p, solid);
            let drag = if p.behavior == Behavior::Smoke {
                creep_on_floor(p);
                0.96_f32
            } else {
                0.9_f32
            };
            p.vel = p.vel.map(|v| v * f64::from(drag));
        }
        Behavior::Cloud => {
            step(p, solid);
            p.vel = p.vel.map(|v| v * f64::from(0.96_f32));
        }
        Behavior::RedDust => {
            step(p, solid);
            creep_on_floor(p);
            p.vel = p.vel.map(|v| v * f64::from(0.96_f32));
        }
        Behavior::Spell => {
            p.vel[1] += 0.004;
            step(p, solid);
            creep_on_floor(p);
            p.vel = p.vel.map(|v| v * f64::from(0.96_f32));
        }
        Behavior::Snow => {
            p.vel[1] -= 0.03;
            step(p, solid);
            p.vel = p.vel.map(|v| v * f64::from(0.99_f32));
        }
        Behavior::Spark => {
            if p.age > p.max_age / 2 {
                p.alpha = 1.0 - (p.age - p.max_age / 2) as f32 / p.max_age as f32;
            }
            if let (true, Some(fade)) = (p.age > p.max_age / 2, p.fade) {
                for (c, f) in p.color.iter_mut().zip(fade) {
                    *c += (f - *c) * 0.2;
                }
            }
            p.vel[1] -= 0.004;
            step(p, solid);
            p.vel = p.vel.map(|v| v * f64::from(0.91_f32));
        }
        Behavior::Crit => {
            step(p, solid);
            p.color[1] = (f64::from(p.color[1]) * 0.96) as f32;
            p.color[2] = (f64::from(p.color[2]) * 0.9) as f32;
            p.vel = p.vel.map(|v| v * f64::from(0.7_f32));
            p.vel[1] -= f64::from(0.02_f32);
        }
        Behavior::Flame | Behavior::Drift => fx::move_fx(p, solid),
        _ => {
            p.vel[1] -= 0.04 * p.gravity;
            step(p, solid);
            p.vel = p.vel.map(|v| v * p.drag);
        }
    }
}

/// A particle that did not move vertically (it hit a floor or ceiling) speeds up sideways by 1.1.
fn creep_on_floor(p: &mut Particle) {
    if p.pos[1] == p.prev[1] {
        p.vel[0] *= 1.1;
        p.vel[2] *= 1.1;
    }
}

/// `LiquidDripParticle.onUpdate`: it hangs for 40 ticks, then falls; water splashes on the ground,
/// lava stays as a puddle tile. `leakTime` is `40 - age`.
fn tick_drip(
    p: &mut Particle,
    block: &impl Fn(i32, i32, i32) -> u16,
    spawned: &mut Vec<(Kind, [f64; 3], [f64; 3])>,
) -> bool {
    let solid = |x, y, z| crate::is_solid(block(x, y, z));
    let water = p.behavior == Behavior::DripWater;
    let age = p.age as i32;
    p.color = if water {
        [0.2, 0.3, 1.0]
    } else {
        [1.0, 16.0 / (age + 16) as f32, 4.0 / (age + 8) as f32]
    };
    if age == 0 {
        // `setSize(0.01, 0.01)` keeps the box's min corner, which was `0.1` below the centre, so the first
        // `moveEntity` recentres `posX` and `posZ` on the shrunk box: `0.1 - 0.01 / 2` toward -x and -z.
        p.pos[0] -= 0.095;
        p.pos[2] -= 0.095;
    }
    p.vel[1] -= p.gravity;
    let tile = if age < 40 {
        p.vel = p.vel.map(|v| v * 0.02);
        113
    } else {
        112
    };
    p.sprite = Sprite::Sheet {
        base: tile,
        anim: false,
    };
    step(p, &solid);
    p.vel = p.vel.map(|v| v * f64::from(0.98_f32));
    let mut dead = p.age >= p.max_age;
    p.age += 1;
    if p.on_ground {
        if water {
            dead = true;
            spawned.push((Kind::Splash, p.pos, [0.0; 3]));
        } else {
            p.sprite = Sprite::Sheet {
                base: 114,
                anim: false,
            };
        }
        p.vel[0] *= f64::from(0.7_f32);
        p.vel[2] *= f64::from(0.7_f32);
    }
    !(dead || buried(block, p.pos, false))
}

fn is_water(state: u16) -> bool {
    matches!(state >> 4, 8 | 9)
}

/// Whether the cell holding `pos` has a liquid surface or solid top above `pos` (`LiquidBlock.getHeightLoss`;
/// rain splashes use the block's real top, drips the full cell).
fn buried(block: &impl Fn(i32, i32, i32) -> u16, pos: [f64; 3], real_top: bool) -> bool {
    let c = pos.map(|v| v.floor() as i32);
    let state = block(c[0], c[1], c[2]);
    let top = if matches!(state >> 4, 8..=11) {
        let level = state & 15;
        1.0 - f64::from(if level >= 8 { 1 } else { level + 1 }) / 9.0
    } else if !crate::blocks::material_solid(state) {
        return false;
    } else if real_top {
        let at = |p: [i32; 3]| block(p[0], p[1], p[2]);
        world::dig::selection_box(&at, c).map_or(1.0, |b| b[4])
    } else {
        1.0
    };
    pos[1] < f64::from(c[1]) + top
}

/// Screen-right and screen-up world vectors for vanilla yaw/pitch degrees.
fn basis(yaw: f32, pitch: f32) -> ([f32; 3], [f32; 3]) {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    let f = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
    let r = {
        let r = [-f[2], 0.0, f[0]];
        let l = (r[0] * r[0] + r[2] * r[2]).sqrt().max(1e-6);
        [r[0] / l, 0.0, r[2] / l]
    };
    let u = [
        r[1] * f[2] - r[2] * f[1],
        r[2] * f[0] - r[0] * f[2],
        r[0] * f[1] - r[1] * f[0],
    ];
    (r, u)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explosion(shape: i8) -> FireworkExplosion {
        FireworkExplosion {
            shape,
            colors: vec![0xFF0000],
            ..FireworkExplosion::default()
        }
    }

    /// Sparks one `Starter` with a single `shape` explosion has made after its first tick.
    fn sparks(shape: i8) -> usize {
        let mut ps = Particles::new();
        ps.firework([0.0, 64.0, 0.0], [0.0; 3], vec![explosion(shape)]);
        ps.tick(|_, _, _| 0);
        ps.list
            .iter()
            .filter(|p| p.behavior == Behavior::Spark)
            .count()
    }

    #[test]
    fn grass_block_dust_samples_the_dirt_texture() {
        // Vanilla `grass_normal` model: `"particle": "blocks/dirt"`, not the grass side.
        let mut atlas = Atlas::flat();
        atlas.textured = true;
        atlas.width = 16 * atlas.tile;
        atlas.height = 16 * atlas.tile;
        atlas.cells.insert("dirt".into(), 1);
        atlas.cells.insert("grass_side".into(), 2);
        let mut ps = Particles::new();
        ps.sprint_dust([0.0; 3], [1.0, 0.0, 0.0], 0.6, 2 << 4);
        let mut p = ps.list[0];
        let Sprite::Block { jitter, .. } = &mut p.sprite else {
            unreachable!()
        };
        *jitter = [1.0, 2.0];
        let (_, [a, _]) = sprite_uv(&p, &atlas, 0.0).unwrap();
        assert_eq!(a, atlas.uv("dirt", [0.25, 0.5]));
        assert_ne!(a, atlas.uv("grass_side", [0.25, 0.5]));
    }

    #[test]
    fn firework_shapes_make_the_vanilla_spark_counts() {
        // `createBall`: the (2n+1)^3 cube keeps only its shell, 98 for n = 2 and 386 for n = 4.
        assert_eq!(sparks(0), 98);
        assert_eq!(sparks(1), 386);
        // `createShape`: the first point, then 3 turns of 4 steps and 2 sides per outline segment.
        assert_eq!(sparks(2), 121);
        assert_eq!(sparks(3), 1 + 3 * 11 * 4 * 2);
        assert_eq!(sparks(4), 70);
    }

    #[test]
    fn a_firework_blast_flashes_sounds_and_ends_after_its_lifetime() {
        let mut ps = Particles::new();
        let all = [explosion(0), explosion(0), explosion(0)];
        ps.firework([0.0, 64.0, 0.0], [0.0; 3], all.to_vec());
        ps.set_viewer([1.0, 64.0, 0.0], 0.0);
        ps.tick(|_, _, _| 0);
        assert_eq!(ps.take_sounds()[0].name, "fireworks.largeBlast");
        assert_eq!(
            ps.list
                .iter()
                .filter(|p| p.behavior == Behavior::Overlay)
                .count(),
            1
        );
        // 3 explosions last 5 ticks; one more tick and the starter is gone.
        for _ in 0..5 {
            ps.tick(|_, _, _| 0);
        }
        assert!(ps.starters.is_empty());
        let mut far = Particles::new();
        far.firework([100.0, 64.0, 0.0], [0.0; 3], vec![explosion(0)]);
        far.set_viewer([0.0, 64.0, 0.0], 0.0);
        far.tick(|_, _, _| 0);
        assert_eq!(far.take_sounds()[0].name, "fireworks.blast_far");
    }

    #[test]
    fn a_flickering_firework_twinkles_when_it_ends() {
        let mut ps = Particles::new();
        let flicker = FireworkExplosion {
            flicker: true,
            ..explosion(0)
        };
        ps.firework([0.0, 64.0, 0.0], [0.0; 3], vec![flicker]);
        ps.set_viewer([0.0, 64.0, 0.0], 0.0);
        ps.tick(|_, _, _| 0);
        ps.take_sounds();
        // Lifetime 1 * 2 - 1 + 15 = 16, so the starter ends on the 17th tick.
        for _ in 0..15 {
            ps.tick(|_, _, _| 0);
        }
        assert!(ps.take_sounds().is_empty());
        ps.tick(|_, _, _| 0);
        assert_eq!(ps.take_sounds()[0].name, "fireworks.twinkle");
    }

    #[test]
    fn a_trail_spark_leaves_one_spark_every_other_tick_of_its_first_half() {
        let mut ps = Particles::new();
        let mut p = ps.spark([0.0, 64.0, 0.0], [0.0; 3]);
        p.trail = true;
        p.max_age = 50;
        ps.push(p);
        for _ in 0..24 {
            ps.tick(|_, _, _| 0);
        }
        // Ticks 2, 4, .. 24 (age + 50 even and age < 25) each add a trailing spark that does not trail.
        let trail = ps.list.iter().filter(|p| !p.trail).count();
        assert_eq!(trail, 12);
    }

    #[test]
    fn a_critical_arrow_spawns_four_crits_a_tick() {
        let mut ps = Particles::new();
        ps.arrow_crit([0.0, 64.0, 0.0], [1.0, 0.0, 0.0]);
        assert_eq!(ps.len(), 4);
    }

    #[test]
    fn an_ender_pearl_impact_makes_32_portal_specks() {
        let mut ps = Particles::new();
        ps.thrown_impact(65, [0.0; 3]);
        assert_eq!(ps.len(), 32);
    }

    #[test]
    fn break_block_spawns_64_shards_that_fall_and_expire() {
        let mut ps = Particles::new();
        ps.break_block([0, 10, 0], 1 << 4, |_, _| 1);
        assert_eq!(ps.len(), 64);
        for _ in 0..200 {
            ps.tick(|_, y, _| if y < 5 { 16 } else { 0 });
        }
        assert!(ps.is_empty());
    }
    #[test]
    fn blaze_smoke_is_two_large_puffs_inside_the_hitbox() {
        let mut ps = Particles::new();
        ps.blaze_smoke([10.0, 64.0, -5.0], (0.6, 1.8));
        assert_eq!(ps.len(), 2);
        for p in &ps.list {
            assert!((p.pos[0] - 10.0).abs() <= 0.3 && (p.pos[2] + 5.0).abs() <= 0.3);
            assert!((64.0..=65.8).contains(&p.pos[1]));
        }
    }

    #[test]
    fn endermite_portal_is_two_portal_specks_inside_the_hitbox() {
        let mut ps = Particles::new();
        ps.endermite_portal([10.0, 64.0, -5.0], (0.4, 0.3));
        assert_eq!(ps.len(), 2);
        for p in &ps.list {
            assert!(p.behavior == Behavior::Portal);
            assert!((p.pos[0] - 10.0).abs() <= 0.2 && (64.0..=64.3).contains(&p.pos[1]));
        }
    }

    #[test]
    fn hit_burst_spawns_near_the_entity_and_death_puff_makes_20() {
        let mut ps = Particles::new();
        ps.hit_burst(false, [0.0; 3], (0.6, 1.8));
        assert!(!ps.is_empty() && ps.len() <= 16);
        assert!(ps
            .list
            .iter()
            .all(|p| p.pos[0].abs() <= 0.5 && (p.pos[1] - 0.9).abs() <= 1.2));
        let mut ps = Particles::new();
        ps.death_puff([0.0; 3], (0.6, 1.8));
        assert_eq!(ps.len(), 20);
    }

    #[test]
    fn sprint_dust_spawns_one_block_crack_shard_at_the_feet() {
        // Vanilla Entity.doSprintingEffect: one shard within the hitbox width, 0.1 above the feet,
        // thrown against the motion (4x outweighs the +-0.4 start jitter at vx = 1).
        let mut ps = Particles::new();
        ps.sprint_dust([10.0, 64.0, -5.0], [1.0, 0.0, 0.0], 0.6, 0x1234);
        assert_eq!(ps.len(), 1);
        let p = ps.list[0];
        assert!(matches!(p.sprite, Sprite::Block { state: 0x1234, .. }));
        assert!((p.pos[0] - 10.0).abs() <= 0.3 && (p.pos[2] + 5.0).abs() <= 0.3);
        assert!((p.pos[1] - 64.1).abs() < 1e-9);
        assert!(p.vel[0] < 0.0 && p.vel[1] > 0.0);
    }

    #[test]
    fn particles_rest_on_floor() {
        let mut ps = Particles::new();
        ps.spawn(Kind::BlockCrack, [0.5, 6.5, 0.5], [0.0; 3], 16);
        for _ in 0..3 {
            ps.tick(|_, y, _| if y < 5 { 16 } else { 0 });
        }
        assert!(ps.list.iter().all(|p| p.pos[1] >= 5.0));
    }

    #[test]
    fn packet_count_zero_spawns_one_and_count_n_spawns_n() {
        let mut ps = Particles::new();
        ps.spawn_packet(9, [0.0; 3], [0.0, 1.0, 0.0], 0.1, 0, &[]);
        assert_eq!(ps.len(), 1);
        ps.spawn_packet(9, [0.0; 3], [0.5; 3], 0.1, 10, &[]);
        assert_eq!(ps.len(), 11);
        ps.spawn_packet(99, [0.0; 3], [0.0; 3], 0.0, 5, &[]);
        assert_eq!(ps.len(), 11);
    }

    #[test]
    fn mining_shard_on_a_lower_slab_top_sits_just_above_its_surface() {
        let mut ps = Particles::new();
        for _ in 0..50 {
            ps.dig_hit(
                [3, 10, 4],
                1,
                44 << 4,
                [0.0, 0.0, 0.0, 1.0, 0.5, 1.0],
                |_, _| 1,
            );
        }
        for p in &ps.list {
            // Vanilla `maxY + (double) 0.1F`: the float widens to 0.10000000149, not 0.1.
            assert!(
                (p.pos[1] - (10.5 + f64::from(0.1_f32))).abs() < 1e-12,
                "y {}",
                p.pos[1]
            );
            assert!((3.1..=3.9).contains(&p.pos[0]) && (4.1..=4.9).contains(&p.pos[2]));
        }
    }

    #[test]
    fn mining_shard_velocity_uses_0_2_around_the_upward_offset() {
        let mut ps = Particles::new();
        for _ in 0..200 {
            ps.dig_hit(
                [0, 0, 0],
                4,
                1 << 4,
                [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                |_, _| 1,
            );
        }
        // Fresh `EntityFX` motion is at most 0.45 * 0.4 per axis, so x and z stay within 0.2 * that.
        for p in &ps.list {
            assert!(
                p.vel[0].abs() <= 0.036 && p.vel[2].abs() <= 0.036,
                "{:?}",
                p.vel
            );
            assert!((0.064..=0.136).contains(&p.vel[1]), "{:?}", p.vel);
            // Vanilla size is 1..2, halved by the shard and cut to 0.6 by `multiplySize`.
            assert!((0.3..=0.6).contains(&p.scale), "{}", p.scale);
        }
    }

    #[test]
    fn portal_particle_follows_its_curve_and_dies_after_its_lifetime() {
        let mut ps = Particles::new();
        ps.spawn(Kind::Portal, [0.0; 3], [1.0, 0.0, 0.0], 0);
        let life = ps.list[0].max_age;
        assert!((40..50).contains(&life));
        ps.tick(|_, _, _| 0);
        // t = 0: f = 1, so the particle sits at origin + motion and 1 block above.
        assert_eq!(ps.list[0].pos, [1.0, 1.0, 0.0]);
        for _ in 0..life {
            ps.tick(|_, _, _| 0);
        }
        assert!(ps.is_empty());
    }

    #[test]
    fn huge_explosion_emits_six_large_explosions_for_eight_ticks() {
        let mut ps = Particles::new();
        ps.spawn(Kind::HugeExplode, [0.0; 3], [0.0; 3], 0);
        for _ in 0..8 {
            ps.tick(|_, _, _| 0);
        }
        let large = ps
            .list
            .iter()
            .filter(|p| p.behavior == Behavior::LargeExplosion)
            .count();
        assert!(large > 0 && large <= 48);
        ps.tick(|_, _, _| 0);
        assert!(ps.list.iter().all(|p| p.behavior != Behavior::HugeEmitter));
    }

    #[test]
    fn large_explosions_from_the_emitter_tick_in_the_pass_that_emits_them() {
        let mut ps = Particles::new();
        ps.spawn(Kind::HugeExplode, [0.0; 3], [0.0; 3], 0);
        ps.tick(|_, _, _| 0);
        let ages: Vec<u32> = ps
            .list
            .iter()
            .filter(|p| p.behavior == Behavior::LargeExplosion)
            .map(|p| p.age)
            .collect();
        assert_eq!(ages, [1; 6]);
    }

    #[test]
    fn cloud_near_the_player_sinks_to_his_feet_but_a_far_one_does_not() {
        let mut ps = Particles::new();
        ps.set_viewer([0.0, 64.0, 0.0], 0.0);
        ps.spawn(Kind::Cloud, [0.0, 65.0, 0.0], [0.0; 3], 0);
        ps.spawn(Kind::Cloud, [5.0, 65.0, 0.0], [0.0; 3], 0);
        ps.list.iter_mut().for_each(|p| p.vel = [0.0; 3]);
        ps.tick(|_, _, _| 0);
        assert!((ps.list[0].pos[1] - 64.8).abs() < 1e-9);
        assert_eq!(ps.list[1].pos[1], 65.0);
    }

    #[test]
    fn mob_spell_takes_its_colour_from_the_motion_and_ambient_ones_are_faint() {
        let mut ps = Particles::new();
        ps.spawn_packet(15, [0.0; 3], [0.25, 0.5, 0.75], 1.0, 0, &[]);
        ps.spawn_packet(16, [0.0; 3], [0.25, 0.5, 0.75], 1.0, 0, &[]);
        assert_eq!(ps.list[0].color, [0.25, 0.5, 0.75]);
        assert_eq!(ps.list[0].alpha, 1.0);
        assert_eq!(ps.list[1].alpha, 0.15);
    }

    #[test]
    fn swirl_sheds_about_half_the_ticks_and_only_with_a_colour() {
        let mut ps = Particles::new();
        for _ in 0..1000 {
            ps.potion_swirl([0.0; 3], (0.6, 1.8), 0, false, false);
        }
        assert!(ps.is_empty());
        for _ in 0..1000 {
            ps.potion_swirl([0.0; 3], (0.6, 1.8), 0x00FF_8000, false, false);
        }
        assert!((400..600).contains(&ps.len()), "{}", ps.len());
        // Invisible entities shed 1 tick in 15.
        let mut inv = Particles::new();
        for _ in 0..3000 {
            inv.potion_swirl([0.0; 3], (0.6, 1.8), 1, false, true);
        }
        assert!((120..300).contains(&inv.len()), "{}", inv.len());
        let first = &ps.list[0];
        assert!((first.color[1] - 128.0 / 255.0).abs() < 1e-6 && first.color[0] == 1.0);
    }

    #[test]
    fn spell_particle_drifts_up_and_ends_with_its_lifetime() {
        let mut ps = Particles::new();
        ps.spawn(Kind::MobSpell, [0.0, 10.0, 0.0], [1.0, 1.0, 1.0], 0);
        let life = ps.list[0].max_age;
        let y = ps.list[0].pos[1];
        ps.tick(|_, _, _| 0);
        assert!(ps.list[0].pos[1] > y);
        for _ in 0..=life {
            ps.tick(|_, _, _| 0);
        }
        assert!(ps.is_empty());
    }

    #[test]
    fn red_dust_without_red_motion_tints_red() {
        let mut ps = Particles::new();
        for _ in 0..20 {
            ps.spawn(Kind::RedDust, [0.0; 3], [0.0; 3], 0);
        }
        // red = (0.8..1.0) * 1 * (0.6..1.0); green and blue are 0.
        for p in &ps.list {
            assert!((0.48..=1.0).contains(&p.color[0]));
            assert_eq!(p.color[1..], [0.0, 0.0]);
        }
    }

    #[test]
    fn explosion_bursts_then_puffs_and_smokes_per_block() {
        let mut ps = Particles::new();
        ps.explosion([0.0; 3], 4.0, &[[1, 0, 0], [0, 1, 0], [0, 0, 2]]);
        // One emitter plus an explosion puff and a smoke per block.
        assert_eq!(ps.len(), 1 + 3 * 2);
        assert!(ps.list.iter().any(|p| p.behavior == Behavior::HugeEmitter));
        let mut small = Particles::new();
        small.explosion([0.0; 3], 1.0, &[]);
        assert!(small
            .list
            .iter()
            .all(|p| p.behavior == Behavior::LargeExplosion));
    }

    #[test]
    fn spawner_effect_makes_20_smoke_and_20_flames() {
        let mut ps = Particles::new();
        ps.world_effect(2004, [0, 64, 0], 0);
        assert_eq!(ps.len(), 40);
        let smoke = ps
            .list
            .iter()
            .filter(|p| p.behavior == Behavior::Smoke)
            .count();
        let flames = ps
            .list
            .iter()
            .filter(|p| matches!(p.sprite, Sprite::Sheet { base: 48, .. }))
            .count();
        assert_eq!((smoke, flames), (20, 20));
    }

    #[test]
    fn splash_potion_uses_the_instant_or_plain_spell_sprite() {
        let tile = |instant| {
            let mut ps = Particles::new();
            ps.splash_potion([0, 0, 0], 16_421, 0xF8_2423, instant);
            ps.list
                .iter()
                .filter(|p| p.behavior == Behavior::Spell)
                .map(|p| match p.sprite {
                    Sprite::Sheet { base, .. } => base,
                    _ => 0,
                })
                .collect::<Vec<_>>()
        };
        assert!(tile(true).iter().all(|&b| b == 144));
        assert!(tile(false).iter().all(|&b| b == 128));
    }

    #[test]
    fn dispenser_effect_puffs_10_smoke_ahead_of_its_facing() {
        // `data` 5 is facing +x: x offset 1, z offset 0 (WorldRenderer.doEvent case 2000).
        let mut ps = Particles::new();
        ps.world_effect(2000, [0, 64, 0], 5);
        assert_eq!(ps.len(), 10);
        assert!(ps.list.iter().all(|p| p.behavior == Behavior::Smoke));
        // Spawn x is 0.5 + 0.6 + 0.01; the sideways spread acts on z only.
        assert!(ps.list.iter().all(|p| (p.pos[0] - 1.11).abs() < 1e-9));
        assert!(ps.list.iter().all(|p| (0.25..=0.75).contains(&p.pos[2])));
    }

    #[test]
    fn bone_meal_effect_spawns_15_sparkles_by_default_or_data_many_in_the_block() {
        let mut ps = Particles::new();
        ps.bone_meal([2, 5, 3], 0, 0.5);
        assert_eq!(ps.len(), 15);
        let mut ps = Particles::new();
        ps.bone_meal([2, 5, 3], 7, 0.5);
        assert_eq!(ps.len(), 7);
        for p in &ps.list {
            assert!((2.0..=3.0).contains(&p.pos[0]) && (3.0..=4.0).contains(&p.pos[2]));
            assert!((5.0..=5.5).contains(&p.pos[1]), "y {}", p.pos[1]);
            assert!(matches!(
                p.sprite,
                Sprite::Sheet {
                    base: 82,
                    anim: false
                }
            ));
        }
    }

    #[test]
    fn splash_potion_tints_100_swirls_and_ender_eye_ring_is_portal() {
        let mut ps = Particles::new();
        ps.splash_potion([0, 0, 0], 16_421, 0xF8_2423, true);
        let swirls: Vec<_> = ps
            .list
            .iter()
            .filter(|p| p.behavior == Behavior::Spell)
            .collect();
        assert_eq!(swirls.len(), 100);
        assert!(swirls
            .iter()
            .all(|p| p.color[0] > p.color[1] && p.color[0] <= 1.0));
        let mut ring = Particles::new();
        ring.world_effect(2003, [0, 0, 0], 0);
        let portal = |ps: &Particles| {
            ps.list
                .iter()
                .filter(|p| p.behavior == Behavior::Portal)
                .count()
        };
        assert_eq!(portal(&ring), 2 * 40);
    }

    #[test]
    fn new_packet_ids_are_mapped_and_spawn() {
        for id in [3, 7, 8, 18, 19, 22, 25, 32] {
            let mut ps = Particles::new();
            ps.spawn_packet(id, [0.0; 3], [0.0; 3], 0.0, 0, &[]);
            assert_eq!(ps.len(), 1, "id {id}");
        }
    }

    #[test]
    fn enchant_glyph_flies_from_offset_back_to_its_origin() {
        let mut ps = Particles::new();
        ps.spawn(Kind::Enchant, [0.0, 0.0, 0.0], [1.0, 2.0, 0.0], 0);
        assert_eq!(ps.list[0].pos, [1.0, 2.0, 0.0]);
        for _ in 0..ps.list[0].max_age {
            ps.tick(|_, _, _| 0);
        }
        assert!(ps.list[0].pos[0].abs() < 0.05, "{:?}", ps.list[0].pos);
    }

    #[test]
    fn water_drip_splashes_on_the_ground_and_lava_stays() {
        let floor = |_: i32, y: i32, _: i32| if y < 0 { 16 } else { 0 };
        let mut ps = Particles::new();
        ps.spawn(Kind::DripWater, [0.5, 0.2, 0.5], [0.0; 3], 0);
        for _ in 0..200 {
            ps.tick(floor);
        }
        assert!(ps.list.iter().all(|p| p.behavior != Behavior::DripWater));
        let mut lava = Particles::new();
        lava.spawn(Kind::DripLava, [0.5, 0.2, 0.5], [0.0; 3], 0);
        for _ in 0..60 {
            lava.tick(floor);
        }
        assert!(lava.list.iter().all(|p| p.behavior == Behavior::DripLava));
    }

    #[test]
    fn lava_drip_colour_follows_the_1_8_9_age_formula() {
        // Oracle: javap of 1.8.9 EntityDropParticleFX: (1, 16/(age+16), 4/(age+8)).
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [0.5, 100.0, 0.5], [0.0; 3], 0);
        for _ in 0..=40 {
            let age = ps.list[0].age as f32;
            ps.tick(|_, _, _| 0);
            let want = match age as u32 {
                0 => [1.0, 1.0, 0.5],
                20 => [1.0, 0.4444, 0.1429],
                40 => [1.0, 0.2857, 0.0833],
                _ => continue,
            };
            for (got, want) in ps.list[0].color.iter().zip(want) {
                assert!((got - want).abs() < 1e-3, "age {age}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn drip_recentres_on_its_shrunk_box_at_the_first_tick() {
        // Oracle: `setSize(0.01, 0.01)` keeps the min corner of the 0.2 box, so `moveEntity` puts posX/posZ 0.095 lower.
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [0.5, 100.0, 0.5], [0.0; 3], 0);
        ps.tick(|_, _, _| 0);
        ps.tick(|_, _, _| 0);
        let p = &ps.list[0];
        assert!((p.pos[0] - 0.405).abs() < 1e-9 && (p.pos[2] - 0.405).abs() < 1e-9);
    }

    #[test]
    fn lava_drip_is_drawn_at_half_brightness_like_the_clamped_light_map() {
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [0.5, 100.0, 0.5], [0.0; 3], 0);
        ps.tick(|_, _, _| 0);
        let atlas = crate::assets::Atlas::flat();
        let q = ps.vertices(
            &atlas,
            0.0,
            0.0,
            [0.0; 3],
            ([0.0; 3], [0.0; 3]),
            0.0,
            |_| [0.0, 1.0],
        );
        // Age 0 colour is (1, 1, 0.5).
        let c = q.solid.sheet[0].color;
        assert!(
            (c[0] - 0.5).abs() < 1e-3 && (c[1] - 0.5).abs() < 1e-3 && (c[2] - 0.25).abs() < 1e-2
        );
        // The transparent black border halves the alpha too: the real client draws a half-clear drop.
        assert!((c[3] - 0.5).abs() < 1e-2, "alpha {}", c[3]);
    }

    fn at(cell: [i32; 3], state: u16) -> impl Fn(i32, i32, i32) -> u16 {
        move |x, y, z| if [x, y, z] == cell { state } else { 0 }
    }

    #[test]
    fn suspended_dies_on_the_first_tick_outside_water() {
        let mut ps = Particles::new();
        ps.spawn(Kind::Suspended, [0.5, 0.5, 0.5], [0.0; 3], 0);
        let cell = ps.list[0].pos.map(|v| v.floor() as i32);
        ps.tick(at(cell, 9 << 4));
        assert_eq!(ps.list.len(), 1);
        ps.tick(|_, _, _| 0);
        assert!(ps.is_empty());
        let mut dry = Particles::new();
        dry.spawn(Kind::Suspended, [0.5, 0.5, 0.5], [0.0; 3], 0);
        dry.tick(|_, _, _| 0);
        assert!(dry.is_empty());
    }

    #[test]
    fn drip_dies_below_a_liquid_surface_but_not_above_it() {
        // Water level 7 (height loss 8/9): the surface is 1/9 above the cell floor.
        let water = |y: f64| {
            let mut ps = Particles::new();
            ps.spawn(Kind::DripWater, [0.5, y, 0.5], [0.0; 3], 0);
            ps.tick(at([0, 0, 0], (9 << 4) | 7));
            ps.is_empty()
        };
        assert!(water(0.05));
        assert!(!water(0.5));
    }

    #[test]
    fn drip_dies_inside_a_solid_cell() {
        let mut ps = Particles::new();
        ps.spawn(Kind::DripLava, [0.5, 0.9, 0.5], [0.0; 3], 0);
        ps.tick(at([0, 0, 0], 1 << 4));
        assert!(ps.is_empty());
    }

    #[test]
    fn drip_dies_in_shaped_solid_cells_but_not_in_snow_layers() {
        let mut slab = Particles::new();
        slab.spawn(Kind::DripLava, [0.5, 0.9, 0.5], [0.0; 3], 0);
        slab.tick(at([0, 0, 0], 44 << 4));
        assert!(slab.is_empty());
        let mut snow = Particles::new();
        snow.spawn(Kind::DripLava, [0.5, 0.9, 0.5], [0.0; 3], 0);
        snow.tick(at([0, 0, 0], 78 << 4));
        assert!(!snow.is_empty());
    }

    fn item_of(p: &Particle) -> Option<(i16, i16)> {
        match p.sprite {
            Sprite::Item { id, damage, .. } => Some((id, damage)),
            _ => None,
        }
    }

    #[test]
    fn splash_potion_and_ender_eye_shed_eight_item_shards_each() {
        let mut potion = Particles::new();
        potion.splash_potion([0, 0, 0], 16_421, 0xF8_2423, false);
        let shards =
            |ps: &Particles, item| ps.list.iter().filter(|p| item_of(p) == Some(item)).count();
        assert_eq!(shards(&potion, (POTION, 16_421)), 8);
        let mut eye = Particles::new();
        eye.world_effect(2003, [0, 0, 0], 0);
        assert_eq!(shards(&eye, (ENDER_EYE, 0)), 8);
    }

    #[test]
    fn item_crack_packet_reads_the_item_and_adds_the_motion_to_a_tenth_of_the_random_start() {
        let mut ps = Particles::new();
        ps.spawn_packet(36, [0.0; 3], [0.0, 1.0, 0.0], 1.0, 0, &[332, 0]);
        let p = &ps.list[0];
        assert_eq!(item_of(p), Some((332, 0)));
        // base speed <= 0.4 * 0.1, plus the 1.0 upward motion.
        assert!(p.vel[1] > 0.9 && p.vel[1] <= 1.05);
        assert_eq!(p.gravity, 1.0);
    }

    #[test]
    fn snowball_slime_and_barrier_use_their_item_icons() {
        let icon = |id| {
            let mut ps = Particles::new();
            ps.spawn_packet(id, [0.0; 3], [0.0; 3], 0.0, 0, &[]);
            (item_of(&ps.list[0]), ps.list[0].max_age)
        };
        assert_eq!(icon(31).0, Some((SNOWBALL, 0)));
        assert_eq!(icon(33).0, Some((SLIME_BALL, 0)));
        // The barrier hovers still for 80 ticks as a whole block-sized icon.
        assert_eq!(icon(35), (Some((BARRIER, 0)), 80));
    }

    #[test]
    fn footprint_stays_flat_for_200_ticks_and_fades() {
        let mut ps = Particles::new();
        ps.spawn_packet(28, [0.0, 5.0, 0.0], [0.0; 3], 0.0, 0, &[]);
        let floor = |_, _, _| 0_u16;
        for _ in 0..199 {
            ps.tick(floor);
        }
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.list[0].pos, [0.0, 5.0, 0.0]);
        let atlas = crate::assets::Atlas::flat();
        let quads = |eye_y: f64| {
            ps.vertices(
                &atlas,
                0.0,
                0.0,
                [0.0, eye_y, 0.0],
                ([0.0; 3], [0.0; 3]),
                0.0,
                |_| [1.0; 2],
            )
            .solid
            .footprint
        };
        let fresh = quads(6.0);
        assert_eq!(fresh.len(), 4);
        assert!(fresh.iter().all(|v| v.color[3] < 0.05 && v.pos[1] == -1.0));
        assert!(quads(4.0).is_empty(), "seen from below, the quad is culled");
        ps.tick(floor);
        assert!(ps.is_empty());
    }

    #[test]
    fn particles_take_the_world_light_at_eye_height_like_vanilla() {
        // Dark below y 6, sky 0.5 and block 0.25 from y 6 up.
        let light = |p: [f64; 3]| if p[1] < 6.0 { [0.0; 2] } else { [0.5, 0.25] };
        let atlas = crate::assets::Atlas::flat();
        let lights = |ps: &Particles| {
            let q = ps.vertices(&atlas, 0.0, 0.0, [0.0; 3], ([0.0; 3], [0.0; 3]), 0.0, light);
            let mut v: Vec<[f32; 2]> = [q.blend, q.solid]
                .into_iter()
                .flat_map(|l| {
                    [l.sheet, l.block, l.explosion]
                        .into_iter()
                        .flatten()
                        .chain(l.items.into_iter().flat_map(|g| g.1))
                })
                .map(|v| v.light)
                .collect();
            v.dedup();
            v
        };
        let one = |id, y, data: &[i32]| {
            let mut ps = Particles::new();
            ps.spawn_packet(id, [0.0, y, 0.0], [0.0; 3], 0.0, 0, data);
            ps
        };
        // Slime at y 5.9: eye height 0.17 reaches the lit block; at 5.8 it stays dark.
        assert_eq!(lights(&one(33, 5.9, &[])), [[0.5, 0.25]]);
        assert_eq!(lights(&one(33, 5.8, &[])), [[0.0, 0.0]]);
        // Lava: full block light, world sky light.
        assert_eq!(lights(&one(27, 6.0, &[])), [[0.5, 1.0]]);
        // Firework spark: full bright even in the dark.
        assert_eq!(lights(&one(3, 0.0, &[])), [[1.0, 1.0]]);
        // Large explosion: block light only.
        assert_eq!(lights(&one(1, 6.0, &[])), [[0.0, 1.0]]);
        // Flame and portal brighten with age: block light for the flame, sky light for the portal.
        let mut flame = one(26, 6.0, &[]);
        flame.list[0].age = flame.list[0].max_age;
        assert_eq!(lights(&flame), [[0.5, 1.0]]);
        let mut portal = one(24, 6.0, &[]);
        (portal.list[0].age, portal.list[0].max_age) = (20, 40);
        assert_eq!(lights(&portal), [[0.5 + 0.0625, 0.25]]);
        // Block crack in a dark spot takes the light of its source cell.
        let mut crack = one(37, 6.0, &[1]);
        crack.list[0].pos[1] = 0.0;
        assert_eq!(lights(&crack), [[0.5, 0.25]]);
    }

    /// `EffectRenderer.addEffect` files a particle by alpha: alpha 1 writes depth, so the water surface drawn
    /// later does not blend over a bubble underwater (#854, #579).
    #[test]
    fn particles_written_with_alpha_one_go_to_the_depth_pass() {
        let mut ps = Particles::new();
        ps.spawn(Kind::Bubble, [0.0, 5.0, 0.0], [0.0; 3], 0);
        ps.spawn(Kind::MobSpellAmbient, [0.0, 5.0, 0.0], [0.0; 3], 0);
        let atlas = crate::assets::Atlas::flat();
        let q = ps.vertices(
            &atlas,
            0.0,
            0.0,
            [0.0; 3],
            ([0.0; 3], [0.0; 3]),
            0.0,
            |_| [1.0; 2],
        );
        assert_eq!((q.solid.sheet.len(), q.blend.sheet.len()), (4, 4));
        assert!(q.blend.sheet.iter().all(|v| v.color[3] < 1.0));
    }
}
