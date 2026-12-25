//! A window or a page of the menu as its layout file has it.

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::{
    AutoResize, ControlKind, PinCorner, TextAlignment, VguiControlSpec, VguiResDocument,
};
use egui::{Color32, Pos2, Rect, Vec2};

use super::border::{TrackerBorder, paint_tracker_border};
use super::button::{
    draw_tracker_button_rect, draw_tracker_check_button_rect, draw_tracker_icon_button_rect,
    draw_tracker_radio_button_rect, draw_tracker_toggle_button_rect,
};
use super::combo::{ComboRows, draw_tracker_combo_box_with_rows};
use super::controls::{TrackerCtx, draw_tracker_text_entry_rect, paint_tracker_label_rect};
use super::runtime::VguiRuntime;
use super::slider::draw_tracker_slider_rect;

/// The text of a token, or `fallback` where no file has it.
pub fn localized(loc: Option<&LocalizationTable>, token: &str, fallback: &str) -> String {
    let text = loc.map_or("", |loc| loc.resolve(token));
    if text.is_empty() || text.starts_with('#') {
        fallback.to_string()
    } else {
        text.to_string()
    }
}

/// The controls of a layout file. Each has a place `[x, y, w, h]` and a text of its own for a game
/// folder without the file.
pub struct TrackerForm<'a> {
    pub tc: TrackerCtx<'a>,
    pub loc: Option<&'a LocalizationTable>,
    doc: Option<VguiResDocument>,
    /// The window or the page.
    area: Rect,
    /// How much larger it is than its layout file has it.
    grown: Vec2,
}

impl<'a> TrackerForm<'a> {
    /// Tells the window's keyboard about the order of the controls, too.
    pub fn new(
        rt: &VguiRuntime,
        tc: &TrackerCtx<'a>,
        loc: Option<&'a LocalizationTable>,
        file: &str,
        area: Rect,
    ) -> Self {
        let doc = rt.doc(file).cloned();
        if let (Some(doc), Some(focus)) = (&doc, tc.focus) {
            let name = |c: &VguiControlSpec| c.field_name.clone();
            let places = doc.controls.iter().map(|c| (name(c), c.tab_position));
            // A check box may say it too.
            let default = |kind: ControlKind| {
                let is = |c: &&VguiControlSpec| c.default_button && c.visible && c.kind == kind;
                doc.controls.iter().rfind(is).map(name)
            };
            let mut focus = focus.borrow_mut();
            focus.page_layout(places.collect(), default(ControlKind::Button));
            focus.quiet_default(default(ControlKind::CheckButton));
        }
        Self {
            tc: *tc,
            loc,
            doc,
            area,
            grown: Vec2::ZERO,
        }
    }

    /// The form of a window or a page that its layout file has with this size, but the player may
    /// make larger. Its controls keep to their corners.
    pub fn grown_from(mut self, [w, h]: [f32; 2]) -> Self {
        self.grown = self.area.size() - Vec2::new(self.tc.t(w), self.tc.t(h));
        self
    }

    fn spec(&self, field: &str) -> Option<&VguiControlSpec> {
        self.doc.as_ref()?.find(field)
    }

    /// The place `[x, y, w, h]` of a layout file on the screen.
    pub fn at(&self, place: [f32; 4]) -> Rect {
        let [x, y, w, h] = place.map(|n| self.tc.t(n));
        Rect::from_min_size(self.area.min + Vec2::new(x, y), Vec2::new(w, h))
    }

    /// The place of a control.
    pub fn rect(&self, field: &str, or: [f32; 4]) -> Rect {
        let Some(spec) = self.spec(field) else {
            return self.at(or);
        };
        let size = self.area.size() / self.tc.scale;
        let pick = |given: bool, value: f32, or: f32| if given { value } else { or };
        let x = spec.xpos.resolve_pos(0.0, size.x, 1.0);
        let y = spec.ypos.resolve_pos(0.0, size.y, 1.0);
        let w = pick(
            spec.wide_specified,
            spec.wide.resolve_size(0.0, size.x, 1.0),
            or[2],
        );
        let h = pick(
            spec.tall_specified,
            spec.tall.resolve_size(0.0, size.y, 1.0),
            or[3],
        );
        self.follow(spec, self.at([x, y, w, h]))
    }

