//! Entity models of 1.8.9, ported from `ModelBiped`, `ModelQuadruped`, `ModelCreeper`, `ModelPig`
//! and `ModelCow` (also the mooshroom, with its mushrooms in [`mooshroom`]) and `ModelRabbit` here and from the villager, golem, silverfish, chicken, sheep, spider and
//! enderman models in [`mobs`], and from the slime, magma cube, blaze, ghast and bat models in
//! [`mobs2`], and from the squid model in [`squid`] the snow golem model in [`snowman`] and the witch model in [`witch`] and the wither in [`wither`] (the giant zombie is a zombie scaled 6): box geometry, texture layout and limb animation. Mobs without a
//! ported model draw as a tinted box of their hitbox size.
//!
//! Boats and minecarts are in [`vehicle`]. Held items and dropped items are in [`item`]. Name tags
//! are laid out by [`nametags`].

mod armorstand;
mod arrows;
mod baby;
mod block;
pub mod crystal;
mod dragon;
mod ears;
mod endermite;
pub(crate) mod fire;
mod glint_mask;
pub(crate) mod guardian;
mod guardian_body;
pub(crate) mod gui;
pub mod hanging;
mod heldblock;
pub(crate) mod helmet;
mod horse;
pub mod item;
mod layer_light;
pub mod leash;
pub(crate) mod mobs;
mod mobs2;
mod mobs3;
pub(crate) mod mooshroom;
pub(crate) mod outline;
mod projectile;
mod sneak;
mod undead;
pub use horse::HorseLook;
mod rabbit;
pub(crate) mod shadow;
mod sheep;
mod skin;
pub mod skull;
mod snowman;
mod squid;
pub mod vehicle;
mod wielded;
mod witch;
mod wither;

// Indices of the player model's second skin layer in `Model::parts`, after the 7 base boxes.
const PLAYER_JACKET: usize = 7;
const PLAYER_RIGHT_SLEEVE: usize = 8;
const PLAYER_LEFT_SLEEVE: usize = 9;
const PLAYER_RIGHT_PANTS: usize = 10;
const PLAYER_LEFT_PANTS: usize = 11;

use crate::hand::UseAction;
use crate::mesh::{MeshData, Vertex};
pub use armorstand::StandLook;
use glint_mask::Mask;
pub use projectile::{bobber_line, Thrower};
pub use skin::{Skin, Skins, SLOT};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};

/// What to draw; mob and object ids are the 1.8.9 network type ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Player {
        slim: bool,
    },
    Mob(u8),
    Object(i8),
    Orb,
    /// `EntityPainting`; item frames are `Object(71)`.
    Painting,
}

/// One entity as the renderer needs it, already interpolated for the frame.
#[derive(Clone, Debug)]
pub struct EntityDraw {
    pub class: Class,
    /// Feet position in world space.
    pub pos: [f64; 3],
    pub yaw: f32,
    pub head_yaw: f32,
    pub pitch: f32,
    pub limb_swing: f32,
    pub limb_swing_amount: f32,
    /// Arm swing progress `0..1`, 0 when idle.
    pub swing: f32,
    pub age: f32,
    pub sneaking: bool,
    pub hurt: bool,
    /// Ticks into the death animation, 0 when alive.
    pub death_time: f32,
    pub invisible: bool,
    /// Hitbox size, used for the generic box.
    pub size: (f32, f32),
    /// Held item id (0 none) and armor item ids for boots, leggings, chestplate, helmet.
    pub held: i16,
    pub armor: [i16; 4],
    /// `display.color` of each worn leather piece.
    pub armor_dye: [Option<i32>; 4],
    /// `ItemStack.hasEffect` of each armor piece (boots first) and of the held item.
    pub armor_glint: [bool; 4],
    pub held_glint: bool,
    /// Damage value of the held item, which picks the model of block and variant items.
    pub held_damage: i16,
    /// `display.color` of held leather armor.
    pub held_dye: Option<i32>,
    /// Dropped items (object 2): the stack shown.
    pub stack: Option<item::Stack>,
    /// `EntityItem.hoverStart`: phase of the bob and the spin.
    pub hover_start: f32,
    /// Paintings and item frames: facing, motive and item rotation.
    pub hang: hanging::Hang,
    pub name: Option<String>,
    /// Player whose downloaded skin to draw; the default skin when none is stored.
    pub skin: Option<u128>,
    /// Metadata 0 bit 0: drawn full-bright (`RenderManager.renderEntityStatic`).
    pub burning: bool,
    /// `Entity.getEyeHeight`: the light is read at feet plus this.
    pub eye_height: f32,
    /// Metadata byte 3 (`getAlwaysRenderNameTag`).
    pub always_name: bool,
    /// The entity under the crosshair (`RenderManager.pointedEntity`).
    pub pointed: bool,
    /// Scoreboard data of a player's tag; see [`TeamTag`].
    pub team_tag: TeamTag,
    /// Another entity rides this one (`riddenByEntity != null`), which hides its tag.
    pub ridden: bool,
    /// `isChild`: the tag hangs half a height lower (`RendererLivingEntity.renderName`), the model takes baby proportions (`baby::apply`) and a held item shrinks.
    pub child: bool,
    /// Action of the timed item use in progress (`getItemUseTimer() > 0`), players only.
    pub using: Option<UseAction>,
    /// Camera yaw and pitch in degrees, for sprites that face the viewer.
    pub view: [f32; 2],
    /// Fishing bobber: world point where the line leaves the rod and the vertical eye offset.
    pub line: Option<([f64; 3], f32)>,
    /// Metadata the models read; see [`Look`].
    pub look: Look,
}

/// What the scoreboard says about a player's name tag.
#[derive(Clone, Debug, Default)]
pub struct TeamTag {
    /// The team's `nameTagVisibility` decision for this viewer; `None` for a player with no team.
    pub shown: Option<bool>,
    /// The `"<score> <objective>"` line of display slot 2 (`BELOW_NAME`).
    pub below: Option<String>,
    /// RGB of the team prefix color that tints the spectator outline; `None` draws it white.
    pub outline: Option<u32>,
}

/// Per-entity appearance data that comes from metadata and the profile.
#[derive(Clone, Debug)]
pub struct Look {
    /// Players: the skin parts byte (metadata 10): 1 cape, 2 jacket, 4 left sleeve, 8 right sleeve,
    /// 16 left pants, 32 right pants, 64 hat. A player with no byte shows every part.
    pub skin_parts: u8,
    /// Villager: profession (metadata 16), 0 farmer to 4 butcher. Sheep: metadata 16, dye in the low
    /// four bits and 16 when sheared. Pig: metadata 16, 1 when saddled. Wolf and ocelot: metadata 16, 1 sitting, 2 angry, 4 tamed.
    pub variant: u8,
    /// Enderman: the carried block as `id << 4 | meta` (metadata 16 and 17), 0 for none.
    pub carried: u16,
    /// Enderman: metadata 18, open mouth.
    pub screaming: bool,
    /// Players with a cape: how it sways.
    pub cape: Option<CapeSway>,
    /// Armor stands: flags, pose and worn block; see [`StandLook`].
    pub stand: StandLook,
    /// `SkullOwner.Id` of a worn skull item: the player whose skin the head shows.
    pub head_owner: Option<u128>,
    /// A dropped banner item: its base colour and pattern layers.
    pub banner: Option<crate::Banner>,
    /// Entity id, the seed of the stuck-arrow placement (`LayerArrow`).
    pub id: i32,
    /// Living entities: metadata 9, arrows stuck in the body.
    pub arrows: u8,
    /// Wolf: metadata byte 20, the collar dye damage value. Ocelot: metadata byte 18, the cat type. Rabbit: metadata byte 18, the rabbit type.
    pub collar: u8,
    /// Wolf: metadata float 18, the health that sets the tail angle of a tame wolf.
    pub health: f32,
    /// Ocelot: the sprinting flag (metadata 0 bit 3), which picks the run pose.
    pub sprinting: bool,
    /// Rabbit: `getJumpCompletion`, 0 at rest and 0 to 1 over a jump.
    pub jump: f32,
    /// Squid: body roll, pitch and tentacle angle of the frame; see [`world::squid::Pose`].
    pub squid: world::squid::Pose,
    /// Slimes and magma cubes: `prevSquishFactor` eased to `squishFactor` by the partial tick.
    pub squish: f32,
    /// Chicken: `RenderChicken.handleRotationFloat`, the wing angle in radians.
    pub chicken_flap: f32,
    /// Sheep: `sheepTimer`, the ticks left of the grass-eating head animation.
    pub eat_timer: i32,
    /// Iron golem: `attackTimer` and `holdRoseTick`, the arm swing and rose pose.
    pub golem_attack: i32,
    pub golem_rose: i32,
    /// Wolf: `getShakeAngle` roll in radians of the head, mane, body and tail (offsets 0, -0.08, -0.16, -0.2).
    pub wolf_shake: [f32; 4],
    /// Wolf: `getInterestedAngle`, the begging head roll in radians.
    pub wolf_interested: f32,
    /// Wolf: `getShadingWhileWet` while the wolf is wet (`isWolfWet`), else `None`. [`build`] multiplies it by the
    /// light brightness, which makes it the color `RenderWolf.doRender` sets.
    pub wolf_wet: Option<f32>,
    /// Fraction of the tick the frame is drawn at; the eating head interpolates with it.
    pub partial: f32,
    /// `isRiding`: the model sits on its vehicle, which poses the arms and legs of a biped.
    pub riding: bool,
    /// Boats and minecarts: hit wobble and carried block; see [`vehicle::VehicleLook`].
    pub vehicle: vehicle::VehicleLook,
    /// Ender crystals: `renderTicks`, the tick counter that spins and bobs the cubes.
    pub crystal_ticks: i32,
    /// Wither skulls: metadata byte 10, the blue skull.
    pub invulnerable: bool,
    /// Wither: `getInvulTime` (metadata int 20), the ticks left of the spawn charge.
    pub wither_invul: i32,
    /// Creeper: metadata byte 17, charged (`getPowered`), which draws `LayerCreeperCharge`.
    pub powered: bool,
    /// Creeper: `getCreeperFlashIntensity`, which swells the model and blinks it white.
    pub creeper_flash: f32,
    /// Leashed mobs: the holder the rope runs to.
    pub leash: Option<leash::Holder>,
    /// Horses: type, coat, armor and the animation of the frame; see [`horse::HorseLook`].
    pub horse: horse::HorseLook,
    /// Guardian: `getSpikesExtension`, 0 retracted to 1 out. The client simulates it in `mobTick`;
    /// 0 is the value of a guardian that never ticked (a spawner's).
    pub guardian_spikes: f32,
    /// Guardian: `getTailAngle`, the phase of the tail wag. 0 for a guardian that never ticked.
    pub guardian_tail: f32,
    /// Eye position of the camera entity (`Minecraft.getCamera`), the target the guardian's eye
    /// looks at. The origin by default.
    pub viewer: [f64; 3],
    /// Ender dragon: the wing clock and ring buffer of the frame. `None` is a dragon that never
    /// ticked (a spawner's): all offsets 0 and the wing clock 0.
    pub dragon: Option<Box<world::mob_anim::DragonPose>>,
    /// An invisible entity the viewer can see (`!isInvisibleTo(viewer)`): the body draws at [`GHOST_ALPHA`].
    pub ghost: bool,
    /// A player in spectator mode (`NetworkPlayerInfo.getGameType`): the model shows only head and hat.
    pub spectator: bool,
    /// The local player's own draw (`EntityPlayerSP`): `RenderPlayer.doRender` does not lower it when it sneaks.
    pub local: bool,
    /// Experience orb: `xpValue`, which picks the icon of `RenderXPOrb`.
    pub xp: u16,
}

/// `LivingEntityRenderer.renderModel`: alpha of the body of an invisible entity the viewer can see.
pub const GHOST_ALPHA: f32 = 0.15;
/// Vertex alpha that sends a layer to the blended pass at full strength (`LayerSlimeGel`:
/// `enableBlend`, `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`); the texture alpha does the blending.
pub const BLEND_ALPHA: f32 = 0.999;
/// Vertex alpha that sends an eye layer to the additive pass (`LayerSpiderEyes`, `LayerEndermanEyes`,
/// `LayerEnderDragonEyes`: `blendFunc(ONE, ONE)`), so the glow adds to the body texture.
pub const EYES_ALPHA: f32 = 0.998;

impl Default for Look {
    fn default() -> Look {
        Look {
            skin_parts: 0x7F,
            variant: 0,
            carried: 0,
            screaming: false,
            cape: None,
            stand: StandLook::default(),
            head_owner: None,
            banner: None,
            id: 0,
            arrows: 0,
            collar: 14,
            health: 1.0,
            sprinting: false,
            jump: 0.0,
            squid: world::squid::Pose::default(),
            squish: 0.0,
            chicken_flap: 0.0,
            eat_timer: 0,
            golem_attack: 0,
            golem_rose: 0,
            wolf_shake: [0.0; 4],
            wolf_interested: 0.0,
            wolf_wet: None,
            partial: 0.0,
            riding: false,
            vehicle: vehicle::VehicleLook::default(),
            crystal_ticks: 0,
            invulnerable: false,
            wither_invul: 0,
            powered: false,
            creeper_flash: 0.0,
            leash: None,
            horse: horse::HorseLook::default(),
            guardian_spikes: 0.0,
            guardian_tail: 0.0,
            viewer: [0.0; 3],
            dragon: None,
            ghost: false,
            spectator: false,
            local: false,
            xp: 0,
        }
    }
}

/// Inputs of `LayerCape`, already interpolated for the frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct CapeSway {
    /// `chasingPos - pos` of the player (`EntityPlayer.updateCape` keeps `chasingPos` trailing).
    pub chase: [f32; 3],
    /// `renderYawOffset`, degrees.
    pub body_yaw: f32,
    /// `cameraYaw`, the walking bob.
    pub camera_yaw: f32,
    /// `distanceWalkedModified`.
    pub walked: f32,
}

impl CapeSway {
    /// `LayerCape.doRenderLayer`: the cape pitch about x, and the twist about z and y, in degrees.
    fn angles(&self, sneaking: bool) -> (f32, f32) {
        let [dx, dy, dz] = self.chase;
        let (sin, cos) = self.body_yaw.to_radians().sin_cos();
        let (s, c) = (sin, -cos);
        let mut pitch = (dy * 10.0).clamp(-6.0, 32.0);
        let swing = (dx * s + dz * c) * 100.0;
        let twist = (dx * c - dz * s) * 100.0;
        pitch += (self.walked * 6.0).sin() * 32.0 * self.camera_yaw;
        if sneaking {
            pitch += 25.0;
        }
        (6.0 + swing.max(0.0) / 2.0 + pitch, twist)
    }
}

