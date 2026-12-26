//! The pages Crosshair, Radar and HUD: what this client has and the original has not. The custom
//! crosshair, the custom radar, the colour of the HUD, the CS2-style buy menu.

mod backdrop;
mod color;
mod tables;

use std::collections::BTreeMap;

use cs_cvar::crosshair_code::{Crosshair, SETTINGS};

use egui::epaint::{Mesh, Shape};

use super::{
    CVarRegistry, Color32, Pos2, Rect, TextAlignment, TrackerCtx, VguiRuntime, dlg_subrect,
    draw_tracker_button_rect, paint_etched_divider,
};
use crate::ui::custom_crosshair::{self, COLORS, CUSTOM_COLOR, Opened, STYLES};
use crate::ui::custom_radar;
use crate::ui::hud_color::{self, OWN, OWN_CVARS};
use crate::ui::vgui2::{
    draw_tracker_check_button_rect, draw_tracker_combo_box_rect, draw_tracker_slider_rect,
    draw_tracker_text_entry_rect, paint_tracker_bevel_rect, paint_tracker_label_rect,
};

use backdrop::Backdrop;
use color::{Picker, Strip};

/// The cvars these pages set.
pub(super) fn cvars<'a>() -> impl Iterator<Item = &'a str> {
    let crosshair = SETTINGS.iter().map(|setting| setting.cvar);
    let radar = custom_radar::CVARS.iter().map(|(cvar, ..)| *cvar);
    let others = [
        "cl_crosshair_custom",
        "cl_radar_custom",
        "cl_buymenu_style",
        "cl_buymenu_icons",
        "cl_buymenu_background_alpha",
        "cl_mod_hud",
        "cl_touch_buttons",
        "cl_hud_color",
    ];
    let ours = others.into_iter().chain(OWN_CVARS);
    ours.chain(crosshair).chain(radar)
}

/// A place on the page: `x y width height` at 720 lines.
type Place = [f32; 4];

/// The weapon in the hand of the preview.
const AK47: u8 = 28;

/// A check button: its cvar and name.
struct Check(&'static str, &'static str, Place);

/// A sentence that says what a setting does.
struct Note(&'static str, Place);

/// A list whose lines are the values 0, 1, 2 ... of a cvar.
struct Choice {
    cvar: &'static str,
    label: &'static str,
    places: [Place; 2],
    names: &'static [&'static str],
}

/// The controls of a page.
struct Table {
    /// Where its columns begin.
    columns: &'static [f32],
    checks: &'static [Check],
    choices: &'static [Choice],
    numbers: &'static [Number],
    notes: &'static [Note],
    /// Lines across it: `x y width`.
    dividers: &'static [[f32; 3]],
}

/// A number with a slider and a field. One without a name stands beside its check button.
pub(super) struct Number {
    cvar: &'static str,
    label: &'static str,
    /// The places of its name, the slider and the field.
    row: [Place; 3],
    range: [f32; 2],
    /// The range while the sizes count in pixels.
    pixels: [f32; 2],
    decimals: usize,
}

impl Number {
    const fn pixels(self, pixels: [f32; 2]) -> Self {
        Self { pixels, ..self }
    }
}

pub(super) const fn number(
    cvar: &'static str,
    label: &'static str,
    row: [Place; 3],
    range: [f32; 2],
    decimals: usize,
) -> Number {
    Number {
        cvar,
        label,
        row,
        range,
        pixels: range,
        decimals,
    }
}

/// What these pages, and the numbers on the others, keep between two pictures.
#[derive(Default)]
pub(super) struct OwnPages {
    backdrop: Backdrop,
    picker: Picker,
    strip: Strip,
    /// The value each field was filled from, and its text.
    fields: BTreeMap<&'static str, [String; 2]>,
    /// The same for the share code.
    code: [String; 2],
    note: &'static str,
}

/// Where a page is drawn.
pub(in crate::ui) struct Canvas<'a, 'b> {
    pub(in crate::ui) ui: &'a mut egui::Ui,
    pub(in crate::ui) rt: &'a mut VguiRuntime,
    pub(in crate::ui) tc: &'a TrackerCtx<'b>,
    pub(in crate::ui) origin: Pos2,
}

impl Canvas<'_, '_> {
    pub(in crate::ui) fn at(&self, place: Place) -> Rect {
        dlg_subrect(self.origin, self.tc, place)
    }