    /// `Panel::OnSizeChanged` for a control that keeps to a corner or grows with its parent.
    fn follow(&self, spec: &VguiControlSpec, place: Rect) -> Rect {
        let Vec2 { x, y } = self.grown;
        let (right, down) = match spec.pin_corner {
            PinCorner::TopLeft => (0.0, 0.0),
            PinCorner::TopRight => (x, 0.0),
            PinCorner::BottomLeft => (0.0, y),
            PinCorner::BottomRight => (x, y),
        };
        let (wider, taller) = match spec.auto_resize {
            AutoResize::None => (0.0, 0.0),
            AutoResize::Right => (x, 0.0),
            AutoResize::Down => (0.0, y),
            AutoResize::DownAndRight => (x, y),
        };
        let place = place.translate(Vec2::new(right, down));
        Rect::from_min_size(place.min, place.size() + Vec2::new(wider, taller))
    }

    /// The text of a control. `token` is for a file that has none.
    pub fn text(&self, field: &str, token: &str) -> String {
        let own = self.spec(field).map(|s| s.label_text.as_str());
        let token = own.filter(|text| !text.is_empty()).unwrap_or(token);
        localized(self.loc, token, token)
    }

    /// Whether the file shows a control. Without the file it is there.
    pub fn visible(&self, field: &str) -> bool {
        self.spec(field).is_none_or(|s| s.visible)
    }

    /// The colour of a label (0x1004d640): bright while the control it stands for has the keyboard.
    fn label_color(&self, field: &str) -> Color32 {
        let palette = &self.tc.palette;
        let Some(spec) = self.spec(field) else {
            return palette.base_text;
        };
        let focused = |id: &str| self.tc.focus.is_some_and(|f| f.borrow().stands_on(id));
        if !spec.associate.is_empty() && focused(&spec.associate) {
            palette.bright_control_text
        } else if spec.dull_text {
            palette.dim_text
        } else if spec.bright_text {
            palette.bright_control_text
        } else {
            palette.base_text
        }
    }

    pub fn label(
        &self,
        ui: &egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        token: &str,
        or: [f32; 4],
    ) {
        if self.visible(field) {
            let text = self.text(field, token);
            self.label_with(ui, rt, field, &text, or);
        }
    }

    /// A label with a text of the program.
    pub fn label_with(
        &self,
        ui: &egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        text: &str,
        or: [f32; 4],
    ) {
        let align = self.spec(field).map(|s| s.text_alignment);
        let align = align.unwrap_or(TextAlignment::West);
        self.label_aligned(ui, rt, field, text, or, align);
    }

