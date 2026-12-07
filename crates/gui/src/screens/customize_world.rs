//! `GuiCustomizeWorldScreen` (with its `GuiPageButtonList`) and `GuiScreenCustomizePresets`.

use super::chunk_settings::{field, fixed3, kind, Factory, Kind, HELL};
use super::flat_world::{draw_list, list_click};
use super::{
    button, centered, default_background, draw_buttons, hline, key, press, release_all, text,
    vline, Button, Canvas, Ctx, Metrics, Mods, Nav, Screen, ScrollList, TextField, GRAY_LABEL,
    OPTIONS_BACKGROUND, WHITE,
};
use crate::debug_data::biome_name;
use render::JavaRandom;
use std::cell::RefCell;
use std::rc::Rc;

const DONE: i32 = 300;
const RANDOMIZE: i32 = 301;
const PREV: i32 = 302;
const NEXT: i32 = 303;
const DEFAULTS: i32 = 304;
const PRESETS: i32 = 305;
const YES: i32 = 306;
const NO: i32 = 307;

/// `GuiPageButtonList.GuiListEntry` subclasses, with the translation key and the factory field.
enum Spec {
    Slider(i32, String, f32, f32, usize),
    Toggle(i32, String, usize),
    Label(i32, String),
    Text(i32, usize),
}

fn custom(k: &str) -> String {
    format!("createWorld.customize.custom.{k}")
}

fn slider(id: i32, k: &str, min: f32, max: f32) -> Option<Spec> {
    field(k).map(|f| Spec::Slider(id, custom(k), min, max, f))
}

fn toggle(id: i32, k: &str) -> Option<Spec> {
    field(k).map(|f| Spec::Toggle(id, custom(k), f))
}

/// Page 3, the noise sliders, in `GuiCustomizeWorldScreen.func_175325_f` order.
const NOISE: [(&str, f32, f32); 16] = [
    ("mainNoiseScaleX", 1.0, 5000.0),
    ("mainNoiseScaleY", 1.0, 5000.0),
    ("mainNoiseScaleZ", 1.0, 5000.0),
    ("depthNoiseScaleX", 1.0, 2000.0),
    ("depthNoiseScaleZ", 1.0, 2000.0),
    ("depthNoiseScaleExponent", 0.01, 20.0),
    ("baseSize", 1.0, 25.0),
    ("coordinateScale", 1.0, 6000.0),
    ("heightScale", 1.0, 6000.0),
    ("stretchY", 0.01, 50.0),
    ("upperLimitScale", 1.0, 5000.0),
    ("lowerLimitScale", 1.0, 5000.0),
    ("biomeDepthWeight", 1.0, 20.0),
    ("biomeDepthOffset", 0.0, 20.0),
    ("biomeScaleWeight", 1.0, 20.0),
    ("biomeScaleOffset", 0.0, 20.0),
];

/// Page 2: the label, the field prefix and the slider ids of each ore; coal skips id 188.
const ORES: [(&str, &str, [i32; 4]); 11] = [
    ("tile.dirt.name", "dirt", [165, 166, 167, 168]),
    ("tile.gravel.name", "gravel", [169, 170, 171, 172]),
    ("tile.stone.granite.name", "granite", [173, 174, 175, 176]),
    ("tile.stone.diorite.name", "diorite", [177, 178, 179, 180]),
    ("tile.stone.andesite.name", "andesite", [181, 182, 183, 184]),
    ("tile.oreCoal.name", "coal", [185, 186, 187, 189]),
    ("tile.oreIron.name", "iron", [190, 191, 192, 193]),
    ("tile.oreGold.name", "gold", [194, 195, 196, 197]),
    ("tile.oreRedstone.name", "redstone", [198, 199, 200, 201]),
    ("tile.oreDiamond.name", "diamond", [202, 203, 204, 205]),
    ("tile.oreLapis.name", "lapis", [206, 207, 208, 209]),
];

