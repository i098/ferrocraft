//! `GuiCreateFlatWorld` and `GuiFlatPresets`.

use super::flat_info::{presets, FlatInfo, Layer};
use super::stats_list::item_icon;
use super::{
    button, centered, default_background, draw_buttons, key, press, release_all, text, Button,
    Canvas, Ctx, Mods, Nav, Screen, ScrollList, TextField, GRAY_LABEL, WHITE,
};
use crate::inventory::tooltip;
use std::cell::RefCell;
use std::rc::Rc;
use world::inventory::items;
use world::inventory::ItemStack;

const DONE: i32 = 0;
const CANCEL: i32 = 1;
const ADD: i32 = 2;
const EDIT: i32 = 3;
const REMOVE: i32 = 4;
const PRESETS: i32 = 5;

/// `ItemBucket` ids: `GuiCreateFlatWorld` shows water and lava layers as buckets.
const WATER_BUCKET: i16 = 326;
const LAVA_BUCKET: i16 = 327;

/// A list click: selects the row it hits, as `GuiSlot.handleMouseInput` calls `elementClicked`.
pub(super) fn list_click(list: &mut ScrollList, x: i32, y: i32, rows: usize) -> Option<usize> {
    list.press(x, y, rows);
    if y < list.top || y > list.bottom {
        return None;
    }
    list.row_at(x, y, rows)
}

/// Rows of a list with their selection box, between its dirt bands.
pub(super) fn draw_list(
    list: &mut ScrollList,
    c: &mut dyn Canvas,
    rows: usize,
    selected: Option<usize>,
    mut row: impl FnMut(&mut dyn Canvas, usize, i32, i32),
) {
    list.draw_back(c, rows);
    for i in (0..rows).filter(|&i| list.row_visible(i)) {
        if selected == Some(i) {
            list.draw_selection(c, i);
        }
        row(c, i, list.row_x(), list.row_y(i));
    }
    list.draw_front(c, rows);
}

/// The icon and name of a layer's block, as `GuiCreateFlatWorld.Details.drawSlot` picks them.
fn layer_item(l: &Layer, ctx: &Ctx) -> (Option<(i16, i16)>, String) {
    let (id, meta) = (l.block as i16, i16::from(l.meta));
    if l.block != 0 && items::item(id).id == id {
        let stack = ItemStack {
            id,
            count: 1,
            damage: meta,
            nbt: None,
        };
        return (Some((id, meta)), tooltip::name(&stack).0);
    }
    match l.block {
        8 | 9 => (Some((WATER_BUCKET, meta)), ctx.tr("tile.water.name")),
        10 | 11 => (Some((LAVA_BUCKET, meta)), ctx.tr("tile.lava.name")),
        _ => (None, "Air".into()),
    }
}

/// `GuiCreateFlatWorld`: edits the superflat layers of the Create New World screen.
pub struct CreateFlatWorld {
    parent: Option<Box<dyn Screen>>,
    /// `GuiCreateWorld.chunkProviderSettingsJson`, written on Done.
    options: Rc<RefCell<String>>,
    info: Rc<RefCell<FlatInfo>>,
    list: ScrollList,
    selected: Option<usize>,
    held: bool,
    buttons: Vec<Button>,
}

impl CreateFlatWorld {
    pub fn new(parent: Box<dyn Screen>, options: Rc<RefCell<String>>) -> CreateFlatWorld {
        let info = FlatInfo::parse(&options.borrow());
        CreateFlatWorld {
            parent: Some(parent),
            options,
            info: Rc::new(RefCell::new(info)),
            list: ScrollList::new(0, 0, 0, 0, 24),
            selected: None,
            held: false,
            buttons: Vec::new(),
        }
    }

    fn rows(&self) -> usize {
        self.info.borrow().layers.len()
    }

    /// `func_146375_g`: only Remove Layer acts on the selected row; Add and Edit are not built
    /// in 1.8.9.
    fn update_buttons(&mut self) {
        let one = self.selected.is_some_and(|i| i < self.rows());
        button(&mut self.buttons, REMOVE).enabled = one;
        button(&mut self.buttons, EDIT).enabled = false;
        button(&mut self.buttons, ADD).enabled = false;
    }