    pub(super) fn label(&mut self, place: Place, text: &str) {
        let (at, color) = (self.at(place), self.tc.palette.base_text);
        self.text(at, text, TextAlignment::West, color);
    }

    /// One line, bright or dim.
    pub(in crate::ui) fn say(&mut self, place: Place, text: &str, bright: bool) {
        let palette = &self.tc.palette;
        let color = if bright {
            palette.base_text
        } else {
            palette.dim_text
        };
        let at = self.at(place);
        self.text(at, text, TextAlignment::West, color);
    }

    /// A line across the page: `x y width`.
    pub(in crate::ui) fn line(&self, place: [f32; 3]) {
        paint_etched_divider(self.ui.painter(), self.origin, self.tc, place);
    }

    /// A sentence, in as many lines as it needs. One line stands in the middle of its place.
    pub(super) fn note(&mut self, place: Place, text: &str) {
        let align = if place[3] <= 24.0 {
            TextAlignment::West
        } else {
            TextAlignment::NorthWest
        };
        let (at, color) = (self.at(place), self.tc.palette.dim_text);
        self.text(at, text, align, color);
    }

    fn text(&mut self, at: Rect, text: &str, align: TextAlignment, color: Color32) {
        let (painter, rt) = (self.ui.painter(), &mut *self.rt);
        paint_tracker_label_rect(
            painter, rt, self.tc, at, text, "Default", align, color, true, true,
        );
    }

    fn check(&mut self, cvars: &mut CVarRegistry, &Check(cvar, label, place): &Check) {
        let (mut on, at) = (cvars.get_bool(cvar), self.at(place));
        let (ui, rt) = (&mut *self.ui, &mut *self.rt);
        if draw_tracker_check_button_rect(ui, rt, self.tc, cvar, at, &mut on, label, true) {
            cvars.set(cvar, if on { "1" } else { "0" });
        }
    }

    /// Gives whether another line was chosen.
    pub(in crate::ui) fn list(
        &mut self,
        id: &str,
        [label, list]: [Place; 2],
        text: &str,
        names: &[String],
        chosen: &mut usize,
        enabled: bool,
    ) -> bool {
        self.say(label, text, enabled);
        let at = self.at(list);
        let (ui, rt) = (&mut *self.ui, &mut *self.rt);
        draw_tracker_combo_box_rect(ui, rt, self.tc, id, at, names, chosen, enabled)
    }

    fn button(&mut self, id: &str, place: Place, label: &str) -> bool {
        let (at, align) = (self.at(place), TextAlignment::West);
        let (ui, rt) = (&mut *self.ui, &mut *self.rt);
        draw_tracker_button_rect(ui, rt, self.tc, id, at, label, align, false, true).clicked()
    }
}