/// `func_175325_f`: the four pages of entries; a page row holds two entries.
fn pages() -> [Vec<Option<Spec>>; 4] {
    let basic = vec![
        slider(160, "seaLevel", 1.0, 255.0),
        toggle(148, "useCaves"),
        toggle(150, "useStrongholds"),
        toggle(151, "useVillages"),
        toggle(152, "useMineShafts"),
        toggle(153, "useTemples"),
        toggle(210, "useMonuments"),
        toggle(154, "useRavines"),
        toggle(149, "useDungeons"),
        slider(157, "dungeonChance", 1.0, 100.0),
        toggle(155, "useWaterLakes"),
        slider(158, "waterLakeChance", 1.0, 100.0),
        toggle(156, "useLavaLakes"),
        slider(159, "lavaLakeChance", 10.0, 100.0),
        toggle(161, "useLavaOceans"),
        slider(162, "fixedBiome", -1.0, 37.0),
        slider(163, "biomeSize", 1.0, 8.0),
        slider(164, "riverSize", 1.0, 5.0),
    ];
    let mut ores = Vec::new();
    for (k, (tile, ore, ids)) in ORES.iter().enumerate() {
        let lapis = *ore == "lapis";
        let last = if lapis {
            [("center", "CenterHeight"), ("spread", "Spread")]
        } else {
            [("minHeight", "MinHeight"), ("maxHeight", "MaxHeight")]
        };
        let parts = [("size", "Size", 1.0, 50.0), ("count", "Count", 0.0, 40.0)]
            .into_iter()
            .chain(last.map(|(k, s)| (k, s, 0.0, 255.0)));
        ores.push(Some(Spec::Label(416 + k as i32, (*tile).to_owned())));
        ores.push(None);
        for ((key, suffix, min, max), id) in parts.zip(ids) {
            let f = field(&format!("{ore}{suffix}"));
            ores.push(f.map(|f| Spec::Slider(*id, custom(key), min, max, f)));
        }
    }
    let noise = NOISE
        .iter()
        .zip(100..)
        .map(|(&(k, min, max), id)| slider(id, k, min, max))
        .collect();
    let texts = NOISE
        .iter()
        .zip(0..)
        .flat_map(|(&(k, ..), i)| {
            [
                Some(Spec::Label(400 + i, format!("{}:", custom(k)))),
                field(k).map(|f| Spec::Text(132 + i, f)),
            ]
        })
        .collect();
    [basic, ores, noise, texts]
}

/// `GuiPageButtonList.func_178058_a` and friends: one built entry.
enum Widget {
    /// `GuiSlider`: the translated name, its range and the field.
    Slider(Button, String, f32, f32, usize),
    /// `GuiListButton`: the translated name, its state and the field.
    Toggle(Button, String, bool, usize),
    /// `GuiLabel`: the id, the text, its x and width.
    Label(i32, String, i32, i32),
    /// A `GuiTextField` in the noise page, and the field.
    Text(TextField, i32, usize),
}

impl Widget {
    fn id(&self) -> i32 {
        match self {
            Widget::Slider(b, ..) | Widget::Toggle(b, ..) => b.id,
            Widget::Label(id, ..) | Widget::Text(_, id, _) => *id,
        }
    }

    fn button(&mut self) -> Option<&mut Button> {
        match self {
            Widget::Slider(b, ..) | Widget::Toggle(b, ..) => Some(b),
            _ => None,
        }
    }

    fn set_y(&mut self, y: i32) {
        match self {
            Widget::Slider(b, ..) | Widget::Toggle(b, ..) => b.y = y,
            Widget::Text(f, ..) => f.y = y,
            Widget::Label(..) => {}
        }
    }
}

/// `GuiCustomizeWorldScreen.func_175330_b`: a value as its slider and text field show it.
fn value_text(id: i32, f: usize, v: f32, all: &str) -> String {
    match kind(f) {
        _ if id == 162 => {
            let b = v as i32;
            match b {
                _ if v < 0.0 => all.to_owned(),
                // `BiomeGenBase.getBiome` is null past Mesa Plateau (39): vanilla shows "?".
                _ if b + 2 > 39 => "?".to_owned(),
                _ if b >= HELL => biome_name((b + 2) as u8).to_owned(),
                _ => biome_name(b as u8).to_owned(),
            }
        }
        Kind::Float => fixed3(v),
        Kind::Int | Kind::Bool => (v as i32).to_string(),
    }
}

/// The text field filter: empty, or a finite number of zero or more (`Floats.tryParse`).
fn number_ok(s: &str) -> bool {
    s.is_empty() || s.parse::<f32>().is_ok_and(|v| v.is_finite() && v >= 0.0)
}

/// `GuiCustomizeWorldScreen`: the pages of Customized world sliders.
pub struct CustomizeWorld {
    parent: Option<Box<dyn Screen>>,
    /// `GuiCreateWorld.chunkProviderSettingsJson`, written on Done.
    options: Rc<RefCell<String>>,
    factory: Rc<RefCell<Factory>>,
    widgets: Vec<Widget>,
    /// Widget indices of each row of each page.
    pages: Vec<Vec<[Option<usize>; 2]>>,
    page: usize,
    /// `GuiEntry.field_178030_e` of each row on the page: its last pressed widget.
    last: Vec<Option<usize>>,
    /// `GuiPageButtonList.field_178075_A`: the widget that takes keys.
    focus: Option<usize>,
    list: ScrollList,
    held: bool,
    /// `field_175338_A`: the settings differ from the defaults, so Defaults is enabled.
    modified: bool,
    /// `field_175339_B`: the button whose confirmation is open, or 0.
    confirm: i32,
    /// `field_175340_C`: the confirmation closed on this press; skip its release.
    swallow: bool,
    rng: JavaRandom,
    page_line: String,
    page_title: String,
    buttons: Vec<Button>,
    yes_no: [String; 2],
    all: String,
}