    fn act(&mut self, id: i32) -> Option<Nav> {
        match id {
            CANCEL => return self.parent.take().map(Nav::Open),
            DONE => {
                *self.options.borrow_mut() = self.info.borrow().to_string();
                return self.parent.take().map(Nav::Open);
            }
            PRESETS => {
                let info = self.info.clone();
                return Some(Nav::Child(Box::new(move |p| {
                    Box::new(FlatPresets::new(p, info))
                })));
            }
            REMOVE => {
                if let Some(i) = self.selected.filter(|&i| i < self.rows()) {
                    let mut info = self.info.borrow_mut();
                    let at = info.layers.len() - i - 1;
                    info.layers.remove(at);
                    let last = info.layers.len().checked_sub(1);
                    self.selected = last.map(|l| i.min(l));
                }
            }
            _ => {}
        }
        self.update_buttons();
        None
    }
}

impl Screen for CreateFlatWorld {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        let t = |k: &str| ctx.tr(k);
        self.list = ScrollList::new(w, h, 43, h - 60, 24);
        self.list.bar_x = w - 70;
        self.selected = None;
        let nyi = |k: &str| format!("{} (NYI)", t(k));
        self.buttons = vec![
            Button::new(
                ADD,
                w / 2 - 154,
                h - 52,
                100,
                20,
                nyi("createWorld.customize.flat.addLayer"),
            ),
            Button::new(
                EDIT,
                w / 2 - 50,
                h - 52,
                100,
                20,
                nyi("createWorld.customize.flat.editLayer"),
            ),
            Button::new(
                REMOVE,
                w / 2 - 155,
                h - 52,
                150,
                20,
                t("createWorld.customize.flat.removeLayer"),
            ),
            Button::new(DONE, w / 2 - 155, h - 28, 150, 20, t("gui.done")),
            Button::new(
                PRESETS,
                w / 2 + 5,
                h - 52,
                150,
                20,
                t("createWorld.customize.presets"),
            ),
            Button::new(CANCEL, w / 2 + 5, h - 28, 150, 20, t("gui.cancel")),
        ];
        for id in [ADD, EDIT] {
            button(&mut self.buttons, id).visible = false;
        }
        self.update_buttons();
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        let n = self.rows();
        if self.held {
            self.list.drag(my, n);
        }
        default_background(c, ctx);
        let info = self.info.borrow();
        draw_list(&mut self.list, c, n, self.selected, |c, i, x, y| {
            let l = &info.layers[n - i - 1];
            let (item, name) = layer_item(l, ctx);
            item_icon(c, x, y, item, ctx);
            c.text(&name, (x + 18 + 5) as f32, (y + 3) as f32, WHITE, false);
            let key = match i {
                0 => "createWorld.customize.flat.layer.top",
                _ if i == n - 1 => "createWorld.customize.flat.layer.bottom",
                _ => "createWorld.customize.flat.layer",
            };
            let label = ctx.texts.fmt(key, &[&l.height.to_string()]);
            let lx = x + 2 + 213 - c.width(&label);
            c.text(&label, lx as f32, (y + 3) as f32, WHITE, false);
        });
        drop(info);
        let w = ctx.width;
        centered(
            c,
            &ctx.tr("createWorld.customize.flat.title"),
            w / 2,
            8,
            WHITE,
        );
        let x = w / 2 - 92 - 16;
        text(c, &ctx.tr("createWorld.customize.flat.tile"), x, 32, WHITE);
        let height = ctx.tr("createWorld.customize.flat.height");
        let hx = x + 2 + 213 - c.width(&height);
        text(c, &height, hx, 32, WHITE);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        if let Some(id) = press(&mut self.buttons, x, y, mb, ctx) {
            return self.act(id);
        }
        if mb == 0 {
            self.held = true;
            let rows = self.rows();
            if let Some(i) = list_click(&mut self.list, x, y, rows) {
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
        self.list.wheel(dir, self.rows());
    }
}

const USE: i32 = 0;

/// `GuiFlatPresets`: picks or pastes a superflat options string.
pub struct FlatPresets {
    parent: Option<Box<dyn Screen>>,
    info: Rc<RefCell<FlatInfo>>,
    presets: Vec<(&'static str, (i16, i16), String)>,
    field: TextField,
    list: ScrollList,
    selected: Option<usize>,
    held: bool,
    buttons: Vec<Button>,
}

impl FlatPresets {
    fn new(parent: Box<dyn Screen>, info: Rc<RefCell<FlatInfo>>) -> FlatPresets {
        FlatPresets {
            parent: Some(parent),
            info,
            presets: presets(),
            field: TextField::new(0, 0, 0, 0),
            list: ScrollList::new(0, 0, 0, 0, 24),
            selected: None,
            held: false,
            buttons: Vec::new(),
        }
    }

