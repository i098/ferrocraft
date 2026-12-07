//! `GuiCreateWorld`.

use super::achievements::java_hash;
use super::customize_world::CustomizeWorld;
use super::flat_world::CreateFlatWorld;
use super::{
    centered, connecting::Connecting, default_background, draw_buttons, key, press, release_all,
    text, wrap, Button, Canvas, Ctx, Mods, Nav, Screen, TextField, GRAY_LABEL, WHITE,
};
use ferrocraft_net_client::{create_world, world_exists, NewWorld, WorldSave};
use std::cell::RefCell;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::rc::Rc;

const CREATE: i32 = 0;
const CANCEL: i32 = 1;
const GAME_MODE: i32 = 2;
const MORE: i32 = 3;
const FEATURES: i32 = 4;
const MAP_TYPE: i32 = 5;
const CHEATS: i32 = 6;
const BONUS: i32 = 7;
const CUSTOMIZE: i32 = 8;

/// `WorldType.worldTypes` that `GuiCreateWorld` cycles: name, generator version.
/// shortcut: no debug type (vanilla shows it only with Shift held); add it with Shift in clicks.
const TYPES: [(&str, i32); 5] = [
    ("default", 1),
    ("flat", 0),
    ("largeBiomes", 0),
    ("amplified", 0),
    ("customized", 0),
];
const FLAT: usize = 1;
const AMPLIFIED: usize = 3;
const CUSTOMIZED: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Survival,
    Hardcore,
    Creative,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Mode::Survival => "survival",
            Mode::Hardcore => "hardcore",
            Mode::Creative => "creative",
        }
    }
}

pub struct CreateWorld {
    parent: Option<Box<dyn Screen>>,
    name: TextField,
    seed: TextField,
    mode: Mode,
    structures: bool,
    cheats: bool,
    /// `field_146339_u`: the player set Allow Cheats, so a game mode change keeps it.
    cheats_set: bool,
    bonus: bool,
    world_type: usize,
    /// `chunkProviderSettingsJson`: the generator options; the Customize screen writes it.
    options: Rc<RefCell<String>>,
    more: bool,
    folder: String,
    buttons: Vec<Button>,
}

impl CreateWorld {
    pub fn new(parent: Box<dyn Screen>) -> CreateWorld {
        CreateWorld {
            parent: Some(parent),
            name: TextField::new(0, 0, 200, 20),
            seed: TextField::new(0, 0, 200, 20),
            mode: Mode::Survival,
            structures: true,
            cheats: false,
            cheats_set: false,
            bonus: false,
            world_type: 0,
            options: Rc::default(),
            more: false,
            folder: String::new(),
            buttons: Vec::new(),
        }
    }