impl CustomizeWorld {
    pub fn new(parent: Box<dyn Screen>, options: Rc<RefCell<String>>) -> CustomizeWorld {
        let factory = Factory::parse(&options.borrow());
        CustomizeWorld {
            parent: Some(parent),
            options,
            factory: Rc::new(RefCell::new(factory)),
            widgets: Vec::new(),
            pages: Vec::new(),
            page: 0,
            last: Vec::new(),
            focus: None,
            list: ScrollList::new(0, 0, 0, 0, 25),
            held: false,
            modified: false,
            confirm: 0,
            swallow: false,
            // `new Random()`: a clock seed.
            rng: JavaRandom::new(
                std::time::SystemTime::UNIX_EPOCH
                    .elapsed()
                    .map_or(0, |d| d.as_nanos() as i64),
            ),
            page_line: String::new(),
            page_title: String::new(),
            buttons: Vec::new(),
            yes_no: Default::default(),
            all: String::new(),
        }
    }

    fn rows(&self) -> usize {
        self.pages.get(self.page).map_or(0, Vec::len)
    }

    /// The widgets of the current page, row by row.
    fn on_page(&self) -> Vec<usize> {
        self.pages[self.page]
            .iter()
            .flatten()
            .flatten()
            .copied()
            .collect()
    }

    fn find(&self, id: i32) -> Option<usize> {
        self.widgets.iter().position(|w| w.id() == id)
    }

    /// `func_175325_f`: builds every page from the factory, on page 1.
    fn build(&mut self, ctx: &Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        self.yes_no = [ctx.tr("gui.yes"), ctx.tr("gui.no")];
        self.all = ctx.tr("gui.all");
        let values = self.factory.borrow().0;
        self.widgets.clear();
        self.pages.clear();
        for (p, specs) in pages().into_iter().enumerate() {
            let mut rows = Vec::new();
            for pair in specs.chunks(2) {
                let (a, b) = (&pair[0], pair.get(1).and_then(Option::as_ref));
                let row = [
                    a.as_ref()
                        .map(|s| self.widget(s, w / 2 - 155, b.is_none(), &values, ctx)),
                    b.map(|s| self.widget(s, w / 2 + 5, false, &values, ctx)),
                ];
                for i in row.into_iter().flatten() {
                    if let Some(b) = self.widgets[i].button() {
                        b.visible = p == 0;
                    }
                }
                rows.push(row);
            }
            self.pages.push(rows);
        }
        self.page = 0;
        self.last = vec![None; self.rows()];
        self.focus = None;
        self.list = ScrollList::new(w, h, 32, h - 32, 25);
        self.list.row_w = 400;
        self.list.bar_x += 32;
        self.update_page(ctx);
    }

    fn widget(&mut self, s: &Spec, x: i32, alone: bool, v: &[f32; 78], ctx: &Ctx) -> usize {
        let w = match s {
            Spec::Slider(id, k, min, max, f) => {
                let name = ctx.tr(k);
                let pos = (v[*f] - min) / (max - min);
                // `GuiSlider.func_175220_c`: the label reads the value back from the knob.
                let shown = min + (max - min) * pos;
                let label = format!("{name}: {}", value_text(*id, *f, shown, &self.all));
                let b = Button::slider(*id, x, 0, 150, pos, label);
                Widget::Slider(b, name, *min, *max, *f)
            }
            Spec::Toggle(id, k, f) => {
                let (name, on) = (ctx.tr(k), v[*f] != 0.0);
                let label = format!("{name}: {}", self.yes_no[usize::from(!on)]);
                let b = Button::new(*id, x, 0, 150, 20, label);
                Widget::Toggle(b, name, on, *f)
            }
            Spec::Label(id, k) => {
                let width = if alone { ctx.width - x * 2 } else { 150 };
                // Page 4 labels are `I18n.format(key) + ":"`.
                let s = match k.strip_suffix(':') {
                    Some(stem) => format!("{}:", ctx.tr(stem)),
                    None => ctx.tr(k),
                };
                Widget::Label(*id, s, x, width)
            }
            Spec::Text(id, f) => {
                let mut t = TextField::new(x, 0, 150, 20);
                t.set(&fixed3(v[*f]), ctx.metrics);
                Widget::Text(t, *id, *f)
            }
        };
        self.widgets.push(w);
        self.widgets.len() - 1
    }

    /// `GuiPageButtonList.func_181156_c`: shows another page.
    fn set_page(&mut self, p: usize) {
        if p == self.page {
            return;
        }
        for (page, on) in [(self.page, false), (p, true)] {
            for i in self.pages[page].iter().flatten().flatten().copied() {
                if let Some(b) = self.widgets[i].button() {
                    b.visible = on;
                }
            }
        }
        self.page = p;
        self.last = vec![None; self.rows()];
        self.list.scroll = 0.0;
    }