/// A box of a model, in vanilla model pixels (y down).
#[derive(Clone)]
struct Part {
    pivot: [f32; 3],
    min: [f32; 3],
    size: [f32; 3],
    uv: (f32, f32),
    rot: [f32; 3],
    /// Second texture box over the first (hat layer).
    inflate: f32,
    /// `ModelRenderer.mirror`: the box samples the opposite-hand texture layout, flipped.
    mirror: bool,
    /// Model-wide `scale` of `ModelBiped.render` for a child: the part, moved by `shift`, is scaled
    /// about the model origin.
    scale: f32,
    /// Extra vertical factor of `scale`, for the `scalef(s, 0.5 + s / 2, s)` of a baby horse's legs.
    stretch_y: f32,
    shift: [f32; 3],
    /// `ModelBiped.render` of a sneaking biped: `translate(0, 0.2, 0)`, in model pixels. Only the drawn box moves; the pivot stays, so held items and arrows keep their own offsets.
    lower: f32,
    /// Parent `ModelRenderer`s, nearest first, as (pivot, rotation): the part's box is carried
    /// through each one's translate and rotate (`ModelBat` wings).
    parents: Vec<([f32; 3], [f32; 3])>,
}

impl Part {
    fn new(pivot: [f32; 3], min: [f32; 3], size: [f32; 3], uv: (f32, f32)) -> Part {
        Part {
            pivot,
            min,
            size,
            uv,
            rot: [0.0; 3],
            inflate: 0.0,
            mirror: false,
            scale: 1.0,
            stretch_y: 1.0,
            shift: [0.0; 3],
            lower: 0.0,
            parents: Vec::new(),
        }
    }
    /// `scalef(scale)` after `translatef(shift)`, as `ModelBiped.render` does for a child.
    fn placed(mut self, scale: f32, shift: [f32; 3]) -> Part {
        self.scale = scale;
        self.shift = shift;
        self
    }
    fn stretched(mut self, y: f32) -> Part {
        self.stretch_y = y;
        self
    }
    fn rot(mut self, rot: [f32; 3]) -> Part {
        self.rot = rot;
        self
    }
    fn mirrored(mut self, mirror: bool) -> Part {
        self.mirror = mirror;
        self
    }
    fn under(mut self, parents: Vec<([f32; 3], [f32; 3])>) -> Part {
        self.parents = parents;
        self
    }
}

/// Which parts carry the arms when swinging and which one is the head, by index.
struct Model {
    skin: Skin,
    tint: [f32; 3],
    parts: Vec<Part>,
}

const BODY_OFFSET: f32 = 1.507_812_5;

fn cos(v: f32) -> f32 {
    v.cos()
}

struct Pose {
    r_arm: V3,
    l_arm: V3,
    body_rot: V3,
    r_arm_pivot: V3,
    l_arm_pivot: V3,
    head_pivot: V3,
    leg_pivots: [V3; 2],
}

impl Pose {
    /// Attack swing of the right arm and the body twist (`ModelBiped`, `swingProgress > -9990`).
    fn swing(&mut self, swing: f32, head_rot_x: f32) {
        let s = (swing.sqrt() * 2.0 * PI).sin() * 0.2;
        self.body_rot[1] = s;
        self.r_arm_pivot[2] = s.sin() * 5.0;
        self.r_arm_pivot[0] = -s.cos() * 5.0;
        self.l_arm_pivot[2] = -s.sin() * 5.0;
        self.l_arm_pivot[0] = s.cos() * 5.0;
        self.r_arm[1] += s;
        self.l_arm[1] += s;
        self.l_arm[0] += s;
        let f1 = ((1.0 - (1.0 - swing).powi(4)) * PI).sin();
        let f2 = (swing * PI).sin() * -(head_rot_x - 0.7) * 0.75;
        self.r_arm[0] -= f1 * 1.2 + f2;
        self.r_arm[1] += s * 2.0;
        self.r_arm[2] += (swing * PI).sin() * -0.4;
    }

    /// Idle arm sway driven by the entity age.
    fn sway(&mut self, age: f32) {
        self.r_arm[2] += cos(age * 0.09) * 0.05 + 0.05;
        self.l_arm[2] -= cos(age * 0.09) * 0.05 + 0.05;
        self.r_arm[0] += (age * 0.067).sin() * 0.05;
        self.l_arm[0] -= (age * 0.067).sin() * 0.05;
    }

    /// `ModelZombie.setRotationAngles`, which skeletons inherit: both arms point forward and replace
    /// every arm angle set so far (walk, sneak, held item); only the swing pivots stay.
    fn raise(&mut self, swing: f32, age: f32) {
        let f = (swing * PI).sin();
        let f1 = ((1.0 - (1.0 - swing) * (1.0 - swing)) * PI).sin();
        let arm_x = -FRAC_PI_2 - (f * 1.2 - f1 * 0.4);
        let sway_z = cos(age * 0.09) * 0.05 + 0.05;
        let sway_x = (age * 0.067).sin() * 0.05;
        self.r_arm = [arm_x + sway_x, -(0.1 - f * 0.6), sway_z];
        self.l_arm = [arm_x - sway_x, 0.1 - f * 0.6, -sway_z];
    }

    /// `ModelBiped.aimingBow`: both arms point where the head looks; the swing is ignored.
    fn aim_bow(&mut self, head_rot_x: f32, head_rot_y: f32, age: f32) {
        let sway_z = cos(age * 0.09) * 0.05 + 0.05;
        let sway_x = (age * 0.067).sin() * 0.05;
        let arm_x = -FRAC_PI_2 + head_rot_x;
        self.r_arm = [arm_x + sway_x, -0.1 + head_rot_y, sway_z];
        self.l_arm = [arm_x - sway_x, 0.1 + head_rot_y + 0.4, -sway_z];
    }

    fn sneak(&mut self) {
        self.body_rot[0] = 0.5;
        self.r_arm[0] += 0.4;
        self.l_arm[0] += 0.4;
        for leg in &mut self.leg_pivots {
            leg[1] = 9.0;
            leg[2] = 4.0;
        }
        self.head_pivot[1] = 1.0;
    }
}

/// `RenderPlayer.setModelVisibilities`: `itemInRightHand` is 3 while blocking, else 1.
fn hold_item(r_arm: &mut [f32; 3], blocking: bool) {
    r_arm[0] = r_arm[0] * 0.5 - 0.314_159_27 * if blocking { 3.0 } else { 1.0 };
    if blocking {
        r_arm[1] = -FRAC_PI_6;
    }
}

/// Walk cycle angles of the right arm, left arm, right leg and left leg; `isRiding` tilts the arms forward
/// and sets the legs astride (`ModelBiped.setRotationAngles`).
fn limbs(d: &EntityDraw) -> [V3; 4] {
    let (f, f1) = (d.limb_swing, d.limb_swing_amount);
    let mut l = [
        [cos(f * 0.6662 + PI) * 2.0 * f1 * 0.5, 0.0, 0.0],
        [cos(f * 0.6662) * 2.0 * f1 * 0.5, 0.0, 0.0],
        [cos(f * 0.6662) * 1.4 * f1, 0.0, 0.0],
        [cos(f * 0.6662 + PI) * 1.4 * f1, 0.0, 0.0],
    ];
    if d.look.riding {
        l[0][0] -= PI / 5.0;
        l[1][0] -= PI / 5.0;
        l[2] = [-2.0 * PI / 5.0, PI / 10.0, 0.0];
        l[3] = [-2.0 * PI / 5.0, -PI / 10.0, 0.0];
    }
    l
}

/// `ModelBiped.setRotationAngles` and the box layout. `arm_w` and `limb` are the arm and leg
/// widths (4 for a player, 3 for alex, 2 for a skeleton).
fn biped(
    d: &EntityDraw,
    skin: Skin,
    tint: [f32; 3],
    arm_w: f32,
    limb_w: f32,
    raised: bool,
) -> Model {
    let head_rot_y = wrap(d.head_yaw - d.yaw).to_radians();
    let head_rot_x = d.pitch.to_radians();
    let swing = d.swing;

    let [mut r_arm, l_arm, r_leg, l_leg] = limbs(d);
    let body_rot = [0.0f32; 3];
    let mut r_arm_pivot = [-5.0, 2.0, 0.0];
    let mut l_arm_pivot = [5.0, 2.0, 0.0];
    let head_pivot = [0.0, 0.0, 0.0];
    let mut leg_pivots = [[-1.9, 12.0, 0.0], [1.9, 12.0, 0.0]];
    if arm_w < 4.0 && limb_w == arm_w {
        // Skeleton limbs sit closer to the body.
        r_arm_pivot = [-5.0, 2.0, 0.0];
        leg_pivots = [[-2.0, 12.0, 0.0], [2.0, 12.0, 0.0]];
    }
    if arm_w == 3.0 {
        r_arm_pivot[1] = 2.5;
        l_arm_pivot[1] = 2.5;
    }
    if d.held != 0 && !raised {
        hold_item(&mut r_arm, d.using == Some(UseAction::Block));
    }
    let mut pose = Pose {
        r_arm,
        l_arm,
        body_rot,
        r_arm_pivot,
        l_arm_pivot,
        head_pivot,
        leg_pivots,
    };
    if swing > 0.0 {
        pose.swing(swing, head_rot_x);
    }
    pose.sway(d.age);
    if d.sneaking {
        pose.sneak();
    }
    if raised {
        pose.raise(swing, d.age);
    }
    if d.using == Some(UseAction::Bow) {
        pose.aim_bow(head_rot_x, head_rot_y, d.age);
    }
    let Pose {
        r_arm,
        l_arm,
        body_rot,
        r_arm_pivot,
        l_arm_pivot,
        head_pivot,
        leg_pivots,
    } = pose;

    let arm_min = -(arm_w - 1.0);
    let l_arm_min = -1.0;
    let limb_min = -limb_w / 2.0;
    let arm_d = if limb_w == 2.0 { 2.0 } else { 4.0 };
    let arm_z = -arm_d / 2.0;
    let mut hat = Part::new(head_pivot, [-4.0, -8.0, -4.0], [8.0; 3], (32.0, 0.0))
        .rot([head_rot_x, head_rot_y, 0.0]);
    hat.inflate = 0.5;
    // `ModelBiped` mirrors the right limb for the left one; only `ModelPlayer` has its own 64x64 regions.
    let mirrored = !matches!(d.class, Class::Player { .. });
    let (l_arm_uv, l_leg_uv) = if mirrored {
        ((40.0, 16.0), (0.0, 16.0))
    } else {
        ((32.0, 48.0), (16.0, 48.0))
    };
    let mut parts = vec![
        Part::new(head_pivot, [-4.0, -8.0, -4.0], [8.0; 3], (0.0, 0.0))
            .rot([head_rot_x, head_rot_y, 0.0]),
        hat,
        Part::new([0.0; 3], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], (16.0, 16.0)).rot(body_rot),
        Part::new(
            r_arm_pivot,
            [arm_min, -2.0, arm_z],
            [arm_w, 12.0, arm_d],
            (40.0, 16.0),
        )
        .rot(r_arm),
        Part::new(
            l_arm_pivot,
            [l_arm_min, -2.0, arm_z],
            [arm_w, 12.0, arm_d],
            l_arm_uv,
        )
        .rot(l_arm)
        .mirrored(mirrored),
        Part::new(
            leg_pivots[0],
            [limb_min, 0.0, arm_z],
            [limb_w, 12.0, arm_d],
            (0.0, 16.0),
        )
        .rot(r_leg),
        Part::new(
            leg_pivots[1],
            [limb_min, 0.0, arm_z],
            [limb_w, 12.0, arm_d],
            l_leg_uv,
        )
        .rot(l_leg)
        .mirrored(mirrored),
    ];
    if matches!(d.class, Class::Player { .. }) {
        // `ModelPlayer`'s second skin layer: same boxes and poses, grown by a quarter pixel.
        let layer = |base: usize, uv: (f32, f32)| {
            let mut p = parts[base].clone();
            p.uv = uv;
            p.inflate = 0.25;
            p
        };
        let wear = [
            layer(2, (16.0, 32.0)),
            layer(3, (40.0, 32.0)),
            layer(4, (48.0, 48.0)),
            layer(5, (0.0, 32.0)),
            layer(6, (0.0, 48.0)),
        ];
        parts.extend(wear);
    }
    sneak::lower(d, &mut parts);
    Model { skin, tint, parts }
}

/// `ModelQuadruped` legs: 1 and 4 swing together, 2 and 3 against them.
fn quad_legs(
    d: &EntityDraw,
    height: f32,
    pivots: [[f32; 3]; 4],
    uv: (f32, f32),
    w: f32,
) -> Vec<Part> {
    let (f, f1) = (d.limb_swing, d.limb_swing_amount);
    let a = cos(f * 0.6662) * 1.4 * f1;
    let b = cos(f * 0.6662 + PI) * 1.4 * f1;
    [a, b, b, a]
        .into_iter()
        .zip(pivots)
        .map(|(rx, p)| {
            Part::new(p, [-w / 2.0, 0.0, -w / 2.0], [w, height, w], uv).rot([rx, 0.0, 0.0])
        })
        .collect()
}

/// Mob id of the creeper.
const CREEPER: u8 = 50;

fn creeper(d: &EntityDraw) -> Model {
    Model {
        skin: Skin::Creeper,
        tint: [1.0; 3],
        parts: creeper_parts(d),
    }
}

/// `LayerCreeperCharge`: `ModelCreeper(2.0)` over the scrolling lightning texture, color 0.5, light off.
fn creeper_charge(out: &mut MeshData, d: &EntityDraw) {
    let xf = Xf::new(d, false);
    let start = out.vertices.len();
    for part in creeper_parts(d) {
        emit_part(out, &xf, &part, 2.0, [1.0; 3], 0.0);
    }
    // Skin-atlas uvs back to texels of the 64x32 texture; the texture matrix then translates by `0.01 t`.
    let [sw, sh] = skin_dims();
    let t = d.age * 0.01;
    for v in &mut out.vertices[start..] {
        v.uv = [v.uv[0] * sw / 64.0 + t, v.uv[1] * sh / 32.0 + t];
        (v.color, v.light) = ([0.5, 0.5, 0.5, 1.0], [1.0; 2]);
    }
}