    /// `func_146426_g`: Use Preset needs a row or more than one char of text. Vanilla checks it
    /// only on init and on a row click, not when the text changes.
    fn update_buttons(&mut self) {
        let ok = self.selected.is_some() || self.field.text.chars().count() > 1;
        button(&mut self.buttons, USE).enabled = ok;
    }
}

impl Screen for FlatPresets {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        let text = std::mem::take(&mut self.field.text);
        self.field = TextField::new(50, 40, w - 100, 20);
        self.field.max_len = 1230;
        let text = if self.buttons.is_empty() {
            self.info.borrow().to_string()
        } else {
            text
        };
        self.field.set(&text, ctx.metrics);
        self.list = ScrollList::new(w, h, 80, h - 37, 24);
        self.selected = None;
        let t = |k: &str| ctx.tr(k);
        self.buttons = vec![
            Button::new(
                USE,
                w / 2 - 155,
                h - 28,
                150,
                20,
                t("createWorld.customize.presets.select"),
            ),
            Button::new(CANCEL, w / 2 + 5, h - 28, 150, 20, t("gui.cancel")),
        ];
        self.update_buttons();
    }

    fn tick(&mut self, _ctx: &mut Ctx) -> Option<Nav> {
        self.field.tick();
        None
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        let n = self.presets.len();
        if self.held {
            self.list.drag(my, n);
        }
        default_background(c, ctx);
        let presets = &self.presets;
        draw_list(&mut self.list, c, n, self.selected, |c, i, x, y| {
            let (name, icon, _) = &presets[i];
            item_icon(c, x, y, Some(*icon), ctx);
            c.text(name, (x + 18 + 5) as f32, (y + 6) as f32, WHITE, false);
        });
        centered(
            c,
            &ctx.tr("createWorld.customize.presets.title"),
            ctx.width / 2,
            8,
            WHITE,
        );
        text(
            c,
            &ctx.tr("createWorld.customize.presets.share"),
            50,
            30,
            GRAY_LABEL,
        );
        text(
            c,
            &ctx.tr("createWorld.customize.presets.list"),
            50,
            70,
            GRAY_LABEL,
        );
        self.field.draw(c);
        draw_buttons(&mut self.buttons, c, mx, my);
    }

    fn key(&mut self, code: i32, ch: char, mods: Mods, ctx: &mut Ctx) -> Option<Nav> {
        if !self.field.key(code, ch, mods, ctx.metrics, ctx.clipboard) && code == key::ESCAPE {
            return Some(Nav::Game);
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        self.field.click(x, y, mb, ctx.metrics);
        match press(&mut self.buttons, x, y, mb, ctx) {
            Some(USE) => {
                *self.info.borrow_mut() = FlatInfo::parse(&self.field.text);
                return self.parent.take().map(Nav::Open);
            }
            Some(CANCEL) => return self.parent.take().map(Nav::Open),
            _ => {}
        }
        if mb == 0 {
            self.held = true;
            if let Some(i) = list_click(&mut self.list, x, y, self.presets.len()) {
                self.selected = Some(i);
                self.update_buttons();
                let s = self.presets[i].2.clone();
                // `GuiSlot.handleMouseInput` calls `elementClicked` twice for one press (the press
                // event and the held-button branch); the second `setText` scrolls a long text on.
                self.field.set(&s, ctx.metrics);
                self.field.set(&s, ctx.metrics);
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
        self.list.wheel(dir, self.presets.len());
    }
}
