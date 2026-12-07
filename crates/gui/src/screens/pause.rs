//! `GuiIngameMenu`, the Escape menu.

use super::{
    button, centered, default_background, dirt, draw_buttons, press, release_all,
    share_to_lan::ShareToLan, Achievements, Button, Canvas, Ctx, Effect, Mods, Multiplayer, Nav,
    Options, Screen, Stats, Title, WHITE,
};

const OPTIONS: i32 = 0;
const DISCONNECT: i32 = 1;
const BACK: i32 = 4;
const ACHIEVEMENTS: i32 = 5;
const STATS: i32 = 6;
const LAN: i32 = 7;

#[derive(Default)]
pub struct Pause {
    /// `Minecraft.isIntegratedServerRunning`.
    singleplayer: bool,
    /// `IntegratedServer.getPublic`: the world is open to LAN.
    lan_open: bool,
    buttons: Vec<Button>,
}

impl Pause {
    pub fn new(singleplayer: bool, lan_open: bool) -> Pause {
        Pause {
            singleplayer,
            lan_open,
            buttons: Vec::new(),
        }
    }
}

impl Screen for Pause {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        let i = -16;
        let quit = if self.singleplayer {
            "menu.returnToMenu"
        } else {
            "menu.disconnect"
        };
        self.buttons = vec![
            Button::wide(DISCONNECT, w / 2 - 100, h / 4 + 120 + i, ctx.tr(quit)),
            Button::wide(
                BACK,
                w / 2 - 100,
                h / 4 + 24 + i,
                ctx.tr("menu.returnToGame"),
            ),
            Button::new(
                OPTIONS,
                w / 2 - 100,
                h / 4 + 96 + i,
                98,
                20,
                ctx.tr("menu.options"),
            ),
            Button::new(
                LAN,
                w / 2 + 2,
                h / 4 + 96 + i,
                98,
                20,
                ctx.tr("menu.shareToLan"),
            ),
            Button::new(
                ACHIEVEMENTS,
                w / 2 - 100,
                h / 4 + 48 + i,
                98,
                20,
                ctx.tr("gui.achievements"),
            ),
            Button::new(
                STATS,
                w / 2 + 2,
                h / 4 + 48 + i,
                98,
                20,
                ctx.tr("gui.stats"),
            ),
        ];
        button(&mut self.buttons, LAN).enabled = self.singleplayer && !self.lan_open;
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        default_background(c, ctx);
        centered(c, &ctx.tr("menu.game"), ctx.width / 2, 40, WHITE);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        match press(&mut self.buttons, x, y, mb, ctx)? {
            OPTIONS => Some(Nav::Child(Box::new(|me| Box::new(Options::new(me))))),
            LAN => Some(Nav::Child(Box::new(|me| Box::new(ShareToLan::new(me))))),
            DISCONNECT if self.singleplayer => Some(Nav::Open(Box::new(Leaving::default()))),
            DISCONNECT => {
                ctx.effects.push(Effect::Disconnect);
                ctx.in_world = false;
                Some(Nav::Open(Box::new(Multiplayer::new(Box::new(Title::new(
                    ctx,
                ))))))
            }
            ACHIEVEMENTS => Some(Nav::Child(Box::new(|me| Box::new(Achievements::new(me))))),
            STATS => Some(Nav::Child(Box::new(|me| Box::new(Stats::new(me))))),
            BACK => Some(Nav::Game),
            _ => None,
        }
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        release_all(&mut self.buttons);
    }
}

/// `Minecraft.loadWorld(null)`: the loading screen (dirt, empty message) while the integrated
/// server saves the world, then `GuiMainMenu`.
#[derive(Default)]
struct Leaving {
    drawn: bool,
}

impl Screen for Leaving {
    fn init(&mut self, _ctx: &mut Ctx) {}

    fn draw(&mut self, c: &mut dyn Canvas, _mx: i32, _my: i32, ctx: &mut Ctx) {
        dirt(c, 0, 0, ctx.width, ctx.height, 0, 0xff404040);
        self.drawn = true;
    }

    /// The save blocks the engine, so it starts only after one frame shows this screen.
    fn tick(&mut self, ctx: &mut Ctx) -> Option<Nav> {
        if !self.drawn {
            return None;
        }
        ctx.effects.push(Effect::Disconnect);
        ctx.in_world = false;
        Some(Nav::Open(Box::new(Title::new(ctx))))
    }

    fn key(&mut self, _code: i32, _ch: char, _mods: Mods, _ctx: &mut Ctx) -> Option<Nav> {
        None
    }

    fn click(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) -> Option<Nav> {
        None
    }
}