fn creeper_parts(d: &EntityDraw) -> Vec<Part> {
    let head_rot = [
        d.pitch.to_radians(),
        wrap(d.head_yaw - d.yaw).to_radians(),
        0.0,
    ];
    let mut parts = vec![
        Part::new([0.0, 6.0, 0.0], [-4.0, -8.0, -4.0], [8.0; 3], (0.0, 0.0)).rot(head_rot),
        Part::new(
            [0.0, 6.0, 0.0],
            [-4.0, 0.0, -2.0],
            [8.0, 12.0, 4.0],
            (16.0, 16.0),
        ),
    ];
    parts.extend(quad_legs(
        d,
        6.0,
        [
            [-2.0, 18.0, 4.0],
            [2.0, 18.0, 4.0],
            [-2.0, 18.0, -4.0],
            [2.0, 18.0, -4.0],
        ],
        (0.0, 16.0),
        4.0,
    ));
    parts
}

fn pig(d: &EntityDraw) -> Model {
    let head_rot = [
        d.pitch.to_radians(),
        wrap(d.head_yaw - d.yaw).to_radians(),
        0.0,
    ];
    let mut parts = vec![
        Part::new(
            [0.0, 12.0, -6.0],
            [-4.0, -4.0, -8.0],
            [8.0, 8.0, 8.0],
            (0.0, 0.0),
        )
        .rot(head_rot),
        Part::new(
            [0.0, 12.0, -6.0],
            [-2.0, 0.0, -9.0],
            [4.0, 3.0, 1.0],
            (16.0, 16.0),
        )
        .rot(head_rot),
        Part::new(
            [0.0, 11.0, 2.0],
            [-5.0, -10.0, -7.0],
            [10.0, 16.0, 8.0],
            (28.0, 8.0),
        )
        .rot([FRAC_PI_2, 0.0, 0.0]),
    ];
    parts.extend(quad_legs(
        d,
        6.0,
        [
            [-3.0, 18.0, 7.0],
            [3.0, 18.0, 7.0],
            [-3.0, 18.0, -5.0],
            [3.0, 18.0, -5.0],
        ],
        (0.0, 16.0),
        4.0,
    ));
    Model {
        skin: Skin::Pig,
        tint: [1.0; 3],
        parts,
    }
}

fn cow(d: &EntityDraw) -> Model {
    let head_rot = [
        d.pitch.to_radians(),
        wrap(d.head_yaw - d.yaw).to_radians(),
        0.0,
    ];
    let mut parts = vec![
        Part::new(
            [0.0, 4.0, -8.0],
            [-4.0, -4.0, -6.0],
            [8.0, 8.0, 6.0],
            (0.0, 0.0),
        )
        .rot(head_rot),
        Part::new(
            [0.0, 4.0, -8.0],
            [-5.0, -5.0, -4.0],
            [1.0, 3.0, 1.0],
            (22.0, 0.0),
        )
        .rot(head_rot),
        Part::new(
            [0.0, 4.0, -8.0],
            [4.0, -5.0, -4.0],
            [1.0, 3.0, 1.0],
            (22.0, 0.0),
        )
        .rot(head_rot),
        Part::new(
            [0.0, 5.0, 2.0],
            [-6.0, -10.0, -7.0],
            [12.0, 18.0, 10.0],
            (18.0, 4.0),
        )
        .rot([FRAC_PI_2, 0.0, 0.0]),
        Part::new(
            [0.0, 5.0, 2.0],
            [-2.0, 2.0, -8.0],
            [4.0, 6.0, 1.0],
            (52.0, 0.0),
        )
        .rot([FRAC_PI_2, 0.0, 0.0]),
    ];
    parts.extend(quad_legs(
        d,
        12.0,
        [
            [-4.0, 12.0, 7.0],
            [4.0, 12.0, 7.0],
            [-4.0, 12.0, -6.0],
            [4.0, 12.0, -6.0],
        ],
        (0.0, 16.0),
        4.0,
    ));
    Model {
        skin: Skin::Cow,
        tint: [1.0; 3],
        parts,
    }
}

fn wrap(mut d: f32) -> f32 {
    d %= 360.0;
    if d >= 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

/// Mob ids with a ported model; every other mob draws as a tinted box.
pub(crate) fn has_model(id: u8) -> bool {
    const MODELED: [u8; 32] = [
        50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 90, 91, 92, 93,
        94, 95, 96, 97, 98, 99, 100, 101, 120,
    ];
    MODELED.contains(&id)
}

fn model(d: &EntityDraw) -> Model {
    let mut m = adult_model(d);
    baby::apply(&mut m.parts, d);
    m
}

/// The model of a mob whose renderer is ported, in the module that ports it.
fn ported_mob(d: &EntityDraw, id: u8) -> Option<Model> {
    mobs::build(d, id)
        .or_else(|| mobs2::build(d, id))
        .or_else(|| mobs3::build(d, id))
        .or_else(|| rabbit::build(d, id))
        .or_else(|| endermite::build(d, id))
        .or_else(|| horse::build(d, id))
        .or_else(|| squid::build(d, id))
        .or_else(|| snowman::build(d, id))
        .or_else(|| witch::build(d, id))
        .or_else(|| wither::build(d, id))
        .or_else(|| guardian_body::build(d, id))
        .or_else(|| dragon::build(d, id))
}

fn adult_model(d: &EntityDraw) -> Model {
    if let Some(m) = undead::model(d) {
        return m;
    }
    match d.class {
        Class::Player { slim } => {
            let (skin, arm) = if slim {
                (Skin::Alex, 3.0)
            } else {
                (Skin::Steve, 4.0)
            };
            biped(d, skin, [1.0; 3], arm, 4.0, false)
        }
        // `RenderGiantZombie` draws a `ModelZombie` of the zombie skin, scaled 6 by `model_scale`.
        Class::Mob(53 | 54) => biped(d, Skin::Zombie, [1.0; 3], 4.0, 4.0, true),
        Class::Mob(57) => biped(d, Skin::PigZombie, [1.0; 3], 4.0, 4.0, true),
        Class::Mob(51) => biped(d, Skin::Skeleton, [1.0; 3], 2.0, 2.0, true),
        Class::Mob(CREEPER) => creeper(d),
        Class::Mob(90) => pig(d),
        Class::Mob(92) => cow(d),
        Class::Mob(96) => Model {
            skin: Skin::Mooshroom,
            ..cow(d)
        },
        Class::Mob(id) => ported_mob(d, id).unwrap_or_else(|| generic(d)),
        Class::Object(78) => armorstand::model(d),
        _ => generic(d),
    }
}

/// The model whose boxes the armor layers grow: the body itself, except on a stand, whose armor
/// has its own `ArmorStandArmorModel`, and the undead of [`undead::armor_model`].
fn armor_model(d: &EntityDraw) -> Model {
    match d.class {
        Class::Object(78) => armorstand::armor_model(d),
        _ => undead::armor_model(d).unwrap_or_else(|| model(d)),
    }
}

fn tint_of(class: Class) -> [f32; 3] {
    match class {
        Class::Mob(id) => {
            let h = u32::from(id).wrapping_mul(2_654_435_761);
            [
                0.45 + (h & 0xFF) as f32 / 600.0,
                0.45 + (h >> 8 & 0xFF) as f32 / 600.0,
                0.45 + (h >> 16 & 0xFF) as f32 / 600.0,
            ]
        }
        Class::Object(_) => [0.7, 0.7, 0.75],
        Class::Orb => [0.5, 1.0, 0.2],
        Class::Painting => [1.0; 3],
        Class::Player { .. } => [1.0; 3],
    }
}

/// `getDeathMaxRotation` in radians: 90 degrees, 180 for the spider, cave spider, silverfish
/// (`RenderSpider`, `RenderSilverfish`) and endermite.
fn death_max_rotation(class: Class) -> f32 {
    match class {
        Class::Mob(mobs::SPIDER | mobs::CAVE_SPIDER | mobs::SILVERFISH | endermite::ENDERMITE) => {
            endermite::DEATH_YAW.to_radians()
        }
        _ => FRAC_PI_2,
    }
}

/// A single tinted box of the hitbox size, standing on the feet position.
fn generic(d: &EntityDraw) -> Model {
    let (w, h) = (d.size.0 * 16.0, d.size.1 * 16.0);
    Model {
        skin: Skin::White,
        tint: tint_of(d.class),
        parts: vec![Part::new(
            [0.0, 0.0, 0.0],
            [-w / 2.0, -h, -w / 2.0],
            [w, h, w],
            (0.0, 0.0),
        )],
    }
}

fn armor_tint(id: i16) -> Option<[f32; 3]> {
    Some(match id {
        298..=301 => [0.55, 0.35, 0.2],
        302..=305 => [0.55, 0.55, 0.6],
        306..=309 => [0.85, 0.85, 0.88],
        310..=313 => [0.3, 0.9, 0.9],
        314..=317 => [1.0, 0.85, 0.2],
        _ => return None,
    })
}

pub(crate) type V3 = [f32; 3];
/// Corners in model space, texel corners, outward normal.
type Face = ([V3; 4], [[f32; 2]; 4], V3);

/// Rotation as `ModelRenderer.render` applies it: x first, then y, then z, about the pivot.
pub(crate) fn rotate(p: V3, rot: V3) -> V3 {
    let [mut x, mut y, mut z] = p;
    let (s, c) = rot[0].sin_cos();
    (y, z) = (y * c - z * s, y * s + z * c);
    let (s, c) = rot[1].sin_cos();
    (x, z) = (x * c + z * s, -x * s + z * c);
    let (s, c) = rot[2].sin_cos();
    (x, y) = (x * c - y * s, x * s + y * c);
    [x, y, z]
}

/// `LayerWitherAura.WITHER_ARMOR`, a repeating texture outside the skin atlas.
pub const WITHER_ARMOR_TEXTURE: &str = "textures/entity/wither/wither_armor.png";

/// Mob id of the giant zombie.
const GIANT: u8 = 53;

/// `LayerCreeperCharge.LIGHTNING_TEXTURE`, a repeating 64x32 texture outside the skin atlas.
pub const CREEPER_ARMOR_TEXTURE: &str = "textures/entity/creeper/creeper_armor.png";

/// The charge shell of every charged creeper in `draws`, blended additively over the model.
pub fn build_charge(draws: &[EntityDraw]) -> MeshData {
    let mut out = MeshData::default();
    for d in draws {
        if d.class == Class::Mob(CREEPER) && d.look.powered && !d.invisible {
            creeper_charge(&mut out, d);
        }
    }
    out
}

/// The wither armor aura of every wither in `draws` that is below half health, blended additively over the model.
pub fn build_aura(draws: &[EntityDraw]) -> MeshData {
    let mut out = MeshData::default();
    for d in draws {
        wither::aura(&mut out, d);
    }
    out
}

/// Texture of the enchantment glint, `RenderItem.renderEffect` and `LayerArmorBase.renderGlint`.
pub const GLINT_TEXTURE: &str = "textures/misc/enchanted_item_glint.png";

/// `LayerArmorBase.renderGlint`, pass `pass` (0 or 1): the texture matrix is scale 1/3, rotate
/// `30 - 60 * pass` degrees, translate `(0, ticks * (0.001 + 0.003 * pass) * 20)`, applied to the
/// model's own texture coordinates (`uv` in `0..1` of the 64x32 armor texture).
pub fn glint_uv_armor(uv: [f32; 2], age: f32, pass: usize) -> [f32; 2] {
    let (s, c) = (30.0 - 60.0 * pass as f32).to_radians().sin_cos();
    let (x, y) = (uv[0], uv[1] + age * (0.001 + 0.003 * pass as f32) * 20.0);
    [
        (x * c - y * s) * 0.333_333_34,
        (x * s + y * c) * 0.333_333_34,
    ]
}

/// `RenderItem.renderEffect`, pass `pass`: scale 8, translate `(+-t / 8, 0)`, rotate -50 or 10
/// degrees. `t` is `(ms % 3000) / 3000` or `(ms % 4873) / 4873`. `uv` are the item sprite's
/// coordinates in the block/item atlas; `ms` is the game clock in milliseconds.
pub fn glint_uv_item(uv: [f32; 2], ms: f32, pass: usize) -> [f32; 2] {
    let (period, angle, sign) = if pass == 0 {
        (3000.0, -50.0f32, 1.0)
    } else {
        (4873.0, 10.0f32, -1.0)
    };
    let shift = sign * (ms % period) / period / 8.0;
    let (s, c) = angle.to_radians().sin_cos();
    [
        (uv[0] * c - uv[1] * s + shift) * 8.0,
        (uv[0] * s + uv[1] * c) * 8.0,
    ]
}

/// Item sprites are 16 px of the atlas; vanilla 1.8.9 stitches a 512 px wide atlas.
pub const ITEM_UV_SCALE: f32 = 16.0 / 512.0;

/// Glint tint, 0.5 * 0.76, 0.25 * 0.76, 0.8 * 0.76 as `renderGlint` sets it.
pub const ARMOR_GLINT_COLOR: [f32; 4] = [0.38, 0.19, 0.608, 1.0];
/// Item glint tint, `0xFF8040CC` as `RenderItem.renderEffect` passes it.
pub const ITEM_GLINT_COLOR: [f32; 4] = [0.502, 0.251, 0.8, 1.0];

/// The glint layer: the glowing armor pieces and held items again, once per vanilla pass, with
/// texture coordinates that scroll over the surface. Blended `SRC_COLOR, ONE` at the same depth as
/// the model. With `masked` (the GUI, which has no equal depth test) the armor glint is cut to the
/// opaque texels of the armor texture in `skins`.
pub fn build_glint(draws: &[EntityDraw], masked: Option<&Skins>) -> MeshData {
    let mut out = MeshData::default();
    for d in draws {
        let holds = matches!(
            d.class,
            Class::Player { .. } | Class::Mob(53 | 54 | 57 | 51) | Class::Object(78)
        );
        if holds {
            for pass in 0..2 {
                armor_glint_pass(&mut out, d, masked, pass);
            }
        }
    }
    out
}

/// The opaque texels of the armor texture of `skin` in the skin atlas.
fn armor_mask(skins: &Skins, skin: Skin) -> Mask {
    let row = skins.v_offset(skin) as usize;
    Mask::from_rgba(&skins.rgba, Skins::row_width() as usize, row, 64, 32)
}

/// One vanilla glint pass over the glowing armor pieces of `d`, appended to `out`.
fn armor_glint_pass(out: &mut MeshData, d: &EntityDraw, masked: Option<&Skins>, pass: usize) {
    let m = armor_model(d);
    let xf = Xf::new(d, false);
    for (slot, parts, grow, layer) in ARMOR_PIECES {
        let skin = Skin::armor(d.armor[slot], layer, false).filter(|_| d.armor_glint[slot]);
        let Some(skin) = skin else { continue };
        let mut piece = MeshData::default();
        for &i in parts {
            emit_part(&mut piece, &xf, &m.parts[i], grow, [1.0; 3], 0.0);
        }
        // Texture coordinates of the 64x32 armor texture itself.
        let [sw, sh] = skin_dims();
        for v in &mut piece.vertices {
            v.uv = [v.uv[0] * sw / 64.0, v.uv[1] * sh / 32.0];
            (v.color, v.light) = (ARMOR_GLINT_COLOR, [1.0; 2]);
        }
        let map = |uv| glint_uv_armor(uv, d.age, pass);
        let piece = match masked {
            Some(skins) => glint_mask::split(&piece, &armor_mask(skins, skin), &map),
            None => glint_mask::remap(piece, &map),
        };
        let base = out.vertices.len() as u32;
        out.vertices.extend(piece.vertices);
        out.indices.extend(piece.indices.iter().map(|i| i + base));
    }
}

thread_local! {
    /// Set by [`build_unshaded`]: boxes keep their tint, with no per-face shade.
    static UNSHADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`build`] at full light and without the per-face shade, for the GUI, which lights the model itself.
pub(crate) fn build_unshaded(draws: &[EntityDraw], skins: &Skins) -> MeshData {
    UNSHADED.set(true);
    let mesh = build(draws, skins, |_| [1.0, 1.0]);
    UNSHADED.set(false);
    mesh
}

/// Every item mesh of `draws`: held, worn, dropped and carried stacks and blocks.
pub(crate) fn build_items(
    draws: &[EntityDraw],
    models: &item::Models,
    light: impl Fn([f64; 3]) -> [f32; 2],
) -> item::Items {
    let mut items = item::build(draws, models, &light);
    heldblock::build(&mut items, draws, models, &light);
    items
}

/// The item models `build_items` needs for `d`.
pub(crate) fn wanted_items(d: &EntityDraw) -> impl Iterator<Item = (i16, i16)> {
    item::wanted(d).chain(heldblock::wanted(d))
}

/// [`item::build`] at full light and without the per-face shade, for the GUI.
pub(crate) fn build_items_unshaded(d: &EntityDraw, models: &item::Models) -> item::Items {
    UNSHADED.set(true);
    let mut items = item::build(std::slice::from_ref(d), models, |_| [1.0, 1.0]);
    heldblock::build(&mut items, std::slice::from_ref(d), models, |_| [1.0, 1.0]);
    UNSHADED.set(false);
    items
}

/// Skin or flat color of one draw, meshes appended to `out`. `light` gives the `[sky, block]` level
/// (`0..=1`) at a world position; burning entities skip it and stay full-bright.
pub fn build(
    draws: &[EntityDraw],
    skins: &Skins,
    light: impl Fn([f64; 3]) -> [f32; 2],
) -> MeshData {
    let mut out = MeshData::default();
    for d in draws {
        let start = out.vertices.len();
        let level = light_level(d, &light, true);
        let shaded;
        let d = match mobs3::wet_color(d, level) {
            Some(color) => {
                shaded = EntityDraw {
                    look: Look {
                        wolf_wet: Some(color),
                        ..d.look.clone()
                    },
                    ..d.clone()
                };
                &shaded
            }
            None => d,
        };
        let drawn = draw_entity(&mut out, d, skins);
        // `LivingEntityRenderer.renderLayers` skips the hurt overlay for layers whose
        // `colorsWhenDamaged()` is false: armor, cape, stuck arrows, carried block.
        let plain = light_level(d, &light, false);
        layer_light::apply(
            &mut out.vertices,
            start,
            drawn.bright,
            drawn.plain,
            level,
            plain,
        );
    }
    out
}

/// Moves the triangles of translucent bodies (alpha [`GHOST_ALPHA`]), slime gel (alpha
/// [`BLEND_ALPHA`]) and eye layers ([`EYES_ALPHA`]) out of
/// `mesh`, which the opaque entity pass draws, into `[ghosts, gel, eyes]` meshes for the blended passes.
pub fn take_ghosts(mesh: &mut MeshData) -> [MeshData; 3] {
    let mut out = [
        MeshData::default(),
        MeshData::default(),
        MeshData::default(),
    ];
    let vertices = &mesh.vertices;
    let mut solid: Vec<[u32; 3]> = Vec::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let alpha = vertices[t[0] as usize].color[3];
        let Some(dst) = [GHOST_ALPHA, BLEND_ALPHA, EYES_ALPHA]
            .iter()
            .position(|a| *a == alpha)
            .map(|i| &mut out[i])
        else {
            solid.push(*t);
            continue;
        };
        let base = dst.vertices.len() as u32;
        dst.vertices.extend(t.map(|i| vertices[i as usize]));
        dst.indices.extend([base, base + 1, base + 2]);
    }
    mesh.indices = solid.into_flattened();
    out
}

