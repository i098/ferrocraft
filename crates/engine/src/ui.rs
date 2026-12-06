//! Menu screens: owns the `gui` screen stack, its settings and texts, and runs each call with a `Ctx`.

use gui::inventory::icons::Icons;
use gui::screens::{Canvas, Death, Metrics};
use gui::screens::{Ctx, Effect, Event, PlayerStats, Screen, Screens, Settings, Texts, Toast};
use std::path::PathBuf;
use std::time::Instant;

pub struct Ui {
    pub screens: Screens,
    pub settings: Settings,
    pub texts: Texts,
    /// Process-local copy; the system clipboard is mirrored when one is available.
    clipboard: String,
    system: Option<arboard::Clipboard>,
    /// Scaled screen size in GUI units, from the last [`Ui::resize`].
    pub width: i32,
    pub height: i32,
    pub in_world: bool,
    /// `thePlayer.getHealth() <= 0`, with `getScore`: the player is dead.
    pub dead: Option<i32>,
    pub difficulty: Option<u8>,
    pub hardcore: bool,
    /// `S37PacketStatistics` values of this server session.
    pub stats: PlayerStats,
    /// `NetHandlerPlayClient.field_147308_k`: an S37 arrived in this server session.
    pub stats_seen: bool,
    /// `Minecraft.guiAchievement`.
    toast: Option<Toast>,
    /// `Session.getPlayerID`.
    pub player_id: String,
    game_dir: PathBuf,
    started: Instant,
}

