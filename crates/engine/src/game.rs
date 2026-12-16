//! Window-free game state: chunks, the local player and the 20 TPS step.

use crate::arm_look::ArmLook;
use crate::swing::Swing;
use crate::weather::{raining_at, Weather};
use ferrocraft_net_client::{formatted_text, styled, CombatEventKind, NetEvent, Styled, TileEvent};
use std::collections::HashMap;
use world::border::WorldBorder;
use world::chunk::ChunkStore;
use world::dig::{self, Action, DigWorld, Digger, Frame, Hit};
use world::entities::{Entities, EntityEvent};
use world::horse::{self, HorseJump};
use world::inventory::{merchant, Inventory};
use world::tool::Mining;
use world::{Input, Player, World};

/// `EntityPlayer.getEyeHeight`: 1.62 above the feet, 0.08 lower while sneaking.
pub fn eye_height(sneaking: bool) -> f64 {
    if sneaking {
        1.62 - 0.08
    } else {
        1.62
    }
}

/// `damagedTime`: length of the hit animation in ticks.
const HURT_TICKS: u8 = 10;
const HURT_RESISTANT_TICKS: u8 = 20;
const CREATIVE: u8 = 1;
const SPECTATOR: u8 = 3;

/// Left-button state for one client tick, as `world::dig` wants it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attack {
    pub held: bool,
    pub presses: u32,
    /// `isUsingItem`: only the click counter runs.
    pub using: bool,
}

/// Changes that the renderer or the HUD must mirror.
#[derive(Debug, PartialEq)]
pub enum Effect {
    Upload(i32, i32),
    Remove(i32, i32),
    Clear,
    Chat(Vec<Styled>),
    ActionBar(String),
    /// The local player boarded a vehicle: `mount.onboard` goes to the action bar.
    Mounted,
    OpenWindow,
    CloseWindow,
    /// The server opened a window type this client lacks: answer with `CloseWindow(id)`.
    RejectWindow(u8),
    /// A server reply that must be answered with `confirm_transaction`.
    Confirm {
        window: u8,
        action: i16,
    },
    /// S36: the server asks the player to edit the sign at this block.
    EditSign([i32; 3]),
    /// Health fell to zero or below: the death screen.
    Died,
    /// Chest, sign, skull or banner data for the renderer.
    Tile(TileEvent),
}

/// `World.getCollidingBoundingBoxes`: the chunks, and for a player inside the border every block outside it
/// is stone, which is what stops the walk at the wall. `walls` is `WorldBorder::bounds`.
struct Collision<'a> {
    store: &'a ChunkStore,
    walls: Option<[f64; 4]>,
    /// `Entity.getCollisionShape` of every boat.
    entities: &'a [[f64; 6]],
}

impl World for Collision<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        if self
            .walls
            .is_some_and(|w| !WorldBorder::contains_block(w, x, z))
        {
            return 1 << 4;
        }
        self.store.get_block(x, y, z)
    }

    fn entity_boxes(&self) -> &[[f64; 6]] {
        self.entities
    }
}

/// `System.currentTimeMillis`, which the border's resize runs on.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `Entity.updateRidden`: add the vehicle's yaw and pitch change to the pending `delta`, wrap it to
/// +-180 and hand half of it, at most 10 degrees, to the rider this tick.
fn rider_turn(delta: &mut [f64; 2], vehicle: [f32; 2]) -> [f32; 2] {
    let mut step = [0.0f32; 2];
    for i in 0..2 {
        delta[i] += f64::from(vehicle[i]);
        while delta[i] >= 180.0 {
            delta[i] -= 360.0;
        }
        while delta[i] < -180.0 {
            delta[i] += 360.0;
        }
        let d = (delta[i] * 0.5).clamp(-10.0, 10.0);
        delta[i] -= d;
        step[i] = d as f32;
    }
    step
}

/// Local block removals of the dig state machine, remembering which chunks changed.
struct Local<'a> {
    store: &'a mut ChunkStore,
    touched: &'a mut Vec<(i32, i32)>,
    /// Position and old state of every block removed, for break sounds and particles.
    broken: &'a mut Vec<([i32; 3], u16)>,
}

impl DigWorld for Local<'_> {
    fn state(&self, [x, y, z]: [i32; 3]) -> u16 {
        self.store.get_block(x, y, z)
    }

    fn remove(&mut self, [x, y, z]: [i32; 3]) {
        self.broken.push(([x, y, z], self.store.get_block(x, y, z)));
        self.store.set_block(x, y, z, 0);
        self.touched.push((x >> 4, z >> 4));
    }
}

/// What the crosshair points at (`objectMouseOver`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    Entity(i32, f64),
    Block(Hit, f64),
    /// An entity beyond 3 blocks: no target, and it hides the block behind it.
    Miss,
}

impl Aim {
    pub fn entity(self) -> Option<i32> {
        match self {
            Aim::Entity(id, _) => Some(id),
            _ => None,
        }
    }

    pub fn block(self) -> Option<Hit> {
        match self {
            Aim::Block(h, _) => Some(h),
            _ => None,
        }
    }
}

pub struct Game {
    pub store: ChunkStore,
    pub entities: Entities,
    /// The local player's entity id, from `JoinGame`.
    pub entity_id: i32,
    pub entity_flags: u8,
    /// Sprint bit of the newest own S1C, until the input takes it (`Entity.isSprinting` reads the flag).
    pub sprint_sync: Option<bool>,
    pub vehicle: Option<i32>,
    /// `generic.maxHealth` per entity from S20; an entity without one has the base 20.
    max_health: std::collections::HashMap<i32, f64>,
    /// `getAbsorption` of the local player (metadata float 17).
    pub absorption: f32,
    /// `getAir` of the local player (metadata short 1).
    pub air: i32,
    /// `Entity.entityRiderYawDelta` and `entityRiderPitchDelta`: the vehicle's turn the rider has not followed yet.
    rider_turn: [f64; 2],
    pub horse_jump: HorseJump,
    /// `EntityAction` 5 boost waiting to be sent: the horse jump key was released this tick.
    pub horse_boost: Option<i32>,
    /// `World.getWorldBorder`, set by `S44`.
    pub border: WorldBorder,
    /// `Entity.isOutsideBorder` of the local player.
    border_outside: bool,
    /// `Minecraft.renderViewEntity` when it is not the local player: the spectated entity.
    /// Join and respawn set the player back without a shader change, as vanilla does.
    pub camera: Option<i32>,
    /// Creative mode (6 block entity reach instead of 3).
    pub creative: bool,
    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub gamemode: u8,
    digger: Digger,
    /// `RenderGlobal.damagedBlocks` of other players: breaker id to block, stage `0..=9` and the tick of the last packet.
    cracks: HashMap<i32, ([i32; 3], u8, u64)>,
    pub player: Option<Player>,
    /// Player position before the latest tick, for partial-tick interpolation.
    pub prev_pos: [f64; 3],
    /// Set by S08 until the engine has echoed the new pose to the server.
    pub teleported: bool,
    pub pitch: f32,
    pub disconnected: Option<String>,
    pub weather: Weather,
    /// Lightning bolts of Spawn Global Entity and the flash they cause.
    pub bolts: render::Bolts,
    pub swing: Swing,
    /// `renderArmPitch` and `renderArmYaw`.
    pub arm_look: ArmLook,
    /// Time of day from Time Update; the packet sends a negative value while the cycle is frozen.
    pub world_time: i64,
    /// `World.getTotalWorldTime` from Time Update: it advances every tick, even while the day is
    /// frozen. Block entities (beacon scan and beam scroll, banner sway) run on it.
    pub world_age: i64,
    /// `doDaylightCycle`, from the sign of the last Time Update.
    pub daylight_cycle: bool,
    /// `World.getSpawnPoint` from Spawn Position: the compass target.
    pub spawn: [i32; 3],
    /// `EntityPlayer.hasReducedDebug`: from `JoinGame` and entity status 22/23.
    pub reduced_debug: bool,
    /// Level type `flat` from `JoinGame`/`Respawn`: `Dimension.getFogSize` is 1 instead of 1/32.
    pub flat_world: bool,
    /// Dimension id from `JoinGame`/`Respawn`: -1 Nether, 0 Overworld, 1 End.
    pub dimension: i32,
    /// Client ticks since the world loaded (`EntityRenderer.rendererUpdateCount`).
    pub ticks: u64,
    pub inv: Inventory,
    /// Blocks the player broke locally since the app last drained this.
    pub broken: Vec<([i32; 3], u16)>,
    pub xp_total: i32,
    /// `EntityPlayer.getScore` (metadata 18) for the death screen.
    pub score: i32,
    /// `S42` kind 2 message for the local player, formatted; shown by the death screen.
    pub death_message: Option<String>,
    /// Entity id of the killer from the same packet; -1 when none.
    pub killer_id: i32,
    pub hardcore: bool,
    pub difficulty: u8,
    pub health: f32,
    /// `EntityPlayerSP.hasValidHealth`: the first health packet after a join or respawn is no damage.
    health_seen: bool,
    /// `EntityLivingBase.hurtTime`: ticks left of the hit animation.
    pub hurt_timer: u8,
    /// `Entity.hurtResistantTime`: set to 20 by damage statuses 2, 33, 36 and 37; the heart blink needs it.
    pub hurt_resistant: u8,
    /// `EntityPlayer.playerLocation` while `sleeping`: the bed the player lies in.
    pub bed: Option<[i32; 3]>,
    /// `EntityPlayer.sleepTimer`: counts to 100 in bed, then from 100 to 110 after waking.
    pub sleep_timer: i32,
    /// `EntityLivingBase.deathTime`: ticks since health reached zero, capped at 20.
    pub death_ticks: u8,
    pub food: i32,
    pub saturation: f32,
    pub xp_bar: f32,
    pub xp_level: i32,
    /// `PlayerCapabilities`: bit 0 invulnerable, 1 flying, 2 allow flying, 3 creative.
    pub abilities: u8,
    /// `PlayerCapabilities.walkSpeed`.
    pub walk_speed: f32,
    /// `PlayerCapabilities.flySpeed`.
    pub fly_speed: f32,
    /// `EntityPlayer.flyToggleTimer`: ticks left to double-tap jump.
    fly_toggle_timer: u8,
    /// `MovementInput.jump` of the previous tick.
    jump_held: bool,
    /// `ItemStack.animationsToGo` of each hotbar slot (the pick-up pop).
    pub bob: [i32; 9],
    /// The held slot got another item stack or another index: vanilla's `EntityPlayer.onUpdate`
    /// then clears the item use. The app takes the flag each tick.
    pub held_replaced: bool,
    /// Status 9 for the own player (`finishUsingItem`); the app takes the flag each tick.
    pub finished_use: bool,
    /// `EntityLivingBase.activePotionsMap` of the local player.
    pub effects: world::effects::Effects,
    /// The local player's `generic.movementSpeed` attribute.
    pub speed: world::effects::Speed,
    /// Metadata index 7 and 8 of the local player: potion colour and ambient flag.
    pub potion_color: i32,
    pub potion_ambient: bool,
}