    /// `func_175328_i`: the page buttons and the page lines of the header.
    fn update_page(&mut self, ctx: &Ctx) {
        let (p, n) = (self.page, self.pages.len());
        button(&mut self.buttons, PREV).enabled = p != 0;
        button(&mut self.buttons, NEXT).enabled = p != n - 1;
        button(&mut self.buttons, RANDOMIZE).enabled = p != n - 1;
        let (a, b) = ((p + 1).to_string(), n.to_string());
        self.page_line = ctx.texts.fmt("book.pageIndicator", &[&a, &b]);
        self.page_title = ctx.tr(&format!("createWorld.customize.custom.page{p}"));
    }

    /// `func_181031_a`: Defaults is enabled once the settings differ from the defaults.
    fn set_modified(&mut self, m: bool) {
        self.modified = m;
        button(&mut self.buttons, DEFAULTS).enabled = m;
    }

    fn changed(&mut self) {
        if *self.factory.borrow() != Factory::default() {
            self.set_modified(true);
        }
    }

    /// A slider knob moved: its label, then `onTick` (`func_175320_a` for floats).
    fn slider_moved(&mut self, i: usize, m: &dyn Metrics) {
        let Widget::Slider(b, name, min, max, f) = &mut self.widgets[i] else {
            return;
        };
        let v = *min + (*max - *min) * b.slider.map_or(0.0, |s| s.pos);
        let (id, f) = (b.id, *f);
        b.label = format!("{name}: {}", value_text(id, f, v, &self.all));
        self.factory.borrow_mut().set(f, v);
        if (100..116).contains(&id) {
            let text = value_text(id, f, v, &self.all);
            if let Some(Widget::Text(t, ..)) = self.find(id + 32).map(|t| &mut self.widgets[t]) {
                t.set(&text, m);
            }
        }
        self.changed();
    }

    /// `GuiListButton.func_175212_b`, and `func_175321_a` for booleans.
    fn set_toggle(&mut self, i: usize, on: bool) {
        if let Widget::Toggle(b, name, state, f) = &mut self.widgets[i] {
            *state = on;
            b.label = format!("{name}: {}", self.yes_no[usize::from(!on)]);
            self.factory.borrow_mut().set(*f, f32::from(u8::from(on)));
        }
        self.changed();
    }

    /// `func_175319_a`: a noise text field changed; clamp it and move its slider.
    fn text_changed(&mut self, id: i32, s: &str, ctx: &Ctx) {
        let v = s.trim().parse::<f32>().unwrap_or(0.0);
        let Some(si) = self.find(id - 32) else {
            return;
        };
        let Widget::Slider(b, name, min, max, f) = &mut self.widgets[si] else {
            return;
        };
        let (min, max, f) = (*min, *max, *f);
        let c = if v < min {
            min
        } else if v > max {
            max
        } else {
            v
        };
        let pos = (c - min) / (max - min);
        if let Some(s) = b.slider.as_mut() {
            s.pos = pos;
        }
        let shown = min + (max - min) * pos;
        b.label = format!("{name}: {}", value_text(b.id, f, shown, &self.all));
        self.factory.borrow_mut().set(f, c);
        if c != v && v != 0.0 {
            if let Some(Widget::Text(t, ..)) = self.find(id).map(|t| &mut self.widgets[t]) {
                t.set(&value_text(id, f, c, &self.all), ctx.metrics);
            }
        }
        self.changed();
    }

    /// Randomize: moves each slider and flips each toggle of the page by chance.
    fn randomize(&mut self, m: &dyn Metrics) {
        for i in self.on_page() {
            match &mut self.widgets[i] {
                Widget::Slider(b, ..) => {
                    let rng = &mut self.rng;
                    if let Some(s) = b.slider.as_mut() {
                        let scale = 0.75 + rng.next_float() * 0.5;
                        let p = s.pos * scale + (rng.next_float() * 0.1 - 0.05);
                        s.pos = p.clamp(0.0, 1.0);
                    }
                    self.slider_moved(i, m);
                }
                Widget::Toggle(..) => {
                    let on = self.rng.next_boolean();
                    self.set_toggle(i, on);
                }
                _ => {}
            }
        }
    }

    /// `func_175329_a` and `GuiPageButtonList.func_181155_a`: the confirmation dialog.
    fn dialog(&mut self, show: bool) {
        for id in [YES, NO] {
            button(&mut self.buttons, id).visible = show;
        }
        for id in [RANDOMIZE, DONE, PREV, NEXT, PRESETS] {
            button(&mut self.buttons, id).enabled = !show;
        }
        button(&mut self.buttons, DEFAULTS).enabled = self.modified && !show;
        for i in self.on_page() {
            if let Some(b) = self.widgets[i].button() {
                b.enabled = !show;
            }
        }
    }

    /// `func_175331_h`: the answer to the confirmation.
    fn answer(&mut self, ctx: &Ctx) {
        if self.confirm == DEFAULTS {
            *self.factory.borrow_mut() = Factory::default();
            self.build(ctx);
            self.set_modified(false);
        }
        self.confirm = 0;
        self.swallow = true;
        self.dialog(false);
    }

