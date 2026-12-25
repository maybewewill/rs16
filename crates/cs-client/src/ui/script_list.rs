//! The options of a settings script (`user.scr`, `settings.scr`) one below the other, as the
//! original's `CPanelListPanel` has them.

use std::collections::BTreeMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{ScrOption, ScrOptionKind, SettingsScript};
use cs_cvar::CVarRegistry;
use egui::{Pos2, Rect, Sense, Vec2};

use crate::ui::vgui_theme::VguiPalette;
use crate::ui::vgui2::{
    ScrollRange, TrackerBorder, TrackerCtx, VguiRuntime, draw_tracker_check_button_rect,
    draw_tracker_combo_box_with_rows, draw_tracker_scroll_bar_by, draw_tracker_text_entry_rect,
    localized, paint_tracker_border, paint_tracker_label_rect, tracker_border_inside,
    wheel_notches,
};

/// Where the parts of an option stand in its row (0x1003c380). The numbers are pixels of the
/// screen, not of the layout files.
struct Row {
    all: Rect,
    prompt: Rect,
    control: Rect,
}

impl Row {
    fn new(tc: &TrackerCtx<'_>, row: Rect) -> Self {
        let half = (row.width() * 0.5).floor();
        let tall = row.height() - 8.0;
        let top = row.top() + 4.0;
        let part = |x: f32, wide: f32| {
            Rect::from_min_size(Pos2::new(row.left() + x, top), Vec2::new(wide, tall))
        };
        let mut prompt = part(0.0, half + 20.0);
        prompt.min.x += tc.t(5.0);
        Self {
            all: part(0.0, row.width()),
            prompt,
            control: part(half + 20.0, half - 20.0),
        }
    }
}

/// The control of an option of a settings script. `typed` has the texts of the boxes.
#[allow(clippy::too_many_arguments)]
fn show_option(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    cvars: &mut CVarRegistry,
    option: &ScrOption,
    row: &Row,
    loc: Option<&LocalizationTable>,
    typed: &mut BTreeMap<String, String>,
) {
    let cvar = option.cvar.as_str();
    let prompt = localized(loc, &option.prompt, &option.prompt);
    if matches!(option.kind, ScrOptionKind::Bool) {
        let mut on = cvars.get_bool(cvar);
        if draw_tracker_check_button_rect(ui, rt, tc, cvar, row.all, &mut on, &prompt, true) {
            cvars.set(cvar, if on { "1" } else { "0" });
        }
        return;
    }
    let (align, color) = (TextAlignment::West, tc.palette.base_text);
    let p = ui.painter();
    paint_tracker_label_rect(
        p, rt, tc, row.prompt, &prompt, "Default", align, color, false, true,
    );
    match &option.kind {
        ScrOptionKind::Bool => {}
        ScrOptionKind::List(items) => {
            let names: Vec<String> = (items.iter())
                .map(|(name, _)| localized(loc, name, name))
                .collect();
            let value = cvars.get_str(cvar);
            let number = value.trim().parse::<f32>();
            let is = |item: &str| {
                item == value || number.is_ok() && item.trim().parse::<f32>() == number
            };
            let mut at = (items.iter()).position(|(_, item)| is(item)).unwrap_or(0);
            if draw_tracker_combo_box_with_rows(
                ui,
                rt,
                tc,
                cvar,
                row.control,
                &names,
                &mut at,
                true,
                5,
            ) {
                cvars.set(cvar, items[at].1.clone());
            }
        }
        ScrOptionKind::String => {
            let mut text = cvars.get_str(cvar).to_string();
            if draw_tracker_text_entry_rect(
                ui,
                rt,
                tc,
                cvar,
                row.control,
                &mut text,
                false,
                false,
                true,
            ) {
                cvars.set(cvar, text);
            }
        }
        ScrOptionKind::Number { min, max } => {
            let text = typed
                .entry(cvar.to_string())
                .or_insert_with(|| cvars.get_str(cvar).to_string());
            let changed = draw_tracker_text_entry_rect(
                ui,
                rt,
                tc,
                cvar,
                row.control,
                text,
                false,
                true,
                true,
            );
            if changed && let Ok(number) = text.trim().parse::<f32>() {
                // A range that ends below its start has no end.
                let max = if max > min { *max } else { f32::MAX };
                cvars.set(cvar, number.clamp(*min, max).to_string());
            }
        }
    }
}