    /// `func_146318_a`: the screen filled from the world that Re-Create was pressed on.
    /// shortcut: `generatorOptions` is not copied yet; CreateWorld holds no options string on main.
    /// `name` is `selectWorld.newWorld.copyOf` of the world name.
    pub fn recreate(parent: Box<dyn Screen>, save: &WorldSave, name: String) -> CreateWorld {
        let mut w = CreateWorld::new(parent);
        w.name.text = name;
        // A non-empty folder makes `init` keep the name; `init` then computes the real folder.
        w.folder.clone_from(&w.name.text);
        w.seed.text = save.seed.to_string();
        w.world_type = TYPES
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(&save.generator))
            .unwrap_or(0);
        w.structures = save.structures;
        w.cheats = save.cheats;
        w.mode = match (save.hardcore, save.game_mode) {
            (true, _) => Mode::Hardcore,
            (_, 1) => Mode::Creative,
            // Spectator keeps the default survival, as vanilla does.
            _ => Mode::Survival,
        };
        w
    }

    fn button(&mut self, id: i32) -> &mut Button {
        super::button(&mut self.buttons, id)
    }

    /// `func_146319_h`: the button labels.
    fn update_labels(&mut self, ctx: &Ctx) {
        let on_off = |v: bool| ctx.tr(if v { "options.on" } else { "options.off" });
        let hardcore = self.mode == Mode::Hardcore;
        let labels = [
            (
                GAME_MODE,
                format!(
                    "{}: {}",
                    ctx.tr("selectWorld.gameMode"),
                    ctx.tr(&format!("selectWorld.gameMode.{}", self.mode.key()))
                ),
            ),
            (
                FEATURES,
                format!(
                    "{} {}",
                    ctx.tr("selectWorld.mapFeatures"),
                    on_off(self.structures)
                ),
            ),
            (
                BONUS,
                format!(
                    "{} {}",
                    ctx.tr("selectWorld.bonusItems"),
                    on_off(self.bonus && !hardcore)
                ),
            ),
            (
                MAP_TYPE,
                format!(
                    "{} {}",
                    ctx.tr("selectWorld.mapType"),
                    ctx.tr(&format!("generator.{}", TYPES[self.world_type].0))
                ),
            ),
            (
                CHEATS,
                format!(
                    "{} {}",
                    ctx.tr("selectWorld.allowCommands"),
                    on_off(self.cheats && !hardcore)
                ),
            ),
            (
                MORE,
                ctx.tr(if self.more {
                    "gui.done"
                } else {
                    "selectWorld.moreWorldOptions"
                }),
            ),
        ];
        for (id, label) in labels {
            self.button(id).label = label;
        }
    }

    /// `func_146316_a`: show the main page or the More World Options page.
    fn show_more(&mut self, more: bool, ctx: &Ctx) {
        self.more = more;
        let t = self.world_type;
        let vis = [
            (GAME_MODE, !more),
            (FEATURES, more && t != CUSTOMIZED),
            (BONUS, more),
            (MAP_TYPE, more),
            (CHEATS, more),
            (CUSTOMIZE, more && (t == FLAT || t == CUSTOMIZED)),
        ];
        for (id, v) in vis {
            self.button(id).visible = v;
        }
        self.button(CUSTOMIZE).enabled = true;
        self.update_labels(ctx);
    }

    /// `calcSaveDirName`.
    fn update_folder(&mut self, saves: &Path) {
        self.folder = folder_name(&self.name.text, |f| world_exists(saves, f));
    }

    /// `actionPerformed` id 8: Superflat opens `GuiCreateFlatWorld`, Customized opens
    /// `GuiCustomizeWorldScreen`; both edit the generator options.
    fn customize(&self) -> Nav {
        let options = self.options.clone();
        if self.world_type == CUSTOMIZED {
            Nav::Child(Box::new(move |p| Box::new(CustomizeWorld::new(p, options))))
        } else {
            Nav::Child(Box::new(move |p| {
                Box::new(CreateFlatWorld::new(p, options))
            }))
        }
    }

    fn act(&mut self, id: i32, ctx: &mut Ctx) -> Option<Nav> {
        match id {
            CANCEL => return self.parent.take().map(Nav::Open),
            CREATE => return self.create(ctx),
            GAME_MODE => {
                self.mode = match self.mode {
                    Mode::Survival => Mode::Hardcore,
                    Mode::Hardcore => Mode::Creative,
                    Mode::Creative => Mode::Survival,
                };
                if !self.cheats_set {
                    self.cheats = self.mode == Mode::Creative;
                }
                let free = self.mode != Mode::Hardcore;
                self.button(CHEATS).enabled = free;
                self.button(BONUS).enabled = free;
            }
            FEATURES => self.structures = !self.structures,
            BONUS => self.bonus = !self.bonus,
            MAP_TYPE => {
                self.world_type = (self.world_type + 1) % TYPES.len();
                self.options.borrow_mut().clear();
                self.show_more(self.more, ctx);
            }
            CUSTOMIZE => return Some(self.customize()),
            CHEATS => {
                self.cheats_set = true;
                self.cheats = !self.cheats;
            }
            MORE => self.show_more(!self.more, ctx),
            _ => {}
        }
        self.update_labels(ctx);
        None
    }

    /// `actionPerformed` for Create New World: write `level.dat`, then
    /// `Minecraft.launchIntegratedServer` joins the new world.
    fn create(&mut self, ctx: &mut Ctx) -> Option<Nav> {
        let saves = ctx.game_dir.join("saves");
        self.update_folder(&saves);
        let hardcore = self.mode == Mode::Hardcore;
        let (generator, generator_version) = TYPES[self.world_type];
        let world = NewWorld {
            name: java_trim(&self.name.text).to_owned(),
            seed: seed(&self.seed.text),
            game_mode: i32::from(self.mode == Mode::Creative),
            structures: self.structures,
            hardcore,
            cheats: self.cheats && !hardcore,
            generator: generator.to_owned(),
            generator_version,
            generator_options: self.options.borrow().clone(),
        };
        if let Err(e) = create_world(&saves, &self.folder, &world) {
            eprintln!("Couldn't create world {}: {e}", self.folder);
            return self.parent.take().map(Nav::Open);
        }
        let folder = self.folder.clone();
        self.parent
            .take()
            .map(|p| Nav::Open(Box::new(Connecting::world(p, folder))))
    }
}