    fn act(&mut self, id: i32, ctx: &mut Ctx) -> Option<Nav> {
        match id {
            DONE => {
                *self.options.borrow_mut() = self.factory.borrow().to_json();
                return self.parent.take().map(Nav::Open);
            }
            PRESETS => {
                let factory = self.factory.clone();
                return Some(Nav::Child(Box::new(move |p| {
                    Box::new(CustomizePresets::new(p, factory))
                })));
            }
            RANDOMIZE => self.randomize(ctx.metrics),
            PREV | NEXT => {
                let p = self.page;
                if id == PREV && p > 0 {
                    self.set_page(p - 1);
                } else if id == NEXT && p + 1 < self.pages.len() {
                    self.set_page(p + 1);
                }
                self.update_page(ctx);
            }
            DEFAULTS if self.modified => {
                self.confirm = DEFAULTS;
                self.dialog(true);
            }
            NO => {
                self.confirm = 0;
                self.answer(ctx);
            }
            YES => self.answer(ctx),
            _ => {}
        }
        None
    }

    /// `func_175327_a`: Up and Down step the focused text field; Shift and Ctrl scale the step.
    /// shortcut: Mods has no Alt, so Ctrl+Alt steps by 10 and not by 100.
    fn step(&mut self, dir: f32, mods: Mods, ctx: &Ctx) {
        let Some(Widget::Text(t, id, f)) = self.focus.map(|i| &self.widgets[i]) else {
            return;
        };
        let mut d = dir;
        if mods.shift {
            d *= 0.1;
            if mods.ctrl {
                d *= 0.1;
            }
        } else if mods.ctrl {
            d *= 10.0;
        }
        let Ok(v) = t.text.parse::<f32>() else {
            return;
        };
        let (id, s) = (*id, value_text(*id, *f, v + d, &self.all));
        if let Some(Widget::Text(t, ..)) = self.focus.map(|i| &mut self.widgets[i]) {
            if number_ok(&s) {
                t.set(&s, ctx.metrics);
            }
        }
        self.text_changed(id, &s, ctx);
    }

    /// `GuiPageButtonList.func_178062_a`: keys for the focused text field.
    fn list_key(&mut self, code: i32, ch: char, mods: Mods, ctx: &mut Ctx) {
        let fields: Vec<usize> = (0..self.widgets.len())
            .filter(|&i| matches!(self.widgets[i], Widget::Text(..)))
            .collect();
        let Some(at) = fields.iter().position(|&i| Some(i) == self.focus) else {
            return;
        };
        let fi = fields[at];
        if code == key::V && mods.ctrl && !mods.shift {
            self.paste(&fields, at, ctx);
            return;
        }
        if code == key::TAB {
            let n = fields.len();
            let next = if mods.shift { at + n - 1 } else { at + 1 };
            self.tab(fi, fields[next % n]);
            return;
        }
        let Widget::Text(t, id, _) = &mut self.widgets[fi] else {
            return;
        };
        let before = t.clone();
        t.key(code, ch, mods, ctx.metrics, ctx.clipboard);
        if t.text == before.text {
            return;
        }
        if !number_ok(&t.text) {
            *t = before;
            return;
        }
        let (id, s) = (*id, t.text.clone());
        self.text_changed(id, &s, ctx);
    }

    /// Ctrl+V: spreads the `;` parts of the clipboard over the fields from the focused one.
    fn paste(&mut self, fields: &[usize], at: usize, ctx: &Ctx) {
        // `String.split(";")`: no `;` keeps the whole text, else trailing empty parts drop.
        let clip = ctx.clipboard.clone();
        let mut parts: Vec<&str> = clip.split(';').collect();
        while parts.len() > 1 && parts.last() == Some(&"") {
            parts.pop();
        }
        if clip.contains(';') && parts == [""] {
            parts.clear();
        }
        for (k, p) in parts.into_iter().take(fields.len()).enumerate() {
            if let Widget::Text(t, ..) = &mut self.widgets[fields[(at + k) % fields.len()]] {
                if number_ok(p) {
                    t.set(p, ctx.metrics);
                }
            }
        }
    }

    /// Tab: moves the focus to field `ni` and scrolls it into view.
    fn tab(&mut self, fi: usize, ni: usize) {
        for (i, on) in [(fi, false), (ni, true)] {
            if let Widget::Text(t, ..) = &mut self.widgets[i] {
                t.set_focused(on);
            }
        }
        self.focus = Some(ni);
        if let Widget::Text(t, ..) = &self.widgets[ni] {
            if t.y + self.list.slot_h > self.list.bottom {
                self.list.scroll += (t.y + self.list.slot_h - self.list.bottom) as f32;
            } else if t.y < self.list.top {
                self.list.scroll = t.y as f32;
            }
        }
    }

