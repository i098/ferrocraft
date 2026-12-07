//! `GuiSelectWorld` with its world list, and `GuiRenameWorld`.

use super::connecting::Connecting;
use super::create_world::CreateWorld;
use super::{
    centered, default_background, draw_buttons, key, press, release_all, text, Button, Canvas, Ctx,
    Mods, Nav, Screen, ScrollList, TextField, YesNo, GRAY_LABEL, WHITE,
};
use ferrocraft_net_client::{delete_world, load_saves, rename_world, WorldSave};

const CANCEL: i32 = 0;
const SELECT: i32 = 1;
const DELETE: i32 = 2;
const CREATE: i32 = 3;
const RENAME: i32 = 6;
const RECREATE: i32 = 7;
const GRAY: u32 = 0x808080;
const GAME_MODES: [&str; 4] = [
    "gameMode.survival",
    "gameMode.creative",
    "gameMode.adventure",
    "gameMode.spectator",
];

pub struct SelectWorld {
    parent: Option<Box<dyn Screen>>,
    saves: Vec<WorldSave>,
    selected: Option<usize>,
    list: ScrollList,
    buttons: Vec<Button>,
    held: bool,
}

impl SelectWorld {
    pub fn new(parent: Box<dyn Screen>) -> SelectWorld {
        SelectWorld {
            parent: Some(parent),
            saves: Vec::new(),
            selected: None,
            list: ScrollList::new(0, 0, 0, 0, 36),
            buttons: Vec::new(),
            held: false,
        }
    }

    /// `List.drawSlot`.
    fn draw_row(&self, c: &mut dyn Canvas, i: usize, ctx: &Ctx) {
        let s = &self.saves[i];
        let (x, y) = (self.list.row_x(), self.list.row_y(i));
        let detail = if s.needs_conversion {
            format!("{} ", ctx.tr("selectWorld.conversion"))
        } else if s.hardcore {
            format!("§4{}§r", ctx.tr("gameMode.hardcore"))
        } else {
            ctx.tr(GAME_MODES[s.game_mode as usize])
        };
        let detail = if s.cheats && !s.needs_conversion {
            format!("{detail}, {}", ctx.tr("selectWorld.cheats"))
        } else {
            detail
        };
        text(c, &s.name, x + 2, y + 1, WHITE);
        let when = format!("{} ({})", s.folder, date(s.last_played));
        text(c, &when, x + 2, y + 12, GRAY);
        text(c, &detail, x + 2, y + 22, GRAY);
    }

    /// `List.elementClicked`: a selection enables the buttons that act on one world.
    fn update_buttons(&mut self) {
        let one = self.selected.is_some();
        for b in &mut self.buttons {
            b.enabled = match b.id {
                CANCEL | CREATE => true,
                SELECT | RENAME | DELETE | RECREATE => one,
                _ => false,
            };
        }
    }

    fn act(&mut self, id: i32, ctx: &Ctx) -> Option<Nav> {
        let sel = self.selected.and_then(|i| self.saves.get(i));
        match id {
            CANCEL => self.parent.take().map(Nav::Open),
            CREATE => Some(Nav::Child(Box::new(|p| Box::new(CreateWorld::new(p))))),
            SELECT => {
                let folder = sel?.folder.clone();
                Some(Nav::Child(Box::new(move |p| {
                    Box::new(Connecting::world(p, folder))
                })))
            }
            RENAME => {
                let s = sel?.clone();
                Some(Nav::Child(Box::new(move |p| {
                    Box::new(RenameWorld::new(p, s.folder, s.name))
                })))
            }
            RECREATE => {
                let s = sel?.clone();
                let name = ctx.texts.fmt("selectWorld.newWorld.copyOf", &[&s.name]);
                Some(Nav::Child(Box::new(move |p| {
                    Box::new(CreateWorld::recreate(p, &s, name))
                })))
            }
            DELETE => {
                // `GuiSelectWorld.makeDeleteWorldYesNo`.
                let title = ctx.tr("selectWorld.deleteQuestion");
                let msg = format!("'{}' {}", sel?.name, ctx.tr("selectWorld.deleteWarning"));
                let (yes, no) = (ctx.tr("selectWorld.deleteButton"), ctx.tr("gui.cancel"));
                let i = self.selected? as i32;
                Some(Nav::Child(Box::new(move |p| {
                    Box::new(YesNo::new(p, title, msg, yes, no, i))
                })))
            }
            _ => None,
        }
    }
}

/// `new SimpleDateFormat()` in the en_US locale: `M/d/yy h:mm a`.
/// shortcut: UTC and en_US only; use the local zone and locale when a host needs them.
fn date(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, sod) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, min) = (sod / 3600, sod / 60 % 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let ampm = if h < 12 { "AM" } else { "PM" };
    format!("{m}/{d}/{:02} {h12}:{min:02} {ampm}", y.rem_euclid(100))
}