impl Ui {
    pub fn new(game_dir: PathBuf, texts: Texts) -> Ui {
        Ui {
            screens: Screens::default(),
            settings: Settings::load(game_dir.clone()),
            texts,
            clipboard: String::new(),
            system: arboard::Clipboard::new().ok(),
            width: 0,
            height: 0,
            in_world: false,
            dead: None,
            difficulty: None,
            hardcore: false,
            stats: PlayerStats::default(),
            stats_seen: false,
            toast: None,
            player_id: String::new(),
            game_dir,
            started: Instant::now(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.screens.is_open()
    }

    /// `currentScreen instanceof GuiGameOver`.
    pub fn is_game_over(&self) -> bool {
        self.screens.is_game_over()
    }

    /// `currentScreen.doesGuiPauseGame()`.
    pub fn pauses(&self) -> bool {
        self.screens.pauses()
    }

    /// `Minecraft.isUnicode`: the language or `forceUnicodeFont` asks for the unicode glyphs.
    pub fn unicode(&self) -> bool {
        self.settings.force_unicode || self.texts.unicode
    }

    /// `LanguageManager.isCurrentLanguageBidirectional`: `FontRenderer.bidiFlag`.
    pub fn bidirectional(&self) -> bool {
        self.texts.bidirectional(&self.settings.lang)
    }

    /// Runs `f` with a `Ctx`; returns the effects the screens pushed.
    fn run<R>(
        &mut self,
        m: &dyn Metrics,
        shift: bool,
        f: impl FnOnce(&mut Screens, &mut Ctx) -> R,
    ) -> (R, Vec<Effect>) {
        self.run_with(m, shift, None, f)
    }

    /// [`Ui::run`] with the item icons the screens may draw.
    fn run_with<R>(
        &mut self,
        m: &dyn Metrics,
        shift: bool,
        icons: Option<&Icons>,
        f: impl FnOnce(&mut Screens, &mut Ctx) -> R,
    ) -> (R, Vec<Effect>) {
        let mut ctx = Ctx {
            width: self.width,
            height: self.height,
            texts: &self.texts,
            settings: &mut self.settings,
            in_world: self.in_world,
            difficulty: self.difficulty,
            hardcore: self.hardcore,
            now_ms: self.started.elapsed().as_millis() as u64,
            game_dir: self.game_dir.clone(),
            effects: Vec::new(),
            clipboard: &mut self.clipboard,
            metrics: m,
            shift,
            stats: &self.stats,
            icons,
            player_id: &self.player_id,
        };
        let before = ctx.clipboard.clone();
        let r = f(&mut self.screens, &mut ctx);
        // `Minecraft.displayGuiScreen`: closing to the game while `thePlayer.getHealth() <= 0` opens
        // `GuiGameOver` instead. The respawn button builds a new player first.
        if ctx.effects.iter().any(|e| matches!(e, Effect::Respawn)) {
            self.dead = None;
        } else if let Some(score) = self
            .dead
            .filter(|_| ctx.in_world && !self.screens.is_open())
        {
            self.screens.open(Box::new(Death::new(score)), &mut ctx);
        }
        let changed = *ctx.clipboard != before;
        let (w, h, effects) = (ctx.width, ctx.height, ctx.effects);
        (self.width, self.height) = (w, h);
        if changed {
            if let Some(sys) = &mut self.system {
                // A failed write keeps the process-local copy, so paste still works in-game.
                let _ = sys.set_text(self.clipboard.clone());
            }
        }
        (r, effects)
    }

    /// Runs `f` on the clipboard text; `read` pulls the system clipboard first (Ctrl chords), and a
    /// change is written back, as for the screens.
    pub fn with_clipboard<R>(&mut self, read: bool, f: impl FnOnce(&mut String) -> R) -> R {
        if read {
            if let Some(text) = self.system.as_mut().and_then(|c| c.get_text().ok()) {
                self.clipboard = text;
            }
        }
        let before = self.clipboard.clone();
        let r = f(&mut self.clipboard);
        if self.clipboard != before {
            if let Some(sys) = &mut self.system {
                let _ = sys.set_text(self.clipboard.clone());
            }
        }
        r
    }

    pub fn open(&mut self, m: &dyn Metrics, screen: Box<dyn Screen>) -> Vec<Effect> {
        self.run(m, false, |s, c| s.open(screen, c)).1
    }

    /// `displayGuiScreen(null)`: the game, or the title screen without a world.
    pub fn close(&mut self, m: &dyn Metrics) -> Vec<Effect> {
        self.run(m, false, |s, c| s.close(c)).1
    }

    pub fn resize(&mut self, m: &dyn Metrics, px: (u32, u32)) -> Vec<Effect> {
        self.run(m, false, |s, c| {
            s.resize(px.0, px.1, c);
        })
        .1
    }

    pub fn event(&mut self, m: &dyn Metrics, ev: Event, shift: bool) -> Vec<Effect> {
        if matches!(ev, Event::Key { ctrl: true, .. } | Event::Click { .. }) {
            if let Some(text) = self.system.as_mut().and_then(|c| c.get_text().ok()) {
                self.clipboard = text;
            }
        }
        self.run(m, shift, |s, c| s.event(ev, c)).1
    }

    pub fn tick(&mut self, m: &dyn Metrics) -> Vec<Effect> {
        self.run(m, false, |s, c| s.tick(c)).1
    }

    pub fn draw(
        &mut self,
        m: &dyn Metrics,
        c: &mut dyn Canvas,
        (mx, my): (i32, i32),
        icons: Option<&Icons>,
    ) -> Vec<Effect> {
        let mut toast = self.toast.take();
        let (_, effects) = self.run_with(m, false, icons, |s, ctx| {
            s.draw(c, mx, my, ctx);
            // `updateAchievementWindow` runs after the screen, while `thePlayer` exists.
            if toast
                .as_ref()
                .is_some_and(|t| !ctx.in_world || !t.draw(c, ctx))
            {
                toast = None;
            }
        });
        self.toast = toast;
        effects
    }

    /// `S37PacketStatistics`: store the values, then tell the open screen.
    pub fn stats_arrived(&mut self, values: &[(String, i32)]) {
        let now = self.started.elapsed().as_millis() as u64;
        let first = !self.stats_seen;
        let toast = Toast::from_stats(
            &self.stats,
            values,
            first,
            &self.texts,
            &mut self.settings,
            now,
        );
        if toast.is_some() {
            self.toast = toast;
        }
        self.stats_seen = true;
        for (name, value) in values {
            self.stats.set(name, *value);
        }
        self.screens.stats_ready();
    }

    /// A fresh title screen, as the parent of the login screen.
    pub fn title(&mut self, m: &dyn Metrics) -> Box<dyn Screen> {
        self.run(m, false, |_, c| {
            Box::new(gui::screens::Title::new(c)) as Box<dyn Screen>
        })
        .0
    }

    pub fn connect_failed(&mut self, m: &dyn Metrics, reason: &str) -> Vec<Effect> {
        self.run(m, false, |s, c| s.connect_failed(reason, c)).1
    }

    pub fn joined(&mut self, m: &dyn Metrics) -> Vec<Effect> {
        self.run(m, false, |s, c| s.joined(c)).1
    }

    pub fn disconnected(&mut self, m: &dyn Metrics, reason: &str) -> Vec<Effect> {
        self.run(m, false, |s, c| s.disconnected(reason, c)).1
    }
}

/// Font measurement for screens, from the renderer's font.
pub struct Fm<'a>(pub gui::Metrics<'a>);

impl Metrics for Fm<'_> {
    fn width(&self, s: &str) -> i32 {
        self.0.width(s)
    }
}