    /// `GuiListExtended.mouseClicked` and `GuiPageButtonList.mouseClicked`.
    fn list_click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> bool {
        let rows = self.rows();
        let l = &self.list;
        let inside = y >= l.top && y <= l.bottom && x >= l.left && x <= l.left + l.width;
        let row = self.list.row_at(x, y, rows);
        let mut hit = false;
        if let Some(r) = row.filter(|_| inside) {
            for i in self.pages[self.page][r].into_iter().flatten() {
                if self.widgets[i].button().is_some_and(|b| b.pressed(x, y)) {
                    self.last[r] = Some(i);
                    hit = true;
                    if let Widget::Toggle(_, _, on, _) = self.widgets[i] {
                        self.set_toggle(i, !on);
                    } else {
                        self.slider_moved(i, ctx.metrics);
                    }
                } else if let Widget::Text(t, ..) = &mut self.widgets[i] {
                    t.click(x, y, mb, ctx.metrics);
                    if t.focused {
                        self.last[r] = Some(i);
                    }
                }
            }
        }
        if let Some(r) = row {
            let d = self.last[r];
            if self.focus != d {
                if let Some(Widget::Text(t, ..)) = self.focus.map(|i| &mut self.widgets[i]) {
                    t.set_focused(false);
                }
            }
            self.focus = d;
        }
        hit
    }

    /// The confirmation box of Defaults over the screen.
    fn draw_dialog(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        let (x0, x1) = (w / 2 - 91, w / 2 + 90);
        c.fill(0, 0, w, h, 0x8000_0000);
        hline(c, x0, x1, 99, 0xffe0_e0e0);
        hline(c, x0, x1, 185, 0xffa0_a0a0);
        vline(c, x0, 99, 185, 0xffe0_e0e0);
        vline(c, x1, 99, 185, 0xffa0_a0a0);
        // `drawRect` turned blending off, so the dark tint draws opaque.
        let uv = [0.0, 0.0, 180.0 / 32.0, 85.0 / 32.0];
        let x = (w / 2 - 90) as f32;
        c.blit(OPTIONS_BACKGROUND, x, 100.0, 180.0, 85.0, uv, 0xff40_4040);
        let lines = [("confirmTitle", 105), ("confirm1", 125), ("confirm2", 135)];
        for (k, y) in lines {
            centered(c, &ctx.tr(&custom(k)), w / 2, y, WHITE);
        }
        for id in [YES, NO] {
            button(&mut self.buttons, id).draw(c, mx, my);
        }
    }
}

impl Screen for CustomizeWorld {
    fn init(&mut self, ctx: &mut Ctx) {
        let (page, scroll) = (self.page, self.list.scroll);
        let (w, h) = (ctx.width, ctx.height);
        let b = |id, x, y, bw, k: &str| Button::new(id, x, y, bw, 20, ctx.tr(k));
        self.buttons = vec![
            b(PREV, 20, 5, 80, &custom("prev")),
            b(NEXT, w - 100, 5, 80, &custom("next")),
            b(DEFAULTS, w / 2 - 187, h - 27, 90, &custom("defaults")),
            b(RANDOMIZE, w / 2 - 92, h - 27, 90, &custom("randomize")),
            b(PRESETS, w / 2 + 3, h - 27, 90, &custom("presets")),
            b(DONE, w / 2 + 98, h - 27, 90, "gui.done"),
            b(YES, w / 2 - 55, 160, 50, "gui.yes"),
            b(NO, w / 2 + 5, 160, 50, "gui.no"),
        ];
        button(&mut self.buttons, DEFAULTS).enabled = self.modified;
        for id in [YES, NO] {
            button(&mut self.buttons, id).visible = self.confirm != 0;
        }
        self.build(ctx);
        if page != 0 {
            self.set_page(page);
            self.list.scroll_by(scroll as i32, self.rows());
            self.update_page(ctx);
        }
    }

    fn draw(&mut self, c: &mut dyn Canvas, mx: i32, my: i32, ctx: &mut Ctx) {
        default_background(c, ctx);
        let rows = self.rows();
        if self.held {
            self.list.drag(my, rows);
        }
        self.list.draw_back(c, rows);
        for r in 0..rows {
            let (y, shown) = (self.list.row_y(r), self.list.row_visible(r));
            for i in self.pages[self.page][r].into_iter().flatten() {
                self.widgets[i].set_y(y);
                if !shown {
                    continue;
                }
                // `GuiSlider.mouseDragged` runs in `drawButton`.
                let dragged = match &mut self.widgets[i] {
                    Widget::Slider(b, ..) => b.drag(mx).is_some(),
                    _ => false,
                };
                if dragged {
                    self.slider_moved(i, ctx.metrics);
                }
                match &mut self.widgets[i] {
                    Widget::Slider(b, ..) | Widget::Toggle(b, ..) => b.draw(c, mx, my),
                    Widget::Text(t, ..) => t.draw(c),
                    Widget::Label(_, s, x, w) => centered(c, s, *x + *w / 2, y + 5, WHITE),
                }
            }
        }
        self.list.draw_front(c, rows);
        let cx = ctx.width / 2;
        centered(c, &ctx.tr("options.customizeTitle"), cx, 2, WHITE);
        centered(c, &self.page_line, cx, 12, WHITE);
        centered(c, &self.page_title, cx, 22, WHITE);
        draw_buttons(&mut self.buttons, c, mx, my);
        if self.confirm != 0 {
            self.draw_dialog(c, mx, my, ctx);
        }
    }