/// The order of TAB: down one column after the other.
fn walk(table: &Table, others: &[(&'static str, Place)]) -> Vec<(String, i32)> {
    let mut stops: Vec<(String, Place)> = Vec::new();
    stops.extend(table.checks.iter().map(|c| (c.0.to_string(), c.2)));
    let lists = table.choices.iter().map(|c| (c.cvar, c.places[1]));
    let lists = lists.chain(others.iter().copied());
    stops.extend(lists.map(|(id, place)| (id.to_string(), place)));
    for n in table.numbers {
        stops.push((n.cvar.to_string(), n.row[1]));
        stops.push((field_of(n.cvar), n.row[2]));
    }
    let column = |x: f32| table.columns.iter().filter(|start| **start <= x).count();
    // Controls of one row differ by a few lines.
    let row = |y: f32| (y / 12.0).round() as i32;
    stops.sort_by(|(_, [x, y, ..]), (_, [other_x, other_y, ..])| {
        let first = (column(*x), row(*y)).cmp(&(column(*other_x), row(*other_y)));
        first.then(x.total_cmp(other_x))
    });
    let ids = stops.into_iter().map(|(id, _)| id);
    ids.zip(1..).collect()
}

/// The id of the field beside the slider of a number.
fn field_of(cvar: &str) -> String {
    format!("{cvar}_field")
}

impl OwnPages {
    /// To call when the page turns.
    pub(super) fn close(&mut self) {
        self.fields.clear();
        self.backdrop.close();
        self.strip.close();
    }

    /// Draws a table. `others` are the controls of the page that it does not have.
    fn table(
        &mut self,
        on: &mut Canvas<'_, '_>,
        cvars: &mut CVarRegistry,
        table: &Table,
        others: &[(&'static str, Place)],
    ) {
        if let Some(focus) = on.tc.focus {
            let places = walk(table, others);
            focus.borrow_mut().page_layout(places, None);
        }
        for divider in table.dividers {
            paint_etched_divider(on.ui.painter(), on.origin, on.tc, *divider);
        }
        for Note(text, place) in table.notes {
            on.note(*place, text);
        }
        for check in table.checks {
            on.check(cvars, check);
        }
        for number in table.numbers {
            self.number(on, cvars, number);
        }
        for c in table.choices {
            let names: Vec<String> = c.names.iter().map(|name| name.to_string()).collect();
            let mut at = if SETTINGS.iter().any(|s| s.cvar == c.cvar) {
                Crosshair::from_cvars(cvars).get(c.cvar) as usize
            } else {
                (cvars.get_i32(c.cvar).max(0) as usize).min(names.len() - 1)
            };
            if on.list(c.cvar, c.places, c.label, &names, &mut at, true) {
                cvars.set(c.cvar, at.to_string());
            }
        }
    }

    pub(super) fn show_crosshair(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry) {
        self.table(on, cvars, &tables::CROSSHAIR, &tables::CROSSHAIR_OTHERS);

        let height = on.tc.ctx.content_rect().height();
        let crosshair = Crosshair::from_cvars(cvars);
        let mut at = usize::from(crosshair.sizes(height).in_pixels);
        let names = ["Units of CS:GO", "Pixels, as in CS2"].map(String::from);
        let text = "Sizes count in";
        if on.list("opt_x_units", tables::UNITS, text, &names, &mut at, true) {
            let custom = cvars.get_str("cl_crosshair_custom").to_owned();
            crosshair.recounted(at == 1, height).apply(cvars);
            cvars.set("cl_crosshair_custom", custom);
        }

        let names = self.backdrop.names(on.tc.vfs);
        let at = &mut self.backdrop.at;
        on.list("opt_x_view", tables::VIEW, "View", &names, at, true);
        let mut names: Vec<String> = COLORS.iter().map(|(name, _)| name.to_string()).collect();
        names.push("Custom".into());
        let color = cvars.get_i32("cl_crosshaircolor");
        let mut at = if (0..=CUSTOM_COLOR).contains(&color) {
            color as usize
        } else {
            1
        };
        if on.list("opt_x_color", tables::COLOR, "Color", &names, &mut at, true) {
            cvars.set("cl_crosshaircolor", at.to_string());
        }

        let at = on.at(tables::PREVIEW);
        let points = on.tc.ctx.pixels_per_point();
        let size = [at.width(), at.height()].map(|v| (v * points).round().max(1.0) as u32);
        let view = self.backdrop.picture(on.tc.ctx, on.tc.vfs, size);
        paint_preview(on.ui, on.tc, at, cvars, view.map(egui::TextureHandle::id));
        self.share_code(on, cvars);
    }

    pub(super) fn show_radar(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry) {
        self.table(on, cvars, &tables::RADAR, &[]);
    }

    /// `touch`: this is the client in the browser.
    pub(super) fn show_hud(
        &mut self,
        on: &mut Canvas<'_, '_>,
        cvars: &mut CVarRegistry,
        touch: bool,
    ) {
        let others = [
            ("opt_x_hud", tables::HUD_COLOR[1]),
            (tables::TOUCH.0, tables::TOUCH.2),
        ];
        self.table(on, cvars, &tables::HUD, &others);
        if touch {
            on.check(cvars, &tables::TOUCH);
            on.note(tables::TOUCH_NOTE.1, tables::TOUCH_NOTE.0);
        }
        on.label(tables::OWN_LABEL, "Own color");
        let (field, bar) = (on.at(tables::FIELD), on.at(tables::BAR));
        self.picker.show(on.ui, on.tc, cvars, field, bar);
        let strip = on.at(tables::STRIP);
        self.strip.show(on.ui, on.tc, cvars, strip);

        let names: Vec<String> = hud_color::names().map(String::from).collect();
        let color = usize::try_from(cvars.get_i32("cl_hud_color")).unwrap_or(0);
        let mut at = if color < names.len() { color } else { 0 };
        let places = tables::HUD_COLOR;
        if on.list("opt_x_hud", places, "HUD color", &names, &mut at, true) {
            cvars.set("cl_hud_color", at.to_string());
        }
    }

    pub(super) fn number(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry, n: &Number) {
        if !n.label.is_empty() {
            on.label(n.row[0], n.label);
        }
        let [slider, field] = [n.row[1], n.row[2]].map(|place| on.at(place));
        let (ui, rt, tc) = (&mut *on.ui, &mut *on.rt, on.tc);
        let in_pixels = cvars.get_i32("cl_crosshair_screen_height") != 0;
        let [min, max] = if in_pixels { n.pixels } else { n.range };
        let text = |v: f32| format!("{v:.*}", n.decimals);
        let mut value = cvars.get_f32(n.cvar);
        let mut changed =
            draw_tracker_slider_rect(ui, rt, tc, n.cvar, slider, &mut value, min, max, "", "");
        let [filled_from, typed] = self.fields.entry(n.cvar).or_default();
        if *filled_from != text(value) {
            *filled_from = text(value);
            typed.clone_from(filled_from);
        }
        let id = field_of(n.cvar);
        if draw_tracker_text_entry_rect(ui, rt, tc, &id, field, typed, false, false, true)
            && let Ok(v) = typed.trim().parse::<f32>()
            && v.is_finite()
        {
            value = v.clamp(min, max);
            *filled_from = text(value);
            // More digits would not bring it back; a number too small may only be unfinished.
            if v > max || v < min.min(0.0) {
                typed.clone_from(filled_from);
            }
            changed = true;
        }
        if changed {
            cvars.set(n.cvar, text(value));
            if n.cvar.starts_with("cl_crosshaircolor_") {
                cvars.set("cl_crosshaircolor", CUSTOM_COLOR.to_string());
            }
            if OWN_CVARS.contains(&n.cvar) {
                cvars.set("cl_hud_color", OWN.to_string());
            }
        }
    }

    /// The field has the code of the crosshair until another one is written into it.
    fn share_code(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry) {
        let current = Crosshair::from_cvars(cvars).encode();
        let [filled_from, typed] = &mut self.code;
        if *filled_from != current {
            typed.clone_from(&current);
            filled_from.clone_from(&current);
            self.note = "";
        }
        on.label(tables::CODE_LABEL, "Share code");
        let (field, id) = (on.at(tables::CODE), "opt_x_code");
        let (ui, rt) = (&mut *on.ui, &mut *on.rt);
        if draw_tracker_text_entry_rect(ui, rt, on.tc, id, field, typed, false, false, true) {
            self.note = "";
        }
        if on.button("opt_x_use", tables::CODE_USE, "Use code") {
            match Crosshair::decode(typed) {
                Ok(crosshair) => {
                    crosshair.apply(cvars);
                    *filled_from = Crosshair::from_cvars(cvars).encode();
                    typed.clone_from(filled_from);
                    self.note = "The crosshair of the code is set.";
                }
                Err(error) => self.note = error.text(),
            }
        }
        if on.button("opt_x_copy", tables::CODE_COPY, "Copy") {
            on.tc.ctx.copy_text(current);
            self.note = "The code of this crosshair is copied.";
        }
        on.note(tables::CODE_NOTE, self.note);
    }
}

/// The crosshair in the size it has in the game, before a map or a sky and a wall.
fn paint_preview(
    ui: &egui::Ui,
    tc: &TrackerCtx<'_>,
    at: Rect,
    cvars: &CVarRegistry,
    view: Option<egui::TextureId>,
) {
    let painter = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
    if let Some(view) = view {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(view, at, whole, Color32::WHITE);
    } else {
        paint_sky_and_wall(&painter, at);
    }
    let mut opened = Opened::at_rest(AK47);
    let (moving, firing) = custom_crosshair::opens(cvars.get_i32("cl_crosshairstyle"));
    if moving || firing {
        // A short burst every two seconds.
        let time = (ui.input(|i| i.time) % 2.0) as f32;
        opened.spread += 14.0 * (time * 5.0).min(1.0 - (time - 0.4).max(0.0) * 2.0).max(0.0);
        ui.ctx().request_repaint();
    }
    custom_crosshair::paint(
        &painter,
        &Crosshair::from_cvars(cvars),
        at.center(),
        tc.ctx.content_rect().height(),
        opened,
        false,
    );
    paint_tracker_bevel_rect(&painter, at, false, tc.palette);
}

fn paint_sky_and_wall(painter: &egui::Painter, at: Rect) {
    let mut mesh = Mesh::default();
    for (y, color) in [
        (at.top(), Color32::from_rgb(92, 116, 146)),
        (at.center().y, Color32::from_rgb(158, 164, 160)),
        (at.center().y, Color32::from_rgb(142, 118, 80)),
        (at.bottom(), Color32::from_rgb(86, 70, 48)),
    ] {
        mesh.colored_vertex(Pos2::new(at.left(), y), color);
        mesh.colored_vertex(Pos2::new(at.right(), y), color);
    }
    for i in [0, 4] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use egui::Vec2;

    use super::*;
    use crate::ui::options::{OptionsRenderCtx, OptionsTab, OptionsUi};
    use crate::ui::vgui_theme::VguiPalette;

    struct Dialog {
        ctx: egui::Context,
        opts: OptionsUi,
        rt: VguiRuntime,
        cvars: CVarRegistry,
        copied: Vec<String>,
    }

    impl Dialog {
        fn new(tab: OptionsTab) -> Self {
            let mut dialog = Self {
                ctx: egui::Context::default(),
                opts: OptionsUi {
                    open: true,
                    tab,
                    ..OptionsUi::default()
                },
                rt: VguiRuntime::new(),
                cvars: CVarRegistry::new_with_defaults(),
                copied: Vec::new(),
            };
            dialog.frame(Vec::new());
            dialog
        }

        /// The settings as the dialog shows them.
        fn shown(&self) -> &CVarRegistry {
            &self.opts.draft.as_ref().unwrap().cvars
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(raw, |ui| {
                let o = OptionsRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                };
                self.opts.show(ui.ctx(), &mut self.rt, &mut self.cvars, &o);
            });
            for command in out.platform_output.commands.drain(..) {
                if let egui::OutputCommand::CopyText(text) = command {
                    self.copied.push(text);
                }
            }
            out.textures_delta.clear();
        }

        /// Clicks into a place, `part` of its width from the left.
        fn click(&mut self, [x, y, w, h]: Place, part: f32) {
            let pos = self.opts.page_min + Vec2::new(x + w * part, y + h * 0.4);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(Vec::new());
        }

        fn press(&mut self, key: egui::Key) {
            for pressed in [true, false] {
                self.frame(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            self.frame(Vec::new());
        }

        /// Puts a text in the place of what a field has.
        fn paste(&mut self, field: Place, text: &str) {
            self.click(field, 0.5);
            self.click(field, 0.5);
            self.frame(vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]);
            self.frame(vec![egui::Event::Paste(text.into())]);
        }
    }

    type Named = (&'static str, Place);

    /// The pages with their tables and what each has besides.
    fn pages() -> [(OptionsTab, &'static Table, Vec<Named>); 3] {
        use tables::*;
        let mut crosshair = vec![
            ("preview", PREVIEW),
            ("code label", CODE_LABEL),
            ("code", CODE),
            ("use", CODE_USE),
            ("copy", CODE_COPY),
            ("code note", CODE_NOTE),
        ];
        for (name, list) in [("units", UNITS), ("view", VIEW), ("color", COLOR)] {
            crosshair.extend(list.map(|place| (name, place)));
        }
        let mut hud = vec![
            ("own", OWN_LABEL),
            ("field", FIELD),
            ("bar", BAR),
            ("strip", STRIP),
            ("touch", TOUCH.2),
            ("touch note", TOUCH_NOTE.1),
        ];
        hud.extend(HUD_COLOR.map(|place| ("color", place)));
        [
            (OptionsTab::Crosshair, &CROSSHAIR, crosshair),
            (OptionsTab::Radar, &RADAR, Vec::new()),
            (OptionsTab::Hud, &HUD, hud),
        ]
    }

    #[test]
    fn everything_has_its_own_place_on_the_page() {
        let rect = |[x, y, w, h]: Place| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let page = Rect::from_min_size(Pos2::ZERO, Vec2::new(790.0, 352.0));
        for (_, table, mut places) in pages() {
            places.extend(table.checks.iter().map(|c| (c.1, c.2)));
            places.extend(table.notes.iter().map(|n| (n.0, n.1)));
            let lists = table.choices.iter();
            places.extend(lists.flat_map(|c| c.places.map(|place| (c.cvar, place))));
            let lines = table.dividers.iter();
            places.extend(lines.map(|[x, y, w]| ("divider", [*x, *y, *w, 2.0])));
            for n in table.numbers {
                let skip = usize::from(n.label.is_empty());
                places.extend(n.row[skip..].iter().map(|place| (n.cvar, *place)));
            }
            for (i, (name, place)) in places.iter().enumerate() {
                assert!(page.contains_rect(rect(*place)), "{name}");
                for (other, second) in &places[i + 1..] {
                    let both = rect(*place).intersect(rect(*second));
                    assert!(!both.is_positive(), "{name} and {other}");
                }
            }
        }
    }

    #[test]
    fn the_controls_set_their_cvars_and_cancel_takes_them_back() {
        let mut dialog = Dialog::new(OptionsTab::Crosshair);
        for (tab, table, _) in pages() {
            dialog.opts.tab = tab;
            dialog.frame(Vec::new());
            for Check(cvar, _, place) in table.checks {
                let before = dialog.shown().get_bool(cvar);
                dialog.click(*place, 0.1);
                assert_eq!(dialog.shown().get_bool(cvar), !before, "{cvar}");
            }
            for n in table.numbers {
                dialog.click(n.row[1], 0.99);
                let [_, max] = n.range;
                let value = dialog.shown().get_f32(n.cvar);
                assert!((value - max).abs() <= max * 0.05, "{} {value}", n.cvar);
            }
        }
        assert_eq!(dialog.shown().get_i32("cl_crosshaircolor"), CUSTOM_COLOR);
        assert_eq!(dialog.shown().get_i32("cl_hud_color"), OWN);
        dialog.opts.cancel_and_close(&mut dialog.cvars);
        let fresh = CVarRegistry::new_with_defaults();
        for cvar in cvars() {
            assert_eq!(dialog.cvars.get_str(cvar), fresh.get_str(cvar), "{cvar}");
        }

        dialog.opts.open = true;
        dialog.opts.tab = OptionsTab::Radar;
        dialog.frame(Vec::new());
        let Check(cvar, _, place) = tables::RADAR.checks[0];
        dialog.click(place, 0.1);
        let shown = dialog.shown().get_bool(cvar);
        assert_ne!(dialog.cvars.get_bool(cvar), shown);
        dialog.opts.apply_changes(&mut dialog.cvars);
        assert_eq!(dialog.cvars.get_bool(cvar), shown);
    }

    /// The buttons for touch screens are only in the browser.
    #[test]
    fn a_switch_of_the_browser_is_only_there() {
        let mut dialog = Dialog::new(OptionsTab::Hud);
        let Check(cvar, _, place) = tables::TOUCH;
        dialog.click(place, 0.1);
        assert!(dialog.shown().get_bool(cvar));
        dialog.opts.features.browser = true;
        dialog.click(place, 0.1);
        assert!(!dialog.shown().get_bool(cvar));
    }

    /// TAB goes down the first column, then down the next one.
    #[test]
    fn tab_walks_the_columns() {
        let mut dialog = Dialog::new(OptionsTab::Crosshair);
        let stops = walk(&tables::CROSSHAIR, &tables::CROSSHAIR_OTHERS);
        let first: Vec<&str> = stops[..5].iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            first,
            [
                "cl_crosshair_custom",
                "cl_crosshairstyle",
                "opt_x_units",
                "cl_crosshairsize",
                "cl_crosshairsize_field",
            ]
        );
        assert_eq!(stops.last().unwrap().0, "opt_x_copy");
        dialog.frame(Vec::new());
        for (id, _) in &stops {
            assert!(dialog.opts.focus.stands_on(id), "{id}");
            dialog.press(egui::Key::Tab);
        }
    }

    /// The place of a row of an open list.
    fn list_row([_, [x, y, w, h]]: [Place; 2], row: usize) -> Place {
        [x, y + h + 1.0 + 22.0 * row as f32, w - 20.0, 22.0]
    }

    #[test]
    fn the_colours_of_teammates_are_chosen_from_a_list() {
        let mut dialog = Dialog::new(OptionsTab::Radar);
        let choice = &tables::RADAR.choices[0];
        assert_eq!(dialog.shown().get_i32(choice.cvar), 1);
        for (row, wanted) in [(2, 2), (0, 0), (1, 1)] {
            dialog.click(choice.places[1], 0.5);
            dialog.click(list_row(choice.places, row), 0.3);
            assert_eq!(dialog.shown().get_i32(choice.cvar), wanted);
        }
    }

    #[test]
    fn a_field_shows_the_number_that_counts() {
        let mut dialog = Dialog::new(OptionsTab::Crosshair);
        let length = &tables::CROSSHAIR.numbers[0];
        dialog.paste(length.row[2], "99");
        assert_eq!(dialog.shown().get_str(length.cvar), "15.0");
        assert_eq!(dialog.opts.own.fields[length.cvar][1], "15.0");
    }

    #[test]
    fn a_colour_of_the_hud_is_chosen_and_picked() {
        let mut dialog = Dialog::new(OptionsTab::Hud);
        let own = |dialog: &Dialog| OWN_CVARS.map(|cvar| dialog.shown().get_i32(cvar));
        // The third line of the open list.
        dialog.click(tables::HUD_COLOR[1], 0.5);
        dialog.click(list_row(tables::HUD_COLOR, 2), 0.3);
        assert_eq!(dialog.shown().get_i32("cl_hud_color"), 2);
        assert_eq!(own(&dialog), [255, 160, 0]);

        // Two thirds to the right is blue; `click` hits 0.4 of the height.
        dialog.click(tables::FIELD, 2.0 / 3.0);
        assert_eq!(dialog.shown().get_i32("cl_hud_color"), OWN);
        let [r, g, b] = own(&dialog);
        assert!((r - 102).abs() < 5 && (g - 102).abs() < 5, "{r} {g} {b}");
        assert_eq!(b, 255);
        dialog.click(tables::BAR, 0.5);
        let [r, _, b] = own(&dialog);
        assert!((b - 153).abs() < 5 && (r * 5 - b * 2).abs() < 9, "{r} {b}");

        // Black does not forget what was picked.
        for cvar in OWN_CVARS {
            dialog.opts.draft_mut().unwrap().set(cvar, "0");
        }
        dialog.frame(Vec::new());
        let [x, y, w, _] = tables::BAR;
        dialog.click([x, y, w, 2.0], 0.5);
        let [r, g, b] = own(&dialog);
        assert!(
            (r - 102).abs() < 9 && (g - 102).abs() < 9 && b > 245,
            "{r} {g} {b}"
        );

        // A value that is none is shown as the original colour.
        dialog.opts.draft_mut().unwrap().set("cl_hud_color", "77");
        dialog.frame(Vec::new());
        assert_eq!(dialog.shown().get_str("cl_hud_color"), "77");
    }

    #[test]
    fn changing_the_units_keeps_the_size() {
        let mut dialog = Dialog::new(OptionsTab::Crosshair);
        let sizes = |dialog: &Dialog| {
            let sizes = Crosshair::from_cvars(dialog.shown()).sizes(720.0);
            [sizes.length, sizes.thickness, sizes.distance]
        };
        let before = sizes(&dialog);
        dialog.click(tables::UNITS[1], 0.5);
        // The second line of the open list.
        dialog.click(list_row(tables::UNITS, 1), 0.3);
        assert_eq!(dialog.shown().get_i32("cl_crosshair_screen_height"), 720);
        assert_eq!(sizes(&dialog), before);
        assert!(!dialog.shown().get_bool("cl_crosshair_custom"));
    }

    #[test]
    fn a_share_code_is_pasted_and_copied() {
        let mut dialog = Dialog::new(OptionsTab::Crosshair);
        dialog.click(tables::CODE_COPY, 0.5);
        let own = Crosshair::from_cvars(dialog.shown()).encode();
        assert!(own.starts_with("CS16-"));
        assert_eq!(dialog.copied, [own.as_str()]);

        let page = |dialog: &Dialog| dialog.opts.own.code[1].clone();
        assert_eq!(page(&dialog), own);
        for (code, size) in [
            ("CSGO-nonsense", "5"),
            ("CSGO-Cn37R-YE7vo-pLCAL-aURmZ-z6zkG", "4.6"),
            (own.as_str(), "5"),
        ] {
            dialog.paste(tables::CODE, code);
            assert_eq!(page(&dialog), code);
            dialog.click(tables::CODE_USE, 0.5);
            assert_eq!(
                dialog.shown().get_f32("cl_crosshairsize").to_string(),
                size,
                "{code}"
            );
            assert!(!dialog.opts.own.note.is_empty());
        }
        assert!(dialog.shown().get_bool("cl_crosshair_custom"));
    }
}
