//! "Advanced..." of the page Multiplayer (`CMultiplayerAdvancedDialog` of GameUI.dll, vtable
//! 0x1009d6ec): the options of `user.scr` in a `CPanelListPanel`.

use std::cell::RefCell;

use cs_assets::vgui_scripts::{ScrOption, ScrOptionKind};
use cs_cvar::CVarRegistry;
use egui::{Rect, Sense, Vec2};

use super::{OptionsRenderCtx, OptionsUi};
use crate::ui::SizedArea;
use crate::ui::script_list::{ScriptList, write_numbers};
use crate::ui::vgui2::{
    TrackerCtx, TrackerForm, VguiRuntime, WindowFocus, draw_tracker_window, localized,
};

const FILE: &str = "resource/MultiplayerAdvancedDialog.res";
/// The place of the window, which this one takes from its layout file.
const WINDOW: [f32; 4] = [60.0, 108.0, 472.0, 376.0];
const LIST: [f32; 4] = [16.0, 56.0, 442.0, 274.0];

/// What the window keeps while it is open.
#[derive(Default)]
pub(super) struct AdvancedDialog {
    /// What Cancel brings back.
    pub(super) saved: Vec<(String, String)>,
    pub(super) focus: WindowFocus,
    drag: Vec2,
    list: ScriptList,
}

/// The options without `user.scr`.
fn own_options() -> Vec<ScrOption> {
    let option = |(cvar, prompt): (&str, &str)| ScrOption {
        cvar: cvar.into(),
        prompt: prompt.into(),
        kind: ScrOptionKind::Bool,
        default: String::new(),
    };
    [
        ("cl_righthand", "Right-handed weapon models"),
        ("hud_fastswitch", "Fast weapon switch"),
        ("hud_centerid", "Center player ID names"),
        ("cl_radartype", "Solid radar type"),
    ]
    .map(option)
    .into()
}

impl OptionsUi {
    pub(super) fn open_advanced(&mut self, cvars: &CVarRegistry) {
        let value = |name: &str| Some((name.to_string(), cvars.get(name)?.value.clone()));
        let saved = self.advanced_cvars().into_iter().filter_map(value);
        self.advanced = AdvancedDialog {
            saved: saved.collect(),
            ..AdvancedDialog::default()
        };
        self.advanced_open = true;
    }

    /// The cvars this window hands over at its own OK.
    pub(super) fn advanced_cvars(&self) -> Vec<&str> {
        let script = self.user_script.iter().flat_map(|script| &script.options);
        let own = [
            "cl_righthand",
            "hud_fastswitch",
            "hud_centerid",
            "cl_radartype",
            "mp_decals",
            "cl_corpsestay",
            "max_shells",
            "cl_observercrosshair",
        ];
        let script = script.map(|option| option.cvar.as_str());
        own.into_iter().chain(script).collect()
    }

    /// True when its OK was pressed.
    pub(super) fn show_advanced(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) -> bool {
        let own;
        let options = match &self.user_script {
            Some(script) => &script.options,
            None => {
                own = own_options();
                &own
            }
        };
        let dialog = &mut self.advanced;
        let focus = RefCell::new(std::mem::take(&mut dialog.focus));
        let mut tc = *tc;
        tc.focus = Some(&focus);
        focus.borrow_mut().begin(tc.ctx, (0, 0), &[]);

        let [x, y, w, h] = WINDOW.map(|n| tc.t(n));
        let screen = tc.ctx.content_rect();
        let window = crate::ui::vgui2::moved_window(
            screen,
            Rect::from_min_size(screen.min + Vec2::new(x, y), Vec2::new(w, h)),
            &mut dialog.drag,
        );
        let (mut ok, mut cancel) = (false, false);
        let title = localized(o.loc, "#GameUI_MultiplayerAdvanced", "Multiplayer Advanced");
        egui::Area::new(egui::Id::unique("cs16_vgui_options_advanced"))
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(tc.ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let form = TrackerForm::new(rt, &tc, o.loc, FILE, window);
                let events = draw_tracker_window(ui, rt, &tc, window, &title, o.steam_icon);
                dialog.drag += events.dragged;
                cancel = events.closed;
                let list = form.rect("PanelListPanel", LIST);
                let options_list = &mut dialog.list;
                options_list.show(ui, rt, &tc, cvars, options, list, o.loc);
                let at = [308.0, 338.0, 72.0, 24.0];
                ok = form.button(ui, rt, "OK", "#GameUI_OK", at, true);
                let at = [388.0, 338.0, 72.0, 24.0];
                cancel |= form.button(ui, rt, "Cancel", "#GameUI_Cancel", at, true);
            });
        focus.borrow_mut().end(tc.ctx);
        dialog.focus = focus.into_inner();
        if ok {
            write_numbers(options, cvars);
            self.advanced_open = false;
        } else if cancel {
            self.take_back_advanced(cvars);
        }
        ok
    }

    /// Cancel: the options are again what they were when the window opened.
    pub(super) fn take_back_advanced(&mut self, cvars: &mut CVarRegistry) {
        for (name, value) in std::mem::take(&mut self.advanced.saved) {
            cvars.set(&name, value);
        }
        self.advanced_open = false;
    }
}