/// Potion id of Water Breathing.
const WATER_BREATHING: i8 = 13;

impl Game {
    /// Third-person camera distance from `eye` back along `dir`, stopped by block shapes.
    pub fn camera_distance(&self, eye: [f64; 3], dir: [f64; 3], max_dist: f64) -> f64 {
        world::camera::camera_distance(
            &|p| self.store.get_block(p[0], p[1], p[2]),
            eye,
            dir,
            max_dist,
        )
    }

    /// Respiration level of the worn helmet; window 0 slots 5 to 8 are the armor, enchantment 5.
    pub fn respiration(&self) -> i32 {
        world::dig::highest_enchant_level(&self.inv.player[5..=8], 5)
    }

    pub fn water_breathing(&self) -> bool {
        self.effects.has(WATER_BREATHING)
    }

    pub fn new() -> Game {
        Game {
            store: ChunkStore::default(),
            entities: Entities::default(),
            entity_id: -1,
            entity_flags: 0,
            sprint_sync: None,
            vehicle: None,
            max_health: Default::default(),
            absorption: 0.0,
            air: 300,
            rider_turn: [0.0; 2],
            horse_jump: HorseJump::default(),
            horse_boost: None,
            border: WorldBorder::default(),
            border_outside: false,
            camera: None,
            creative: false,
            gamemode: 0,
            digger: Digger::default(),
            cracks: HashMap::new(),
            player: None,
            prev_pos: [0.0; 3],
            teleported: false,
            pitch: 0.0,
            disconnected: None,
            weather: Weather::default(),
            bolts: render::Bolts::default(),
            swing: Swing::default(),
            arm_look: ArmLook::default(),
            world_time: 6000,
            world_age: 0,
            daylight_cycle: true,
            spawn: [0; 3],
            reduced_debug: false,
            flat_world: false,
            dimension: 0,
            ticks: 0,
            inv: Inventory::default(),
            broken: Vec::new(),
            xp_total: 0,
            score: 0,
            death_message: None,
            killer_id: -1,
            hardcore: false,
            difficulty: 1,
            health: 20.0,
            health_seen: false,
            hurt_timer: 0,
            hurt_resistant: 0,
            bed: None,
            sleep_timer: 0,
            death_ticks: 0,
            food: 20,
            saturation: 5.0,
            xp_bar: 0.0,
            xp_level: 0,
            abilities: 0,
            walk_speed: 0.1,
            fly_speed: 0.05,
            fly_toggle_timer: 0,
            jump_held: false,
            bob: [0; 9],
            held_replaced: false,
            finished_use: false,
            effects: world::effects::Effects::default(),
            speed: world::effects::Speed::default(),
            potion_color: 0,
            potion_ambient: false,
        }
    }

    /// Spawn a lightning bolt; the seed only shapes the bolt, so any entropy will do.
    /// Damage statuses 2, 33, 36, 37 set `hurtResistantTime`; only status 2 tilts the view.
    fn start_damage(&mut self, status: i8) {
        self.hurt_resistant = HURT_RESISTANT_TICKS;
        if status == 2 {
            self.hurt_timer = HURT_TICKS;
        }
    }

    fn strike(&mut self, pos: [f64; 3]) {
        let entropy = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        self.bolts.spawn(pos, entropy);
    }

    pub fn apply(&mut self, ev: NetEvent) -> Option<Effect> {
        let ev = match self.apply_player(ev) {
            Ok(e) => return e,
            Err(ev) => ev,
        };
        let ev = match self.apply_window(ev) {
            Ok(e) => return e,
            Err(ev) => ev,
        };
        self.apply_world(ev)
    }

    /// Score metadata and the S42 death message of the local player.
    fn apply_death_info(&mut self, ev: NetEvent) -> Option<Effect> {
        match ev {
            NetEvent::PlayerScore { entity_id, score } if entity_id == self.entity_id => {
                self.score = score;
            }
            NetEvent::Combat(CombatEventKind::EntityDead {
                player_id,
                entity_id,
                message,
            }) if player_id.0 == self.entity_id => {
                self.death_message = Some(formatted_text(&styled(&message)));
                self.killer_id = entity_id;
                return Some(Effect::Died);
            }
            _ => {}
        }
        None
    }