/// `[sky, block]` light of one entity; `flash` adds the hurt flag of a flashing body.
pub(crate) fn light_level(
    d: &EntityDraw,
    light: &impl Fn([f64; 3]) -> [f32; 2],
    flash: bool,
) -> [f32; 2] {
    let level = if d.burning || mobs2::glows(d) {
        [1.0, 1.0]
    } else {
        // `EntityLeashKnot` stands at the centre of its block, the packet carries the block corner.
        let at = if d.class == Class::Object(leash::KNOT) {
            d.pos.map(|p| p.floor() + 0.5)
        } else {
            d.pos
        };
        light([at[0], at[1] + f64::from(d.eye_height), at[2]])
    };
    // `EntityXPOrb.getBrightnessForRender` adds 120 of 240 to the block light.
    let block = if d.class == Class::Orb {
        (level[1] + 0.5).min(1.0)
    } else {
        level[1]
    };
    [level[0], block + if flash { overlay_flag(d) } else { 0.0 }]
}

/// Added to the block light of every vertex of a flashing entity; `fs_world` strips it and mixes
/// in `HURT_RED` (`RenderLivingBase.setBrightness`: `(1, 0, 0, 0.3)` interpolated over the lit texture).
pub const HURT_FLAG: f32 = 2.0;

/// `RenderLivingBase.setBrightness` runs for `hurtTime > 0 || deathTime > 0`.
fn hurt_flash(d: &EntityDraw) -> bool {
    d.hurt || d.death_time > 0.0
}

/// Block light flag of the creeper's white `getColorMultiplier`: `WHITE_FLAG + 2 * alpha byte`
/// is added to the block light (`0..=1`), and `fs_world` splits the two again.
pub const WHITE_FLAG: f32 = 4.0;

/// The overlay of `setBrightness`: the hurt red first, else the blinking white of a swelling creeper.
fn overlay_flag(d: &EntityDraw) -> f32 {
    if hurt_flash(d) {
        return HURT_FLAG;
    }
    let f = d.look.creeper_flash;
    // `RenderCreeper.getColorMultiplier`: no overlay while `(int) (f * 10)` is even (f = 0 included).
    if d.class != Class::Mob(CREEPER) || (f * 10.0) as i32 % 2 == 0 {
        return 0.0;
    }
    WHITE_FLAG + 2.0 * ((f * 0.2 * 255.0) as i32).clamp(0, 255) as f32
}

/// `RenderCreeper.preRenderCallback`: the swell of flash intensity `f`, horizontal and vertical.
fn creeper_scale(f: f32) -> [f32; 2] {
    let wobble = 1.0 + (f * 100.0).sin() * f * 0.01;
    let f = f.clamp(0.0, 1.0).powi(4);
    [(1.0 + f * 0.4) * wobble, (1.0 + f * 0.1) / wobble]
}

/// Model-space to world-space transform of one entity: yaw, death tilt, sneak drop and bob.
struct Xf {
    pos: [f64; 3],
    st: f32,
    ct: f32,
    sneak_drop: f32,
    fall: f32,
    /// Horizontal and vertical scale of `preRenderCallback`.
    scale: [f32; 2],
    /// The generic box is built y-up from the feet, so it skips the body offset.
    generic: bool,
    /// `RenderSquid.rotateCorpse`: the squid turns about its own center instead of its feet.
    squid: Option<world::squid::Pose>,
    /// `RenderDragon.rotateCorpse`: the pitch of the body in radians, after the yaw.
    pitch: f32,
}

/// Vertical drop of the model: `RenderPlayer.doRender` lowers a sneaking player by 0.125 unless it is
/// the `EntityPlayerSP`; `RenderBat.rotateCorpse` lifts a flying bat and drops a roosting one.
fn sneak_drop(d: &EntityDraw) -> f32 {
    if d.sneaking && matches!(d.class, Class::Player { .. }) && !d.look.local {
        0.125
    } else if d.class == Class::Mob(mobs2::BAT) {
        -mobs2::bat_lift(d)
    } else {
        0.0
    }
}

/// `preRenderCallback` scale: the player by 15/16, `RenderCaveSpider` 0.7, `RenderVillager` 15/16
/// (halved for a child), `RenderSlime` and `RenderMagmaCube` by the size and the squish,
/// `RenderGhast` (8 + 1) / 2 and `RenderBat` 0.35. Returns the horizontal and the vertical scale.
fn model_scale(d: &EntityDraw) -> [f32; 2] {
    if let Class::Mob(mobs2::SLIME | mobs2::MAGMA_CUBE) = d.class {
        return mobs2::cube_scale(d);
    }
    if d.class == Class::Mob(CREEPER) {
        return creeper_scale(d.look.creeper_flash);
    }
    let s = match d.class {
        Class::Player { .. } => 0.9375,
        Class::Mob(mobs::CAVE_SPIDER) => 0.7,
        // `RenderVillager.preRenderCallback`: 15/16, halved for a child.
        Class::Mob(mobs::VILLAGER) if d.child => 0.46875,
        // `RenderWitch.preRenderCallback` is the same 15/16.
        Class::Mob(mobs::VILLAGER | witch::WITCH) => 0.9375,
        // `RenderGiantZombie` is built with scale 6; `RenderWither.preRenderCallback` scales by 2 and more while it charges.
        Class::Mob(GIANT | 51) => undead::scale(d),
        Class::Mob(wither::WITHER) => wither::scale(d),
        // `RenderGhast.preRenderCallback` (8 + 1) / 2 and `RenderBat.preRenderCallback`.
        Class::Mob(mobs2::GHAST) => 4.5,
        // `RenderOcelot.preRenderCallback`: a tame ocelot is drawn at 0.8.
        Class::Mob(mobs3::OCELOT) if d.look.variant & mobs3::TAMED != 0 => 0.8,
        Class::Mob(mobs2::BAT) => 0.35,
        Class::Mob(guardian_body::GUARDIAN) => guardian_body::scale(d.look.variant),
        Class::Mob(horse::HORSE) => horse::scale(&d.look.horse),
        _ => 1.0,
    };
    [s, s]
}

impl Xf {
    fn new(d: &EntityDraw, generic: bool) -> Xf {
        let body_yaw = if d.class == Class::Mob(dragon::DRAGON) {
            // `RenderDragon.rotateCorpse` turns by `-yaw` of the ring buffer, not by `180 - yaw`.
            d.look
                .dragon
                .as_ref()
                .map_or(d.yaw, |p| p.offsets[7][0] as f32)
                + 180.0
        } else {
            d.yaw
        };
        let (st, ct) = (180.0 - body_yaw).to_radians().sin_cos();
        // Dead mobs fall onto their side over 20 ticks (`getDeathMaxRotation` 90 degrees, 180 for
        // the spiders, silverfish and endermite).
        let max_fall = death_max_rotation(d.class);
        let fall = if d.death_time > 0.0 {
            ((d.death_time - 1.0).max(0.0) / 20.0 * 1.6).sqrt().min(1.0) * max_fall
        } else {
            0.0
        };
        // `RenderIronGolem.rotateCorpse` rolls the walking golem about the same axis.
        let fall = fall
            + if d.class == Class::Mob(mobs::IRON_GOLEM) {
                mobs::golem_sway(d)
            } else {
                0.0
            };
        Xf {
            pos: d.pos,
            st,
            ct,
            sneak_drop: sneak_drop(d),
            fall,
            scale: model_scale(d),
            generic,
            squid: (d.class == Class::Mob(squid::SQUID)).then_some(d.look.squid),
            pitch: match (&d.look.dragon, d.class) {
                (Some(p), Class::Mob(dragon::DRAGON)) => {
                    ((p.offsets[5][1] - p.offsets[10][1]) as f32 * 10.0).to_radians()
                }
                _ => 0.0,
            },
        }
    }

    fn yaw(&self, x: f32, y: f32, z: f32, y_shift: f32) -> V3 {
        let (wx, wz) = (x * self.ct + z * self.st, -x * self.st + z * self.ct);
        [
            (self.pos[0] + f64::from(wx)) as f32,
            (self.pos[1] + f64::from(y + y_shift)) as f32,
            (self.pos[2] + f64::from(wz)) as f32,
        ]
    }

    /// Model pixels (y down) to world blocks.
    fn world(&self, q: V3) -> V3 {
        if self.generic {
            // y-up block coordinates: the box hangs from y = 0 downward in model space.
            return self.yaw(-q[0] / 16.0, -q[1] / 16.0, q[2] / 16.0, 0.0);
        }
        let [sx, sy] = self.scale;
        let (x, y) = (-q[0] / 16.0 * sx, (BODY_OFFSET - q[1] / 16.0) * sy);
        let z = q[2] / 16.0 * sx;
        if let Some(pose) = &self.squid {
            let p = squid::place(pose, [x, y, z]);
            return [0, 1, 2].map(|i| (self.pos[i] + f64::from(p[i])) as f32);
        }
        let (x, y) = if self.fall != 0.0 {
            // `LivingRenderer.applyRotation`: a z rotation about the feet origin.
            let (sf, cf) = self.fall.sin_cos();
            (x * cf - y * sf, x * sf + y * cf)
        } else {
            (x, y)
        };
        let (y, z) = if self.pitch != 0.0 {
            let (sp, cp) = self.pitch.sin_cos();
            (y * cp - z * sp, y * sp + z * cp)
        } else {
            (y, z)
        };
        self.yaw(x, y, z, -self.sneak_drop)
    }
}