    /// A label whose text stands elsewhere than the file says.
    pub fn label_aligned(
        &self,
        ui: &egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        text: &str,
        or: [f32; 4],
        align: TextAlignment,
    ) {
        let spec = self.spec(field);
        // The text is placed in what the window shows of the label (0x1004dd50).
        let place = self.rect(field, or).intersect(self.area);
        paint_tracker_label_rect(
            ui.painter(),
            rt,
            &self.tc,
            place,
            text,
            spec.map_or("Default", |s| s.font.as_str()),
            align,
            self.label_color(field),
            spec.is_some_and(|s| s.wrap),
            true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn check(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        token: &str,
        or: [f32; 4],
        checked: &mut bool,
        enabled: bool,
    ) -> bool {
        let text = self.text(field, token);
        let rect = self.rect(field, or);
        draw_tracker_check_button_rect(ui, rt, &self.tc, field, rect, checked, &text, enabled)
    }

    /// Gives whether it is chosen now.
    #[allow(clippy::too_many_arguments)]
    pub fn radio(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        token: &str,
        or: [f32; 4],
        chosen: bool,
    ) -> bool {
        let text = self.text(field, token);
        let rect = self.rect(field, or);
        draw_tracker_radio_button_rect(ui, rt, &self.tc, field, rect, chosen, &text, true)
    }

    pub fn combo(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        or: [f32; 4],
        rows: &ComboRows<'_>,
        selected: &mut usize,
    ) -> bool {
        let rect = self.rect(field, or);
        draw_tracker_combo_box_with_rows(ui, rt, &self.tc, field, rect, rows, selected)
    }

    /// A slider with the texts of the file below its ends, or with its range.
    #[allow(clippy::too_many_arguments)]
    pub fn slider(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        or: [f32; 4],
        value: &mut f32,
        [min, max]: [f32; 2],
        texts: [&str; 2],
    ) -> bool {
        let spec = self.spec(field);
        let own = spec.map_or(["", ""], |s| [s.left_text.as_str(), s.right_text.as_str()]);
        let text = |i: usize| {
            let token = if own[i].is_empty() { texts[i] } else { own[i] };
            localized(self.loc, token, token)
        };
        let (left, right) = (text(0), text(1));
        let rect = self.rect(field, or);
        draw_tracker_slider_rect(
            ui, rt, &self.tc, field, rect, value, min, max, &left, &right,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn entry(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        or: [f32; 4],
        text: &mut String,
        password: bool,
        numbers: bool,
    ) -> bool {
        let rect = self.rect(field, or);
        draw_tracker_text_entry_rect(ui, rt, &self.tc, field, rect, text, password, numbers, true)
    }

    pub fn button(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        token: &str,
        or: [f32; 4],
        enabled: bool,
    ) -> bool {
        let text = self.text(field, token);
        self.button_with(ui, rt, field, &text, or, enabled)
    }

    /// A button with a text of the program.
    pub fn button_with(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        text: &str,
        or: [f32; 4],
        enabled: bool,
    ) -> bool {
        let align = (self.spec(field)).map_or(TextAlignment::West, |s| s.text_alignment);
        let rect = self.rect(field, or);
        draw_tracker_button_rect(ui, rt, &self.tc, field, rect, text, align, false, enabled)
            .clicked()
    }

    /// A button that stays pressed in.
    pub fn toggle(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        token: &str,
        or: [f32; 4],
        on: &mut bool,
    ) -> bool {
        let text = self.text(field, token);
        let align = (self.spec(field)).map_or(TextAlignment::West, |s| s.text_alignment);
        let rect = self.rect(field, or);
        draw_tracker_toggle_button_rect(ui, rt, &self.tc, field, rect, on, &text, align)
    }

    /// A button with a picture instead of a text.
    pub fn icon_button(
        &self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        field: &str,
        icon: &str,
        or: [f32; 4],
    ) -> bool {
        let rect = self.rect(field, or);
        draw_tracker_icon_button_rect(ui, rt, &self.tc, field, rect, icon)
    }

    /// A line across the window (`Divider`, 0x10083e10).
    pub fn divider(&self, ui: &egui::Ui, rt: &VguiRuntime, field: &str, or: [f32; 4]) {
        let line = TrackerBorder::ButtonDepressed;
        let place = self.rect(field, or);
        paint_tracker_border(ui.painter(), rt, &self.tc, line, place, None);
    }

    /// The picture of an `ImagePanel`, as large as the file says.
    pub fn picture(&self, ui: &egui::Ui, rt: &mut VguiRuntime, field: &str, or: [f32; 4]) {
        let Some(name) = self.spec(field).map(|s| s.image.trim()) else {
            return;
        };
        let known = [".tga", ".bmp", ".png"];
        let ends = |end: &&str| name.to_ascii_lowercase().ends_with(end);
        let file = if known.iter().any(ends) {
            name.to_string()
        } else {
            format!("{name}.tga")
        };
        if let Some(texture) = rt.ensure_texture(self.tc.ctx, self.tc.vfs, &file) {
            let all = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let place = self.rect(field, or);
            ui.painter().image(texture.id(), place, all, Color32::WHITE);
        }
    }

    /// The upper left corner.
    pub fn min(&self) -> Pos2 {
        self.area.min
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::ui::vgui_theme::VguiPalette;
    use crate::ui::vgui2::WindowFocus;

    /// "EnableBotsCheck" of New game says that it is the default, too.
    #[test]
    fn enter_presses_only_a_button_of_the_file() {
        let control = |kind: &str, name: &str| {
            format!(
                r#""{name}" {{ "ControlName" "{kind}" "fieldName" "{name}" "tabPosition" "1" "Default" "1" }}"#
            )
        };
        let page = |controls: &str| format!(r#""Resource/Page.res" {{ {controls} }}"#).into_bytes();
        let check = control("CheckButton", "Bots");
        let both = format!("{check} {}", control("Button", "Go"));
        let vfs = cs_vfs::Vfs::from_memory([
            ("resource/check.res".to_string(), page(&check)),
            ("resource/both.res".to_string(), page(&both)),
        ]);
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        for (file, enter) in [("check", None), ("both", Some("Go"))] {
            let file = format!("resource/{file}.res");
            rt.load_res(&vfs, &file);
            let focus = RefCell::new(WindowFocus::default());
            focus.borrow_mut().begin(&ctx, (0, 0), &[]);
            let tc = TrackerCtx {
                ctx: &ctx,
                vfs: Some(&vfs),
                palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                screen_h: 720,
                scale: 1.0,
                focus: Some(&focus),
            };
            let form = TrackerForm::new(&rt, &tc, None, &file, Rect::ZERO);
            assert!(form.visible("Bots"));
            assert_eq!(focus.borrow().default_button(), enter, "{file}");
        }
    }
}