    /// Join, vitals, game mode and abilities. `Err` hands back an event it does not own.
    #[allow(
        clippy::result_large_err,
        reason = "`Err` hands the unmatched event back"
    )]
    fn apply_player(&mut self, ev: NetEvent) -> Result<Option<Effect>, NetEvent> {
        match ev {
            NetEvent::JoinGame {
                entity_id,
                gamemode,
                hardcore,
                difficulty,
                reduced_debug_info,
                ..
            } => {
                self.entity_id = entity_id;
                self.health_seen = false;
                (self.death_message, self.killer_id, self.score) = (None, -1, 0);
                self.vehicle = None;
                self.border = WorldBorder::default();
                self.camera = None;
                self.hardcore = hardcore;
                self.difficulty = difficulty;
                self.reduced_debug = reduced_debug_info;
                self.inv = Inventory::default();
                self.set_gamemode(gamemode);
            }
            NetEvent::WorldBorder(u) => self.border.apply(u, now_ms()),
            NetEvent::Difficulty(d) => self.difficulty = d,
            NetEvent::Entity(EntityEvent::Metadata { id, flags, .. }) if id == self.entity_id => {
                self.entity_flags = flags.unwrap_or(self.entity_flags);
                if let Some(f) = flags {
                    self.sprint_sync = Some(f & world::entities::flag::SPRINTING != 0);
                }
            }
            NetEvent::Health {
                health,
                food,
                saturation,
            } => {
                let was_alive = self.health > 0.0;
                if self.health_seen && health < self.health {
                    self.hurt_timer = HURT_TICKS;
                }
                self.health_seen = true;
                (self.health, self.food, self.saturation) = (health, food, saturation);
                return Ok((was_alive && health <= 0.0).then_some(Effect::Died));
            }
            ev @ (NetEvent::PlayerScore { .. } | NetEvent::Combat(_)) => {
                return Ok(self.apply_death_info(ev));
            }
            NetEvent::Experience { bar, level, total } => {
                (self.xp_bar, self.xp_level, self.xp_total) = (bar, level, total);
                self.inv.xp_level = level;
            }
            NetEvent::Abilities {
                flags,
                fly_speed,
                walk_speed,
            } => (self.abilities, self.fly_speed, self.walk_speed) = (flags, fly_speed, walk_speed),
            NetEvent::GameMode(mode) => self.set_gamemode(mode),
            other => return self.apply_effects(other).map(|()| None),
        }
        Ok(None)
    }

    /// Potion effects and attributes of the local player. `Err` hands back an event it does not own.
    #[allow(
        clippy::result_large_err,
        reason = "`Err` hands the unmatched event back"
    )]
    fn apply_effects(&mut self, ev: NetEvent) -> Result<(), NetEvent> {
        match ev {
            NetEvent::EntityEffect { entity_id, effect } if entity_id == self.entity_id => {
                self.effects.add(effect);
            }
            NetEvent::RemoveEntityEffect {
                entity_id,
                effect_id,
            } if entity_id == self.entity_id => self.effects.remove(effect_id),
            NetEvent::MovementSpeed { entity_id, speed } if entity_id == self.entity_id => {
                self.speed = speed;
            }
            NetEvent::MaxHealth { entity_id, health } => {
                self.max_health.insert(entity_id, health.value());
            }
            NetEvent::PlayerMeta {
                entity_id,
                absorption,
                air,
            } if entity_id == self.entity_id => {
                self.absorption = absorption.unwrap_or(self.absorption);
                self.air = air.map_or(self.air, i32::from);
            }
            NetEvent::EntityEffect { entity_id, effect } => {
                self.entities.apply(EntityEvent::Effect {
                    id: entity_id,
                    effect,
                })
            }
            NetEvent::RemoveEntityEffect {
                entity_id,
                effect_id,
            } => self.entities.apply(EntityEvent::RemoveEffect {
                id: entity_id,
                effect_id,
            }),
            // Speed of other entities is not tracked.
            NetEvent::PlayerMeta { .. } | NetEvent::MovementSpeed { .. } => {}
            other => return Err(other),
        }
        Ok(())
    }

    /// `S2FSetSlot`: also starts the pick-up pop and flags a replaced held stack.
    fn set_slot(&mut self, window: i8, slot: i16, item: world::inventory::Slot) {
        self.held_replaced |= window == 0 && slot == 36 + i16::from(self.inv.held);
        if window == 0 && (36..45).contains(&slot) {
            let old = &self.inv.player[slot as usize];
            let grew = item
                .as_ref()
                .is_some_and(|n| old.as_ref().is_none_or(|o| o.count < n.count));
            self.bob[(slot - 36) as usize] = if grew { 5 } else { 0 };
        }
        self.inv.set_slot(window, slot, item);
    }

    /// Hotbar, slots and container windows.
    #[allow(
        clippy::result_large_err,
        reason = "`Err` hands the unmatched event back"
    )]
    fn apply_window(&mut self, ev: NetEvent) -> Result<Option<Effect>, NetEvent> {
        let effect = match ev {
            NetEvent::HeldItem(slot) => {
                self.held_replaced |= self.inv.held != slot;
                self.inv.held = slot;
                None
            }
            NetEvent::SetSlot { window, slot, item } => {
                self.set_slot(window, slot, item);
                None
            }
            NetEvent::WindowItems { window, items } => {
                self.held_replaced |= window == 0;
                self.inv.set_items(window, items);
                None
            }
            NetEvent::OpenWindow {
                id,
                kind,
                title,
                slots,
                horse,
            } => Some(self.open_window(id, &kind, title, slots, horse)),
            NetEvent::SignEditorOpen { pos } => Some(Effect::EditSign(pos)),
            NetEvent::PluginMessage { channel, data } if channel == "MC|TrList" => {
                self.set_trades(&data);
                None
            }
            NetEvent::CloseWindow => {
                self.inv.close_window();
                Some(Effect::CloseWindow)
            }
            NetEvent::WindowProperty {
                window,
                property,
                value,
            } => {
                self.inv.set_property(window, property, value);
                None
            }
            NetEvent::Transaction {
                window,
                action,
                accepted,
            } => {
                // `handleInventoryMenuConfirm`: the player menu (0) or the open menu answers, no other id.
                let known = window == 0 || window == self.inv.window_id();
                (known && !accepted).then_some(Effect::Confirm { window, action })
            }
            other => return Err(other),
        };
        Ok(effect)
    }

    /// `NetHandlerPlayClient.handleCustomPayload`: the trade list, only for the open window.
    fn set_trades(&mut self, data: &[u8]) {
        let Ok((id, recipes)) = merchant::parse_list(data) else {
            return;
        };
        if u8::try_from(id) == Ok(self.inv.window_id()) {
            self.inv.set_recipes(self.inv.window_id(), recipes);
        }
    }

    /// Chunks, blocks, entities, time, weather, chat and disconnects.
    fn apply_world(&mut self, ev: NetEvent) -> Option<Effect> {
        match ev {
            NetEvent::Respawn { dimension_changed } => {
                return Some(self.respawn(dimension_changed))
            }
            NetEvent::Dimension(id) => self.dimension = id,
            NetEvent::LevelType { flat } => self.flat_world = flat,
            NetEvent::Chunk(c) => {
                let at = (c.x, c.z);
                self.store.insert(*c);
                return Some(Effect::Upload(at.0, at.1));
            }
            NetEvent::ChunkSections(c) => {
                let at = (c.x, c.z);
                self.store.merge_sections(*c)?;
                return Some(Effect::Upload(at.0, at.1));
            }
            NetEvent::UnloadChunk(x, z) => {
                self.store.remove(x, z);
                return Some(Effect::Remove(x, z));
            }
            NetEvent::BlockChange { x, y, z, state } => {
                self.store.get(x >> 4, z >> 4)?;
                self.store.set_block(x, y, z, state);
                return Some(Effect::Upload(x >> 4, z >> 4));
            }
            NetEvent::Tile(t) => return Some(Effect::Tile(t)),
            NetEvent::Chat(m) => return Some(Effect::Chat(m)),
            NetEvent::ActionBar(m) => return Some(Effect::ActionBar(m)),
            NetEvent::Entity(EntityEvent::Attach { id, vehicle }) if id == self.entity_id => {
                return self.attach_own(vehicle)
            }
            NetEvent::BlockBreakAnim { id, pos, stage } => self.set_crack(id, pos, stage),
            NetEvent::Lightning { pos } => self.strike(pos),
            ev => self.apply_state(ev),
        }
        None
    }

    fn respawn(&mut self, dimension_changed: bool) -> Effect {
        self.entity_flags = 0;
        self.vehicle = None;
        if dimension_changed {
            self.border = WorldBorder::default();
            self.weather.reset();
        }
        self.camera = None;
        (
            self.health_seen,
            self.hurt_timer,
            self.hurt_resistant,
            self.death_ticks,
        ) = (false, 0, 0, 0);
        (self.bed, self.sleep_timer) = (None, 0);
        (self.death_message, self.killer_id, self.score) = (None, -1, 0);
        self.effects.clear();
        self.speed = world::effects::Speed::default();
        self.max_health.clear();
        self.absorption = 0.0;
        self.air = 300;
        self.potion_color = 0;
        self.potion_ambient = false;
        self.digger = Digger::default();
        self.cracks.clear();
        self.bolts.clear();
        self.store.clear();
        Effect::Clear
    }

    fn apply_entity(&mut self, e: EntityEvent) {
        if let EntityEvent::Destroy(ids) = &e {
            for id in ids {
                self.max_health.remove(id);
            }
            if self.vehicle.is_some_and(|v| ids.contains(&v)) {
                self.vehicle = None;
            }
        }
        self.entities.apply(e)
    }

    /// `handleEntityAttach` for the local player: `startRiding(null)` for an unknown vehicle, and the
    /// dismount hint when the player goes from no vehicle to a known one.
    fn attach_own(&mut self, vehicle: i32) -> Option<Effect> {
        let known = self.entities.get(vehicle).is_some();
        let boarded = self.vehicle.is_none() && known;
        self.vehicle = known.then_some(vehicle);
        self.rider_turn = [0.0; 2];
        self.entities.apply(EntityEvent::Attach {
            id: self.entity_id,
            vehicle,
        });
        boarded.then_some(Effect::Mounted)
    }

    /// `handleUseBed` -> `trySleep` for the own player.
    fn apply_bed(&mut self, ev: &NetEvent) {
        if let NetEvent::UseBed { entity_id, pos } = *ev {
            if entity_id == self.entity_id {
                (self.bed, self.sleep_timer) = (Some(pos), 0);
            }
        }
    }

    /// Animation 2 of the own player -> `wakeUpPlayer(false, false, false)`.
    fn apply_entity_event(&mut self, e: EntityEvent) {
        if let EntityEvent::Animation { id, animation: 2 } = e {
            if id == self.entity_id {
                (self.bed, self.sleep_timer) = (None, 100);
            }
        }
        self.apply_entity(e);
    }

    fn apply_state(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Entity(EntityEvent::Velocity { id, vel }) if id == self.entity_id => {
                if let Some(p) = &mut self.player {
                    p.vel = vel.map(|v| f64::from(v) / 8000.0);
                }
            }
            NetEvent::Entity(EntityEvent::Status { id, status: 9 }) if id == self.entity_id => {
                self.finished_use = true;
            }
            NetEvent::Entity(EntityEvent::Potion { id, color, ambient })
                if id == self.entity_id =>
            {
                self.potion_color = color.unwrap_or(self.potion_color);
                self.potion_ambient = ambient.unwrap_or(self.potion_ambient);
            }
            NetEvent::Entity(EntityEvent::Status {
                id,
                status: s @ (22 | 23),
            }) if id == self.entity_id => self.reduced_debug = s == 22,
            // `doEvent(2)` and animation 1 (`animateDamage`) start the hit tilt.
            NetEvent::Entity(EntityEvent::Animation { id, animation: 1 })
                if id == self.entity_id =>
            {
                self.hurt_timer = HURT_TICKS;
            }
            NetEvent::Entity(EntityEvent::Status {
                id,
                status: s @ (2 | 33 | 36 | 37),
            }) if id == self.entity_id => self.start_damage(s),
            NetEvent::Entity(e) => self.apply_entity_event(e),
            NetEvent::PlayerPosLook {
                x,
                y,
                z,
                yaw,
                pitch,
                flags,
            } => self.teleport([x, y, z], yaw, pitch, flags),
            NetEvent::TimeUpdate {
                world_age,
                time_of_day,
            } => {
                self.daylight_cycle = time_of_day >= 0;
                self.world_time = time_of_day.wrapping_abs();
                self.world_age = world_age;
            }
            NetEvent::SpawnPosition { x, y, z } => self.spawn = [x, y, z],
            NetEvent::GameState { reason, value } => self.weather.apply(reason, value),
            NetEvent::Disconnect(r) => self.disconnected = Some(r),
            ev => self.apply_bed(&ev),
        }
    }

    /// Stage `0..=9` shows a crack, anything else clears the breaker's entry.
    fn set_crack(&mut self, id: i32, pos: [i32; 3], stage: i8) {
        if (0..10).contains(&stage) {
            self.cracks.insert(id, (pos, stage as u8, self.ticks));
        } else {
            self.cracks.remove(&id);
        }
    }

    /// S08: bits 0..=2 make x/y/z relative, bit 3 yaw, bit 4 pitch.
    fn teleport(&mut self, pos: [f64; 3], yaw: f32, pitch: f32, flags: u8) {
        let rel = |bit: u8| flags & (1 << bit) != 0;
        let (old_pos, old_yaw) = self
            .player
            .as_ref()
            .map_or(([0.0; 3], 0.0), |p| (p.pos, p.yaw));
        let mut at = pos;
        for (i, v) in at.iter_mut().enumerate() {
            if rel(i as u8) {
                *v += old_pos[i];
            }
        }
        let yaw = if rel(3) { old_yaw + yaw } else { yaw };
        // `Entity.setRotation`: both angles wrap with `% 360.0f`.
        self.pitch = (if rel(4) { self.pitch + pitch } else { pitch }) % 360.0;
        let keep_vel = [rel(0), rel(1), rel(2)];
        match &mut self.player {
            Some(p) => p.teleport(at, yaw, keep_vel),
            None => self.player = Some(Player::new(at, yaw % 360.0)),
        }
        self.prev_pos = at;
        self.teleported = true;
    }

    /// Apply a look delta in degrees; pitch clamps to +-90 like `Entity.setAngles`.
    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        if let Some(p) = &mut self.player {
            p.yaw += dyaw;
        }
        self.pitch = (self.pitch + dpitch).clamp(-90.0, 90.0);
    }

    /// Whether the local player burns visibly (spectators show no fire).
    pub fn burning(&self) -> bool {
        self.entity_flags & world::entities::flag::BURNING != 0 && self.gamemode != 3
    }

    /// The flight toggle of `EntityPlayerSP.onLivingUpdate`, before the movement: a second jump press within
    /// 7 ticks flips `isFlying` of a player that may fly, and a spectator always flies. `true` means `abilities`
    /// changed and vanilla's `sendPlayerAbilities` (C13) is due.
    pub fn fly_toggle(&mut self, jump: bool) -> bool {
        let was_held = std::mem::replace(&mut self.jump_held, jump);
        let pressed = jump && !was_held;
        let mut changed = false;
        if self.player.is_some() && self.abilities & 4 != 0 {
            if self.gamemode == SPECTATOR {
                changed = self.abilities & 2 == 0;
                self.abilities |= 2;
            } else if pressed {
                if self.fly_toggle_timer == 0 {
                    self.fly_toggle_timer = 7;
                } else {
                    self.abilities ^= 2;
                    self.fly_toggle_timer = 0;
                    changed = true;
                }
            }
        }
        // `EntityPlayer.onLivingUpdate`, right after the toggle.
        self.fly_toggle_timer = self.fly_toggle_timer.saturating_sub(1);
        changed
    }

    /// After the movement: landing ends flight outside spectator mode. `true` as for `fly_toggle`.
    pub fn fly_land(&mut self) -> bool {
        let landed = self.player.as_ref().is_some_and(|p| p.on_ground);
        let flying = self.abilities & 2 != 0 && self.gamemode != SPECTATOR;
        if landed && flying {
            self.abilities &= !2;
        }
        landed && flying
    }

    /// `deathTime`: `death_ticks` runs one past it, to the tick after `setDead()`.
    pub fn death_time(&self) -> u8 {
        self.death_ticks.min(20)
    }

    /// `onDeathUpdate` calls `setDead()` at `deathTime == 20`, inside the same `onUpdate` that still ends
    /// in `onUpdateWalkingPlayer`. `World.updateEntities` skips the player from the next tick on, so no
    /// C03-C06, C0B or C0C goes out until the respawn.
    pub fn player_removed(&self) -> bool {
        self.health <= 0.0 && self.death_ticks > 20
    }

    /// One 20 TPS step. The player stays frozen until the chunk under it has arrived, so
    /// it does not fall through the void while the world loads.
    pub fn tick(&mut self, input: Input) {
        self.ticks += 1;
        self.world_age += 1;
        if self.daylight_cycle {
            self.world_time += 1;
        }
        self.bolts.tick();
        self.swing.tick(self.effects.arm_swing_duration());
        if let Some(p) = &self.player {
            self.arm_look.tick([self.pitch, p.yaw]);
        }
        for b in &mut self.bob {
            *b = (*b - 1).max(0);
        }
        self.hurt_timer = self.hurt_timer.saturating_sub(1);
        self.hurt_resistant = self.hurt_resistant.saturating_sub(1);
        self.death_ticks = if self.health > 0.0 {
            0
        } else {
            (self.death_ticks + 1).min(21)
        };
        self.sleep_timer = next_sleep_timer(self.bed.is_some(), self.sleep_timer);
        let store = &self.store;
        let rained_on = raining_at(store, self.weather.strengths().0);
        self.entities
            .update_wet(|x, y, z| store.get_block(x, y, z), rained_on);
        if self.player.is_some() && self.gamemode != SPECTATOR {
            let b = self.body();
            self.entities.set_local(
                self.entity_id,
                [b[0], b[1], b[2]],
                [b[3], b[4], b[5]],
                self.abilities & 1 != 0,
            );
        } else {
            self.entities.clear_local();
        }
        self.entities
            .tick_in(&|p| store.get_block(p[0], p[1], p[2]));
        if self.ticks.is_multiple_of(20) {
            // `RenderGlobal.updateDamagedBlocks`: a stage nobody refreshed for 400 ticks goes.
            let now = self.ticks;
            self.cracks.retain(|_, c| now - c.2 <= 400);
        }
        self.effects.tick();
        let riding = self.riding_saddled_horse();
        self.horse_boost = self.horse_jump.tick(riding, input.jump);
        let Some(p) = &mut self.player else { return };
        self.prev_pos = p.pos;
        let (cx, cz) = (
            (p.pos[0].floor() as i32) >> 4,
            (p.pos[2].floor() as i32) >> 4,
        );
        // `Entity.updateRiderPosition`: the rider sits on its vehicle (the player's `getYOffset` is -0.35).
        if let Some(v) = self.vehicle.and_then(|id| self.entities.get(id)) {
            p.pos = v.rider_seat(v.pos, f64::from(-0.35f32));
            p.vel = [0.0; 3];
            p.on_ground = false;
            // `Entity.updateRidden`: the view turns with the vehicle.
            let turn = rider_turn(
                &mut self.rider_turn,
                [v.yaw - v.prev_yaw, v.pitch - v.prev_pitch],
            );
            p.yaw += turn[0];
            self.pitch += turn[1];
        } else {
            // `ClientChunkCache.hasChunk` is always true, so the player ticks; only `isLoaded` differs.
            p.chunk_loaded = self.store.get(cx, cz).is_some();
            let flying = self.abilities & 2 != 0;
            let input = world::Input {
                fly_speed: flying.then_some(self.fly_speed),
                ..input
            };
            p.speed_attr = Some(self.speed.value());
            // `PlayerEntity.onUpdate`: `noClip = isSpectator()`.
            p.no_clip = self.gamemode == SPECTATOR;
            // Window 0 slots 5 to 8 are the worn armor; Depth Strider is enchantment 8.
            p.depth_strider = world::dig::highest_enchant_level(&self.inv.player[5..=8], 8);
            p.jump_boost = self
                .effects
                .get(world::effects::id::JUMP_BOOST)
                .map_or(0.0, |e| f32::from(e.amplifier) + 1.0);
            let now = now_ms();
            self.border.settle(now);
            let walls = self.border.bounds(now);
            // `isInsideBorder` decides, and `setOutsideBorder` remembers, whether the walls are solid.
            let inside = WorldBorder::inside(walls, p.pos[0], p.pos[2], self.border_outside);
            self.border_outside = !inside;
            let solid: Vec<[f64; 6]> = self
                .entities
                .iter()
                .filter_map(world::entities::Entity::collision_box)
                .collect();
            let collision = Collision {
                store: &self.store,
                walls: inside.then_some(walls),
                entities: &solid,
            };
            p.tick(&collision, input);
        }
    }

    fn open_window(
        &mut self,
        id: u8,
        kind: &str,
        title: String,
        slots: u8,
        horse: Option<i32>,
    ) -> Effect {
        if !self.inv.open_window(id, kind, title, slots) {
            return Effect::RejectWindow(id);
        }
        if let Some(w) = &mut self.inv.open {
            // `canWearArmor`: only a plain horse (type 0) wears armor.
            w.horse = horse;
            w.horse_armor = horse
                .and_then(|h| self.entities.get(h))
                .is_some_and(|e| e.meta.horse == Some(0));
        }
        Effect::OpenWindow
    }

    /// `ClientPlayerInteractionManager.hasRidingInventory`: the vehicle is a horse, saddled or not.
    pub fn riding_horse(&self) -> bool {
        self.vehicle
            .and_then(|id| self.entities.get(id))
            .is_some_and(|v| v.kind == world::entities::Kind::Mob(100))
    }

    /// `LocalClientPlayerEntity.isRidingRideableMob`: the vehicle is a horse with a saddle.
    pub fn riding_saddled_horse(&self) -> bool {
        self.riding_horse()
            && self
                .vehicle
                .and_then(|id| self.entities.get(id))
                .is_some_and(|v| v.meta.horse_flags.is_some_and(horse::is_saddled))
    }

    /// `getMaxHealth` of an entity: the S20 value, else the base 20.
    pub fn max_health_of(&self, id: i32) -> f32 {
        self.max_health.get(&id).map_or(20.0, |&m| m as f32)
    }

    /// `GameGui.renderStatusBars` vehicle row: the living vehicle's health and max health.
    pub fn mount_health(&self) -> Option<(f32, f32)> {
        let id = self.vehicle?;
        let v = self.entities.get(id)?;
        matches!(v.kind, world::entities::Kind::Mob(_))
            .then(|| (v.health.unwrap_or(20.0), self.max_health_of(id)))
    }

    fn set_gamemode(&mut self, mode: u8) {
        self.gamemode = mode;
        self.creative = mode == CREATIVE;
        self.inv.creative = self.creative;
    }

    /// World-space outline box of the block `hit`, grown by 0.002 like vanilla.
    pub fn selection(&self, hit: Hit) -> Option<[f64; 6]> {
        let at = |p: [i32; 3]| self.store.get_block(p[0], p[1], p[2]);
        let b = dig::selection_box(&at, hit.pos)?;
        let o = hit.pos.map(f64::from);
        let e = 0.002;
        Some([
            o[0] + b[0] - e,
            o[1] + b[1] - e,
            o[2] + b[2] - e,
            o[0] + b[3] + e,
            o[1] + b[4] + e,
            o[2] + b[5] + e,
        ])
    }

    /// The block under the crosshair of a viewer at `eye` looking along `yaw`, `pitch`, within
    /// the game mode's reach, plus the distance to the hit point.
    pub fn ray_dist(&self, eye: [f64; 3], yaw: f32, pitch: f32) -> Option<(Hit, f64)> {
        let at = |pos: [i32; 3]| self.store.get_block(pos[0], pos[1], pos[2]);
        dig::raycast_dist(&at, eye, yaw, pitch, dig::reach(self.creative))
    }

    /// `EntityRenderer.getMouseOver`: what the crosshair of a viewer at `eye` points at. The entity
    /// search runs to the full reach (6 with `extendedReach`, else the block reach); a block nearer
    /// than the entity hides it. Outside creative an entity beyond 3 blocks is no target but
    /// still clears the block: a miss.
    pub fn aim(
        &self,
        eye: [f64; 3],
        yaw: f32,
        pitch: f32,
        skip: i32,
        vehicle: Option<i32>,
    ) -> Option<Aim> {
        let block = self.ray_dist(eye, yaw, pitch);
        let reach = if self.creative {
            6.0
        } else {
            dig::reach(false)
        };
        let dir = dig::look_vector(yaw, pitch);
        let far = block.map(|(_, d)| d);
        match self.entities.pick(eye, dir, reach, skip, vehicle, far) {
            Some((_, d)) if !self.creative && d > 3.0 => Some(Aim::Miss),
            Some((id, d)) => Some(Aim::Entity(id, d)),
            None => block.map(|(h, d)| Aim::Block(h, d)),
        }
    }

    /// The block `aim` gives, if the crosshair points at one.
    pub fn block_aim(
        &self,
        eye: [f64; 3],
        yaw: f32,
        pitch: f32,
        skip: i32,
        vehicle: Option<i32>,
    ) -> Option<(Hit, f64)> {
        match self.aim(eye, yaw, pitch, skip, vehicle)? {
            Aim::Block(h, d) => Some((h, d)),
            _ => None,
        }
    }

    /// `GuiIngame.showCrosshair` for a spectator: an entity under the crosshair, or a block whose
    /// tile entity is an `IInventory`.
    pub fn spectator_crosshair(&self, aim: Option<Aim>) -> bool {
        // Chest, dispenser, furnace (both), brewing stand, beacon, trapped chest, hopper, dropper.
        const INVENTORY_BLOCKS: [u16; 9] = [54, 23, 61, 62, 117, 138, 146, 154, 158];
        match aim {
            Some(Aim::Entity(..)) => true,
            Some(Aim::Block(h, _)) => {
                let [x, y, z] = h.pos;
                INVENTORY_BLOCKS.contains(&(self.store.get_block(x, y, z) >> 4))
            }
            _ => false,
        }
    }

    /// The outline box of the block under the crosshair, when `outline::draws` allows it.
    pub fn outline(&self, hide_hud: bool, ray: Option<crate::outline::Ray>) -> Option<[f64; 6]> {
        crate::outline::selection(self, hide_hud, ray)
    }

    /// A selectable block lies between `from` and `to`.
    pub fn line_blocked(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        self.block_dist(from, to).is_some()
    }

    /// Distance from `from` to the first selectable block on the way to `to`.
    pub fn block_dist(&self, from: [f64; 3], to: [f64; 3]) -> Option<f64> {
        let d = [0, 1, 2].map(|i| to[i] - from[i]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if len < 1e-6 {
            return None;
        }
        let yaw = (-d[0]).atan2(d[2]).to_degrees() as f32;
        let pitch = (-d[1] / len).asin().to_degrees() as f32;
        let at = |pos: [i32; 3]| self.store.get_block(pos[0], pos[1], pos[2]);
        dig::raycast_dist(&at, from, yaw, pitch, len).map(|(_, t)| t)
    }

    /// The local player's bounding box `[x0, y0, z0, x1, y1, z1]`, which blocks a placement.
    pub fn body(&self) -> [f64; 6] {
        let [x, y, z] = self.player.as_ref().map_or([0.0; 3], |p| p.pos);
        [x - 0.3, y, z - 0.3, x + 0.3, y + 1.8, z + 0.3]
    }

    /// Every box `World.checkNoEntityCollision` tests: the local player and each entity with
    /// `preventEntitySpawning`.
    pub fn bodies(&self) -> Vec<[f64; 6]> {
        let mut v = vec![self.body()];
        v.extend(
            self.entities
                .iter()
                .filter(|e| e.blocks_placement())
                .map(|e| {
                    let (min, max) = e.bounds();
                    [min[0], min[1], min[2], max[0], max[1], max[2]]
                }),
        );
        v
    }

    /// The client half of `ItemBlock.onItemUse`: set the blocks and use up one item outside
    /// creative mode. Unloaded chunks are skipped.
    pub fn place_blocks(&mut self, blocks: &[([i32; 3], u16)]) -> Vec<Effect> {
        let mut touched = Vec::new();
        for &([x, y, z], state) in blocks {
            if self.store.get(x >> 4, z >> 4).is_some() {
                self.store.set_block(x, y, z, state);
                touched.push((x >> 4, z >> 4));
            }
        }
        if !touched.is_empty() && !self.creative {
            let slot = 36 + usize::from(self.inv.held);
            let stack = &mut self.inv.player[slot];
            if let Some(s) = stack {
                s.count -= 1;
                if s.count <= 0 {
                    *stack = None;
                }
            }
        }
        touched.sort_unstable();
        touched.dedup();
        touched
            .into_iter()
            .map(|(x, z)| Effect::Upload(x, z))
            .collect()
    }

    /// Blocks to draw cracked: the local dig and other players' digs within 32 blocks.
    pub fn cracks(&self) -> Vec<([i32; 3], u8)> {
        let near = |at: [i32; 3]| {
            self.player.as_ref().is_none_or(|p| {
                (0..3)
                    .map(|i| (f64::from(at[i]) - p.pos[i]).powi(2))
                    .sum::<f64>()
                    <= 1024.0
            })
        };
        self.digger
            .stage()
            .into_iter()
            .chain(self.cracks.values().map(|c| (c.0, c.1)))
            .filter(|c| near(c.0))
            .collect()
    }

    /// `!WorldBorder.contains(BlockPos)`: digging and block use refuse a block outside the border.
    pub fn outside_border(&self, pos: [i32; 3]) -> bool {
        !WorldBorder::contains_block(self.border.bounds(now_ms()), pos[0], pos[2])
    }

    /// `PlayerControllerMP.getIsHittingBlock`: right click does nothing while a block is dug.
    pub fn is_hitting_block(&self) -> bool {
        self.digger.is_hitting()
    }

    /// One client tick of block breaking. Returns the packets to send and the chunks whose
    /// blocks the player removed locally. `entity` is the entity under the crosshair: it hides
    /// the block `block` and a click attacks it, as in vanilla's `objectMouseOver`. Only
    /// survival and creative can dig. `eyes_in_water` is `isSubmergedIn(WATER)`.
    pub fn dig_tick(
        &mut self,
        attack: Attack,
        entity: Option<i32>,
        block: Option<Hit>,
        eyes_in_water: bool,
    ) -> (Vec<Action>, Vec<Effect>) {
        let (mut actions, mut touched) = (Vec::new(), Vec::new());
        let Some(p) = &self.player else {
            return (actions, Vec::new());
        };
        let frame = Frame {
            held: attack.held,
            presses: attack.presses,
            grabbed: false,
            using: attack.using,
            creative: self.creative,
            no_dig: self.gamemode > CREATIVE,
            outside_border: block.is_some_and(|h| self.outside_border(h.pos)),
            on_ground: p.on_ground,
            mining: Mining::of_player(
                self.inv.held_stack(),
                &self.inv.player[5..=8],
                &self.effects,
                eyes_in_water,
            ),
            target: block.filter(|_| entity.is_none()),
            tool: self.inv.held_stack().as_ref(),
            entity,
        };
        let mut local = Local {
            store: &mut self.store,
            touched: &mut touched,
            broken: &mut self.broken,
        };
        self.digger.tick(&frame, &mut local, &mut actions);
        touched.sort_unstable();
        touched.dedup();
        let effects = touched.into_iter().map(|(x, z)| Effect::Upload(x, z));
        (actions, effects.collect())
    }
}