/// Texture and tint of the main layer: the real skin when loaded, else white with a stand-in tint.
fn base_look(m: &Model, d: &EntityDraw, skins: &Skins) -> (Skin, [f32; 3]) {
    let own = match (d.class, d.skin) {
        (Class::Player { .. }, Some(key)) => skins.player(key),
        _ => None,
    };
    let (skin, tint) = if let Some(own) = own {
        (own, m.tint)
    } else if skins.has(m.skin) {
        (m.skin, m.tint)
    } else if m.skin == Skin::White {
        (Skin::White, m.tint)
    } else {
        (Skin::White, fallback_tint(m.skin))
    };
    (skin, tint)
}

fn emit_part(out: &mut MeshData, xf: &Xf, part: &Part, grow: f32, color: V3, v_off: f32) {
    let min = part.min.map(|m| m - grow);
    let size = part.size.map(|s| s + 2.0 * grow);
    let tf = |p: V3| -> V3 {
        let mut q = rotate(p, part.rot);
        q = [0, 1, 2].map(|i| q[i] + part.pivot[i]);
        for &(pivot, rot) in &part.parents {
            q = rotate(q, rot);
            q = [0, 1, 2].map(|i| q[i] + pivot[i]);
        }
        let mut w = [0, 1, 2].map(|i| {
            (q[i] + part.shift[i]) * part.scale * if i == 1 { part.stretch_y } else { 1.0 }
        });
        w[1] += part.lower;
        xf.world(w)
    };
    add_box(
        out,
        &tf,
        min,
        size,
        part.size,
        part.uv,
        part.mirror,
        v_off,
        color,
        skin_dims(),
    );
}

/// Mask bit of the skin parts byte that shows model part `i` of a player.
fn player_part_bit(i: usize) -> Option<u8> {
    match i {
        1 => Some(0x40),
        PLAYER_JACKET => Some(0x02),
        PLAYER_RIGHT_SLEEVE => Some(0x08),
        PLAYER_LEFT_SLEEVE => Some(0x04),
        PLAYER_RIGHT_PANTS => Some(0x20),
        PLAYER_LEFT_PANTS => Some(0x10),
        _ => None,
    }
}

/// `LayerCape.shouldCombineTextures`/`doRenderLayer`: drawn when the cape bit is on, the player is
/// visible and wears no chestplate.
fn cape_shown(d: &EntityDraw) -> bool {
    matches!(d.class, Class::Player { .. })
        && d.look.skin_parts & 0x01 != 0
        && !d.invisible
        && d.armor[2] == 0
}

/// `LayerCape`: the 10x16x1 cape box on the back, tilted by the sway.
fn emit_cape(out: &mut MeshData, xf: &Xf, d: &EntityDraw, sway: CapeSway, v_off: f32) {
    let (pitch, twist) = sway.angles(d.sneaking);
    let half = (twist / 2.0).to_radians();
    // `ModelPlayer.setRotationAngles`: `bipedCape.rotationPointY` is 2 while sneaking, before the layer's rotations.
    let pivot_y = if d.sneaking { 2.0 } else { 0.0 };
    let tf = |p: V3| -> V3 {
        let q = rotate([p[0], p[1] + pivot_y, p[2]], [0.0, PI, 0.0]);
        let q = rotate(q, [0.0, -half, 0.0]);
        let q = rotate(q, [0.0, 0.0, half]);
        let q = rotate(q, [pitch.to_radians(), 0.0, 0.0]);
        // `translate(0, 0, 0.125)`, in model pixels.
        xf.world([q[0], q[1], q[2] + 2.0])
    };
    let size = [10.0, 16.0, 1.0];
    let (min, uv) = ([-5.0, 0.0, -1.0], (0.0, 0.0));
    add_box(
        out,
        &tf,
        min,
        size,
        size,
        uv,
        false,
        v_off,
        [1.0; 3],
        skin_dims(),
    );
}

/// Meshes one entity into `out` and returns the index of the first full-bright vertex (the eye
/// layers), or the vertex count when there are none.
fn draw_entity(out: &mut MeshData, d: &EntityDraw, skins: &Skins) -> Drawn {
    if other_drawer(out, d, skins) {
        return Drawn::all(out.vertices.len());
    }
    let drawn = draw_body(out, d, skins);
    leash::rope(out, d, skins);
    drawn
}

/// Where the full-bright vertices start, and the vertex ranges that stay free of the hurt flag.
pub(super) struct Drawn {
    pub bright: usize,
    pub plain: Vec<std::ops::Range<usize>>,
}

impl Drawn {
    fn all(bright: usize) -> Self {
        Self {
            bright,
            plain: Vec::new(),
        }
    }
}

/// Projectiles, dropped items, item frames and paintings, which skip the body model; `true` when
/// `d` was one of them.
fn other_drawer(out: &mut MeshData, d: &EntityDraw, skins: &Skins) -> bool {
    if d.class == Class::Orb {
        projectile::orb(out, d, skins);
        return true;
    }
    if let Class::Object(id) = d.class {
        if projectile::handles(id) {
            projectile::build(out, id, d, skins);
            return true;
        }
        if crystal::handles(id) {
            crystal::build(out, d, skins);
            return true;
        }
        if box_object(out, id, d, skins) {
            return true;
        }
        if vehicle::handles(id) {
            vehicle::build(out, d, skins);
            return true;
        }
        // Dropped items draw through `item::build`, TNT and falling blocks through `block::build`, item
        // frames through `hanging::build`.
        if matches!(id, 2 | 50 | 70 | 71) {
            return true;
        }
    }
    d.class == Class::Painting
}

/// Objects that are one box model: the wither skull and the leash knot.
fn box_object(out: &mut MeshData, id: i8, d: &EntityDraw, skins: &Skins) -> bool {
    match id {
        skull::ID => skull::build(out, d, skins),
        leash::KNOT => leash::knot(out, d, skins),
        _ => return false,
    }
    true
}

/// `LivingEntityRenderer.renderModel` skips the body of an invisible entity unless the viewer can
/// see it, then draws it at `GHOST_ALPHA`; layers still draw.
fn emit_body(
    out: &mut MeshData,
    xf: &Xf,
    m: &Model,
    (d, skins): (&EntityDraw, &Skins),
    (skin, tint): (Skin, [f32; 3]),
    shown: impl Fn(usize) -> bool,
) {
    let start = out.vertices.len();
    if !d.invisible || d.look.ghost {
        for (i, part) in m.parts.iter().enumerate() {
            if shown(i) && (part.inflate == 0.0 || skin != Skin::White) {
                emit_part(out, xf, part, part.inflate, tint, skins.v_offset(skin));
            }
        }
    }
    if d.invisible {
        for v in &mut out.vertices[start..] {
            v.color[3] = GHOST_ALPHA;
        }
    }
}

/// The body model, its armor and layers; returns where the full-bright layers start.
fn draw_body(out: &mut MeshData, d: &EntityDraw, skins: &Skins) -> Drawn {
    if d.class == Class::Object(78) {
        return armorstand::draw(out, d, skins);
    }
    let m = model(d);
    let (skin, tint) = base_look(&m, d, skins);
    let tint = tint.map(|c| c * mobs3::wet_factor(d));
    let generic = m.skin == Skin::White
        && matches!(d.class, Class::Mob(_) | Class::Object(_))
        && m.parts.len() == 1;
    let xf = Xf::new(d, generic);
    let player = matches!(d.class, Class::Player { .. });
    // `RenderPlayer.setModelVisibilities`: a spectator shows only the head and the hat layer.
    let shown = |i: usize| match player {
        false => true,
        true if d.look.spectator => i <= 1,
        true => player_part_bit(i).is_none_or(|bit| d.look.skin_parts & bit != 0),
    };

    emit_body(out, &xf, &m, (d, skins), (skin, tint), shown);
    let holds = matches!(
        d.class,
        Class::Player { .. } | Class::Mob(53 | 54 | 57 | 51)
    );
    let armor_start = out.vertices.len();
    if holds {
        emit_armor(out, &xf, &armor_model(d), d, skins);
    }
    let armor = armor_start..out.vertices.len();
    let mut drawn = emit_layers(out, &xf, &m, d, skins);
    drawn.plain.push(armor);
    drawn
}

/// The cape, stuck arrows and the model layers; returns where the full-bright
/// layers start and which vertices stay free of the hurt flag.
fn emit_layers(out: &mut MeshData, xf: &Xf, m: &Model, d: &EntityDraw, skins: &Skins) -> Drawn {
    let first = out.vertices.len();
    if let (Some(sway), Some(cape)) = (d.look.cape, d.skin.and_then(|k| skins.cape(k))) {
        if cape_shown(d) {
            emit_cape(out, xf, d, sway, skins.v_offset(cape));
        }
    }
    ears::emit(out, xf, m, d, skins);
    arrows::emit(out, xf, m, d, skins);
    let mut plain = Vec::new();
    plain.push(first..out.vertices.len());
    let mut bright = None;
    let layers = mobs::layers(d, m).into_iter().chain(mobs3::layers(d, m));
    for layer in layers.filter(|l| skins.has(l.skin)) {
        if layer.bright {
            bright.get_or_insert(out.vertices.len());
        }
        let v_off = skins.v_offset(layer.skin);
        let from = out.vertices.len();
        for part in &layer.parts {
            emit_part(out, xf, part, part.inflate, layer.tint, v_off);
        }
        if layer.skin == Skin::Slime {
            out.vertices[from..]
                .iter_mut()
                .for_each(|v| v.color[3] = BLEND_ALPHA);
        }
        if layer.bright {
            out.vertices[from..]
                .iter_mut()
                .for_each(|v| v.color[3] = EYES_ALPHA);
        }
        if !layer.colors_when_damaged {
            plain.push(from..out.vertices.len());
        }
    }
    Drawn {
        bright: bright.unwrap_or(out.vertices.len()),
        plain,
    }
}

/// (slot: boots, leggings, chest, helmet), part indices, grow, texture layer
const ARMOR_PIECES: [(usize, &[usize], f32, u8); 4] = [
    (0, &[5, 6], 1.0, 1),
    (1, &[2, 5, 6], 0.5, 2),
    (2, &[2, 3, 4], 1.0, 1),
    (3, &[0], 1.0, 1),
];

/// `ArmorLayer`: head, chest and arms, leggings and boots draw the armor texture over the body,
/// grown by 1 pixel (layer 1) or half a pixel (leggings, layer 2).
fn emit_armor(out: &mut MeshData, xf: &Xf, m: &Model, d: &EntityDraw, skins: &Skins) {
    for (slot, parts, grow, layer) in ARMOR_PIECES {
        let item = d.armor[slot];
        let Some(base) = Skin::armor(item, layer, false) else {
            continue;
        };
        let leather = item <= 301;
        let dye = d.armor_dye[slot].unwrap_or(LEATHER_DEFAULT);
        let dye = [16, 8, 0].map(|shift| ((dye >> shift) & 0xFF) as f32 / 255.0);
        let (tint, layers) = if leather { (dye, 2) } else { ([1.0; 3], 1) };
        for pass in 0..layers {
            let Some((v_off, color)) = armor_pass(item, layer, pass, base, tint, skins) else {
                break;
            };
            for &i in parts {
                emit_part(out, xf, &m.parts[i], grow, color, v_off);
            }
        }
    }
}

/// Texture v offset and color of one armor pass; `None` when the overlay pass has no texture.
fn armor_pass(
    item: i16,
    layer: u8,
    pass: u8,
    base: Skin,
    tint: [f32; 3],
    skins: &Skins,
) -> Option<(f32, [f32; 3])> {
    let skin = if pass == 0 {
        base
    } else {
        Skin::armor(item, layer, true).filter(|o| skins.has(*o))?
    };
    Some(if skins.has(skin) {
        (
            skins.v_offset(skin),
            if pass == 0 { tint } else { [1.0; 3] },
        )
    } else {
        (
            skins.v_offset(Skin::White),
            armor_tint(item).unwrap_or([1.0; 3]),
        )
    })
}

/// Color of undyed leather armor, `ItemArmor.getColor`.
const LEATHER_DEFAULT: i32 = 0xA0_65_40;

fn fallback_tint(skin: Skin) -> [f32; 3] {
    if let Some(c) = mob_tint(skin) {
        return c;
    }
    match skin {
        Skin::Steve | Skin::Alex => [0.75, 0.6, 0.5],
        Skin::Zombie => [0.35, 0.6, 0.3],
        Skin::Skeleton => [0.85, 0.85, 0.8],
        Skin::PigZombie => [0.8, 0.55, 0.5],
        Skin::Creeper => [0.3, 0.7, 0.25],
        Skin::Pig => [0.95, 0.65, 0.65],
        Skin::Cow => [0.4, 0.3, 0.25],
        Skin::Mooshroom => [0.6, 0.15, 0.15],
        Skin::Armor(_) | Skin::GuardianElder => [0.7; 3],
        Skin::ArmorStand => [0.65, 0.5, 0.35],
        Skin::Arrow
        | Skin::Snowball
        | Skin::Egg
        | Skin::EnderPearl
        | Skin::FireCharge
        | Skin::Bobber
        | Skin::Firework
        | Skin::EnderEye
        | Skin::XpBottle
        | Skin::SplashPotion => [0.8, 0.8, 0.85],
        _ => [1.0; 3],
    }
}

/// Flat color of a mob texture that has no vertex tint of its own.
fn mob_tint(skin: Skin) -> Option<[f32; 3]> {
    Some(match skin {
        Skin::Villager(_) | Skin::Witch => [0.7, 0.55, 0.45],
        Skin::IronGolem => [0.75, 0.75, 0.7],
        Skin::Silverfish => [0.5, 0.5, 0.52],
        Skin::Chicken | Skin::Snowman => [0.95; 3],
        Skin::Sheep | Skin::SheepFur => [0.9; 3],
        Skin::Spider | Skin::CaveSpider => [0.25, 0.22, 0.2],
        Skin::Enderman => [0.1, 0.08, 0.12],
        Skin::SpiderEyes | Skin::EndermanEyes => [1.0; 3],
        Skin::Slime => [0.35, 0.75, 0.3],
        Skin::MagmaCube => [0.45, 0.12, 0.05],
        Skin::Blaze => [0.9, 0.7, 0.1],
        Skin::Ghast | Skin::GhastShooting => [0.92; 3],
        Skin::Bat => [0.3, 0.22, 0.15],
        _ => return None,
    })
}