/// `String.trim`: strips chars up to U+0020 at both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// The seed of `GuiCreateWorld`: a number, else the text's `hashCode`, else random.
fn seed(text: &str) -> i64 {
    match text.parse::<i64>() {
        _ if text.is_empty() => random(),
        Ok(0) => random(),
        Ok(n) => n,
        Err(_) => i64::from(java_hash(text)),
    }
}

fn random() -> i64 {
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish() as i64
}

/// `calcSaveDirName` and `func_146317_a`: a folder name that is safe and not taken yet.
fn folder_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    const BAD: &[char] = &[
        '/', '\n', '\r', '\t', '\0', '\x0c', '`', '?', '*', '\\', '<', '>', '|', '"', ':', '.',
    ];
    const RESERVED: &[&str] = &[
        "CON", "COM", "PRN", "AUX", "CLOCK$", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5",
        "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
        "LPT8", "LPT9",
    ];
    let mut f: String = java_trim(name)
        .chars()
        .map(|c| if BAD.contains(&c) { '_' } else { c })
        .collect();
    if f.is_empty() {
        f = "World".into();
    }
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&f)) {
        f = format!("_{f}_");
    }
    while taken(&f) {
        f.push('-');
    }
    f
}

impl Screen for CreateWorld {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        let b = |id, x, y, k: &str| Button::new(id, x, y, 150, 20, ctx.tr(k));
        self.buttons = vec![
            b(CREATE, w / 2 - 155, h - 28, "selectWorld.create"),
            b(CANCEL, w / 2 + 5, h - 28, "gui.cancel"),
            b(GAME_MODE, w / 2 - 75, 115, "selectWorld.gameMode"),
            b(MORE, w / 2 - 75, 187, "selectWorld.moreWorldOptions"),
            b(FEATURES, w / 2 - 155, 100, "selectWorld.mapFeatures"),
            b(BONUS, w / 2 + 5, 151, "selectWorld.bonusItems"),
            b(MAP_TYPE, w / 2 + 5, 100, "selectWorld.mapType"),
            b(CHEATS, w / 2 - 155, 151, "selectWorld.allowCommands"),
            b(CUSTOMIZE, w / 2 + 5, 120, "selectWorld.customizeType"),
        ];
        let free = self.mode != Mode::Hardcore;
        self.button(CHEATS).enabled = free;
        self.button(BONUS).enabled = free;
        let name = if self.folder.is_empty() {
            ctx.tr("selectWorld.newWorld")
        } else {
            std::mem::take(&mut self.name.text)
        };
        let seed = std::mem::take(&mut self.seed.text);
        self.name = TextField::new(w / 2 - 100, 60, 200, 20);
        self.name.set_focused(true);
        self.name.set(&name, ctx.metrics);
        self.seed = TextField::new(w / 2 - 100, 60, 200, 20);
        self.seed.set(&seed, ctx.metrics);
        self.show_more(self.more, ctx);
        self.update_folder(&ctx.game_dir.join("saves"));
    }

    fn tick(&mut self, _ctx: &mut Ctx) -> Option<Nav> {
        self.name.tick();
        self.seed.tick();
        None
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        default_background(c, ctx);
        let x = ctx.width / 2 - 100;
        centered(c, &ctx.tr("selectWorld.create"), ctx.width / 2, 20, WHITE);
        if self.more {
            text(c, &ctx.tr("selectWorld.enterSeed"), x, 47, GRAY_LABEL);
            text(c, &ctx.tr("selectWorld.seedInfo"), x, 85, GRAY_LABEL);
            if self.button(FEATURES).visible {
                let s = ctx.tr("selectWorld.mapFeatures.info");
                text(c, &s, x - 50, 122, GRAY_LABEL);
            }
            if self.button(CHEATS).visible {
                let s = ctx.tr("selectWorld.allowCommands.info");
                text(c, &s, x - 50, 172, GRAY_LABEL);
            }
            self.seed.draw(c);
            if self.world_type == AMPLIFIED {
                // `drawSplitString`: no shadow, 9 units per line.
                let b = self.button(MAP_TYPE);
                let (bx, by, bw) = (b.x + 2, b.y + 22, b.w);
                let info = wrap(c, &ctx.tr("generator.amplified.info"), bw);
                for (i, l) in info.iter().enumerate() {
                    c.text(l, bx as f32, (by + 9 * i as i32) as f32, GRAY_LABEL, false);
                }
            }
        } else {
            text(c, &ctx.tr("selectWorld.enterName"), x, 47, GRAY_LABEL);
            let folder = format!("{} {}", ctx.tr("selectWorld.resultFolder"), self.folder);
            text(c, &folder, x, 85, GRAY_LABEL);
            self.name.draw(c);
            let mode = format!("selectWorld.gameMode.{}", self.mode.key());
            text(c, &ctx.tr(&format!("{mode}.line1")), x, 137, GRAY_LABEL);
            text(c, &ctx.tr(&format!("{mode}.line2")), x, 149, GRAY_LABEL);
        }
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    /// No Escape: `GuiCreateWorld.keyTyped` does not call the base method.
    fn key(&mut self, code: i32, ch: char, mods: Mods, ctx: &mut Ctx) -> Option<Nav> {
        if self.name.focused && !self.more {
            self.name.key(code, ch, mods, ctx.metrics, ctx.clipboard);
        } else if self.seed.focused && self.more {
            self.seed.key(code, ch, mods, ctx.metrics, ctx.clipboard);
        }
        // Vanilla presses Create on Enter even when the button is disabled.
        if code == key::RETURN || code == key::NUMPAD_ENTER {
            return self.create(ctx);
        }
        let named = !self.name.text.is_empty();
        self.button(CREATE).enabled = named;
        self.update_folder(&ctx.game_dir.join("saves"));
        None
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        let pressed = press(&mut self.buttons, x, y, mb, ctx);
        if let Some(nav) = pressed.and_then(|id| self.act(id, ctx)) {
            return Some(nav);
        }
        if self.more {
            self.seed.click(x, y, mb, ctx.metrics);
        } else {
            self.name.click(x, y, mb, ctx.metrics);
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        release_all(&mut self.buttons);
    }
}

#[cfg(test)]
mod tests {
    use super::{folder_name, seed};

    #[test]
    fn folder_names_match_vanilla() {
        let free = |_: &str| false;
        assert_eq!(folder_name("  My: World.v2 ", free), "My_ World_v2");
        assert_eq!(folder_name("   ", free), "World");
        assert_eq!(folder_name("con", free), "_con_");
        let taken = |f: &str| f == "New World" || f == "New World-";
        assert_eq!(folder_name("New World", taken), "New World--");
    }

    #[test]
    fn seed_text_parses_like_java() {
        assert_eq!(seed("-42"), -42);
        assert_eq!(seed("+7"), 7);
        // `"abc".hashCode()`.
        assert_eq!(seed("abc"), 96354);
        assert_eq!(seed("99999999999999999999"), 1_260_560_192);
    }
}