/// `EntityPlayer.onUpdate`: the sleep timer counts to 100 in bed, then from 100 to 110 after waking.
fn next_sleep_timer(in_bed: bool, t: i32) -> i32 {
    match (in_bed, t) {
        (true, t) => (t + 1).min(100),
        (false, t) if t > 0 && t + 1 < 110 => t + 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rider_follows_half_the_vehicle_turn_up_to_ten_degrees() {
        let mut d = [0.0; 2];
        assert_eq!(super::rider_turn(&mut d, [8.0, 0.0]), [4.0, 0.0]);
        assert_eq!(super::rider_turn(&mut d, [0.0, 0.0]), [2.0, 0.0]);
        let mut d = [0.0; 2];
        assert_eq!(super::rider_turn(&mut d, [90.0, -90.0]), [10.0, -10.0]);
        // 350 degrees is a turn of -10 once wrapped
        let mut d = [0.0; 2];
        assert_eq!(super::rider_turn(&mut d, [350.0, 0.0]), [-5.0, 0.0]);
    }
    use super::*;
    use world::chunk::Chunk;

    fn floor_chunk() -> Chunk {
        let mut c = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                c.set_block(x, 63, z, 1 << 4);
            }
        }
        c
    }

    const IDLE: Input = Input {
        forward: 0.0,
        strafe: 0.0,
        jump: false,
        sprint: false,
        sneak: false,
        using_item: false,
        fly_speed: None,
    };

    /// A 2 block tall wall at z 4 and a zombie `z` blocks in front of an eye at the origin of the wall row.
    fn wall_and_zombie(z: f64, creative: bool) -> Game {
        let mut g = Game::new();
        let mut c = floor_chunk();
        c.set_block(0, 64, 4, 1 << 4);
        c.set_block(0, 65, 4, 1 << 4);
        g.store.insert(c);
        g.creative = creative;
        g.entities.apply(world::entities::EntityEvent::SpawnMob {
            id: 7,
            kind: 54,
            pos: [16, 64 * 32, (z * 32.0) as i32],
            yaw: 0,
            pitch: 0,
            head_yaw: 0,
            vel: [0; 3],
            flags: None,
            name: None,
            health: None,
            size: Default::default(),
        });
        g
    }

    #[test]
    fn entity_beyond_3_blocks_misses_and_hides_the_block() {
        let eye = [0.5, 64.9, 0.0];
        let near = wall_and_zombie(2.9, false);
        assert!(matches!(near.aim(eye, 0.0, 0.0, 0, None), Some(Aim::Entity(7, d)) if d < 3.0));
        let far = wall_and_zombie(3.5, false);
        assert_eq!(far.aim(eye, 0.0, 0.0, 0, None), Some(Aim::Miss));
        assert_eq!(far.block_aim(eye, 0.0, 0.0, 0, None), None);
        // `extendedReach`: creative keeps the entity out to 6 blocks.
        let creative = wall_and_zombie(3.5, true);
        assert!(matches!(
            creative.aim(eye, 0.0, 0.0, 0, None),
            Some(Aim::Entity(7, _))
        ));
    }

    #[test]
    fn lightning_event_flashes_the_sky_until_the_bolt_expires() {
        let mut g = Game::new();
        assert_eq!(g.bolts.flash(0.0), 0.0);
        g.apply(NetEvent::Lightning {
            pos: [1.0, 64.0, 1.0],
        });
        g.tick(IDLE);
        assert!(g.bolts.flash(0.0) > 0.0);
        // A bolt strikes at most 3 times, each followed by a delay under 10 ticks.
        for _ in 0..100 {
            g.tick(IDLE);
        }
        assert!(g.bolts.is_empty());
        assert_eq!(g.bolts.flash(0.0), 0.0);
    }

    #[test]
    fn animation_2_wakes_the_own_player_from_the_bed() {
        let mut g = Game::new();
        g.entity_id = 5;
        g.apply(NetEvent::UseBed {
            entity_id: 5,
            pos: [1, 64, 1],
        });
        assert!(g.bed.is_some());
        g.apply(NetEvent::Entity(world::entities::EntityEvent::Animation {
            id: 5,
            animation: 2,
        }));
        assert!(g.bed.is_none());
    }

    #[test]
    fn a_new_held_stack_or_slot_ends_the_item_use() {
        let mut g = Game::new();
        g.apply(NetEvent::HeldItem(0));
        g.apply(NetEvent::SetSlot {
            window: 0,
            slot: 20,
            item: None,
        });
        assert!(!g.held_replaced, "same slot and another slot keep the use");
        g.apply(NetEvent::SetSlot {
            window: 0,
            slot: 36,
            item: None,
        });
        assert!(std::mem::take(&mut g.held_replaced));
        g.apply(NetEvent::HeldItem(3));
        assert!(std::mem::take(&mut g.held_replaced));
    }

    #[test]
    fn placing_uses_up_one_item_outside_creative() {
        let mut g = Game::new();
        g.store.insert(world::chunk::Chunk::new(0, 0));
        let stack = |n| {
            Some(world::inventory::ItemStack {
                id: 1,
                count: n,
                damage: 0,
                nbt: None,
            })
        };
        g.inv.player[36] = stack(2);
        assert_eq!(
            g.place_blocks(&[([1, 4, 1], 1 << 4)]),
            vec![Effect::Upload(0, 0)]
        );
        assert_eq!(g.store.get_block(1, 4, 1), 1 << 4);
        assert_eq!(g.inv.player[36], stack(1));
        g.place_blocks(&[([2, 4, 1], 1 << 4)]);
        assert_eq!(g.inv.player[36], None);
        g.inv.player[36] = stack(5);
        g.creative = true;
        g.place_blocks(&[([3, 4, 1], 1 << 4)]);
        assert_eq!(g.inv.player[36], stack(5));
    }

    #[test]
    fn relative_teleport_adds_and_absolute_replaces() {
        let mut g = Game::new();
        g.apply(NetEvent::PlayerPosLook {
            x: 1.0,
            y: 70.0,
            z: 2.0,
            yaw: 10.0,
            pitch: 5.0,
            flags: 0,
        });
        g.apply(NetEvent::PlayerPosLook {
            x: 1.0,
            y: 1.0,
            z: 1.0,
            yaw: 5.0,
            pitch: 5.0,
            flags: 0b11111,
        });
        let p = g.player.as_ref().unwrap();
        assert!(g.teleported);
        assert_eq!(g.prev_pos, [2.0, 71.0, 3.0]);
        assert_eq!(p.pos, [2.0, 71.0, 3.0]);
        assert_eq!(p.yaw, 15.0);
        assert_eq!(g.pitch, 10.0);
    }

    #[test]
    fn look_clamps_pitch_to_vertical_and_accumulates_yaw() {
        // Vanilla `Entity.setAngles` clamps pitch to [-90, 90].
        let mut g = Game::new();
        g.apply(NetEvent::PlayerPosLook {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            flags: 0,
        });
        g.look(30.0, 1000.0);
        assert_eq!(g.pitch, 90.0);
        g.look(0.0, 10.0);
        assert_eq!(g.pitch, 90.0);
        g.look(0.0, -1000.0);
        assert_eq!(g.pitch, -90.0);
        g.look(15.0, 45.0);
        assert_eq!(g.pitch, -45.0);
        assert_eq!(g.player.as_ref().unwrap().yaw, 45.0);
    }

    #[test]
    fn player_waits_for_chunk_then_lands_on_floor() {
        let mut g = Game::new();
        g.apply(NetEvent::PlayerPosLook {
            x: 8.5,
            y: 66.0,
            z: 8.5,
            yaw: 0.0,
            pitch: 0.0,
            flags: 0,
        });
        g.tick(IDLE);
        assert_eq!(g.player.as_ref().unwrap().pos[1], 66.0);
        assert_eq!(
            g.apply(NetEvent::Chunk(Box::new(floor_chunk()))),
            Some(Effect::Upload(0, 0))
        );
        for _ in 0..40 {
            g.tick(IDLE);
        }
        let p = g.player.as_ref().unwrap();
        assert_eq!(p.pos[1], 64.0);
        assert!(p.on_ground);
    }

    /// `LivingEntity.mobTick` pushes only when `!world.isClient`; the client never pushes.
    #[test]
    fn overlapping_player_never_pushes_the_local_player() {
        let mut g = Game::new();
        g.apply(NetEvent::PlayerPosLook {
            x: 8.5,
            y: 66.0,
            z: 8.5,
            yaw: 0.0,
            pitch: 0.0,
            flags: 0,
        });
        g.apply(NetEvent::Chunk(Box::new(floor_chunk())));
        for _ in 0..40 {
            g.tick(IDLE);
        }
        g.entities.apply(world::entities::EntityEvent::SpawnPlayer {
            id: 9,
            uuid: 9,
            pos: [272, 64 * 32, 272],
            yaw: 0,
            pitch: 0,
            held: 0,
            flags: None,
        });
        for _ in 0..10 {
            g.tick(IDLE);
            let p = g.player.as_ref().unwrap();
            assert_eq!((p.vel[0], p.vel[2]), (0.0, 0.0));
        }
    }

    #[test]
    fn block_change_in_unloaded_chunk_is_dropped() {
        let mut g = Game::new();
        assert_eq!(
            g.apply(NetEvent::BlockChange {
                x: 0,
                y: 1,
                z: 0,
                state: 16
            }),
            None
        );
    }

    #[test]
    fn dimension_event_sets_the_dimension() {
        let mut g = Game::new();
        assert_eq!(g.dimension, 0);
        g.apply(NetEvent::Dimension(-1));
        assert_eq!(g.dimension, -1);
    }

    #[test]
    fn level_type_sets_flat_world_and_survives_respawn_event_order() {
        let mut g = Game::new();
        assert!(!g.flat_world);
        g.apply(NetEvent::LevelType { flat: true });
        assert!(g.flat_world);
        g.apply(NetEvent::LevelType { flat: false });
        assert!(!g.flat_world);
    }

    #[test]
    fn respawn_drops_chunks() {
        let mut g = Game::new();
        g.apply(NetEvent::Chunk(Box::new(floor_chunk())));
        assert_eq!(
            g.apply(NetEvent::Respawn {
                dimension_changed: false
            }),
            Some(Effect::Clear)
        );
        assert!(g.store.is_empty());
    }

    #[test]
    fn health_loss_and_status_start_hurt_and_death_counts_to_twenty() {
        let mut g = Game::new();
        g.entity_id = 7;
        let hp = |health| NetEvent::Health {
            health,
            food: 20,
            saturation: 5.0,
        };
        g.apply(hp(20.0));
        assert_eq!(g.hurt_timer, 0, "first packet is no damage");
        g.apply(hp(16.0));
        assert_eq!(g.hurt_timer, 10);
        g.tick(IDLE);
        assert_eq!(g.hurt_timer, 9);
        g.apply(NetEvent::Entity(EntityEvent::Status { id: 7, status: 2 }));
        assert_eq!(g.hurt_timer, 10);
        g.apply(hp(0.0));
        for _ in 0..30 {
            g.tick(IDLE);
        }
        assert_eq!(g.death_ticks, 21);
        assert!(g.player_removed());
        g.apply(hp(20.0));
        g.tick(IDLE);
        assert!(!g.player_removed());
    }

    #[test]
    fn spawn_position_is_kept_for_the_compass() {
        let mut g = Game::new();
        g.apply(NetEvent::SpawnPosition {
            x: -12,
            y: 70,
            z: 345,
        });
        assert_eq!(g.spawn, [-12, 70, 345]);
    }

    #[test]
    fn time_runs_unless_frozen_and_local_velocity_and_status_apply() {
        let mut g = Game::new();
        g.entity_id = 7;
        g.apply(NetEvent::TimeUpdate {
            world_age: 0,
            time_of_day: 100,
        });
        g.tick(IDLE);
        assert_eq!(g.world_time, 101);
        g.apply(NetEvent::TimeUpdate {
            world_age: 0,
            time_of_day: -200,
        });
        g.tick(IDLE);
        assert_eq!(g.world_time, 200);
        assert_eq!(g.world_age, 1, "world age runs while the day is frozen");
        g.apply(NetEvent::PlayerPosLook {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            flags: 0,
        });
        g.apply(NetEvent::Entity(EntityEvent::Velocity {
            id: 7,
            vel: [8000, -4000, 0],
        }));
        assert_eq!(g.player.as_ref().unwrap().vel, [1.0, -0.5, 0.0]);
        g.apply(NetEvent::Entity(EntityEvent::Status { id: 7, status: 22 }));
        assert!(g.reduced_debug);
    }

    fn flier(abilities: u8, gamemode: u8) -> Game {
        let mut g = Game::new();
        g.apply(NetEvent::PlayerPosLook {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            flags: 0,
        });
        g.abilities = abilities;
        g.gamemode = gamemode;
        g
    }

    /// Presses jump on tick 0 and again `gap` ticks later; `true` when the second press flips flight.
    fn second_press_toggles(g: &mut Game, gap: usize) -> bool {
        assert!(!g.fly_toggle(true));
        for _ in 1..gap {
            assert!(!g.fly_toggle(false));
        }
        g.fly_toggle(true)
    }

    #[test]
    fn a_second_jump_press_within_the_window_toggles_flight() {
        // Oracle: decompiled 1.8.9 `EntityPlayerSP.onLivingUpdate` sets `flyToggleTimer` 7 and
        // `EntityPlayer.onLivingUpdate` counts it down in the same tick, so the 6th tick after the first press
        // is still a toggle and the 7th is a new first press.
        let mut g = flier(4, 1);
        assert!(second_press_toggles(&mut g, 6));
        assert_eq!(g.abilities, 6);
        let mut g = flier(4, 1);
        assert!(!second_press_toggles(&mut g, 7));
        assert_eq!(g.abilities, 4);
        let mut g = flier(6, 1);
        assert!(second_press_toggles(&mut g, 2));
        assert_eq!(g.abilities, 4, "a second double tap ends flight");
    }

    #[test]
    fn a_held_jump_or_a_player_that_may_not_fly_never_toggles() {
        let mut g = flier(4, 1);
        assert!(!g.fly_toggle(true));
        for _ in 0..20 {
            assert!(!g.fly_toggle(true));
        }
        let mut g = flier(0, 0);
        assert!(!second_press_toggles(&mut g, 2));
        assert_eq!(g.abilities, 0);
    }

    #[test]
    fn landing_ends_flight_but_not_in_spectator_mode() {
        let mut g = flier(6, 1);
        g.player.as_mut().unwrap().on_ground = false;
        assert!(!g.fly_land());
        g.player.as_mut().unwrap().on_ground = true;
        assert!(g.fly_land());
        assert_eq!(g.abilities, 4);
        assert!(!g.fly_land(), "only the landing sends");
        let mut g = flier(6, 3);
        g.player.as_mut().unwrap().on_ground = true;
        assert!(!g.fly_land());
        assert_eq!(g.abilities, 6);
    }

    #[test]
    fn a_flying_player_hovers_and_is_not_landed() {
        // Oracle: decompiled 1.8.9 `EntityPlayer.moveEntityWithHeading` keeps 0.6 of the vertical speed while
        // `isFlying`, so with no key held a player at rest stays in the air; `fly_land` then never fires.
        let mut g = flier(6, 1);
        g.store.insert(floor_chunk());
        g.player = Some(world::Player::new([0.5, 70.0, 0.5], 0.0));
        for _ in 0..40 {
            g.tick(IDLE);
            assert!(!g.fly_land());
        }
        let y = g.player.as_ref().unwrap().pos[1];
        assert_eq!(y, 70.0, "no gravity while flying");
        assert_eq!(g.abilities, 6);
        g.abilities = 4;
        for _ in 0..40 {
            g.tick(IDLE);
        }
        assert!(
            g.player.as_ref().unwrap().on_ground,
            "a walking player falls to the floor"
        );
        assert!(g.player.as_ref().unwrap().pos[1] < y);
    }

    #[test]
    fn a_spectator_that_may_fly_starts_flying() {
        let mut g = flier(4, 3);
        assert!(g.fly_toggle(false));
        assert_eq!(g.abilities, 6);
        assert!(!g.fly_toggle(false));
    }

    #[test]
    fn combat_death_keeps_message_killer_and_score_until_respawn() {
        use ferrocraft_protocol::codec::VarInt;
        let mut g = Game::new();
        g.entity_id = 7;
        g.apply(NetEvent::PlayerScore {
            entity_id: 7,
            score: 42,
        });
        let dead = |player| {
            NetEvent::Combat(CombatEventKind::EntityDead {
                player_id: VarInt(player),
                entity_id: 9,
                message: "{\"text\":\"Steve was slain by Bob\"}".into(),
            })
        };
        assert_eq!(g.apply(dead(8)), None, "another player's death is ignored");
        assert_eq!(g.apply(dead(7)), Some(Effect::Died));
        assert_eq!(g.score, 42);
        assert_eq!(g.killer_id, 9);
        assert!(g
            .death_message
            .as_deref()
            .unwrap()
            .contains("Steve was slain by Bob"));
        g.apply(NetEvent::Respawn {
            dimension_changed: false,
        });
        assert_eq!(g.death_message, None);
        assert_eq!(g.score, 0);
        assert_eq!(g.killer_id, -1);
        g.apply(dead(7));
        g.apply(NetEvent::JoinGame {
            entity_id: 7,
            gamemode: 0,
            hardcore: false,
            difficulty: 1,
            max_players: 20,
            reduced_debug_info: false,
        });
        assert_eq!(
            (g.death_message.as_deref(), g.killer_id, g.score),
            (None, -1, 0)
        );
    }

    /// `handleEntityAttributes` replaces the modifier list: a server list without the sprint entry drops the boost
    /// until the next local `setSprinting`.
    #[test]
    fn own_speed_packet_replaces_the_local_sprint_modifier() {
        let mut g = Game::new();
        g.entity_id = 7;
        let base = world::effects::Speed::default();
        g.speed.set_sprint(true);
        g.apply(NetEvent::MovementSpeed {
            entity_id: 7,
            speed: base.clone(),
        });
        assert!((g.speed.value() - 0.100_000_001_490_116_12).abs() < 1e-12);
        g.speed.set_sprint(false);
        g.speed.set_sprint(true);
        assert!((g.speed.value() - 0.13).abs() < 1e-7);
    }

    #[test]
    fn own_flag_metadata_reports_the_sprint_bit() {
        let mut g = Game::new();
        g.entity_id = 7;
        let flags = |f| {
            NetEvent::Entity(EntityEvent::Metadata {
                id: 7,
                flags: f,
                name: None,
                health: None,
                stack: None,
                size: world::entities::SizeMeta::default(),
            })
        };
        g.apply(flags(Some(8)));
        assert_eq!(g.sprint_sync.take(), Some(true));
        g.apply(flags(None));
        assert_eq!(g.sprint_sync, None);
        g.apply(flags(Some(0)));
        assert_eq!(g.sprint_sync.take(), Some(false));
    }

    #[test]
    fn local_fire_metadata_survives_partial_updates_and_resets_on_respawn() {
        let mut g = Game::new();
        g.entity_id = 7;
        let flags = |id, flags| {
            NetEvent::Entity(EntityEvent::Metadata {
                id,
                flags,
                name: None,
                health: None,
                stack: None,
                size: world::entities::SizeMeta::default(),
            })
        };
        g.apply(flags(8, Some(1)));
        assert_eq!(g.entity_flags, 0);
        g.apply(flags(7, Some(1)));
        g.apply(flags(7, None));
        assert_eq!(g.entity_flags, 1);
        g.apply(flags(7, Some(0)));
        assert_eq!(g.entity_flags, 0);
        g.apply(flags(7, Some(1)));
        g.apply(NetEvent::Respawn {
            dimension_changed: false,
        });
        assert_eq!(g.entity_flags, 0);
    }

    /// Chest, sign, skull and banner packets reach the renderer unchanged.
    #[test]
    fn tile_events_become_render_effects() {
        let mut g = Game::new();
        for tile in [
            TileEvent::Action {
                pos: [1, 64, 2],
                block: 54,
                event: 1,
                value: 1,
            },
            TileEvent::Sign {
                pos: [1, 64, 2],
                lines: Default::default(),
            },
            TileEvent::Skull {
                pos: [1, 64, 2],
                kind: 3,
                rotation: 4,
                owner: Some(7),
            },
            TileEvent::Banner {
                pos: [1, 64, 2],
                base: 1,
                layers: vec![("bs".into(), 4)],
            },
        ] {
            assert_eq!(
                g.apply(NetEvent::Tile(tile.clone())),
                Some(Effect::Tile(tile))
            );
        }
    }

    #[test]
    fn respawn_resets_border_only_on_dimension_change() {
        let mut g = Game::new();
        g.apply(NetEvent::WorldBorder(world::border::Update::SetSize(100.0)));
        assert_ne!(g.border, WorldBorder::default());
        g.apply(NetEvent::Respawn {
            dimension_changed: false,
        });
        assert_ne!(g.border, WorldBorder::default());
        g.apply(NetEvent::Respawn {
            dimension_changed: true,
        });
        assert_eq!(g.border, WorldBorder::default());
    }

    /// Oracle: 1.8.9 `EntityLivingBase.moveEntityWithHeading` raises the water speed with Depth Strider on
    /// worn armor only (`EnchantmentHelper.getDepthStrider` reads `getInventory()`, the 4 armor slots).
    #[test]
    fn depth_strider_boots_speed_up_swimming_only_when_worn() {
        use world::inventory::{ItemStack, Nbt, Tag};
        let boots = |lvl: i16| {
            let ench = Tag::Compound(vec![
                ("id".into(), Tag::Short(8)),
                ("lvl".into(), Tag::Short(lvl)),
            ]);
            Some(ItemStack {
                id: 301,
                count: 1,
                damage: 0,
                nbt: Some(Nbt {
                    name: String::new(),
                    root: vec![("ench".into(), Tag::List(vec![ench]))],
                }),
            })
        };
        let swim = |slot: Option<usize>, lvl: i16| {
            let mut g = Game::new();
            let mut c = floor_chunk();
            for x in 0..16 {
                for z in 0..16 {
                    for y in 64..70 {
                        c.set_block(x, y, z, 9 << 4);
                    }
                }
            }
            g.store.insert(c);
            g.player = Some(world::Player::new([8.5, 64.0, 1.5], 0.0));
            if let Some(i) = slot {
                g.inv.player[i] = boots(lvl);
            }
            let go = Input {
                forward: 1.0,
                sprint: true,
                ..IDLE
            };
            for _ in 0..12 {
                g.tick(go);
            }
            g.player.as_ref().unwrap().pos[2] - 1.5
        };
        let bare = swim(None, 0);
        let worn = swim(Some(8), 3);
        assert!(bare > 0.0);
        assert!(worn > bare * 1.2, "worn {worn} vs bare {bare}");
        assert!(swim(Some(8), 1) > bare && swim(Some(8), 1) < worn);
        assert_eq!(swim(Some(36), 3), bare, "a hotbar stack is not armor");
        assert_eq!(swim(Some(5), 3), worn, "any armor slot counts");
    }

    fn unloaded_player(y: f64) -> Game {
        let mut g = Game::new();
        g.player = Some(world::Player::new([0.5, y, 0.5], 0.0));
        g
    }

    #[test]
    fn player_sinks_in_an_unloaded_chunk_and_rests_at_y_0() {
        // `LivingEntity.travel`: no loaded chunk gives a vertical speed of -0.1, times 0.98F.
        let mut g = unloaded_player(80.0);
        g.tick(IDLE);
        assert_eq!(g.player.as_ref().unwrap().pos[1], 80.0);
        for n in 1..=5 {
            g.tick(IDLE);
            let y = g.player.as_ref().unwrap().pos[1];
            assert!(
                (y - (80.0 - 0.098 * f64::from(n))).abs() < 1e-5,
                "tick {n}: {y}"
            );
        }
        let mut g = unloaded_player(0.0);
        for _ in 0..5 {
            g.tick(IDLE);
        }
        assert_eq!(g.player.as_ref().unwrap().pos[1], 0.0);
    }

    #[test]
    fn horizontal_input_moves_the_player_in_an_unloaded_chunk() {
        let mut g = unloaded_player(80.0);
        let go = Input {
            forward: 1.0,
            ..IDLE
        };
        for _ in 0..5 {
            g.tick(go);
        }
        assert!(g.player.as_ref().unwrap().pos[2] > 0.5);
    }

    #[test]
    fn transaction_is_answered_only_for_the_player_menu_and_the_open_window() {
        let tx = |window| NetEvent::Transaction {
            window,
            action: 3,
            accepted: false,
        };
        let mut g = Game::new();
        assert!(g.apply(tx(5)).is_none());
        assert!(matches!(
            g.apply(tx(0)),
            Some(Effect::Confirm {
                window: 0,
                action: 3
            })
        ));
        g.apply(NetEvent::OpenWindow {
            id: 5,
            kind: "minecraft:chest".into(),
            title: String::new(),
            slots: 27,
            horse: None,
        });
        assert!(matches!(
            g.apply(tx(5)),
            Some(Effect::Confirm {
                window: 5,
                action: 3
            })
        ));
        assert!(g.apply(tx(6)).is_none());
    }
}