impl Screen for SelectWorld {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        self.saves = load_saves(&ctx.game_dir.join("saves"));
        self.selected = None;
        self.list = ScrollList::new(w, h, 32, h - 64, 36);
        let t = |k: &str| ctx.tr(k);
        self.buttons = vec![
            Button::new(
                SELECT,
                w / 2 - 154,
                h - 52,
                150,
                20,
                t("selectWorld.select"),
            ),
            Button::new(CREATE, w / 2 + 4, h - 52, 150, 20, t("selectWorld.create")),
            Button::new(RENAME, w / 2 - 154, h - 28, 72, 20, t("selectWorld.rename")),
            Button::new(DELETE, w / 2 - 76, h - 28, 72, 20, t("selectWorld.delete")),
            Button::new(
                RECREATE,
                w / 2 + 4,
                h - 28,
                72,
                20,
                t("selectWorld.recreate"),
            ),
            Button::new(CANCEL, w / 2 + 82, h - 28, 72, 20, t("gui.cancel")),
        ];
        self.update_buttons();
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        let n = self.saves.len();
        if self.held {
            self.list.drag(my, n);
        }
        default_background(c, ctx);
        self.list.draw_back(c, n);
        for i in (0..n).filter(|&i| self.list.row_visible(i)) {
            if self.selected == Some(i) {
                self.list.draw_selection(c, i);
            }
            self.draw_row(c, i, ctx);
        }
        self.list.draw_front(c, n);
        centered(c, &ctx.tr("selectWorld.title"), ctx.width / 2, 20, WHITE);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        if let Some(id) = press(&mut self.buttons, x, y, mb, ctx) {
            return self.act(id, ctx);
        }
        let n = self.saves.len();
        if mb != 0 {
            return None;
        }
        self.held = true;
        self.list.press(x, y, n);
        if y >= self.list.top && y <= self.list.bottom {
            if let Some(i) = self.list.row_at(x, y, n) {
                self.selected = Some(i);
                self.update_buttons();
            }
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        self.held = false;
        self.list.release();
        release_all(&mut self.buttons);
    }

    fn scroll(&mut self, dir: i32, _ctx: &mut Ctx) {
        self.list.wheel(dir, self.saves.len());
    }

    /// `confirmClicked` after the delete question; [`Screen::init`] then reads the list again.
    fn confirm(&mut self, yes: bool, id: i32, ctx: &mut Ctx) -> Option<Nav> {
        let folder = self.saves.get(id as usize).map(|s| s.folder.as_str());
        if let (true, Some(folder)) = (yes, folder) {
            if let Err(e) = delete_world(&ctx.game_dir.join("saves"), folder) {
                eprintln!("Couldn't delete world {folder}: {e}");
            }
        }
        None
    }
}

/// `GuiRenameWorld`.
struct RenameWorld {
    parent: Option<Box<dyn Screen>>,
    folder: String,
    field: TextField,
    buttons: Vec<Button>,
}

impl RenameWorld {
    fn new(parent: Box<dyn Screen>, folder: String, name: String) -> RenameWorld {
        let mut field = TextField::new(0, 0, 200, 20);
        field.text = name;
        RenameWorld {
            parent: Some(parent),
            folder,
            field,
            buttons: Vec::new(),
        }
    }

    fn done(&mut self, rename: bool, ctx: &mut Ctx) -> Option<Nav> {
        if rename {
            let saves = ctx.game_dir.join("saves");
            if let Err(e) = rename_world(&saves, &self.folder, self.field.text.trim()) {
                eprintln!("Couldn't rename world {}: {e}", self.folder);
            }
        }
        self.parent.take().map(Nav::Open)
    }
}

impl Screen for RenameWorld {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        self.buttons = vec![
            Button::wide(
                0,
                w / 2 - 100,
                h / 4 + 96 + 12,
                ctx.tr("selectWorld.renameButton"),
            ),
            Button::wide(1, w / 2 - 100, h / 4 + 120 + 12, ctx.tr("gui.cancel")),
        ];
        let name = std::mem::take(&mut self.field.text);
        self.field = TextField::new(w / 2 - 100, 60, 200, 20);
        self.field.set_focused(true);
        self.field.set(&name, ctx.metrics);
    }

    fn tick(&mut self, _ctx: &mut Ctx) -> Option<Nav> {
        self.field.tick();
        None
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        default_background(c, ctx);
        let cx = ctx.width / 2;
        centered(c, &ctx.tr("selectWorld.renameTitle"), cx, 20, WHITE);
        text(
            c,
            &ctx.tr("selectWorld.enterName"),
            cx - 100,
            47,
            GRAY_LABEL,
        );
        self.field.draw(c);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    /// No Escape: `GuiRenameWorld.keyTyped` does not call the base method.
    fn key(&mut self, code: i32, ch: char, mods: Mods, ctx: &mut Ctx) -> Option<Nav> {
        self.field.key(code, ch, mods, ctx.metrics, ctx.clipboard);
        self.buttons[0].enabled = !self.field.text.trim().is_empty();
        if code == key::RETURN || code == key::NUMPAD_ENTER {
            return self.done(true, ctx);
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        let pressed = press(&mut self.buttons, x, y, mb, ctx);
        self.field.click(x, y, mb, ctx.metrics);
        self.done(pressed? == 0, ctx)
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        release_all(&mut self.buttons);
    }
}

#[cfg(test)]
mod tests {
    use super::date;

    #[test]
    fn date_matches_java_default_format() {
        assert_eq!(date(0), "1/1/70 12:00 AM");
        // 2026-12-07 15:04:05 UTC.
        assert_eq!(date(1_796_655_845_000), "12/7/26 3:04 PM");
        // 2000-02-29 12:30 UTC, a leap day at noon.
        assert_eq!(date(951_827_400_000), "2/29/00 12:30 PM");
    }
}