fn skin_dims() -> [f32; 2] {
    [Skins::width() as f32, Skins::height() as f32]
}

/// `ModelBox`: six quads with the unfolded-cuboid texture layout of a `layout`-sized box at `uv`
/// (texels, plus `v_off`); `size` may be larger (inflate).
#[allow(
    clippy::too_many_arguments,
    reason = "box dimensions and texture layout can vary independently"
)]
pub(crate) fn add_box(
    out: &mut MeshData,
    tf: &dyn Fn(V3) -> V3,
    min: V3,
    size: V3,
    layout: V3,
    uv0: (f32, f32),
    mirror: bool,
    v_off: f32,
    color: [f32; 3],
    tex: [f32; 2],
) {
    add_box_lit(
        out, tf, min, size, layout, uv0, mirror, v_off, color, tex, 1.0,
    );
}

/// [`add_box`] with GL normals of length `normal_len`: a renderer that scales the model view
/// without `GL_RESCALE_NORMAL` shrinks the normals, and GL then dims the diffuse light by that length.
#[allow(
    clippy::too_many_arguments,
    reason = "box dimensions and texture layout can vary independently"
)]
pub(crate) fn add_box_lit(
    out: &mut MeshData,
    tf: &dyn Fn(V3) -> V3,
    min: V3,
    size: V3,
    layout: V3,
    (u0, v0): (f32, f32),
    mirror: bool,
    v_off: f32,
    color: [f32; 3],
    tex: [f32; 2],
    normal_len: f32,
) {
    let [x1, y1, z1] = min;
    let [x2, y2, z2] = [min[0] + size[0], min[1] + size[1], min[2] + size[2]];
    // `ModelBox` lays the texture out by the box size, not by the inflated geometry.
    let [w, h, d] = layout;
    let at = Skins::uv_offset(v_off);
    let uv = |u: f32, v: f32| [u / tex[0] + at[0], v / tex[1] + at[1]];
    // (corners in model space, texel corners, outward model-space normal)
    let mut faces: [Face; 6] = [
        // +x: u grows with z
        (
            [[x2, y1, z1], [x2, y1, z2], [x2, y2, z2], [x2, y2, z1]],
            [
                uv(u0 + d + w, v0 + d),
                uv(u0 + d + w + d, v0 + d),
                uv(u0 + d + w + d, v0 + d + h),
                uv(u0 + d + w, v0 + d + h),
            ],
            [1.0, 0.0, 0.0],
        ),
        // -x: u grows as z falls
        (
            [[x1, y1, z2], [x1, y1, z1], [x1, y2, z1], [x1, y2, z2]],
            [
                uv(u0, v0 + d),
                uv(u0 + d, v0 + d),
                uv(u0 + d, v0 + d + h),
                uv(u0, v0 + d + h),
            ],
            [-1.0, 0.0, 0.0],
        ),
        // top (y1)
        (
            [[x1, y1, z2], [x2, y1, z2], [x2, y1, z1], [x1, y1, z1]],
            [
                uv(u0 + d, v0),
                uv(u0 + d + w, v0),
                uv(u0 + d + w, v0 + d),
                uv(u0 + d, v0 + d),
            ],
            [0.0, -1.0, 0.0],
        ),
        // bottom (y2): `ModelBox` flips v, so the front edge takes row v + d
        (
            [[x1, y2, z1], [x2, y2, z1], [x2, y2, z2], [x1, y2, z2]],
            [
                uv(u0 + d + w, v0 + d),
                uv(u0 + d + 2.0 * w, v0 + d),
                uv(u0 + d + 2.0 * w, v0),
                uv(u0 + d + w, v0),
            ],
            [0.0, 1.0, 0.0],
        ),
        // front (z1): u grows with x
        (
            [[x1, y1, z1], [x2, y1, z1], [x2, y2, z1], [x1, y2, z1]],
            [
                uv(u0 + d, v0 + d),
                uv(u0 + d + w, v0 + d),
                uv(u0 + d + w, v0 + d + h),
                uv(u0 + d, v0 + d + h),
            ],
            [0.0, 0.0, -1.0],
        ),
        // back (z2): u grows as x falls
        (
            [[x2, y1, z2], [x1, y1, z2], [x1, y2, z2], [x2, y2, z2]],
            [
                uv(u0 + 2.0 * d + w, v0 + d),
                uv(u0 + 2.0 * d + 2.0 * w, v0 + d),
                uv(u0 + 2.0 * d + 2.0 * w, v0 + d + h),
                uv(u0 + 2.0 * d + w, v0 + d + h),
            ],
            [0.0, 0.0, 1.0],
        ),
    ];
    if mirror {
        let (plus, minus) = (faces[0].1, faces[1].1);
        (faces[0].1, faces[1].1) = (minus, plus);
        for f in &mut faces {
            f.1.swap(0, 1);
            f.1.swap(2, 3);
        }
    }
    for (corners, uvs, normal) in faces {
        // GL lights the face by its normal turned through the model view, so the shade follows
        // the world direction the face ends up facing.
        let shade = if UNSHADED.get() {
            1.0
        } else {
            let (a, b) = (
                tf(corners[0]),
                tf(std::array::from_fn(|i| corners[0][i] + normal[i])),
            );
            0.4 + (mooshroom::gl_light_raw(sub(b, a)) - 0.4) * normal_len
        };
        let mut order = [0usize, 1, 2, 3];
        let e1 = sub(corners[1], corners[0]);
        let e2 = sub(corners[2], corners[0]);
        if dot(cross(e1, e2), normal) < 0.0 {
            order = [0, 3, 2, 1];
        }
        let lit = color.map(|c| (c * shade).min(1.0));
        let base = out.vertices.len() as u32;
        for i in order {
            out.vertices.push(Vertex {
                pos: tf(corners[i]),
                uv: uvs[i],
                color: [lit[0], lit[1], lit[2], 1.0],
                light: [1.0, 1.0],
            });
        }
        out.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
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

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// One name tag for the HUD: `screen` is the top-centre of the text in pixels, `scale` the pixels
/// per font pixel (vanilla's 0.02666667 blocks per font pixel, so tags shrink with distance), and
/// `anchor` the world point the tag hangs from. A `sneaking` tag is faint only: no solid pass.
pub struct NameTag {
    pub screen: [f32; 2],
    pub scale: f32,
    pub anchor: [f64; 3],
    pub sneaking: bool,
    /// A player on a team: `LivingEntityRenderer.shouldRenderNameTag` returns the team's visibility
    /// before it reaches the `isGuiEnabled` test, so F1 does not hide this tag.
    pub team: bool,
    pub text: String,
}

/// `canRenderName` of the entity's renderer, before the distance test: armor stands follow the
/// always-show byte alone, other mobs need it or the crosshair, players only need to be visible.
fn shows_name(d: &EntityDraw) -> bool {
    if let (Class::Player { .. }, Some(shown)) = (&d.class, d.team_tag.shown) {
        return shown;
    }
    match d.class {
        Class::Object(78) => d.always_name,
        // `EntityLivingBase.getAlwaysRenderNameTagForRender` is false: mobs ignore the byte.
        Class::Mob(_) => !d.invisible && !d.ridden && d.pointed,
        Class::Player { .. } => !d.invisible && !d.ridden,
        _ => d.always_name,
    }
}

/// Name tags in range, above the hitbox (`RendererLivingEntity.renderName`: 64 blocks, sneaking 32,
/// measured from the viewer's feet). `view_proj` maps world space to clip space; positions are in
/// `0..width` by `0..height` pixels.
pub fn nametags(
    draws: &[EntityDraw],
    viewer: [f64; 3],
    view_proj: &[[f32; 4]; 4],
    fov_deg: f32,
    width: f32,
    height: f32,
) -> Vec<NameTag> {
    let view = TagView {
        view_proj,
        px_per_block: height * 0.5 / (fov_deg.to_radians() * 0.5).tan(),
        size: [width, height],
    };
    draws
        .iter()
        .filter_map(|d| {
            let name = d.name.as_ref()?;
            if !shows_name(d) {
                return None;
            }
            let dist_sq: f64 = (0..3).map(|i| (d.pos[i] - viewer[i]).powi(2)).sum();
            let limit = if d.sneaking { 32.0 } else { 64.0 };
            (dist_sq < limit * limit).then(|| view.tags(d, name, dist_sq))
        })
        .flatten()
        .collect()
}

/// The projection that places name tags.
struct TagView<'a> {
    view_proj: &'a [[f32; 4]; 4],
    px_per_block: f32,
    size: [f32; 2],
}

impl TagView<'_> {
    /// The tags of one entity in range: its name, and for a standing player in front of a below-name
    /// objective the score line (`RenderPlayer.renderNameTag`: within 10 blocks, the test is on the squared
    /// distance) with the name moved up by one line.
    fn tags(&self, d: &EntityDraw, name: &str, dist_sq: f64) -> Vec<NameTag> {
        let mut y = d.pos[1] + f64::from(d.size.1) + 0.5;
        if d.child {
            y -= f64::from(d.size.1) / 2.0;
        }
        y -= sneak::tag_drop(d);
        let below =
            d.team_tag.below.as_ref().filter(|_| {
                matches!(d.class, Class::Player { .. }) && !d.sneaking && dist_sq < 100.0
            });
        let name_y = if below.is_some() {
            y + BELOW_NAME_LIFT
        } else {
            y
        };
        below
            .and_then(|b| self.tag(d, y, b))
            .into_iter()
            .chain(self.tag(d, name_y, name))
            .collect()
    }

    fn tag(&self, d: &EntityDraw, y: f64, text: &str) -> Option<NameTag> {
        let anchor = [d.pos[0], y, d.pos[2]];
        let p = anchor.map(|v| v as f32);
        let m = self.view_proj;
        let c: Vec<f32> = (0..4)
            .map(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
            .collect();
        // 1.8.9 `renderLivingLabel` tests for "deadmau5", but gets `getFormattedText()` (ends in a reset
        // code), so the test never matches and no tag is lifted.
        let scale = 0.026_666_67 * self.px_per_block / c[3];
        (c[3] > 0.0).then(|| NameTag {
            screen: [
                (c[0] / c[3] * 0.5 + 0.5) * self.size[0],
                (0.5 - c[1] / c[3] * 0.5) * self.size[1],
            ],
            scale,
            anchor,
            sneaking: d.sneaking,
            team: matches!(d.class, Class::Player { .. }) && d.team_tag.shown.is_some(),
            text: text.into(),
        })
    }
}

/// `fontHeight * 1.15 * 0.02666667` blocks: how far `renderNameTag` lifts the name over the score line.
const BELOW_NAME_LIFT: f64 = 9.0 * 1.15 * 0.026_666_67;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn box_faces_take_the_gl_light_of_their_world_direction() {
        let mut out = MeshData::default();
        // Model y points down: flip it so the world sees the box right way up.
        let up = |p: V3| [p[0], -p[1], p[2]];
        let (zero, two) = ([0.0; 3], [2.0; 3]);
        add_box(
            &mut out,
            &up,
            zero,
            two,
            two,
            (0.0, 0.0),
            false,
            0.0,
            [1.0; 3],
            [64.0; 2],
        );
        let mut shades: Vec<f32> = out.vertices.chunks(4).map(|q| q[0].color[0]).collect();
        shades.sort_by(f32::total_cmp);
        let (x, z) = (0.4 + 0.6 * 0.2 / 1.2369, 0.4 + 0.6 * 0.7 / 1.2369);
        // bottom, the two x faces, the two z faces, top
        for (got, want) in shades.iter().zip([0.4, x, x, z, z, 1.0]) {
            assert!((got - want).abs() < 1e-3, "{shades:?}");
        }
    }

    pub(crate) fn steve() -> EntityDraw {
        EntityDraw {
            class: Class::Player { slim: false },
            pos: [10.0, 64.0, 10.0],
            yaw: 0.0,
            head_yaw: 0.0,
            pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            swing: 0.0,
            age: 0.0,
            sneaking: false,
            hurt: false,
            death_time: 0.0,
            invisible: false,
            size: (0.6, 1.8),
            held: 0,
            armor: [0; 4],
            armor_dye: [None; 4],
            armor_glint: [false; 4],
            held_glint: false,
            held_damage: 0,
            held_dye: None,
            stack: None,
            hover_start: 0.0,
            hang: Default::default(),
            name: None,
            team_tag: TeamTag::default(),
            skin: None,
            burning: false,
            eye_height: 1.62,
            always_name: false,
            pointed: false,
            ridden: false,
            child: false,
            using: None,
            view: [0.0; 2],
            line: None,
            look: Look::default(),
        }
    }

    #[test]
    fn inflating_a_box_keeps_its_texture_layout() {
        let uvs = |grow: f32| {
            let mut out = MeshData::default();
            let (min, size) = (
                [-4.0 - grow, -grow, -2.0 - grow],
                [8.0 + 2.0 * grow, 12.0 + 2.0 * grow, 4.0 + 2.0 * grow],
            );
            add_box(
                &mut out,
                &|p| p,
                min,
                size,
                [8.0, 12.0, 4.0],
                (16.0, 16.0),
                false,
                0.0,
                [1.0; 3],
                [64.0, 64.0],
            );
            out.vertices.iter().map(|v| v.uv).collect::<Vec<_>>()
        };
        assert_eq!(uvs(1.0), uvs(0.0));
        // The back face of the body unfolds at u 32..40, v 20..32.
        let back = uvs(1.0);
        assert!(back
            .iter()
            .any(|uv| uv[0] == 40.0 / 64.0 && uv[1] == 32.0 / 64.0));
        assert!(back
            .iter()
            .all(|uv| uv[0] >= 16.0 / 64.0 && uv[0] <= 40.0 / 64.0));
    }

    fn mesh(d: &EntityDraw) -> MeshData {
        build(std::slice::from_ref(d), &Skins::flat(), |_| [1.0, 1.0])
    }

    fn extent(m: &MeshData, axis: usize) -> f32 {
        let (lo, hi) = m.vertices.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
            (lo.min(v.pos[axis]), hi.max(v.pos[axis]))
        });
        hi - lo
    }

    #[test]
    fn every_ported_mob_draws_at_its_vanilla_height() {
        // Heights in blocks from the 1.8.9 Model* boxes: (24 - top) / 16 times the render scale.
        let mobs = [
            (120u8, 34.0 / 16.0 * 0.9375),
            (60, 0.5),
            (93, 0.9375),
            (91, 1.41),
        ];
        let mut bad = Vec::new();
        for (id, expected) in mobs {
            let mut d = steve();
            d.class = Class::Mob(id);
            let m = mesh(&d);
            let h = extent(&m, 1);
            if m.vertices.is_empty() || (h - expected).abs() > 0.05 {
                bad.push((id, h, expected));
            }
        }
        for id in [99u8, 52, 59, 58] {
            let mut d = steve();
            d.class = Class::Mob(id);
            if mesh(&d).vertices.is_empty() {
                bad.push((id, 0.0, 0.0));
            }
        }
        assert!(bad.is_empty(), "(id, got, expected): {bad:?}");
    }

    #[test]
    fn cave_spider_is_seven_tenths_of_a_spider() {
        let mut d = steve();
        d.class = Class::Mob(mobs::SPIDER);
        let spider = extent(&mesh(&d), 0);
        d.class = Class::Mob(mobs::CAVE_SPIDER);
        let cave = extent(&mesh(&d), 0);
        assert!((cave / spider - 0.7).abs() < 0.01, "{cave} / {spider}");
    }

    #[test]
    fn player_skin_layers_and_cape_add_geometry() {
        let img = |w, h| crate::assets::Image {
            width: w,
            height: h,
            rgba: vec![255; w * h * 4],
        };
        let mut skins = Skins::flat();
        skins.set_player(1, &img(64, 64));
        let mut d = steve();
        d.skin = Some(1);
        let count = |skins: &Skins, d: &EntityDraw| {
            build(std::slice::from_ref(d), skins, |_| [1.0, 1.0])
                .vertices
                .len()
        };
        d.look.skin_parts = 0x00;
        let bare = count(&skins, &d);
        d.look.skin_parts = 0x7F;
        // Hat, jacket, two sleeves and two pants legs: six extra boxes of 24 vertices.
        let layered = count(&skins, &d);
        assert_eq!(layered, bare + 6 * 24);
        d.look.cape = Some(CapeSway::default());
        assert_eq!(count(&skins, &d), layered);
        skins.set_cape(1, &img(64, 32));
        assert_eq!(count(&skins, &d), layered + 24);
    }

    #[test]
    fn a_sneaking_cape_pivots_two_model_pixels_down() {
        // `ModelRenderer.render` adds the 2 px `rotationPointY` before the cape's rotations, so the
        // sneak pitch foreshortens the shift to about 0.024 block. Without the pivot this is zero.
        let mut d = steve();
        d.look.local = true; // no `RenderPlayer` sneak drop: only the pivot moves
        let mut mean_y = |sneaking: bool| {
            d.sneaking = sneaking;
            let mut out = MeshData::default();
            emit_cape(&mut out, &Xf::new(&d, false), &d, CapeSway::default(), 0.0);
            out.vertices.iter().map(|v| v.pos[1]).sum::<f32>() / out.vertices.len() as f32
        };
        let drop = mean_y(false) - mean_y(true);
        assert!(
            (0.018..0.030).contains(&drop),
            "cape mean drop {drop}, expected about 0.024 block"
        );
    }

    #[test]
    fn invisible_player_keeps_armor_but_not_the_body() {
        let count = |d: &EntityDraw| {
            build(std::slice::from_ref(d), &Skins::flat(), |_| [1.0, 1.0])
                .vertices
                .len()
        };
        let mut d = steve();
        d.invisible = true;
        assert_eq!(count(&d), 0);
        // The held item is a model in `item`, not part of this mesh.
        d.held = 276;
        assert_eq!(count(&d), 0);
        d.armor = [310; 4];
        let worn = count(&d);
        assert!(worn > 0);
        d.invisible = false;
        assert!(count(&d) > worn);
    }

    #[test]
    fn skeleton_left_limbs_sample_the_mirrored_right_limb_regions() {
        // Rows 48..64 of the 64x64 layout hold the player's left arm (u 32..48) and leg (u 16..32).
        let in_left_limb_rows = |d: EntityDraw| {
            build(&[d], &Skins::flat(), |_| [1.0, 1.0])
                .vertices
                .iter()
                .filter(|p| {
                    let at = Skins::uv_offset(Skins::flat().v_offset(Skin::White));
                    let (u, v) = (
                        (p.uv[0] - at[0]) * Skins::width() as f32,
                        (p.uv[1] - at[1]) * Skins::height() as f32,
                    );
                    (48.0..=64.0).contains(&v) && (32.0..=96.0).contains(&u)
                })
                .count()
        };
        let mut skeleton = steve();
        skeleton.class = Class::Mob(51);
        assert!(in_left_limb_rows(steve()) > 0);
        assert_eq!(in_left_limb_rows(skeleton), 0);
    }

    #[test]
    fn bow_and_block_poses_match_vanilla_model_biped_angles() {
        // Vanilla 1.8.9 ModelBiped.setRotationAngles, age 0: sway z = 0.1, sway x = 0.
        let mut pose = Pose {
            r_arm: [0.0; 3],
            l_arm: [0.0; 3],
            body_rot: [0.0; 3],
            r_arm_pivot: [0.0; 3],
            l_arm_pivot: [0.0; 3],
            head_pivot: [0.0; 3],
            leg_pivots: [[0.0; 3]; 2],
        };
        pose.aim_bow(0.25, 0.5, 0.0);
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        let arm_x = -FRAC_PI_2 + 0.25;
        assert!(close(pose.r_arm, [arm_x, 0.4, 0.1]), "{:?}", pose.r_arm);
        assert!(close(pose.l_arm, [arm_x, 1.0, -0.1]), "{:?}", pose.l_arm);

        // itemInRightHand 1: x * 0.5 - 0.314159265; 3 (blocking): x * 0.5 - 3 * 0.314159265, yaw -PI/6.
        let mut held = [0.8, 0.2, 0.0];
        hold_item(&mut held, false);
        assert!(close(held, [0.4 - 0.314_159_27, 0.2, 0.0]));
        let mut blocking = [0.8, 0.2, 0.0];
        hold_item(&mut blocking, true);
        assert!(close(
            blocking,
            [0.4 - 3.0 * 0.314_159_27, -std::f32::consts::PI / 6.0, 0.0]
        ));
    }

    #[test]
    fn build_applies_bow_and_block_but_not_consume() {
        let verts = |held, using| {
            let d = EntityDraw {
                held,
                using,
                ..steve()
            };
            build(&[d], &Skins::flat(), |_| [1.0, 1.0]).vertices
        };
        let idle = verts(261, None);
        assert_ne!(idle, verts(261, Some(UseAction::Bow)));
        assert_ne!(verts(267, None), verts(267, Some(UseAction::Block)));
        assert_eq!(idle, verts(261, Some(UseAction::Consume)));
    }

    #[test]
    fn worn_armor_adds_one_box_per_covered_part() {
        let count = |armor: [i16; 4]| {
            let mut d = steve();
            d.armor = armor;
            build(&[d], &Skins::flat(), |_| [1.0, 1.0]).vertices.len()
        };
        let bare = count([0; 4]);
        // boots 2 boxes, leggings 3, chestplate 3, helmet 1; a box has 24 vertices.
        assert_eq!(count([309, 0, 0, 0]) - bare, 2 * 24);
        assert_eq!(count([0, 308, 0, 0]) - bare, 3 * 24);
        assert_eq!(count([0, 0, 307, 0]) - bare, 3 * 24);
        assert_eq!(count([0, 0, 0, 306]) - bare, 24);
        assert_eq!(count([309, 308, 307, 306]) - bare, 9 * 24);
    }

    #[test]
    fn hurt_flag_covers_the_body_but_not_armor() {
        let flagged = |armor: [i16; 4], hurt: bool| {
            let mut d = steve();
            d.armor = armor;
            d.hurt = hurt;
            mesh(&d)
                .vertices
                .iter()
                .map(|v| v.light[1] >= HURT_FLAG)
                .collect::<Vec<_>>()
        };
        let bare = flagged([0; 4], true);
        let armored = flagged([309, 308, 307, 306], true);
        assert!(bare.iter().all(|&f| f));
        assert_eq!(armored.len(), bare.len() + 9 * 24);
        assert!(armored[..bare.len()].iter().all(|&f| f));
        assert!(armored[bare.len()..].iter().all(|&f| !f));
    }

    #[test]
    fn armor_items_map_to_their_layer_textures() {
        assert_eq!(Skin::armor(298, 1, false), Some(Skin::Armor(0)));
        assert_eq!(Skin::armor(300, 2, false), Some(Skin::Armor(1)));
        assert_eq!(Skin::armor(310, 1, false), Some(Skin::Armor(6)));
        assert_eq!(Skin::armor(317, 2, false), Some(Skin::Armor(9)));
        assert_eq!(Skin::armor(299, 2, true), Some(Skin::Armor(11)));
        assert_eq!(Skin::armor(306, 1, true), None);
        assert_eq!(Skin::armor(276, 1, false), None);
    }

    #[test]
    fn glint_layer_covers_only_enchanted_pieces() {
        let mut d = steve();
        d.armor = [313, 0, 0, 0];
        d.held = 276;
        assert!(build_glint(&[d.clone()], None).is_empty());
        d.armor_glint = [true, false, false, false];
        let boots = build_glint(&[d.clone()], None).vertices.len();
        assert_eq!(boots, 2 * 2 * 24, "two boot boxes, two passes");
        // The held item's glint is drawn with its model in `item`, not here.
        d.held_glint = true;
        assert_eq!(build_glint(&[d], None).vertices.len(), boots);
    }

    #[test]
    fn glint_uv_follows_vanilla_matrices() {
        // Armor pass 0: scale 1/3 after a 30 degree turn; pass 1 turns -30 degrees.
        let [x, y] = glint_uv_armor([1.0, 0.0], 0.0, 0);
        assert!((x - 30f32.to_radians().cos() / 3.0).abs() < 1e-6);
        assert!((y - 30f32.to_radians().sin() / 3.0).abs() < 1e-6);
        let [_, y] = glint_uv_armor([1.0, 0.0], 0.0, 1);
        assert!(y < 0.0);
        // Item pass 0 at ms 0: scale 8 and a -50 degree turn; the scroll adds 1 after 3000 ms.
        let [x, y] = glint_uv_item([1.0, 0.0], 0.0, 0);
        assert!((x - 8.0 * 50f32.to_radians().cos()).abs() < 1e-5);
        assert!((y + 8.0 * 50f32.to_radians().sin()).abs() < 1e-5);
        let near = glint_uv_item([0.0, 0.0], 2999.0, 0);
        assert!((near[0] - 8.0 * 2999.0 / 3000.0 / 8.0).abs() < 1e-5);
    }

    #[test]
    fn standing_player_spans_the_hitbox_height() {
        let m = build(&[steve()], &Skins::flat(), |_| [1.0, 1.0]);
        let ys = m.vertices.iter().map(|v| v.pos[1]);
        let (lo, hi) = (
            ys.clone().fold(f32::MAX, f32::min),
            ys.fold(f32::MIN, f32::max),
        );
        // Feet on the position, model feet at 24 px and head top at -8 px (the hat layer needs a skin), scaled by 15/16.
        assert!((lo - 64.0073).abs() < 0.01, "feet {lo}");
        assert!((hi - 65.8823).abs() < 0.01, "head {hi}");
    }

    #[test]
    fn nose_side_faces_plus_z_at_yaw_zero_and_minus_x_at_yaw_90() {
        // Skeleton arms are the same at both yaws; compare the head front quad (v = 8..16, u = 8..16).
        let front_z = |yaw: f32| {
            let mut d = steve();
            d.yaw = yaw;
            d.head_yaw = yaw;
            let m = build(&[d], &Skins::flat(), |_| [1.0, 1.0]);
            let at = Skins::uv_offset(Skins::flat().v_offset(Skin::White));
            let u = |x: f32| at[0] + x / Skins::width() as f32;
            let v = |y: f32| at[1] + y / Skins::height() as f32;
            let q: Vec<_> = m
                .vertices
                .iter()
                .filter(|p| (p.uv[0] - u(16.0)).abs() < 1e-4 && (p.uv[1] - v(8.0)).abs() < 1e-4)
                .collect();
            (q[0].pos[0] - 10.0, q[0].pos[2] - 10.0)
        };
        let (x0, z0) = front_z(0.0);
        assert!(z0 > 0.2 && x0.abs() < 0.3);
        let (x90, z90) = front_z(90.0);
        assert!(x90 < -0.2 && z90.abs() < 0.3);
    }

    #[test]
    fn every_face_of_a_box_winds_counter_clockwise_seen_from_outside() {
        let mut d = steve();
        d.class = Class::Object(100);
        d.size = (1.0, 1.0);
        let m = build(&[d], &Skins::flat(), |_| [1.0, 1.0]);
        let center = [10.0, 64.5, 10.0];
        assert_eq!(m.indices.len(), 36);
        for tri in m.indices.chunks(3) {
            let p: Vec<V3> = tri.iter().map(|&i| m.vertices[i as usize].pos).collect();
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let out = sub(p[0], center);
            assert!(dot(n, out) > 0.0, "inward face {p:?}");
        }
    }

    #[test]
    fn walking_swings_opposite_limbs_in_opposite_directions() {
        let mut d = steve();
        d.limb_swing = 1.0;
        d.limb_swing_amount = 1.0;
        let walking = build(&[d], &Skins::flat(), |_| [1.0, 1.0]);
        let idle = build(&[steve()], &Skins::flat(), |_| [1.0, 1.0]);
        assert_ne!(walking.vertices.len(), 0);
        assert_ne!(walking.vertices[100].pos, idle.vertices[100].pos);
    }

    #[test]
    fn attack_swing_follows_model_biped() {
        // `ModelBiped.setRotationAngles` at progress 0.5 and level head: sin((1 - 0.5^4) pi) * 1.2 + sin(pi / 2) * 0.7 * 0.75.
        let mut pose = Pose {
            r_arm: [0.0; 3],
            l_arm: [0.0; 3],
            body_rot: [0.0; 3],
            r_arm_pivot: [0.0; 3],
            l_arm_pivot: [0.0; 3],
            head_pivot: [0.0; 3],
            leg_pivots: [[0.0; 3]; 2],
        };
        pose.swing(0.5, 0.0);
        let expected = -((0.9375f32 * PI).sin() * 1.2 + 0.7 * 0.75);
        assert!((pose.r_arm[0] - expected).abs() < 1e-5, "{}", pose.r_arm[0]);
    }

    #[test]
    fn skeleton_arms_point_forward_like_zombie_arms() {
        let mut d = steve();
        d.class = Class::Mob(51);
        let arm = &model(&d).parts[3];
        assert!((arm.rot[0] + FRAC_PI_2).abs() < 0.1, "{}", arm.rot[0]);
    }

    #[test]
    fn dead_mob_rotates_about_its_feet() {
        let mut d = steve();
        d.class = Class::Mob(54);
        d.death_time = 20.0;
        let m = build(&[d], &Skins::flat(), |_| [1.0, 1.0]);
        let top = m.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        // Lying on its side the highest point is the half-width of the model, not the 1.8 block height.
        assert!(top < 64.0 + 0.6, "{top}");
    }

    #[test]
    fn light_comes_from_the_eye_cell_and_fire_stays_full_bright() {
        let seen = std::cell::Cell::new([0.0; 3]);
        let probe = |p: [f64; 3]| {
            seen.set(p);
            [0.2, 0.0]
        };
        let mut d = steve();
        d.eye_height = 1.62;
        let m = build(&[d.clone()], &Skins::flat(), probe);
        assert!(m.vertices.iter().all(|v| v.light == [0.2, 0.0]));
        assert!((seen.get()[1] - 65.62).abs() < 1e-3);
        d.burning = true;
        let m = build(&[d], &Skins::flat(), |_| [0.2, 0.0]);
        assert!(m.vertices.iter().all(|v| v.light == [1.0, 1.0]));
    }

    #[test]
    fn a_leash_knot_takes_the_light_of_its_own_block_not_the_one_under_its_corner() {
        let seen = std::cell::Cell::new([0.0; 3]);
        let mut d = steve();
        d.class = Class::Object(leash::KNOT);
        d.pos = [10.0, 4.0, 77.0];
        d.eye_height = -0.0625;
        build(&[d], &Skins::flat(), |p| {
            seen.set(p);
            [1.0, 0.0]
        });
        let p = seen.get().map(|c| c.floor());
        assert_eq!(p, [10.0, 4.0, 77.0]);
    }

    #[test]
    fn name_tag_rules_follow_the_renderer_class() {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // Looking down -z from the origin: clip w = -z, so put entities at z < 0.
        let tags = |mut d: EntityDraw| {
            d.pos = [0.0, 0.0, -10.0];
            d.name = Some("N".into());
            nametags(&[d], [0.0; 3], &flip(id), 70.0, 800.0, 600.0).len()
        };
        let mut stand = steve();
        stand.class = Class::Object(78);
        stand.invisible = true;
        assert_eq!(tags(stand.clone()), 0, "stand without the byte");
        stand.always_name = true;
        assert_eq!(tags(stand), 1, "invisible stand with the byte");
        let mut mob = steve();
        mob.class = Class::Mob(54);
        assert_eq!(tags(mob.clone()), 0, "named mob out of the crosshair");
        mob.pointed = true;
        assert_eq!(tags(mob.clone()), 1);
        mob.pointed = false;
        mob.always_name = true;
        assert_eq!(tags(mob), 0, "mob ignores the always-show byte");
        let mut player = steve();
        assert_eq!(tags(player.clone()), 1);
        player.invisible = true;
        assert_eq!(tags(player), 0, "invisible player");
        let mut far = steve();
        far.pos = [0.0, 0.0, -64.0];
        far.name = Some("N".into());
        assert!(nametags(&[far], [0.0; 3], &flip(id), 70.0, 800.0, 600.0).is_empty());
    }

    #[test]
    fn sneaking_ridden_and_child_tags_follow_render_name() {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let tag = |f: &dyn Fn(&mut EntityDraw)| {
            let mut d = steve();
            d.pos = [0.0, 0.0, -10.0];
            d.name = Some("N".into());
            f(&mut d);
            nametags(&[d], [0.0; 3], &flip(id), 70.0, 800.0, 600.0)
        };
        assert!(!tag(&|_| {})[0].sneaking);
        let sneak = &tag(&|d| d.sneaking = true)[0];
        assert!(sneak.sneaking);
        // `RenderPlayer.doRender` passes `y - 0.125` to `renderName` for a sneaking player that is not the local one.
        assert!((sneak.anchor[1] - (steve().size.1 as f64 + 0.5 - 0.25 - 0.125)).abs() < 1e-6);
        let own = &tag(&|d| {
            d.sneaking = true;
            d.look.local = true;
        })[0];
        assert!((own.anchor[1] - (steve().size.1 as f64 + 0.5 - 0.25)).abs() < 1e-6);
        let child = &tag(&|d| {
            d.child = true;
            d.size = (0.3, 0.9);
        })[0];
        assert!((child.anchor[1] - (0.9 + 0.5 - 0.45)).abs() < 1e-6);
        assert!(tag(&|d| d.ridden = true).is_empty());
    }

    fn boxes(m: &Model) -> Vec<([f32; 3], [f32; 3])> {
        m.parts.iter().map(|p| (p.min, p.size)).collect()
    }

    #[test]
    fn sneaking_biped_body_is_lowered_by_a_fifth_of_a_block_and_the_local_player_does_not_drop() {
        let mut d = steve();
        assert!(model(&d).parts.iter().all(|p| p.lower == 0.0));
        d.sneaking = true;
        assert!(model(&d).parts.iter().all(|p| p.lower == 3.2));
        assert_eq!(sneak_drop(&d), 0.125);
        d.look.local = true;
        assert_eq!(sneak_drop(&d), 0.0);
    }

    #[test]
    fn wither_skeleton_is_scaled_and_has_its_own_texture() {
        let mut d = steve();
        d.class = Class::Mob(51);
        assert_eq!(model(&d).skin, Skin::Skeleton);
        assert_eq!(model_scale(&d), [1.0, 1.0]);
        d.look.variant = 1;
        assert_eq!(model(&d).skin, Skin::WitherSkeleton);
        assert_eq!(model_scale(&d), [1.2, 1.2]);
    }

    #[test]
    fn skeleton_armor_has_the_limb_boxes_of_a_zombie() {
        let mut d = steve();
        d.class = Class::Mob(54);
        let zombie = boxes(&armor_model(&d));
        d.class = Class::Mob(51);
        assert_eq!(boxes(&armor_model(&d)), zombie);
        assert_ne!(boxes(&model(&d)), zombie);
    }

    #[test]
    fn drawn_skeleton_armor_is_as_wide_as_the_zombie_armor() {
        let skins = Skins::flat();
        let width = |class| {
            let mut d = steve();
            d.class = class;
            d.armor = [309, 308, 307, 306];
            let mut out = MeshData::default();
            emit_armor(&mut out, &Xf::new(&d, false), &armor_model(&d), &d, &skins);
            let xs = out.vertices.iter().map(|v| v.pos[0]);
            xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min)
        };
        let zombie = width(Class::Mob(54));
        assert!((width(Class::Mob(51)) - zombie).abs() < 1e-4, "{zombie}");
    }

    #[test]
    fn zombie_villager_has_the_tall_head_and_the_nose() {
        let mut d = steve();
        d.class = Class::Mob(54);
        d.look.variant = 1;
        let m = model(&d);
        assert_eq!(m.skin, Skin::ZombieVillager);
        assert_eq!(m.parts[0].size, [8.0, 10.0, 8.0]);
        assert_eq!(m.parts.last().unwrap().size, [2.0, 4.0, 2.0]);
        // The armor keeps the plain zombie head.
        assert_eq!(armor_model(&d).parts[0].size, [8.0; 3]);
    }

    #[test]
    fn xp_orb_is_a_point_three_block_textured_quad() {
        let skins = Skins::flat();
        let mut d = steve();
        d.class = Class::Orb;
        d.pos = [0.0; 3];
        d.look.xp = 3;
        let mut out = MeshData::default();
        projectile::orb(&mut out, &d, &skins);
        let ys = out.vertices.iter().map(|v| v.pos[1]);
        let (lo, hi) = ys.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        assert!((lo + 0.075).abs() < 1e-5 && (hi - 0.225).abs() < 1e-5);
        // `RenderXPOrb` never enables blending, so the alpha 128 of its colour does nothing: the quad stays opaque.
        assert!(out.vertices.iter().all(|v| v.color[3] == 1.0));
        let [ghosts, gel, eyes] = take_ghosts(&mut out);
        assert_eq!(
            (ghosts.indices.len(), gel.indices.len(), eyes.indices.len()),
            (0, 0, 0)
        );
        assert_eq!(out.indices.len(), 6);
    }

    #[test]
    fn team_decides_the_tag_and_below_name_lifts_it() {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let tags = |z: f64, f: &dyn Fn(&mut EntityDraw)| {
            let mut d = steve();
            d.pos = [0.0, 0.0, z];
            d.name = Some("N".into());
            d.team_tag.below = Some("17 HP".into());
            f(&mut d);
            nametags(&[d], [0.0; 3], &flip(id), 70.0, 800.0, 600.0)
        };
        let text = |t: &[NameTag]| t.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
        let near = tags(-9.9, &|_| {});
        assert_eq!(text(&near).len(), 2);
        let (below, name) = (
            near.iter().find(|t| t.text == "17 HP").unwrap(),
            near.iter().find(|t| t.text == "N").unwrap(),
        );
        assert!((name.anchor[1] - below.anchor[1] - 0.276).abs() < 1e-6);
        assert_eq!(
            text(&tags(-10.0, &|_| {})),
            ["N"],
            "10 blocks: squared distance is not under 100"
        );
        assert_eq!(text(&tags(-5.0, &|d| d.sneaking = true)), ["N"]);
        // A team with a visible tag shows an invisible player; `never` hides a visible one.
        let shown = |s: Option<bool>| move |d: &mut EntityDraw| d.team_tag.shown = s;
        assert_eq!(
            tags(-5.0, &|d| {
                d.invisible = true;
                shown(Some(true))(d)
            })
            .len(),
            2
        );
        assert!(tags(-5.0, &shown(Some(false))).is_empty());
    }

    /// `w = -z` so a point at negative z is in front, like the real projection.
    fn flip(mut m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
        m[2][3] = -1.0;
        m[3][3] = 0.0;
        m
    }

    #[test]
    fn a_swelling_creeper_grows_and_blinks_white_like_vanilla() {
        let mut d = EntityDraw {
            class: Class::Mob(CREEPER),
            ..steve()
        };
        assert_eq!(model_scale(&d), [1.0, 1.0]);
        assert_eq!(overlay_flag(&d), 0.0);
        // f = 15/28: (int) (f * 10) = 5 is odd, alpha (int) (f * 51) = 27.
        d.look.creeper_flash = 15.0 / 28.0;
        assert_eq!(overlay_flag(&d), WHITE_FLAG + 54.0);
        // f = 30/28: even (10), no overlay; the swell is (1.4, 1.1) times the wobble.
        d.look.creeper_flash = 30.0 / 28.0;
        assert_eq!(overlay_flag(&d), 0.0);
        let w = 1.0 + (d.look.creeper_flash * 100.0).sin() * d.look.creeper_flash * 0.01;
        assert_eq!(model_scale(&d), [1.4 * w, 1.1 / w]);
    }

    #[test]
    fn standing_creeper_matches_vanilla_world_height() {
        let d = EntityDraw {
            class: Class::Mob(CREEPER),
            pos: [0.0; 3],
            ..steve()
        };
        let xf = Xf::new(&d, false);
        let bounds: Vec<_> = creeper(&d)
            .parts
            .iter()
            .map(|part| {
                let mut mesh = MeshData::default();
                emit_part(&mut mesh, &xf, part, 0.0, [1.0; 3], 0.0);
                mesh.vertices
                    .iter()
                    .fold([f32::INFINITY, f32::NEG_INFINITY], |[min, max], v| {
                        [min.min(v.pos[1]), max.max(v.pos[1])]
                    })
            })
            .collect();
        // ModelCreeper at 1/16 scale, with RendererLivingEntity's 193/128-block offset.
        let expected = [[145, 209], [49, 145], [1, 49], [1, 49], [1, 49], [1, 49]];
        assert_eq!(bounds, expected.map(|pair| pair.map(|y| y as f32 / 128.0)));
    }

    #[test]
    fn only_a_visible_charged_creeper_gets_the_shell() {
        let mut d = EntityDraw {
            class: Class::Mob(CREEPER),
            ..steve()
        };
        assert!(build_charge(std::slice::from_ref(&d)).is_empty());
        d.look.powered = true;
        assert_eq!(
            build_charge(std::slice::from_ref(&d)).vertices.len(),
            6 * 24
        );
        d.invisible = true;
        assert!(build_charge(&[d]).is_empty());
    }

    #[test]
    fn creeper_shell_is_inflated_scrolled_and_dim() {
        let mut d = EntityDraw {
            class: Class::Mob(CREEPER),
            ..steve()
        };
        d.look.powered = true;
        d.age = 10.0;
        let a = build_charge(std::slice::from_ref(&d));
        d.age = 30.0;
        let b = build_charge(std::slice::from_ref(&d));
        for (va, vb) in a.vertices.iter().zip(&b.vertices) {
            assert_eq!(va.color, [0.5, 0.5, 0.5, 1.0]);
            assert_eq!(va.light, [1.0, 1.0]);
            assert_eq!(va.pos, vb.pos);
            assert!((vb.uv[0] - va.uv[0] - 0.2).abs() < 1e-5);
            assert!((vb.uv[1] - va.uv[1] - 0.2).abs() < 1e-5);
        }
        let xf = Xf::new(&d, false);
        let mut plain = MeshData::default();
        for part in creeper_parts(&d) {
            emit_part(&mut plain, &xf, &part, 0.0, [1.0; 3], 0.0);
        }
        let width = |m: &MeshData| {
            let xs = m.vertices.iter().map(|v| v.pos[0]);
            xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min)
        };
        // 2 model px of inflation per side is 4/16 block of extra width at yaw 0.
        let grown = width(&b) - width(&plain);
        assert!((grown - 0.25).abs() < 1e-4, "grown by {grown}");
    }
}