    fn key(&mut self, code: i32, ch: char, mods: Mods, ctx: &mut Ctx) -> Option<Nav> {
        if code == key::ESCAPE {
            return Some(Nav::Game);
        }
        if self.confirm != 0 {
            return None;
        }
        match code {
            key::DOWN => self.step(-1.0, mods, ctx),
            key::UP => self.step(1.0, mods, ctx),
            _ => self.list_key(code, ch, mods, ctx),
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, mb: i32, ctx: &mut Ctx) -> Option<Nav> {
        if let Some(nav) = press(&mut self.buttons, x, y, mb, ctx).and_then(|id| self.act(id, ctx))
        {
            return Some(nav);
        }
        if self.confirm != 0 || self.swallow {
            return None;
        }
        if !self.list_click(x, y, mb, ctx) && mb == 0 {
            self.held = true;
            self.list.press(x, y, self.rows());
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32, _b: i32, _ctx: &mut Ctx) {
        release_all(&mut self.buttons);
        self.held = false;
        self.list.release();
        if std::mem::take(&mut self.swallow) || self.confirm != 0 {
            return;
        }
        for i in self.on_page() {
            if let Some(b) = self.widgets[i].button() {
                b.released();
            }
        }
    }

    fn scroll(&mut self, dir: i32, _ctx: &mut Ctx) {
        self.list.wheel(dir, self.rows());
    }
}

/// `GuiScreenCustomizePresets.field_175310_f`: name key, icon and settings of each preset.
const PRESET_LIST: [(&str, &str, &str); 7] = [
    (
        "waterWorld",
        "water",
        r#"{ "coordinateScale":684.412, "heightScale":684.412, "upperLimitScale":512.0, "lowerLimitScale":512.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":5000.0, "mainNoiseScaleY":1000.0, "mainNoiseScaleZ":5000.0, "baseSize":8.5, "stretchY":8.0, "biomeDepthWeight":2.0, "biomeDepthOffset":0.5, "biomeScaleWeight":2.0, "biomeScaleOffset":0.375, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":255 }"#,
    ),
    (
        "isleLand",
        "isles",
        r#"{"coordinateScale":3000.0, "heightScale":6000.0, "upperLimitScale":250.0, "lowerLimitScale":512.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":80.0, "mainNoiseScaleY":160.0, "mainNoiseScaleZ":80.0, "baseSize":8.5, "stretchY":10.0, "biomeDepthWeight":1.0, "biomeDepthOffset":0.0, "biomeScaleWeight":1.0, "biomeScaleOffset":0.0, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":63 }"#,
    ),
    (
        "caveDelight",
        "delight",
        r#"{"coordinateScale":684.412, "heightScale":684.412, "upperLimitScale":512.0, "lowerLimitScale":512.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":5000.0, "mainNoiseScaleY":1000.0, "mainNoiseScaleZ":5000.0, "baseSize":8.5, "stretchY":5.0, "biomeDepthWeight":2.0, "biomeDepthOffset":1.0, "biomeScaleWeight":4.0, "biomeScaleOffset":1.0, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":63 }"#,
    ),
    (
        "mountains",
        "madness",
        r#"{"coordinateScale":738.41864, "heightScale":157.69133, "upperLimitScale":801.4267, "lowerLimitScale":1254.1643, "depthNoiseScaleX":374.93652, "depthNoiseScaleZ":288.65228, "depthNoiseScaleExponent":1.2092624, "mainNoiseScaleX":1355.9908, "mainNoiseScaleY":745.5343, "mainNoiseScaleZ":1183.464, "baseSize":1.8758626, "stretchY":1.7137525, "biomeDepthWeight":1.7553768, "biomeDepthOffset":3.4701107, "biomeScaleWeight":1.0, "biomeScaleOffset":2.535211, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":63 }"#,
    ),
    (
        "drought",
        "drought",
        r#"{"coordinateScale":684.412, "heightScale":684.412, "upperLimitScale":512.0, "lowerLimitScale":512.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":1000.0, "mainNoiseScaleY":3000.0, "mainNoiseScaleZ":1000.0, "baseSize":8.5, "stretchY":10.0, "biomeDepthWeight":1.0, "biomeDepthOffset":0.0, "biomeScaleWeight":1.0, "biomeScaleOffset":0.0, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":20 }"#,
    ),
    (
        "caveChaos",
        "chaos",
        r#"{"coordinateScale":684.412, "heightScale":684.412, "upperLimitScale":2.0, "lowerLimitScale":64.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":80.0, "mainNoiseScaleY":160.0, "mainNoiseScaleZ":80.0, "baseSize":8.5, "stretchY":12.0, "biomeDepthWeight":1.0, "biomeDepthOffset":0.0, "biomeScaleWeight":1.0, "biomeScaleOffset":0.0, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":false, "seaLevel":6 }"#,
    ),
    (
        "goodLuck",
        "luck",
        r#"{"coordinateScale":684.412, "heightScale":684.412, "upperLimitScale":512.0, "lowerLimitScale":512.0, "depthNoiseScaleX":200.0, "depthNoiseScaleZ":200.0, "depthNoiseScaleExponent":0.5, "mainNoiseScaleX":80.0, "mainNoiseScaleY":160.0, "mainNoiseScaleZ":80.0, "baseSize":8.5, "stretchY":12.0, "biomeDepthWeight":1.0, "biomeDepthOffset":0.0, "biomeScaleWeight":1.0, "biomeScaleOffset":0.0, "useCaves":true, "useDungeons":true, "dungeonChance":8, "useStrongholds":true, "useVillages":true, "useMineShafts":true, "useTemples":true, "useRavines":true, "useWaterLakes":true, "waterLakeChance":4, "useLavaLakes":true, "lavaLakeChance":80, "useLavaOceans":true, "seaLevel":40 }"#,
    ),
];

const SELECT: i32 = 0;
const CANCEL: i32 = 1;

/// `GuiScreenCustomizePresets`: picks or pastes the settings text of a Customized world.
struct CustomizePresets {
    parent: Option<Box<dyn Screen>>,
    factory: Rc<RefCell<Factory>>,
    /// The texture and the settings text of each preset.
    presets: Vec<(String, String)>,
    field: TextField,
    list: ScrollList,
    selected: Option<usize>,
    held: bool,
    buttons: Vec<Button>,
}

impl CustomizePresets {
    fn new(parent: Box<dyn Screen>, factory: Rc<RefCell<Factory>>) -> CustomizePresets {
        let presets = PRESET_LIST
            .iter()
            .map(|(_, icon, json)| {
                let tex = format!("textures/gui/presets/{icon}.png");
                (tex, Factory::parse(json).to_json())
            })
            .collect();
        CustomizePresets {
            parent: Some(parent),
            factory,
            presets,
            field: TextField::new(0, 0, 0, 0),
            list: ScrollList::new(0, 0, 0, 0, 38),
            selected: None,
            held: false,
            buttons: Vec::new(),
        }
    }

    /// `func_175304_a`: Select needs a row or more than one char of text.
    fn update_buttons(&mut self) {
        let ok = self.selected.is_some() || self.field.text.chars().count() > 1;
        button(&mut self.buttons, SELECT).enabled = ok;
    }
}

/// `ListPreset.func_178051_a`: the framed 32x32 icon of a preset.
fn preset_icon(c: &mut dyn Canvas, x: i32, y: i32, tex: &str) {
    let x = x + 5;
    hline(c, x - 1, x + 32, y - 1, 0xffe0_e0e0);
    hline(c, x - 1, x + 32, y + 32, 0xffa0_a0a0);
    vline(c, x - 1, y - 1, y + 32, 0xffe0_e0e0);
    vline(c, x + 32, y - 1, y + 32, 0xffa0_a0a0);
    let uv = [0.0, 0.0, 1.0, 1.0];
    c.blit(tex, x as f32, y as f32, 32.0, 32.0, uv, 0xffff_ffff);
}

impl Screen for CustomizePresets {
    fn init(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.width, ctx.height);
        self.field = TextField::new(50, 40, w - 100, 20);
        self.field.max_len = 2000;
        self.field
            .set(&self.factory.borrow().to_json(), ctx.metrics);
        self.list = ScrollList::new(w, h, 80, h - 32, 38);
        self.selected = None;
        let b = |id, x, k: &str| Button::new(id, x, h - 27, 100, 20, ctx.tr(k));
        self.buttons = vec![
            b(SELECT, w / 2 - 102, "createWorld.customize.presets.select"),
            b(CANCEL, w / 2 + 3, "gui.cancel"),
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
            preset_icon(c, x, y, &presets[i].0);
            let name = ctx.tr(&custom(&format!("preset.{}", PRESET_LIST[i].0)));
            c.text(&name, (x + 32 + 10) as f32, (y + 14) as f32, WHITE, false);
        });
        let title = ctx.tr("createWorld.customize.custom.presets.title");
        centered(c, &title, ctx.width / 2, 8, WHITE);
        let share = ctx.tr("createWorld.customize.presets.share");
        text(c, &share, 50, 30, GRAY_LABEL);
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
            Some(SELECT) => {
                *self.factory.borrow_mut() = Factory::parse(&self.field.text);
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
                let s = self.presets[i].1.clone();
                // `GuiSlot.handleMouseInput` calls `elementClicked` twice for one press.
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
