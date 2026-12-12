//! winit glue: window, event routing, the 20 TPS clock and the render call.

/// Font measurement over the renderer's font, for `gui` screens. A macro so the borrow stays
/// on `renderer` alone and `ui` can be borrowed mutably beside it.
macro_rules! metrics {
    ($s:expr) => {
        $crate::ui::Fm(gui::Metrics($s.renderer.as_ref().and_then(|r| r.font())))
    };
}

mod crumbs;
mod crystal;
mod debug_overlay;
mod equip;
mod events;
mod input;
mod lan;
mod leash;
mod limbs;
mod mod_boot;
mod mod_events;
mod mod_lists;
mod mod_world;
mod movement;
mod own_sounds;
mod pack;
mod play;
mod screen;
mod skull;
mod sky_darkness;
mod sleep;
mod use_entity;
mod vehicle;

use limbs::Limbs;

use crate::args::Args;
use crate::game::{eye_height, Aim, Game};
use crate::link::Link;
use crate::skins::PlayerSkins;
use crate::ui::{Fm, Ui};
use gui::inventory::icons::Icons;
use gui::inventory::ContainerScreen;
use gui::screens::{languages, Screen, Texts};
use gui::status::Status;
use input_audio::sound::index::AssetIndex;
use input_audio::sound::Sound;
use input_audio::InputState;
use render::{
    AssetSource, Camera, CapeSway, ChunkBlocks, Class, EntityDraw, Environment, Fluid, Hand,
    HeldKind, HorseLook, Look, Particles, Renderer, StandLook, TeamTag, Thrower, UseAction, Using,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{Window, WindowId};
use world::chunk::Chunk;
use world::effects::id as Fx;
use world::entities::{flag, look_vector, Entity, Kind};

const TICK: Duration = Duration::from_millis(50);
/// Catch-up cap after a stall, like vanilla's `elapsedTicks` clamp.
const MAX_TICKS_PER_FRAME: u32 = 10;
/// `EntityRenderer.thirdPersonDistance`.
const THIRD_PERSON_DISTANCE: f64 = 4.0;
/// `EntityRenderer.orientCamera`: the first-person camera sits this far behind the eye.
const FIRST_PERSON_BACK: f64 = 0.1;
/// `Item.getItemFromBlock(Blocks.pumpkin)`: worn on the head it draws the blur overlay.
const PUMPKIN: i16 = 86;

/// Quads, textures they registered and effects they raised.
type Overlay = (
    Vec<render::Quad>,
    Vec<(String, Vec<u8>)>,
    Vec<gui::screens::Effect>,
);

/// Item shown in the hand: id, damage, glint and leather `display.color`.
type HandItem = (i16, i16, bool, Option<i32>);

pub struct App {
    args: Args,
    /// `EntityPlayer.getUUID` of the session profile: fixed for the run, so no frame hashes it.
    session_uuid: u128,
    link: Link,
    /// The integrated server of the singleplayer world, while one is open.
    integrated: Option<world::server::Server>,
    game: Game,
    input: InputState,
    window: Option<Arc<Window>>,
    x11_focus: crate::x11_focus::FocusFallback,
    renderer: Option<Renderer>,
    hud: gui::Hud,
    /// The Java 8 mod host (Forge mods), when `FERROCRAFT_MODHOST_*` is set or the game dir is a OneClient cluster.
    mods: Option<ferrocraft_modhost::ModHost>,
    /// The mod host while it starts on its thread.
    mods_boot: Option<mod_boot::Boot>,
    /// A reload asked while the host starts: runs when the start ends.
    mods_reload_pending: bool,
    /// Hot reload of the mods folder.
    mods_watch: Option<mod_boot::Watch>,
    /// The resource pack the server sent (S48): on top of the selected packs until the world is left.
    server_pack: Option<std::path::PathBuf>,
    /// `host:port` of the server last connected to, for the mod host's mirror.
    server: String,
    /// `ServerData.getResourceMode` of that server: `None` asks, `Some(true)` accepts, `Some(false)` declines.
    pack_mode: Option<bool>,
    ui: Ui,
    icons: Option<Icons>,
    container: Option<ContainerScreen>,
    particles: Particles,
    /// `EntityRenderer.rainSoundCounter`.
    rain_sound_counter: i32,
    sound: Option<Sound>,
    /// Rendered frames in the last second, for the F3 `fps` line.
    fps: (u32, u32, Instant),
    /// Chunk meshes uploaded this second and in the last one, for the F3 `chunk updates` count.
    chunk_updates: (u32, u32),
    next_tick: Instant,
    grabbed: bool,
    /// Left-click presses since the last tick that did not hit an entity.
    attack_presses: u32,
    /// A window opened this frame: the next tick replays the mouse buttons still held, after the
    /// server's `WindowItems` has filled it.
    replay_held_mouse: bool,
    /// Right-click presses since the last tick: `Minecraft.runTick` handles them in the tick.
    use_presses: u32,
    show_debug: bool,
    /// F3+B: vanilla shows the hitboxes of entities.
    show_hitboxes: bool,
    hide_hud: bool,
    /// F5: 0 first person, 1 behind the player, 2 in front of the player.
    perspective: u8,
    /// `GameRenderer.shaderIndex` into `render::SHADERS`; its length means none.
    shader_index: usize,
    /// The hotbar slot the server last heard of.
    synced_held: u8,
    /// `rightClickDelayTimer`.
    use_delay: i32,
    /// `EntityPlayer.itemInUseCount`: ticks left of an item use. It goes below 0 while the server has
    /// not sent status 9 yet; only `in_use` says whether an item is in use.
    use_ticks: i32,
    /// `EntityPlayer.itemInUse != null` (`isUsingItem`): set by `setItemInUse`, cleared by status 9,
    /// a slot change, a replaced held stack and a release.
    in_use: bool,
    sneak_sent: bool,
    sprint_sent: bool,
    /// What `onUpdateWalkingPlayer` last sent: the position, the look and the ticks since the position.
    sent_move: movement::SentMovement,
    /// Ticks the left button has dug at one block, for hit sounds and shards every 4 ticks.
    dig_ticks: u32,
    /// Whether the chat input was open last tick; closing it resets the chat scroll.
    chat_open: bool,
    /// Chat lines and chat input changes for the mod host, oldest first; see `flush_chat`.
    chat_held: std::collections::VecDeque<(
        ferrocraft_modhost::ChatKind,
        Vec<ferrocraft_net_client::Styled>,
    )>,
    /// The first of `chat_held` was posted and waits for its verdict.
    chat_asked: bool,
    /// `Entity.distanceWalkedOnStepModified` and `nextStepDistance` for footstep sounds.
    walked: f32,
    next_step: i32,
    own_sounds: own_sounds::State,
    limbs: Limbs,
    /// `EntityRenderer.fovModifierHand` and its previous tick value.
    fov_mod: (f32, f32),
    /// What the mods left of the world values at the last frame's start.
    mod_view: ferrocraft_modhost::Overrides,
    /// What the mods drew in the world at the last frame: name tags and the TNT countdown.
    mod_drawn: mod_world::Drawn,
    view_bob: play::ViewBob,
    /// When the last frame was shown, for the `maxFps` limit.
    last_frame: Instant,
    /// Monitor refresh rate in Hz while vsync is on; vsync then paces any `maxFps` at or above it.
    vsync_hz: Option<u32>,
    /// `FERROCRAFT_FRAME_LOG=<file>`: one frame-to-frame time in microseconds per line.
    frame_log: Option<(std::io::BufWriter<std::fs::File>, Instant)>,
    /// Seed of `FontRenderer.fontRandom` for `§k` glyphs; moves on every frame.
    font_seed: u32,
    /// `ItemRenderer.equippedProgress` and its previous value, with the item shown.
    equip: (f32, f32, Option<HandItem>),
    /// `GameRenderer.skyDarkness`: the Wither's dimming of the lightmap and the fog.
    sky_darkness: sky_darkness::SkyDarkness,
    /// `ItemInHandRenderer.itemInHand`: the stack the hand shows or is lowering.
    hand_stack: world::inventory::Slot,
    /// `GuiDownloadingTerrain` stays until the first position packet.
    awaiting_terrain: bool,
    /// A server pack offer that arrived before that screen closed; the prompt opens once it has.
    pending_pack: Option<(String, String)>,
    /// `S36` sign editor to open once the packet batch is applied: vanilla's `GuiEditSign`
    /// reads the sign's block on its first frame, after the block change that follows `S36`.
    pending_sign: Option<[i32; 3]>,
    cursor: (f64, f64),
    ctrl: bool,
    shift: bool,
    mouse_down: bool,
    /// Whether `input` was last told a screen is open.
    input_modal: bool,
    quit: bool,
    started: Instant,
    skins: PlayerSkins,
    /// `FERROCRAFT_WINDOW_SECS`: exit after this long, for smoke tests.
    deadline: Option<Instant>,
}

/// `view_ray`'s eye, yaw, pitch, viewer id and its vehicle.
type ViewRay = ([f64; 3], f32, f32, i32, Option<i32>);

impl App {
    pub fn new(args: Args) -> App {
        let mut ui = Ui::new(args.game_dir.clone(), Texts::default());
        ui.player_id = args
            .auth
            .as_ref()
            .map_or_else(|| args.username.clone(), |auth| auth.uuid().to_owned());
        let session_uuid = crate::skins::local_uuid(args.auth.as_ref(), &args.username);
        let mut app = App {
            session_uuid,
            skins: PlayerSkins::new(&args.game_dir),
            input: InputState::new(ui.settings.mouse_sensitivity),
            link: Link::Offline,
            integrated: None,
            game: Game::new(),
            window: None,
            x11_focus: crate::x11_focus::FocusFallback::new(),
            renderer: None,
            hud: gui::Hud::default(),
            mods: None,
            mods_boot: None,
            mods_reload_pending: false,
            mods_watch: None,
            server_pack: None,
            server: String::new(),
            pack_mode: None,
            ui,
            icons: None,
            container: None,
            particles: Particles::new(),
            rain_sound_counter: 0,
            sound: None,
            fps: (0, 0, Instant::now()),
            chunk_updates: (0, 0),
            next_tick: Instant::now(),
            grabbed: false,
            attack_presses: 0,
            replay_held_mouse: false,
            use_presses: 0,
            show_debug: false,
            show_hitboxes: false,
            hide_hud: false,
            perspective: 0,
            shader_index: render::SHADERS.len(),
            synced_held: 0,
            use_delay: 0,
            use_ticks: 0,
            in_use: false,
            sneak_sent: false,
            sprint_sent: false,
            sent_move: movement::SentMovement::default(),
            dig_ticks: 0,
            chat_open: false,
            chat_held: std::collections::VecDeque::new(),
            chat_asked: false,
            walked: 0.0,
            next_step: 0,
            own_sounds: own_sounds::State::default(),
            limbs: Limbs::default(),
            fov_mod: (1.0, 1.0),
            mod_view: ferrocraft_modhost::Overrides::default(),
            mod_drawn: mod_world::Drawn::default(),
            view_bob: play::ViewBob::default(),
            last_frame: Instant::now(),
            vsync_hz: None,
            frame_log: std::env::var_os("FERROCRAFT_FRAME_LOG")
                .and_then(|p| std::fs::File::create(p).ok())
                .map(|f| (std::io::BufWriter::new(f), Instant::now())),
            font_seed: 1,
            equip: (1.0, 1.0, None),
            sky_darkness: Default::default(),
            hand_stack: None,
            awaiting_terrain: false,
            pending_pack: None,
            pending_sign: None,
            cursor: (0.0, 0.0),
            ctrl: false,
            shift: false,
            mouse_down: false,
            input_modal: false,
            quit: false,
            started: Instant::now(),
            deadline: std::env::var("FERROCRAFT_WINDOW_SECS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .map(|s| Instant::now() + Duration::from_secs(s)),
            args,
        };
        app.apply_settings();
        app
    }

    /// `Minecraft.getSystemTime()`: the clock that scrolls the item glint.
    fn tick_glint_clock(icons: &mut Option<Icons>) {
        if let Some(icons) = icons.as_mut() {
            icons.now_ms = crate::game::now_ms() as u64;
        }
    }

    /// Loads language texts, item icons and sounds once the window and its assets exist.
    fn load_assets(&mut self) {
        self.load_texts();
        let Some(mut src) = self.asset_source() else {
            return;
        };
        self.icons = Some(Icons::new(|name| {
            src.read(&format!("assets/minecraft/{name}"))
        }));
    }

    /// `LanguageManager.onResourceManagerReload`: `en_US` with the chosen language over it, the
    /// splashes and the `pack.mcmeta` language list. Only `en_US` is in the client jar; the other
    /// languages and `pack.mcmeta` come from the launcher's asset index.
    fn load_texts(&mut self) {
        let mut src = self.asset_source();
        let index = self.asset_index();
        let file = |name: &str| {
            index
                .as_ref()?
                .path(name)
                .and_then(|p| std::fs::read(p).ok())
        };
        let mut lang = merged_lang(&file, src.as_mut(), "en_US");
        if self.ui.settings.lang != "en_US" {
            lang.push('\n');
            lang += &merged_lang(&file, src.as_mut(), &self.ui.settings.lang);
        }
        self.inject_chat_lang(&lang);
        let splashes = src
            .as_mut()
            .and_then(|s| s.read("assets/minecraft/texts/splashes.txt"))
            .or_else(|| file("minecraft/texts/splashes.txt"))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let mut texts = Texts::parse(&lang, &splashes);
        let meta = file("pack.mcmeta");
        texts.languages = meta.as_deref().map_or_else(Vec::new, languages);
        // `DefaultResourcePack`: `pack.png` from the jar, the description from the asset index.
        let desc = meta.map_or_else(String::new, |b| gui::screens::default_description(&b));
        let jar = self.args.assets_dir.as_deref().and_then(AssetSource::open);
        texts.default_pack = (jar.and_then(|mut j| j.read("pack.png")), desc);
        self.ui.texts = texts;
    }

    fn asset_index(&self) -> Option<AssetIndex> {
        self.minecraft_dirs()
            .iter()
            .find_map(|d| AssetIndex::load(d, "1.8.9").ok())
    }

    /// `Minecraft.setWindowIcon`: `icons/icon_32x32.png` from the launcher's asset index.
    fn window_icon(&self) -> Option<winit::window::Icon> {
        let bytes = std::fs::read(self.asset_index()?.path("icons/icon_32x32.png")?).ok()?;
        let img = render::decode_png(&bytes)?;
        winit::window::Icon::from_rgba(img.rgba, img.width as u32, img.height as u32).ok()
    }

    /// Folders that may hold `assets/indexes`: the one that holds `--assetsDir` (the launcher's
    /// own, as vanilla reads it), then `--gameDir` and its parent.
    fn minecraft_dirs(&self) -> Vec<std::path::PathBuf> {
        let a = &self.args;
        [
            a.assets_root.clone(),
            Some(a.game_dir.clone()),
            a.game_dir.parent().map(|p| p.to_path_buf()),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// `Minecraft.refreshResources`'s resource manager: the selected packs, top first, over the jar.
    pub(super) fn asset_source(&self) -> Option<AssetSource> {
        AssetSource::layered(&self.pack_stack(), self.args.assets_dir.as_deref()?)
    }

    /// The active packs, top first. `ResourcePackRepository.setServerResourcePack`: the server pack is the top layer.
    fn pack_stack(&self) -> Vec<std::path::PathBuf> {
        self.server_pack
            .iter()
            .cloned()
            .chain(gui::screens::selected_paths(
                &self.args.game_dir,
                &self.ui.settings,
            ))
            .collect()
    }

    /// `SoundHandler.onResourceManagerReload`: sounds from the vanilla index and every active pack.
    pub(super) fn load_sound(&mut self) {
        let packs: Vec<_> = self
            .pack_stack()
            .into_iter()
            .map(input_audio::sound::index::Pack::new)
            .collect();
        self.sound = None;
        for dir in self.minecraft_dirs() {
            if let Ok(s) = Sound::new(&dir, "1.8.9", &packs) {
                for d in s.dropped() {
                    crate::log::line(d);
                }
                self.sound = Some(s);
                self.sync_listener();
                self.apply_settings();
                return;
            }
        }
        crate::log::line("no sound: assets index or output device not found");
    }

    /// Pushes `options.txt` values into the parts that read them.
    fn apply_settings(&mut self) {
        let s = &self.ui.settings;
        self.input.set_sensitivity(s.mouse_sensitivity);
        self.input.set_pause_on_lost_focus(s.pause_on_lost_focus);
        self.input.set_chat_allowed(s.chat_visibility != 2);
        self.input
            .set_bindings(input_audio::KeyBindings::from_options_txt(&s.to_text()));
        if let Some(sound) = &mut self.sound {
            for (cat, v) in input_audio::sound::index::Category::ALL
                .iter()
                .zip(s.volumes)
            {
                sound.set_volume(*cat, v);
            }
        }
        let chat_settings = gui::chat::ChatSettings {
            visibility: match s.chat_visibility {
                0 => gui::chat::Visibility::Full,
                1 => gui::chat::Visibility::System,
                _ => gui::chat::Visibility::Hidden,
            },
            colors: s.chat_colors,
            opacity: s.chat_opacity,
            scale: s.chat_scale,
            width: s.chat_width,
            height_focused: s.chat_height_focused,
            height_unfocused: s.chat_height_unfocused,
        };
        let (fullscreen, vsync, unicode) = (s.fullscreen, s.vsync, self.ui.unicode());
        let mipmap_levels = s.mipmap_levels.max(0) as u32;
        let entity_shadows = s.entity_shadows;
        let smooth_lighting = s.ao != 0;
        let fancy_graphics = s.fancy_graphics;
        let vsync = std::env::var("FERROCRAFT_VSYNC").map_or(vsync, |v| v != "0");
        let unicode = self
            .renderer
            .as_mut()
            .is_some_and(|r| r.set_force_unicode(unicode));
        if unicode || self.hud.chat.settings != chat_settings {
            self.hud.chat.settings = chat_settings;
            let m = gui::Metrics(self.renderer.as_ref().and_then(Renderer::font));
            self.hud.chat.refresh(m);
        }
        self.vsync_hz = vsync.then(|| self.refresh_hz()).flatten();
        if let Some(w) = &self.window {
            if w.fullscreen().is_some() != fullscreen {
                w.set_fullscreen(fullscreen.then_some(winit::window::Fullscreen::Borderless(None)));
            }
        }
        if let Some(r) = &mut self.renderer {
            r.set_vsync(vsync);
            r.set_smooth_lighting(smooth_lighting);
            r.set_fancy_graphics(fancy_graphics);
            r.set_mipmap_levels(mipmap_levels);
            r.set_entity_shadows(entity_shadows);
        }
    }

    /// `GameSettings.sendSettingsToServer`: C15 with the locale, view distance, chat and skin parts.
    fn send_client_settings(&mut self) {
        let s = &self.ui.settings;
        let (lang, distance, chat, colors, parts) = (
            s.lang.clone(),
            s.render_distance as i8,
            s.chat_visibility as i8,
            s.chat_colors,
            s.model_parts,
        );
        if let Some(sess) = self.link.session() {
            let r = sess.client_settings(&lang, distance, chat, colors, parts);
            self.send_result(r);
        }
    }

    /// `Minecraft.getLimitFramerate`: 30 fps in menus without a world, else `maxFps` (260 is
    /// unlimited).
    fn pace_frame(&mut self, el: &ActiveEventLoop) -> bool {
        let limit = if !self.ui.in_world && self.ui.is_open() {
            30
        } else {
            self.ui.settings.max_fps
        };
        // With vsync at a limit the display already meets, a timer limiter wakes just after a
        // vblank on some frames and halves their rate (70 fps judder at 120 Hz); vsync paces them.
        let vsync_paced = self
            .vsync_hz
            .is_some_and(|hz| i64::from(limit) >= i64::from(hz));
        let now = Instant::now();
        let period = ((1..260).contains(&limit) && !vsync_paced)
            .then(|| Duration::from_secs_f64(1.0 / f64::from(limit)));
        let due = period.map(|p| (self.last_frame + p, p));
        if let Some((due, _)) = due.filter(|(due, _)| *due > now) {
            el.set_control_flow(ControlFlow::WaitUntil(due));
            return false;
        }
        el.set_control_flow(ControlFlow::Poll);
        // Keep the schedule on `due` so wake-up lateness does not drift the rate below `limit`.
        self.last_frame = due
            .filter(|(due, p)| now - *due < *p)
            .map_or(now, |(due, _)| due);
        true
    }

    /// `ScreenShotHelper.saveScreenshot`: `screenshots/<date>.png` under the game dir, and a chat line.
    fn save_screenshot(&mut self, (w, h, rgba): (u32, u32, Vec<u8>)) {
        let dir = self.args.game_dir.join("screenshots");
        let stamp = screenshot_stamp();
        let mut path = dir.join(format!("{stamp}.png"));
        for n in 2.. {
            if !path.exists() {
                break;
            }
            path = dir.join(format!("{stamp}_{n}.png"));
        }
        let saved =
            std::fs::create_dir_all(&dir).and_then(|()| render::encode_png(&path, w, h, &rgba));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let runs = match saved {
            Ok(()) => {
                // `ScreenShotHelper.saveScreenshot` underlines the file name inside the translation.
                let text = self.ui.texts.fmt("screenshot.success", &[&name]);
                let (head, tail) = text.rsplit_once(&name).unwrap_or((&text, ""));
                [(head, ""), (name.as_str(), "\u{a7}n"), (tail, "")]
                    .into_iter()
                    .filter(|(t, _)| !t.is_empty())
                    .map(|(t, f)| ferrocraft_net_client::Styled {
                        format: f.to_owned(),
                        text: t.to_owned(),
                        ..Default::default()
                    })
                    .collect()
            }
            Err(e) => vec![ferrocraft_net_client::Styled {
                text: self.ui.texts.fmt("screenshot.failure", &[&e.to_string()]),
                ..Default::default()
            }],
        };
        self.chat_line(runs);
    }

    fn send_result(&mut self, r: std::io::Result<()>) {
        if let Err(e) = r {
            self.game
                .disconnected
                .get_or_insert(format!("send failed: {e}"));
        }
    }

    /// The local player's eye position, lerped between ticks.
    fn eye(&self, frac: f64) -> Option<[f64; 3]> {
        let p = self.game.player.as_ref()?;
        let lerp = |prev: f64, now: f64| prev + (now - prev) * frac;
        let [px, py, pz] = p.pos;
        let [qx, qy, qz] = self.game.prev_pos;
        let height = eye_height(self.input.sneaking());
        Some([lerp(qx, px), lerp(qy, py) + height, lerp(qz, pz)])
    }

    /// `renderViewEntity`'s eyes and look, which `getMouseOver` casts from: the camera entity,
    /// else the local player. Returns the eye, yaw, pitch, viewer id and its vehicle.
    pub(super) fn view_ray(&self, frac: f64) -> Option<ViewRay> {
        let Some(e) = self.game.camera.and_then(|id| self.game.entities.get(id)) else {
            let p = self.game.player.as_ref()?;
            let (id, vehicle) = (self.game.entity_id, self.game.vehicle);
            return Some((self.eye(frac)?, p.yaw, self.game.pitch, id, vehicle));
        };
        let [x, y, z] = e.lerp_pos(frac);
        let (yaw, pitch) = e.lerp_look(frac as f32);
        let eye = [x, y + f64::from(e.eye_height()), z];
        Some((eye, yaw, pitch, e.id, e.vehicle))
    }

    /// `Minecraft.isReducedDebug`: the player's game rule flag or the option.
    fn reduced_debug(&self) -> bool {
        self.game.reduced_debug || self.ui.settings.reduced_debug_info
    }

    /// `EntityRenderer.drawDebugAxes` runs for F3 without reduced debug and without `hideGUI`.
    fn debug_axes(&self) -> bool {
        self.show_debug && self.in_world() && !self.hide_hud && !self.reduced_debug()
    }

    fn camera(&self, frac: f64) -> Camera {
        let mut cam = self.view_camera(frac);
        cam.hurt_roll = self.hurt_roll(frac as f32);
        // `getFOVModifier`: dying zooms out, being in water zooms in.
        let mut zoom = 1.0;
        if self.game.health <= 0.0 {
            let t = f32::from(self.game.death_time()) + frac as f32;
            zoom /= (1.0 - 500.0 / (t + 500.0)) * 2.0 + 1.0;
        }
        if self.fluid_at(cam.pos) == Some(Fluid::Water) {
            zoom *= 60.0 / 70.0;
        }
        cam.fov_deg *= zoom;
        let portal = self.hud.portal.lerp(frac as f32);
        if portal > 0.0 {
            let nausea = self.game.effects.has(Fx::NAUSEA);
            cam.nausea = gui::overlay::wobble(portal, nausea, self.game.ticks as i32, frac as f32);
        }
        cam.hand_fov_deg *= zoom;
        if self.ui.settings.view_bobbing && self.game.player.is_some() {
            cam.bob = self.view_bob.offsets(frac as f32);
        }
        cam
    }

    /// `EntityRenderer.applyHurtCam`; the hit direction is always 0 on the client, so the
    /// yaw rotations around the roll cancel.
    fn hurt_roll(&self, frac: f32) -> f32 {
        let g = &self.game;
        let mut roll = 0.0;
        if g.health <= 0.0 {
            roll += 40.0 - 8000.0 / (f32::from(g.death_time()) + frac + 200.0);
        }
        let t = f32::from(g.hurt_timer) - frac;
        if t >= 0.0 {
            let t = t / 10.0;
            roll -= (t * t * t * t * std::f32::consts::PI).sin() * 14.0;
        }
        roll
    }

    /// The pose of a timed use of the held item (`EnumAction`), for the first-person hand.
    fn using(&self, frac: f32) -> Option<Using> {
        if !self.in_use {
            return None;
        }
        let id = self.game.inv.held_stack().as_ref()?.id;
        Some(Using {
            action: use_action(id),
            timer: self.use_ticks as f32 - frac + 1.0,
        })
    }

    /// A remote player's held model (cast rod) and a bobber's line to its thrower's rod tip.
    fn held_and_line(&self, e: &Entity, d: &mut EntityDraw, frac: f64) {
        if e.kind == Kind::Player {
            let cast = self.casting(e.id);
            let drawn = e.use_ticks.map_or(0, |t| t as i32);
            d.held_damage =
                world::inventory::items::held_variant(d.held, d.held_damage, drawn, cast);
        }
        if e.kind == Kind::Object(90) {
            d.line = self.thrower(e.owner, frac).map(|t| t.rod_tip());
        }
    }

    /// `PlayerEntity.fishingBobber != null`: a bobber of this player is out.
    fn casting(&self, id: i32) -> bool {
        self.game
            .entities
            .iter()
            .any(|e| e.kind == Kind::Object(90) && e.owner == id)
    }

    /// The `damage` the held item model is chosen by: bow draw stage and cast rod
    /// (`ItemRenderer.renderItemInHand`).
    fn held_variant(&self, id: i16, damage: i16) -> i16 {
        let drawn = if self.in_use {
            72_000 - self.use_ticks
        } else {
            0
        };
        world::inventory::items::held_variant(id, damage, drawn, self.casting(self.game.entity_id))
    }

    /// How far into the current tick the frame is, as vanilla's partial tick.
    fn tick_frac(&self) -> f64 {
        let until = self.next_tick.saturating_duration_since(Instant::now());
        (1.0 - until.as_secs_f64() / TICK.as_secs_f64()).clamp(0.0, 1.0)
    }

    /// Ask the mods once per drawn frame for the values they change (kept in `mod_view` for the frame to draw)
    /// and for what their look hook leaves of this frame's mouse look, in degrees. Vanilla look without mods
    /// or when the JVM is late.
    fn mod_look(&mut self, dx: f32, dy: f32) -> (f32, f32) {
        self.mod_view = ferrocraft_modhost::Overrides::default();
        let (Some(mods), Some(p)) = (&self.mods, &self.game.player) else {
            return (dx, dy);
        };
        let frac = self.tick_frac();
        let (rain, thunder) = self.game.weather.strengths();
        let state = ferrocraft_modhost::WorldState {
            partial: frac as f32,
            yaw: p.yaw,
            pitch: self.game.pitch,
            look: (dx, dy),
            perspective: self.perspective,
            world_time: self.game.world_time,
            rain,
            thunder,
            fov: self.ui.settings.fov,
            fov_mod: (self.fov_mod.1, self.fov_mod.0),
            night_vision: self.game.effects.get(Fx::NIGHT_VISION).map(|e| e.duration),
        };
        self.mod_view = mods.overrides(state).unwrap_or_default();
        self.mod_view.look.unwrap_or((dx, dy))
    }

    fn view_camera(&self, frac: f64) -> Camera {
        let fov = self.mod_view.fov.unwrap_or(
            self.ui.settings.fov
                * (self.fov_mod.1 + (self.fov_mod.0 - self.fov_mod.1) * frac as f32),
        );
        if let Some(cam) = self.sleep_camera(fov) {
            return cam;
        }
        let ray = self.view_ray(frac).filter(|_| self.game.player.is_some());
        let Some((eye, yaw, pitch, ..)) = ray else {
            return Camera {
                pos: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                fov_deg: fov,
                ..Camera::default()
            };
        };
        let looked = self.mod_view.camera.filter(|_| self.game.camera.is_none());
        let (yaw, pitch) = looked.map_or((yaw, pitch), |c| (c.yaw, c.pitch));
        let max_dist = looked
            .filter(|c| c.distance > 0.0)
            .map_or(THIRD_PERSON_DISTANCE, |c| f64::from(c.distance));
        if self.perspective == 0 {
            // `EntityRenderer.orientCamera`: first person is `translate(0, 0, -0.1)` behind the eye.
            let back = look_vector(yaw, pitch);
            return Camera {
                pos: [0, 1, 2].map(|i| eye[i] - back[i] * FIRST_PERSON_BACK),
                eye_offset: [0, 1, 2].map(|i| back[i] * FIRST_PERSON_BACK),
                yaw,
                pitch,
                fov_deg: fov,
                ..Camera::default()
            };
        }
        let (yaw, pitch) = if self.perspective == 2 {
            (yaw + 180.0, -pitch)
        } else {
            (yaw, pitch)
        };
        let dir = look_vector(yaw, pitch);
        let dist = self.game.camera_distance(eye, dir, max_dist);
        Camera {
            pos: [0, 1, 2].map(|i| eye[i] - dir[i] * dist),
            yaw,
            pitch,
            fov_deg: fov,
            ..Camera::default()
        }
    }

    /// The scoreboard's say on a remote player's tag: the team-formatted name (`getDisplayName`), the team's
    /// visibility for this viewer and the below-name line.
    fn team_tag(&self, e: &Entity, d: &mut EntityDraw) {
        let (Kind::Player, Some(name), sb) = (e.kind, &e.name, &self.hud.scoreboard) else {
            return;
        };
        d.name = Some(sb.format_name(name));
        d.team_tag = TeamTag {
            shown: sb.name_tag_shown(name, &self.args.username),
            below: sb.below_name(name),
            outline: sb.outline_color(name),
        };
    }

    /// `!isInvisibleTo(viewer)`: this viewer sees an invisible entity, drawn translucent.
    fn sees_invisible(&self, player: Option<&str>) -> bool {
        let sb = &self.hud.scoreboard;
        !sb.is_invisible_to(player, &self.args.username, self.game.gamemode == 3)
    }

    /// The local player is invisible and the viewer sees them, drawn translucent.
    fn sees_own_ghost(&self) -> bool {
        self.game.effects.has(Fx::INVISIBILITY) && self.sees_invisible(Some(&self.args.username))
    }

    /// A remote entity is invisible and the viewer sees it, drawn translucent.
    fn sees_ghost(&self, e: &Entity, d: &EntityDraw) -> bool {
        let player = e.name.as_deref().filter(|_| e.kind == Kind::Player);
        d.invisible && self.sees_invisible(player)
    }

    /// The player who cast a fishing rod, as `FishingBobberRenderer` reads it.
    fn thrower(&self, id: i32, frac: f64) -> Option<Thrower> {
        let f = frac as f32;
        if id == self.game.entity_id {
            let p = self.game.player.as_ref()?;
            let lerp = |a: f64, b: f64| a + (b - a) * frac;
            return Some(Thrower {
                pos: [
                    lerp(self.game.prev_pos[0], p.pos[0]),
                    lerp(self.game.prev_pos[1], p.pos[1]),
                    lerp(self.game.prev_pos[2], p.pos[2]),
                ],
                yaw: p.yaw,
                pitch: self.game.pitch,
                body_yaw: self.limbs.body_yaw(f),
                eye_height: eye_height(self.input.sneaking()) as f32,
                sneaking: self.input.sneaking(),
                swing: self.game.swing.progress(f),
                first_person: self.perspective == 0,
            });
        }
        let e = self.game.entities.get(id)?;
        let (yaw, pitch) = e.lerp_look(f);
        Some(Thrower {
            pos: e.lerp_pos(frac),
            yaw,
            pitch,
            body_yaw: e.lerp_pose(f).0,
            eye_height: e.eye_height(),
            sneaking: e.sneaking(),
            swing: e.swing_progress(f),
            first_person: false,
        })
    }

    /// `EntityPlayer.getUUID` of the session profile: the account uuid, else the offline uuid of the name.
    fn local_uuid(&self) -> u128 {
        self.session_uuid
    }

    fn local_slim(&self) -> bool {
        crate::skins::default_slim(self.local_uuid())
    }

    fn self_draw(&self, frac: f64) -> Option<EntityDraw> {
        let p = self.game.player.as_ref()?;
        let f = frac as f32;
        let lerp = |prev: f64, now: f64| prev + (now - prev) * frac;
        let slot = |i: usize| self.game.inv.player[i].as_ref().map_or(0, |s| s.id);
        Some(EntityDraw {
            class: Class::Player {
                slim: self.local_slim(),
            },
            pos: [
                lerp(self.game.prev_pos[0], p.pos[0]),
                lerp(self.game.prev_pos[1], p.pos[1]),
                lerp(self.game.prev_pos[2], p.pos[2]),
            ],
            yaw: self.limbs.body_yaw(f),
            head_yaw: p.yaw,
            pitch: self.game.pitch,
            limb_swing: self.limbs.swing - self.limbs.amount * (1.0 - f),
            limb_swing_amount: self.limbs.prev_amount
                + (self.limbs.amount - self.limbs.prev_amount) * f,
            swing: self.game.swing.progress(f),
            age: self.game.ticks as f32 + f,
            sneaking: self.input.sneaking(),
            hurt: self.game.hurt_timer > 0 || self.game.health <= 0.0,
            death_time: 0.0,
            invisible: self.game.effects.has(Fx::INVISIBILITY),
            burning: self.game.burning(),
            size: (0.6, 1.8),
            held: self.game.inv.held_stack().as_ref().map_or(0, |s| s.id),
            armor: [slot(8), slot(7), slot(6), slot(5)],
            armor_dye: [8, 7, 6, 5].map(|i| {
                self.game.inv.player[i]
                    .as_ref()
                    .and_then(|s| s.nbt.as_ref()?.dye())
            }),
            armor_glint: [8, 7, 6, 5].map(|i| {
                self.game.inv.player[i]
                    .as_ref()
                    .is_some_and(world::inventory::glint)
            }),
            held_glint: self
                .game
                .inv
                .held_stack()
                .as_ref()
                .is_some_and(world::inventory::glint),
            held_damage: self
                .game
                .inv
                .held_stack()
                .as_ref()
                .map_or(0, |s| self.held_variant(s.id, s.damage)),
            held_dye: self
                .game
                .inv
                .held_stack()
                .as_ref()
                .and_then(|s| s.nbt.as_ref()?.dye()),
            stack: None,
            hover_start: 0.0,
            hang: Default::default(),
            name: None,
            skin: None,
            eye_height: eye_height(self.input.sneaking()) as f32,
            always_name: false,
            team_tag: TeamTag::default(),
            pointed: false,
            ridden: false,
            child: false,
            using: self.using(f).map(|u| u.action),
            view: [0.0; 2],
            line: None,
            look: Look {
                riding: self.game.vehicle.is_some(),
                local: true,
                ghost: self.sees_own_ghost(),
                spectator: self.game.gamemode == 3,
                stand: StandLook {
                    head_damage: self.game.inv.player[5].as_ref().map_or(0, |s| s.damage),
                    ..StandLook::default()
                },
                ..Look::default()
            },
        })
    }

    /// A remote rider sits on its vehicle as `Entity.updateRiderPosition` places it, and takes the riding pose.
    fn seat_rider(&self, e: &Entity, d: &mut EntityDraw, frac: f64) {
        let Some(v) = e.vehicle.and_then(|id| self.game.entities.get(id)) else {
            return;
        };
        d.look.riding = true;
        if v.kind == Kind::Mob(100) && matches!(e.kind, Kind::Player) {
            d.pos = v.rider_seat(v.lerp_pos(frac), f64::from(-0.35f32));
        }
    }

    /// `EntityPickupParticle`: items flying to their collector; an unknown collector is the local player.
    fn pickup_draws(&self, frac: f64) -> Vec<EntityDraw> {
        let g = &self.game;
        let to = |id| match g.entities.get(id) {
            Some(c) => Some(c.lerp_pos(frac)),
            None => g.player.as_ref().map(|p| {
                std::array::from_fn(|i| g.prev_pos[i] + (p.pos[i] - g.prev_pos[i]) * frac)
            }),
        };
        let ghosts = g.entities.pickup_ghosts(frac as f32, to);
        let draw = |e| entity_draw(e, frac, None, None, false, false);
        ghosts.iter().map(draw).collect()
    }

    /// Rounded refresh rate of the window's monitor.
    fn refresh_hz(&self) -> Option<u32> {
        let mhz = self
            .window
            .as_ref()?
            .current_monitor()?
            .refresh_rate_millihertz()?;
        Some((mhz + 500) / 1000)
    }

    fn log_frame(&mut self) {
        if let Some((log, last)) = &mut self.frame_log {
            let now = Instant::now();
            let _ = std::io::Write::write_fmt(log, format_args!("{}\n", (now - *last).as_micros()));
            *last = now;
        }
    }

    fn draw(&mut self) {
        self.log_frame();
        let local_slim = self.local_slim();
        let frac = self.tick_frac();
        let cam = self.camera(frac);
        let spectated = self.game.camera.and_then(|id| self.game.entities.get(id));
        let shadow_view = spectated.map(|e| e.lerp_pos(frac)).or_else(|| {
            self.game.player.as_ref().map(|p| {
                std::array::from_fn(|i| {
                    self.game.prev_pos[i] + (p.pos[i] - self.game.prev_pos[i]) * frac
                })
            })
        });
        // `RenderPlayer.doRender`: the user player draws only as `renderViewEntity`.
        let self_model = (self.perspective != 0 && spectated.is_none())
            .then(|| self.self_draw(frac))
            .flatten();
        // `isDrawBlockOutline`: only a player view draws the outline and the highlight.
        let player_view = spectated.is_none_or(|e| e.kind == Kind::Player);
        let ray = self.view_ray(frac).filter(|_| player_view);
        let pointed = ray
            .and_then(|(eye, yaw, pitch, id, vehicle)| self.game.aim(eye, yaw, pitch, id, vehicle))
            .and_then(Aim::entity);
        let skins = &mut self.skins;
        let size = self.renderer.as_ref().map_or((0, 0), |r| r.size());
        let mut renderer = self.renderer.as_mut();
        let ridden: std::collections::HashSet<i32> = self
            .game
            .entities
            .iter()
            .filter_map(|e| e.vehicle)
            .chain(self.game.vehicle)
            .collect();
        let mut draws: Vec<EntityDraw> = self
            .game
            .entities
            .iter()
            .map(|e| {
                let skin = e.uuid.filter(|_| e.kind == Kind::Player).and_then(|u| {
                    renderer
                        .as_deref_mut()
                        .and_then(|r| skins.show(r, u, e.textures.as_deref()))
                });
                let slim = skin.and_then(|u| skins.slim(u));
                entity_draw(
                    e,
                    frac,
                    skin,
                    slim,
                    pointed == Some(e.id),
                    ridden.contains(&e.id),
                )
            })
            .collect();
        // The guardian's eye looks at the camera entity's eyes (`GuardianModel.setupAnimation`).
        let ray = self.view_ray(frac);
        let viewer = ray.map_or(cam.pos, |r| r.0);
        let sneak_eye = eye_height(self.input.sneaking()) as f32;
        // `MobAppearanceParticle` follows the render view entity, which third person moves off the camera.
        let particle_viewer = ray.map_or(
            (cam.eye(), [cam.yaw, cam.pitch, 1.62]),
            |(eye, yaw, pitch, id, _)| {
                let height = self
                    .game
                    .entities
                    .get(id)
                    .map_or(sneak_eye, |e| e.eye_height());
                (eye, [yaw, pitch, height])
            },
        );
        for (e, d) in self.game.entities.iter().zip(&mut draws) {
            d.view = [cam.yaw, cam.pitch];
            d.look.viewer = viewer;
            self.team_tag(e, d);
            d.look.ghost = self.sees_ghost(e, d);
            d.look.spectator = e.uuid.is_some_and(|u| self.hud.tablist.is_spectator(u));
            self.held_and_line(e, d, frac);
            d.look.leash = self.leash_holder(e, frac);
            vehicle::snap(&self.game.store, e, d);
            self.seat_rider(e, d, frac);
        }
        self.see_bosses(&cam, &draws);
        self.mod_drawn = mod_world::Drawn::ask(
            self.mods.as_ref(),
            &self.game,
            &cam,
            &draws,
            frac,
            size,
            self.show_hitboxes,
        );
        let mut ids: Vec<i32> = self.game.entities.iter().map(|e| e.id).collect();
        let (hurt, glint, cancelled) = self.mod_probe(&draws, self_model.as_ref(), cam.pos);
        if !cancelled.is_empty() {
            let mut at = 0;
            draws.retain(|_| {
                at += 1;
                !cancelled.contains(&ids[at - 1])
            });
            ids.retain(|id| !cancelled.contains(id));
        }
        draws.extend(self_model.filter(|_| !cancelled.contains(&self.game.entity_id)));
        // `RenderGlobal`: the spectated entity is not drawn from its own eyes.
        if let (0, Some(id)) = (self.perspective, self.game.camera) {
            if let Some(i) = ids.iter().position(|&e| e == id) {
                draws.remove(i);
                ids.remove(i);
            }
        }
        let entity_draws = draws.len();
        draws.extend(self.pickup_draws(frac));
        self.tab_heads();
        self.head_skins();
        let (quads, textures, effects) = self.overlay(frac, &cam, &draws, entity_draws);
        self.run_effects(effects);
        let held = self.game.inv.held_stack().as_ref().map(|s| {
            let dye = s.nbt.as_ref().and_then(|n| n.dye());
            (s.id, s.damage, world::inventory::glint(s), dye)
        });
        let [arm_pitch, arm_yaw] = self.game.arm_look.at(frac as f32);
        let look = render::HandLook {
            pitch: self.game.pitch,
            yaw: self.game.player.as_ref().map_or(0.0, |p| p.yaw),
            arm_pitch,
            arm_yaw,
        };
        let lowered = 1.0 - (self.equip.1 + (self.equip.0 - self.equip.1) * frac as f32);
        let swing = self.game.swing.progress(frac as f32);
        let using = self.using(frac as f32);
        // The shown stack keeps its own damage; the draw stage of a bow or a cast rod is picked here (`renderItemInHand`).
        let hand_item = self
            .equip
            .2
            .or(held)
            .map(|(id, damage, glint, dye)| (id, self.held_variant(id, damage), glint, dye));
        let fluid = self.fluid_at(cam.pos);
        let axes = self.debug_axes();
        let hand_visible = self.hand_visible();
        let Some(r) = &mut self.renderer else { return };
        for (name, png) in textures {
            r.register_texture(&name, &png);
        }
        self.fps.0 += 1;
        self.chunk_updates.0 += r.take_chunk_updates();
        if self.fps.2.elapsed() >= Duration::from_secs(1) {
            self.fps = (0, self.fps.0, Instant::now());
            self.chunk_updates = (0, self.chunk_updates.0);
        }
        let (rain, thunder) = self.mod_view.weather.unwrap_or_else(|| {
            let (rain, thunder) = self.game.weather.strengths();
            (rain, thunder * rain)
        });
        r.set_environment(Environment {
            world_time: self.mod_view.time.unwrap_or(self.game.world_time),
            ticks: self.game.ticks,
            partial: frac as f32,
            rain,
            thunder,
            flash: self.game.bolts.flash(frac as f32),
            render_distance_chunks: self.ui.settings.render_distance as u32,
            gamma: self.ui.settings.gamma,
            fluid,
            clouds: self.ui.settings.clouds as u8,
            blindness: self.game.effects.get(Fx::BLINDNESS).map(|e| e.duration),
            night_vision: self.mod_view.night_vision.unwrap_or_else(|| {
                self.game.effects.get(Fx::NIGHT_VISION).map_or(0.0, |e| {
                    world::effects::night_vision_brightness(e.duration, frac as f32)
                })
            }),
            view_y: self.game.player.as_ref().map_or(64.0, |p| p.pos[1] as f32),
            respiration: self.game.respiration(),
            water_breathing: self.game.water_breathing(),
            flat_world: self.game.flat_world,
            dimension: render::Dimension::from_id(self.game.dimension),
            sky_darkness: self.sky_darkness.at(frac as f32),
            ..Environment::default()
        });
        r.set_lightning(self.game.bolts.shapes());
        r.set_border(self.game.player.as_ref().map(|p| {
            let (border, now) = (&self.game.border, crate::game::now_ms());
            render::Border {
                walls: border.bounds(now),
                viewer: p.pos,
                range: f64::from(self.ui.settings.render_distance) * 16.0,
                closest: border.closest_distance(p.pos[0], p.pos[2], now),
                rgb: border.status().color(),
                phase_ms: (now % 3000) as u32,
            }
        }));
        r.set_hand(hand_visible.then(|| Hand {
            held: hand_item.map(|(id, damage, _, dye)| HeldKind::Item { id, damage, dye }),
            swing,
            lowered,
            using,
            glint: hand_item.is_some_and(|h| h.2),
            arm: render::ArmSkin {
                slim: local_slim,
                parts: self.ui.settings.model_parts,
            },
            look,
        }));
        r.set_on_fire(
            self.perspective == 0
                && self.game.player.is_some()
                && self.game.gamemode != 3
                && self.game.burning(),
        );
        r.set_mod_look(hurt, glint);
        r.set_entities(&draws);
        r.set_entity_outlines(play::outline_draws(&self.game, &self.input, &draws));
        r.set_shadow_view(shadow_view);
        r.set_block_entities(cam.pos, self.game.world_age, frac as f32);
        r.set_selection(self.game.outline(self.hide_hud, ray));
        r.set_debug_axes(axes);
        // `FishingBobberRenderer` draws its line as GL lines, 1 px wide at any distance.
        let mut lines = self
            .mod_drawn
            .hitbox_lines(&self.game, &ids, &draws, self.show_hitboxes);
        lines.extend(draws.iter().flat_map(render::bobber_line));
        r.set_lines(lines);
        r.set_cracks(self.game.cracks());
        let verts = self.particles.vertices(
            r.atlas(),
            cam.yaw,
            cam.pitch,
            cam.pos,
            particle_viewer,
            frac as f32,
            |p| r.light_at(p),
        );
        r.set_particles(verts);
        r.render(&cam, &quads);
        if let Some(shot) = r.take_screenshot() {
            self.save_screenshot(shot);
        }
    }

    /// Slice F8, the render probes: ask the mods once per drawn frame for the hurt tint and the glint color that their
    /// patches of the entity and item render methods give, and post `RenderLivingEvent` for the living entities.
    /// `draws` must hold the entities of `self.game.entities` in order. Returns the look for the renderer and the ids of
    /// the entities that a handler cancelled. Vanilla values and no cancel without mods or when the JVM is late.
    fn mod_probe(
        &self,
        draws: &[EntityDraw],
        self_model: Option<&EntityDraw>,
        cam: [f64; 3],
    ) -> (Option<[f32; 4]>, Option<[f32; 4]>, Vec<i32>) {
        let Some(mods) = &self.mods else {
            return Default::default();
        };
        let living = |e: &&Entity| matches!(e.kind, Kind::Player | Kind::Mob(_));
        let targets: Vec<_> = self
            .game
            .entities
            .iter()
            .zip(draws)
            .filter(|(e, _)| living(e))
            .filter(|(e, _)| self.perspective != 0 || self.game.camera != Some(e.id))
            .map(|(e, d)| (e.id, d))
            .chain(self_model.map(|d| (self.game.entity_id, d)))
            .map(|(id, d)| ferrocraft_modhost::probe::Target {
                id,
                pos: [d.pos[0] - cam[0], d.pos[1] - cam[1], d.pos[2] - cam[2]],
            })
            .collect();
        let hurt_time = self
            .game
            .entities
            .iter()
            .filter(living)
            .map(|e| e.hurt_time)
            .filter(|&t| t > 0)
            .max();
        let hand = self
            .game
            .inv
            .held_stack()
            .as_ref()
            .is_some_and(world::inventory::glint);
        let glint = hand
            || draws
                .iter()
                .any(|d| d.held_glint || d.armor_glint.contains(&true));
        let frame = ferrocraft_modhost::probe::Frame {
            hurt_time: hurt_time.map(|t| t.clamp(1, 10) as u8),
            glint,
            targets: &targets,
        };
        let Some(reply) = mods.probe(&frame) else {
            return Default::default();
        };
        (reply.hurt, reply.glint, reply.cancelled)
    }

    /// A screen a mod opened is current in the JVM: it owns the keys, the mouse and the cursor, in a world and on
    /// the main menu.
    fn mod_screen(&self) -> bool {
        self.mods.as_ref().is_some_and(|m| m.screen_open())
    }

    /// A menu of the engine is open in a world. The main menu is not a game screen: a mod sees its keys, so a key bind
    /// opens a mod screen there.
    fn mod_game_screen(&self) -> bool {
        self.in_world() && self.screen_open()
    }

    fn in_world(&self) -> bool {
        self.ui.in_world && self.game.player.is_some()
    }

    /// A menu, the container or a mod screen is open: input goes to it, and the cursor is free.
    fn modal(&self) -> bool {
        self.ui.is_open() || self.container.is_some() || self.mod_screen()
    }

    /// `GuiChat.drawScreen`: the tooltip of the hover event under the mouse.
    fn chat_hover(&self, m: &Fm) -> Option<Vec<String>> {
        if self.input.chat_input().is_none() || self.modal() {
            return None;
        }
        let hover = self.chat_piece()?.hover.as_ref()?;
        let advanced = self.ui.settings.advanced_item_tooltips;
        Some(gui::hover::lines(hover, &self.ui.texts, advanced, m))
    }

    /// A menu, the container, a mod screen or chat is open: vanilla routes input to it, not to the game.
    fn screen_open(&self) -> bool {
        self.modal() || self.input.chat_input().is_some()
    }

    /// What HUD mods read from `Minecraft` and `EntityPlayerSP`, as the engine has it now. `None` without a player.
    fn mod_mirror(&self) -> Option<ferrocraft_modhost::Mirror> {
        use ferrocraft_modhost::mirror::{Effect, Stack, SLOTS};
        let (p, g) = (self.game.player.as_ref()?, &self.game);
        let stack = |i: usize| {
            g.inv.player.get(i)?.as_ref().map(|s| Stack {
                id: s.id,
                count: s.count,
                damage: s.damage,
            })
        };
        // mainInventory: the hotbar is window slots 36..45 and comes first; armorInventory runs boots to helmet.
        let slots: [Option<Stack>; SLOTS] = std::array::from_fn(|i| match i {
            0..9 => stack(36 + i),
            9..36 => stack(i),
            _ => stack(44 - i),
        });
        let (x, z) = (p.pos[0].floor() as i32, p.pos[2].floor() as i32);
        let biome = g.store.get(x >> 4, z >> 4).map_or(1, |c| {
            c.biome(x.rem_euclid(16) as usize, z.rem_euclid(16) as usize)
        });
        Some(ferrocraft_modhost::Mirror {
            fps: self.fps.1 as i32,
            ping: self
                .hud
                .tablist
                .entries
                .iter()
                .find(|e| e.name == self.args.username)
                .map_or(0, |e| e.ping),
            pos: p.pos,
            yaw: p.yaw,
            pitch: g.pitch,
            biome,
            health: g.health,
            game_mode: g.gamemode,
            max_health: g.max_health_of(g.entity_id),
            absorption: g.absorption,
            mount_health: g.mount_health(),
            held: g.inv.held,
            effects: g
                .effects
                .iter()
                .map(|e| Effect {
                    id: e.id,
                    amplifier: e.amplifier,
                    duration: e.duration,
                })
                .collect(),
            slots,
            server: self.server.clone(),
        })
    }

    /// `renderPlayerlist` head inputs: uploads the skins that finished downloading and tells each
    /// entry which skin, hat and flip to draw. Only an online connection draws heads.
    fn tab_heads(&mut self) {
        if !self.hud.tablist.encrypted || !self.input.player_list_held() {
            return;
        }
        let Some(r) = self.renderer.as_mut() else {
            return;
        };
        let own_parts = self.ui.settings.model_parts;
        for e in &mut self.hud.tablist.entries {
            if let Some(img) = self.skins.tab_head(e.uuid, e.textures.as_deref()) {
                r.register_image(&crate::skins::tab_texture(e.uuid), &img);
            }
            let tex = crate::skins::tab_texture(e.uuid);
            let parts = if e.name == self.args.username {
                Some(own_parts)
            } else {
                self.game
                    .entities
                    .iter()
                    .find(|p| p.kind == Kind::Player && p.uuid == Some(e.uuid))
                    .map(|p| p.meta.stand.unwrap_or(0x7F))
            };
            e.head = gui::tablist::Head {
                skin: self.skins.has_tab(e.uuid).then_some(tex),
                hat: parts.is_some_and(|p| p & 0x40 != 0),
                upside_down: parts.is_some_and(|p| p & 1 != 0)
                    && matches!(e.name.as_str(), "Dinnerbone" | "Grumm"),
            };
        }
    }

    /// Player heads in the open window: downloads each owner's skin once and hands it to the item
    /// icons as the GUI texture of the tab list head; until then they draw the default skin.
    fn head_skins(&mut self) {
        let (Some(r), Some(icons)) = (self.renderer.as_mut(), self.icons.as_mut()) else {
            return;
        };
        for i in 0..self.game.inv.slot_count() {
            let stack = self.game.inv.slot(i).as_ref();
            let Some((uuid, textures)) = stack.and_then(gui::inventory::icons::skull_profile)
            else {
                continue;
            };
            if let Some(name) = stack.and_then(gui::inventory::icons::skull_name) {
                self.skins.resolve_head(uuid, name);
            }
            if let Some(img) = self.skins.tab_head(uuid, textures) {
                r.register_image(&crate::skins::tab_texture(uuid), &img);
            }
            if self.skins.has_tab(uuid) {
                icons.heads.insert(uuid);
            }
        }
    }

    /// The HUD, the open container and the menu screens as quads, plus the textures they
    /// registered and the effects they raised.
    fn overlay(
        &mut self,
        frac: f64,
        cam: &Camera,
        draws: &[EntityDraw],
        entity_draws: usize,
    ) -> Overlay {
        let Some(r) = &self.renderer else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        let (w, h) = r.size();
        let scale = gui::GuiScale::new(
            w,
            h,
            u32::from(self.ui.settings.gui_scale),
            self.ui.unicode(),
        );
        let factor = scale.factor.max(1) as f64;
        let (mx, my) = (
            (self.cursor.0 / factor) as i32,
            (self.cursor.1 / factor) as i32,
        );
        self.input.set_gui_size(scale.width, scale.height);
        self.font_seed = self
            .font_seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let mut g = gui::Gui::new(scale, r.font(), self.font_seed);
        g.set_bidi(self.ui.bidirectional());
        let eye_light = self.game.player.as_ref().map_or(1.0, |p| {
            let mut eye = p.pos;
            eye[1] += eye_height(self.input.sneaking());
            r.eye_brightness(eye)
        });
        self.draw_screen_effects(&mut g, (w, h), frac as f32, eye_light);
        let m = Fm(g.metrics());
        let screen_open = self.modal();
        let in_world = self.in_world();
        let show_hud =
            in_world && !(self.hide_hud && !screen_open && self.input.chat_input().is_none());
        let tag_flags = [in_world, self.mod_drawn.labels_owned, show_hud];
        // Name tags go to their own quad list: the world pass draws them before the fire, so the fire covers them.
        let mut tags = gui::Gui::new(scale, r.font(), self.font_seed);
        tags.set_bidi(self.ui.bidirectional());
        mod_world::draw_tags(
            &mut tags,
            &self.game,
            cam,
            draws,
            (w, h),
            factor as f32,
            tag_flags,
        );
        Self::tick_glint_clock(&mut self.icons);
        let mut mod_textures = Vec::new();
        if show_hud {
            mod_world::draw_labels(&mut g, &self.mod_drawn, cam, (w, h), factor as f32);
            let debug = self.debug_lines(frac, cam, &draws[..entity_draws]);
            let in_water = self.game.player.as_ref().is_some_and(|p| {
                let get = |x, y, z| self.game.store.get_block(x, y, z);
                screen::submerged_in_water(&get, p.pos, eye_height(self.input.sneaking()))
            });
            let status = status_of(&self.game, self.hud.update_counter, in_water);
            self.hud.selected_slot = i32::from(self.game.inv.held);
            let inv = &self.game.inv;
            let hotbar = self.icons.as_ref().map(|icons| gui::HotbarItems {
                slots: std::array::from_fn(|i| &inv.player[36 + i]),
                icons,
                bob: self.game.bob,
            });
            let spectator_aim = self.game.gamemode == 3
                && self.game.spectator_crosshair(self.view_ray(frac).and_then(
                    |(eye, yaw, pitch, skip, vehicle)| {
                        self.game.aim(eye, yaw, pitch, skip, vehicle)
                    },
                ));
            let leave_bed = self.leave_bed_button();
            let (mx, my) = self.gui_cursor();
            let frame = gui::Frame {
                partial_ticks: frac as f32,
                chat_input: self.input.chat_field(),
                debug: debug.as_ref().map(|(l, r)| (&l[..], &r[..])),
                reduced_debug: self.reduced_debug(),
                fancy: self.ui.settings.fancy_graphics,
                brightness: self.game.player.as_ref().map_or(1.0, |p| {
                    let mut eye = p.pos;
                    eye[1] += eye_height(self.input.sneaking());
                    r.eye_brightness(eye)
                }),
                border_warning: self.game.player.as_ref().map_or(0.0, |p| {
                    let now = crate::game::now_ms();
                    self.game.border.warning(p.pos[0], p.pos[2], now)
                }),
                player_view: self.game.gamemode != 3,
                status: Some(&status),
                hotbar,
                player_list: self.input.player_list_held(),
                now_ms: crate::game::now_ms(),
                local_player: &self.args.username,
                held_item_tooltips: self.ui.settings.held_item_tooltips,
                helmet_pumpkin: self.perspective == 0
                    && self.game.inv.player[5]
                        .as_ref()
                        .is_some_and(|s| s.id == PUMPKIN),
                nausea: self.game.effects.has(Fx::NAUSEA),
                no_crosshair: false,
                status_late: false,
                spectator_aim,
                sleep_timer: self.game.sleep_timer,
                leave_bed: leave_bed.as_ref().map(|b| (b, mx, my)),
            };
            ferrocraft_modhost::ModHost::draw(
                self.mods.as_ref(),
                &mut g,
                &mut mod_textures,
                frame
                    .hotbar
                    .as_ref()
                    .filter(|_| self.game.gamemode != 3)
                    .map(|h| (h, frame.partial_ticks)),
                |g, owned, late| {
                    let mut frame = frame;
                    let without_armor;
                    if owned.has(ferrocraft_modhost::hud::Element::Armor) {
                        without_armor = gui::Status { armor: 0, ..status };
                        frame.status = Some(&without_armor);
                    }
                    owned.leave_out(&mut frame);
                    self.hud.draw_pass(g, &frame, late);
                },
            );
        }
        if let (Some(mods), Some(m)) = (&self.mods, self.mod_mirror()) {
            mods.set_mirror(m);
            mods.set_lists(self.mod_lists());
        }
        if let Some(mods) = &self.mods {
            mods.set_overlays(
                self.show_debug,
                self.input.player_list_held(),
                self.game.gamemode == 3,
            );
            mods.set_view(
                w as i32,
                h as i32,
                i32::from(self.ui.settings.gui_scale),
                self.ui.unicode(),
                self.mod_game_screen(),
                (self.cursor.0 as i32, self.cursor.1 as i32),
            );
        }
        let hover = self.chat_hover(&m);
        let player = self.container_player(frac);
        let mut c = gui::GuiCanvas::new(&mut g);
        if let (Some(cs), Some(icons)) = (&mut self.container, &self.icons) {
            let view = gui::inventory::InventoryView {
                inv: &self.game.inv,
                icons,
                advanced_tooltips: self.ui.settings.advanced_item_tooltips,
                effects: &self.game.effects,
                player: player.as_ref(),
                partial_ticks: frac as f32,
            };
            cs.draw(&mut c, &view, mx, my);
        }
        // A mod screen draws over the menu and takes its input: the menu's own effects are dropped.
        let effects = self.ui.draw(&m, &mut c, (mx, my), self.icons.as_ref());
        let effects = if self.mod_screen() {
            Vec::new()
        } else {
            effects
        };
        if let Some(lines) = hover {
            gui::screens::tooltip(&mut c, &lines, mx, my, scale.width, scale.height);
        }
        let mut textures = std::mem::take(&mut c.pending_textures);
        // On the main menu a mod screen draws over the menu.
        if let (Some(mods), false, true) = (&self.mods, show_hud, self.mod_screen()) {
            ferrocraft_modhost::ModHost::draw(
                Some(mods),
                &mut g,
                &mut mod_textures,
                None,
                |_, _, _| {},
            );
        }
        textures.extend(mod_textures);
        let (entities, quads) = (g.take_entities(), g.into_quads());
        let tags = tags.into_quads();
        let Some(r) = &mut self.renderer else {
            return (quads, textures, effects);
        };
        r.set_tag_quads(tags);
        (with_entities(r, entities, quads), textures, effects)
    }

    /// The model of an open container screen: the local player, or the horse of a horse window.
    fn container_player(&self, frac: f64) -> Option<EntityDraw> {
        self.container.as_ref()?;
        match &self.game.inv.open {
            Some(w) if matches!(w.kind, world::inventory::Kind::Horse(_)) => {
                let e = self.game.entities.get(w.horse?)?;
                // `ModelHorse` draws the reins and the raised stirrups under any rider.
                let ridden = self.game.vehicle == Some(e.id)
                    || self.game.entities.iter().any(|o| o.vehicle == Some(e.id));
                Some(entity_draw(e, frac, None, None, false, ridden))
            }
            _ => self.self_draw(frac),
        }
    }
}

/// The frame's quads with the entity models of `Gui::entity` spliced in at their draw position.
fn with_entities(
    r: &mut render::Renderer,
    entities: Vec<gui::toolkit::PlacedEntity>,
    mut quads: Vec<render::Quad>,
) -> Vec<render::Quad> {
    for e in entities.iter().rev() {
        let model = r.gui_entity(e.origin, e.scale, e.mouse, &e.draw);
        quads.splice(e.at..e.at, model);
    }
    quads
}

/// One language's `.lang` text: the asset index copy, then every pack's copy over it
/// (`getAllResources`).
fn merged_lang(
    file: &dyn Fn(&str) -> Option<Vec<u8>>,
    src: Option<&mut AssetSource>,
    code: &str,
) -> String {
    let base = file(&format!("minecraft/lang/{code}.lang"));
    let packs = src.map(|s| s.read_all(&format!("assets/minecraft/lang/{code}.lang")));
    let parts: Vec<_> = base
        .into_iter()
        .chain(packs.into_iter().flatten())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .collect();
    parts.join("\n")
}

/// `GuiIngame.renderPlayerStats` inputs from the local player.
fn status_of(game: &Game, update_counter: i32, in_water: bool) -> Status {
    let max_health = game.max_health_of(game.entity_id);
    let armor_points: i32 = (5..9)
        .filter_map(|i| game.inv.player[i].as_ref())
        .map(|s| armor_points(s.id))
        .sum();
    Status {
        health: game.health,
        max_health,
        absorption: game.absorption,
        air: game.air,
        in_water,
        mount_health: game.mount_health(),
        riding: game.vehicle.is_some(),
        food: game.food,
        saturation: game.saturation,
        armor: armor_points,
        xp_bar: game.xp_bar,
        xp_level: game.xp_level,
        hardcore: game.hardcore,
        creative: game.gamemode == 1,
        spectator: game.gamemode == 3,
        poisoned: game.effects.has(Fx::POISON),
        withered: game.effects.has(Fx::WITHER),
        hurt_resistant: game.hurt_resistant > 0,
        hunger: game.effects.has(Fx::HUNGER),
        regen_tick: if game.effects.has(Fx::REGENERATION) {
            update_counter % (max_health + 5.0).ceil() as i32
        } else {
            -1
        },
        horse_jump: game.riding_saddled_horse().then_some(game.horse_jump.power),
        ..Status::default()
    }
}

/// Armor bar points of an armor item (`ItemArmor.damageReduceAmount`); 0 for anything else.
/// Ids 298 to 317 are leather, chain, iron, diamond and gold: helmet, chestplate, leggings, boots.
fn armor_points(id: i16) -> i32 {
    const POINTS: [i32; 20] = [1, 3, 2, 1, 2, 5, 4, 1, 2, 6, 5, 2, 3, 8, 6, 3, 2, 5, 3, 1];
    usize::try_from(id - 298)
        .ok()
        .and_then(|i| POINTS.get(i).copied())
        .unwrap_or(0)
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Minecraft 1.8.9")
            .with_inner_size(winit::dpi::PhysicalSize::new(
                self.args.width,
                self.args.height,
            ))
            .with_fullscreen(
                self.args
                    .fullscreen
                    .then_some(winit::window::Fullscreen::Borderless(None)),
            )
            .with_window_icon(self.window_icon());
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        self.renderer = Some(Renderer::new(
            window.clone(),
            self.asset_source(),
            self.ui.settings.render_distance as u32,
        ));
        self.load_assets();
        self.load_sound();
        self.mods_watch = mod_boot::Watch::new(&self.args.game_dir);
        self.mods_boot = Some(mod_boot::spawn(self.args.game_dir.clone()));
        // A child process (loader, terminal) starts unfocused on macOS: no keys until focused.
        window.focus_window();
        self.window = Some(window);
        // `Minecraft.startGame`: `--fullscreen` toggles full screen on, which sets `gameSettings.fullScreen`.
        if self.args.fullscreen {
            self.ui.settings.fullscreen = true;
        }
        self.apply_settings();
        self.start_screen();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let screen = self.mod_game_screen();
        self.route_window_event(&event);
        if let Some(mods) = &self.mods {
            mods.window_event(&event, screen);
        }
        match event {
            WindowEvent::CloseRequested => {
                crate::log::line("window close requested");
                self.stop_integrated();
                el.exit();
            }
            WindowEvent::Resized(s) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(s.width, s.height);
                }
                self.resize_screens();
            }
            WindowEvent::Focused(f) => self.x11_focus.on_focused(f),
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Pressed,
                ..
            } => {
                if let Some(w) = &self.window {
                    self.x11_focus.on_click(w);
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.on_mouse_motion(delta.0, delta.1);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(done) = self
            .mods_boot
            .as_mut()
            .and_then(|boot| boot.poll(self.mods_watch.as_mut()))
        {
            self.mods = done;
            self.mods_boot = None;
            if std::mem::take(&mut self.mods_reload_pending) {
                self.reload_mods();
            }
        }
        if self
            .mods_watch
            .as_mut()
            .is_some_and(|w| w.poll(std::time::Instant::now()))
        {
            self.reload_mods();
        }
        if let Some(w) = &self.window {
            self.x11_focus.poll(w);
        }
        self.pump_network();
        self.flush_chat();
        let due = self.pace_frame(el);
        if due {
            let (dx, dy) = self.input.take_look_delta();
            let dy = if self.ui.settings.invert_mouse {
                -dy
            } else {
                dy
            };
            let (dx, dy) = self.mod_look(dx, dy);
            self.game.look(dx, dy);
        }
        self.handle_actions();
        self.run_ticks();
        self.sync_cursor();
        if self.quit || self.deadline.is_some_and(|d| Instant::now() >= d) {
            el.exit();
        }
        if due {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

/// `Item.getItemUseAction` of an item id, as far as the poses differ.
fn use_action(id: i16) -> UseAction {
    match id {
        261 => UseAction::Bow,
        267 | 268 | 272 | 276 | 283 => UseAction::Block,
        _ => UseAction::Consume,
    }
}

/// Action of the timed item use a remote entity has in progress, from its `USING_ITEM` flag.
fn remote_using(e: &Entity) -> Option<UseAction> {
    (e.flags & flag::USING_ITEM != 0).then(|| use_action(e.equipment[0].map_or(0, |i| i.id)))
}

/// The per-kind variant byte the models read (see `render::entity::Look::variant`).
fn look_variant(e: &Entity) -> u8 {
    match e.kind {
        Kind::Mob(90 | 91 | 55 | 62 | 56 | 65 | 95 | 98) => e.meta.slime.unwrap_or(0),
        Kind::Mob(120 | 68) => e.meta.guardian.map_or(0, |p| p as u8),
        // A skeleton's type (1 is the wither skeleton) and a zombie's `isVillager`, both metadata byte 13.
        Kind::Mob(51 | 54) => e.meta.skeleton.unwrap_or(0),
        _ => 0,
    }
}

/// Flags and pose of an armor stand. The worn item's damage (the skull type, or the block variant)
/// is read for every entity, because `LayerCustomHead` serves players and mobs too.
fn stand_look(e: &Entity) -> StandLook {
    let head_damage = e.equipment[4].map_or(0, |i| i.damage);
    if e.kind != Kind::Object(78) {
        return StandLook {
            head_damage,
            ..StandLook::default()
        };
    }
    StandLook {
        flags: e.meta.stand.unwrap_or(0),
        head_damage,
        ..StandLook::default()
    }
    .with_pose(e.meta.pose)
}

/// `skin` and `slim` come from a downloaded skin; without one the player has the default skin
/// that `DefaultPlayerSkin` picks from the uuid.
fn entity_draw(
    e: &Entity,
    partial: f64,
    skin: Option<u128>,
    slim: Option<bool>,
    pointed: bool,
    ridden: bool,
) -> EntityDraw {
    let class = match e.kind {
        Kind::Player => Class::Player {
            slim: slim.unwrap_or_else(|| e.uuid.is_some_and(crate::skins::default_slim)),
        },
        Kind::Mob(id) => Class::Mob(id),
        Kind::Object(id) => Class::Object(id),
        Kind::ExperienceOrb => Class::Orb,
        Kind::Painting => Class::Painting,
    };
    let p = partial as f32;
    let (yaw, head_yaw, pitch) = e.lerp_pose(p);
    EntityDraw {
        class,
        pos: e.lerp_pos(partial),
        yaw,
        head_yaw,
        pitch,
        limb_swing: e.limb_swing - e.limb_swing_amount * (1.0 - p),
        limb_swing_amount: e.prev_limb_swing_amount
            + (e.limb_swing_amount - e.prev_limb_swing_amount) * p,
        swing: e.swing_progress(p),
        age: e.age as f32 + p,
        sneaking: e.sneaking(),
        hurt: e.hurt_time > 0,
        death_time: if e.is_dead() {
            e.death_time as f32 + p
        } else {
            0.0
        },
        invisible: e.invisible(),
        size: e.size(),
        held: e.equipment[0].map_or(0, |i| i.id),
        armor: [1, 2, 3, 4].map(|s| e.equipment[s].map_or(0, |i| i.id)),
        armor_dye: [1, 2, 3, 4].map(|s| e.equipment[s].and_then(|i| i.dye)),
        armor_glint: [1, 2, 3, 4].map(|s| e.equipment[s].is_some_and(|i| i.glint)),
        held_glint: e.equipment[0].is_some_and(|i| i.glint),
        held_damage: e.equipment[0].map_or(0, |i| i.damage),
        held_dye: e.equipment[0].and_then(|i| i.dye),
        stack: e.stack.map(|i| render::item::Stack {
            id: i.id,
            damage: i.damage,
            count: i.count,
            glint: i.glint,
            dye: i.dye,
        }),
        hover_start: (e.id as f32 * 0.618) % std::f32::consts::TAU,
        hang: render::hanging::Hang {
            facing: e.facing,
            title: e.title.clone(),
            rotation: e.meta.rotation.unwrap_or(0),
        },
        name: e.name.clone(),
        skin,
        burning: e.burning(),
        eye_height: e.eye_height(),
        always_name: e.always_name(),
        team_tag: TeamTag::default(),
        pointed,
        ridden,
        child: e.is_child(),
        using: remote_using(e),
        view: [0.0; 2],
        line: None,
        look: Look {
            xp: e.xp.max(0) as u16,
            // Metadata 10 of a player is the skin parts byte; a sheep keeps its fleece, a slime or magma cube its size, a ghast its attack flag and a bat its roost flag in byte 16 and a
            // villager its profession in int 16. A server that never sent the byte shows every part.
            skin_parts: e.meta.stand.unwrap_or(0x7F),
            variant: look_variant(e),
            cape: Some(CapeSway::default()),
            stand: stand_look(e),
            head_owner: e.equipment[4].and_then(|i| i.owner),
            banner: e
                .banner
                .clone()
                .map(|(base, layers)| render::Banner { base, layers }),
            id: e.id,
            arrows: e.meta.arrows.unwrap_or(0),
            collar: match e.kind {
                Kind::Mob(98 | 101) => e.meta.cat.unwrap_or(0),
                _ => e.meta.collar.unwrap_or(14),
            },
            // A wither's health is the living health of metadata 6; the wolf tail reads its own float 18.
            health: match e.kind {
                Kind::Mob(64) => e.health.unwrap_or(300.0),
                _ => e.meta.health.unwrap_or(1.0),
            },
            sprinting: e.sprinting(),
            jump: e.anim.jump_completion(p),
            squid: e.squid.pose(p),
            squish: e.squish.factor(p),
            chicken_flap: e.flap.angle(p, f32::sin),
            guardian_spikes: e.anim.guardian.spikes_extension(p),
            guardian_tail: e.anim.guardian.tail_angle(p),
            dragon: e
                .dragon
                .as_ref()
                .map(|d| Box::new(d.pose(p, e.health.is_some_and(|h| h <= 0.0)))),
            eat_timer: e.sheep_timer,
            golem_attack: e.anim.golem_attack,
            golem_rose: e.anim.golem_rose,
            wolf_shake: [0.0, -0.08, -0.16, -0.2].map(|o| e.anim.shake_angle(p, o)),
            wolf_interested: e.anim.interested_angle(p),
            wolf_wet: e.anim.wet_shading(p),
            partial: p,
            vehicle: vehicle::look(e, p),
            crystal_ticks: crystal::ticks(e),
            invulnerable: skull::charged(e),
            horse: horse_look(e, p),
            wither_invul: e.meta.wither_invul.unwrap_or(0),
            powered: e.meta.powered == Some(1),
            creeper_flash: e.anim.creeper_flash(p),
            carried: e.meta.carried.map_or(0, carried_block),
            screaming: e.meta.screaming.unwrap_or(0) != 0,
            ..Look::default()
        },
    }
}

/// Enderman metadata short 16 is a block state id, `id | meta << 12` (`getHeldBlockState`); the
/// result is `id << 4 | meta`.
fn carried_block(state: i16) -> u16 {
    let s = state as u16;
    (s & 4095) << 4 | s >> 12
}

#[cfg(test)]
mod carried_block_tests {
    use super::carried_block;

    #[test]
    fn state_id_splits_into_id_and_meta() {
        // Real 1.8.9 server: `summon Enderman {carried:38,carriedData:1}` sent 4134.
        assert_eq!(carried_block(4134), 38 << 4 | 1);
        assert_eq!(carried_block(46), 46 << 4);
        assert_eq!(carried_block((15u16 << 12 | 35) as i16), 35 << 4 | 15);
        assert_eq!(carried_block(0), 0);
    }
}

/// The horse metadata and the eased animation of the frame.
fn horse_look(e: &Entity, partial: f32) -> HorseLook {
    let [grass, angry, mouth] = e.anim.horse.progress(partial);
    HorseLook {
        kind: e.meta.horse.unwrap_or(0),
        flags: e.meta.horse_flags.unwrap_or(0),
        variant: e.meta.horse_variant.unwrap_or(0),
        armor: e.meta.horse_armor.unwrap_or(0),
        grass,
        angry,
        mouth,
    }
}

/// Lets the renderer read a `world` chunk.
struct View<'a>(&'a Chunk);

impl ChunkBlocks for View<'_> {
    fn chunk_x(&self) -> i32 {
        self.0.x
    }
    fn chunk_z(&self) -> i32 {
        self.0.z
    }
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.0.block(x, y, z)
    }
    fn biome(&self, x: usize, z: usize) -> u8 {
        self.0.biome(x, z)
    }
    fn light_section(&self, s: usize, sky: bool) -> Option<&[u8; 2048]> {
        self.0.light().section(s, sky)
    }
}

/// Builds a screen with no arguments, for effects that open one.
fn boxed<S: Screen + 'static>(s: S) -> Box<dyn Screen> {
    Box::new(s)
}

/// `yyyy-MM-dd_HH.mm.ss` in UTC, the vanilla screenshot file name.
fn screenshot_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}.{:02}.{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_list_reads_pack_mcmeta_from_assets_dir_not_game_dir() {
        let root = std::env::temp_dir().join(format!("fc-lang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mc = root.join("mc");
        let hash = "ab12cd34";
        let obj = mc.join("assets/objects/ab");
        std::fs::create_dir_all(&obj).unwrap();
        std::fs::create_dir_all(mc.join("assets/indexes")).unwrap();
        std::fs::create_dir_all(root.join("game")).unwrap();
        std::fs::write(
            mc.join("assets/indexes/1.8.json"),
            format!(r#"{{"objects":{{"pack.mcmeta":{{"hash":"{hash}","size":1}}}}}}"#),
        )
        .unwrap();
        std::fs::write(
            obj.join(hash),
            r#"{"language":{"fr_FR":{"name":"Fran\u00e7ais","region":"France"},"en_US":{"name":"English","region":"US"}}}"#,
        )
        .unwrap();
        let args = crate::args::parse(
            &[
                "--gameDir".to_string(),
                root.join("game").display().to_string(),
                "--assetsDir".to_string(),
                mc.join("assets").display().to_string(),
            ],
            None,
            None,
        )
        .unwrap();
        let mut app = App::new(args);
        app.load_texts();
        let codes: Vec<&str> = app
            .ui
            .texts
            .languages
            .iter()
            .map(|l| l.code.as_str())
            .collect();
        assert_eq!(codes, ["en_US", "fr_FR"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regeneration_bounce_wraps_on_max_health_even_at_zero_health() {
        let mut game = Game::new();
        game.effects.add(world::effects::Effect {
            id: Fx::REGENERATION,
            amplifier: 0,
            duration: 100,
            permanent: false,
            ambient: false,
            particles: true,
        });
        // Vanilla: updateCounter % ceil(maxHealth + 5) = % 25, independent of current health.
        for health in [1.0, 0.0, -5.0, -20.0] {
            game.health = health;
            assert_eq!(status_of(&game, 24, false).regen_tick, 24);
            assert_eq!(status_of(&game, 25, false).regen_tick, 0);
        }
    }

    #[test]
    fn status_reads_absorption_air_max_health_and_water() {
        use ferrocraft_net_client::NetEvent;
        use world::effects::Speed;
        let mut game = Game::new();
        game.entity_id = 7;
        game.apply(NetEvent::PlayerMeta {
            entity_id: 7,
            absorption: Some(4.0),
            air: Some(120),
        });
        game.apply(NetEvent::MaxHealth {
            entity_id: 7,
            health: Speed {
                base: 20.0,
                modifiers: vec![world::effects::Modifier {
                    uuid: 1,
                    amount: 4.0,
                    operation: 0,
                }],
            },
        });
        let s = status_of(&game, 0, true);
        assert_eq!(
            (s.absorption, s.air, s.max_health, s.in_water),
            (4.0, 120, 24.0, true)
        );
        assert_eq!(s.mount_health, None);
        assert!(!s.riding);
    }

    #[test]
    fn status_shows_the_living_vehicle_health() {
        use ferrocraft_net_client::NetEvent;
        use world::entities::EntityEvent;
        let mut game = Game::new();
        game.entity_id = 7;
        game.vehicle = Some(9);
        assert_eq!(game.mount_health(), None, "vehicle not spawned");
        game.apply(NetEvent::Entity(EntityEvent::SpawnMob {
            id: 9,
            kind: 100,
            pos: [0; 3],
            yaw: 0,
            pitch: 0,
            head_yaw: 0,
            vel: [0; 3],
            flags: None,
            name: None,
            health: Some(12.0),
            size: Default::default(),
        }));
        assert_eq!(game.mount_health(), Some((12.0, 20.0)));
        game.apply(NetEvent::MaxHealth {
            entity_id: 9,
            health: world::effects::Speed {
                base: 30.0,
                modifiers: vec![],
            },
        });
        assert_eq!(status_of(&game, 0, false).mount_health, Some((12.0, 30.0)));
    }
}
