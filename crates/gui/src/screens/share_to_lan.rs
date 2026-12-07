//! `GuiShareToLan`, the "Open to LAN" settings screen of the pause screen.

use super::{
    centered, default_background, draw_buttons, press, release_all, Button, Canvas, Ctx, Effect,
    Nav, Screen, WHITE,
};

const START: i32 = 101;
const CANCEL: i32 = 102;
const CHEATS: i32 = 103;
const GAME_MODE: i32 = 104;

pub struct ShareToLan {
    parent: Option<Box<dyn Screen>>,
    /// `selectWorld.gameMode.<key>`: survival, spectator, creative or adventure.
    mode: &'static str,
    cheats: bool,
    buttons: Vec<Button>,
}

impl ShareToLan {
    pub fn new(parent: Box<dyn Screen>) -> ShareToLan {
        ShareToLan {
            parent: Some(parent),
            mode: "survival",
            cheats: false,
            buttons: Vec::new(),
        }
    }

    /// `updateDisplayNames`.
    fn labels(&mut self, ctx: &Ctx) {
        let mode = format!(
            "{} {}",
            ctx.tr("selectWorld.gameMode"),
            ctx.tr(&format!("selectWorld.gameMode.{}", self.mode))
        );
        let on = if self.cheats {
            "options.on"
        } else {
            "options.off"
        };
        let cheats = format!("{} {}", ctx.tr("selectWorld.allowCommands"), ctx.tr(on));
        for b in &mut self.buttons {
            match b.id {
                GAME_MODE => b.label.clone_from(&mode),
                CHEATS => b.label.clone_from(&cheats),
                _ => {}
            }
        }
    }
}

impl Screen for ShareToLan {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        self.buttons = vec![
            Button::new(
                START,
                w / 2 - 155,
                h - 28,
                150,
                20,
                ctx.tr("lanServer.start"),
            ),
            Button::new(CANCEL, w / 2 + 5, h - 28, 150, 20, ctx.tr("gui.cancel")),
            Button::new(GAME_MODE, w / 2 - 155, 100, 150, 20, String::new()),
            Button::new(CHEATS, w / 2 + 5, 100, 150, 20, String::new()),
        ];
        self.labels(ctx);
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        default_background(c, ctx);
        let x = ctx.width / 2;
        centered(c, &ctx.tr("lanServer.title"), x, 50, WHITE);
        centered(c, &ctx.tr("lanServer.otherPlayers"), x, 82, WHITE);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        match press(&mut self.buttons, x, y, mb, ctx)? {
            CANCEL => return self.parent.take().map(Nav::Open),
            GAME_MODE => {
                self.mode = match self.mode {
                    "spectator" => "creative",
                    "creative" => "adventure",
                    "adventure" => "survival",
                    _ => "spectator",
                };
            }
            CHEATS => self.cheats = !self.cheats,
            START => {
                ctx.effects.push(Effect::OpenToLan {
                    game_type: game_type(self.mode),
                });
                return Some(Nav::Game);
            }
            _ => return None,
        }
        self.labels(ctx);
        None
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        release_all(&mut self.buttons);
    }
}

/// `WorldSettings.GameType.getByName(...).getID()`.
fn game_type(mode: &str) -> i32 {
    match mode {
        "creative" => 1,
        "adventure" => 2,
        "spectator" => 3,
        _ => 0,
    }
}