/// The list (0x1003a600) and what it keeps from picture to picture.
#[derive(Default)]
pub(crate) struct ScriptList {
    /// How many pixels of the list are above its window.
    first: usize,
    /// The texts of the number boxes. A number counts as soon as it is one.
    typed: BTreeMap<String, String>,
}

impl ScriptList {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        cvars: &mut CVarRegistry,
        options: &[ScrOption],
        list: Rect,
        loc: Option<&LocalizationTable>,
    ) {
        let border = TrackerBorder::ButtonDepressed;
        let inner = tracker_border_inside(rt, border, list);
        let tall = tc.t(28.0);
        let mut range = ScrollRange {
            first: self.first,
            page: tc.t(24.0) as usize,
            all: (options.len() as f32 * tall + tc.t(5.0) - list.height() + tc.t(24.0)).max(0.0)
                as usize,
        };
        let id = ui.make_persistent_id("options_list");
        if ui.interact(list, id, Sense::hover()).contains_pointer() {
            range.first = range.moved(-wheel_notches(tc.ctx) * tc.t(15.0) as isize);
        }
        let bar = Rect::from_min_size(
            inner.min + Vec2::new(list.width() - tc.t(20.0), 0.0),
            Vec2::new(tc.t(18.0), list.height() - tc.t(2.0)),
        );
        let step = tc.t(24.0) as isize;
        range.first = draw_tracker_scroll_bar_by(ui, rt, tc, "options_bar", bar, range, step);
        self.first = range.first;

        let size = Vec2::new(list.width() - tc.t(36.0), tall);
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(inner));
        for (i, option) in options.iter().enumerate() {
            let y = i as f32 * tall - range.first as f32;
            let row = Rect::from_min_size(inner.min + Vec2::new(tc.t(8.0), y), size);
            if row.intersects(inner) {
                let row = Row::new(tc, row);
                show_option(ui, rt, tc, cvars, option, &row, loc, &mut self.typed);
            }
        }
        ui.set_clip_rect(clip);
        paint_tracker_border(ui.painter(), rt, tc, border, list, None);
    }
}

/// How the original writes the numbers of a script when its dialog is left with OK
/// (`CScriptObject`, 0x1003d3f0): with six places.
pub(crate) fn write_numbers(options: &[ScrOption], cvars: &mut CVarRegistry) {
    for option in options {
        if matches!(option.kind, ScrOptionKind::Number { .. })
            && let Ok(number) = cvars.get_str(&option.cvar).trim().parse::<f32>()
        {
            cvars.set(&option.cvar, format!("{number:.6}"));
        }
    }
}

/// The options without a list around them.
pub fn render_scr_options(
    ui: &mut egui::Ui,
    cvars: &mut CVarRegistry,
    script: &SettingsScript,
    loc: Option<&LocalizationTable>,
) {
    let ctx = ui.ctx().clone();
    let height = ctx.content_rect().height();
    let tc = TrackerCtx {
        ctx: &ctx,
        vfs: None,
        palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
        screen_h: height.round().max(480.0) as u32,
        scale: (height / 720.0).max(1.0),
        focus: None,
    };
    render_scr_options_tracker(ui, &mut VguiRuntime::new(), &tc, cvars, script, loc);
}

pub fn render_scr_options_tracker(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    cvars: &mut CVarRegistry,
    script: &SettingsScript,
    loc: Option<&LocalizationTable>,
) {
    let size = Vec2::new(ui.available_width().max(260.0), tc.t(28.0));
    for option in &script.options {
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let row = Row::new(tc, row);
        show_option(ui, rt, tc, cvars, option, &row, loc, &mut BTreeMap::new());
    }
}
