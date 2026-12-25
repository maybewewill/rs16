//! "Content lock" of the page Content (`CContentControlDialog` of GameUI.dll, 0x1001dae0): a
//! password switches the blood of the game off, and the same password switches it on again.

use std::cell::RefCell;

use cs_cvar::CVarRegistry;
use egui::{Rect, Sense, Vec2};

use super::{OptionsRenderCtx, OptionsUi, VIOLENCE_CVARS};
use crate::ui::SizedArea;
use crate::ui::vgui2::{
    TrackerCtx, TrackerForm, VguiRuntime, WindowFocus, draw_tracker_window, localized,
};

const FILE: &str = "resource/ContentControlDialog.res";

/// What the window keeps while it is open.
#[derive(Default)]
pub(super) struct LockDialog {
    pub(super) open: bool,
    focus: WindowFocus,
    drag: Vec2,
    typed: [String; 2],
    /// What was wrong with the last OK.
    error: Option<(&'static str, &'static str)>,
    addons: bool,
}

impl LockDialog {
    pub(super) fn focus(&mut self) -> &mut WindowFocus {
        &mut self.focus
    }
}

impl OptionsUi {
    pub(super) fn open_content_lock(&mut self) {
        self.lock = LockDialog {
            open: true,
            ..LockDialog::default()
        };
    }

    /// What OK does with the passwords of the boxes. True when the lock has turned.
    fn turn_lock(&mut self, cvars: &mut CVarRegistry) -> bool {
        let [first, second] = &self.lock.typed;
        self.lock.error = if !self.content_locked && first != second {
            Some(("#GameUI_PasswordsDontMatch", "The passwords do not match."))
        } else if first.is_empty() {
            Some(("#GameUI_MustEnterPassword", "You must enter a password."))
        } else if self.content_locked && *first != self.lock_password {
            Some(("#GameUI_IncorrectPassword", "The password is wrong."))
        } else {
            None
        };
        if self.lock.error.is_some() {
            return false;
        }
        self.lock_password = if self.content_locked {
            String::new()
        } else {
            first.clone()
        };
        self.content_locked = !self.content_locked;
        for cvar in VIOLENCE_CVARS {
            cvars.set(cvar, if self.content_locked { "0" } else { "1" });
        }
        true
    }

    /// True when its OK has turned the lock.
    pub(super) fn show_content_lock(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) -> bool {
        let focus = RefCell::new(std::mem::take(&mut self.lock.focus));
        let mut tc = *tc;
        tc.focus = Some(&focus);
        focus.borrow_mut().begin(tc.ctx, (0, 0), &[]);

        let size = Vec2::new(tc.t(328.0), tc.t(250.0));
        let screen = tc.ctx.content_rect();
        let middle = screen.min + ((screen.size() - size) * 0.5).floor();
        let window = Rect::from_min_size(middle, size);
        let window = crate::ui::vgui2::moved_window(screen, window, &mut self.lock.drag);
        let locked = self.content_locked;
        let (mut ok, mut cancel) = (false, false);
        let title = localized(o.loc, "#GameUI_ContentLock", "Content lock");
        egui::Area::new(egui::Id::unique("cs16_vgui_content_control"))
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(tc.ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let form = TrackerForm::new(rt, &tc, o.loc, FILE, window);
                let events = draw_tracker_window(ui, rt, &tc, window, &title, o.steam_icon);
                self.lock.drag += events.dragged;
                cancel = events.closed;
                let text = |token: &str, or: &str| localized(o.loc, token, or);
                let status = if locked {
                    text("#GameUI_ContentStatusEnabled", "The content lock is on.")
                } else {
                    text("#GameUI_ContentStatusDisabled", "The content lock is off.")
                };
                let at = [30.0, 30.0, 280.0, 36.0];
                form.label_with(ui, rt, "ContentStatus", &status, at);
                let prompt = if locked {
                    text("#GameUI_PasswordDisablePrompt", "Enter the password")
                } else {
                    text("#GameUI_PasswordPrompt", "Enter a password")
                };
                let at = [32.0, 68.0, 280.0, 28.0];
                form.label_with(ui, rt, "PasswordPrompt", &prompt, at);
                let at = [32.0, 98.0, 166.0, 24.0];
                let [first, second] = &mut self.lock.typed;
                form.entry(ui, rt, "Password", at, first, true, false);
                if !locked {
                    let prompt = text("#GameUI_PasswordReentryPrompt", "Re-enter password");
                    let at = [32.0, 124.0, 280.0, 28.0];
                    form.label_with(ui, rt, "PasswordReentryPrompt", &prompt, at);
                    let at = [32.0, 154.0, 166.0, 24.0];
                    form.entry(ui, rt, "Password2", at, second, true, false);
                }
                if let Some((token, or)) = self.lock.error {
                    let at = [30.0, 182.0, 272.0, 28.0];
                    form.label_with(ui, rt, "ContentControlExplain", &text(token, or), at);
                }
                let at = [166.0, 216.0, 72.0, 24.0];
                ok = form.button(ui, rt, "Ok", "#GameUI_OK", at, true);
                let at = [248.0, 216.0, 72.0, 24.0];
                cancel |= form.button(ui, rt, "Cancel", "#GameUI_Cancel", at, true);
                // The layout file has one box too many, half of it outside, that does nothing.
                let (token, at) = ("#GameUI_AddonsFolder", [248.0, 108.0, 280.0, 24.0]);
                let clip = ui.clip_rect();
                ui.set_clip_rect(clip.intersect(window));
                let addons = &mut self.lock.addons;
                form.check(ui, rt, "AddonsFolder", token, at, addons, true);
                ui.set_clip_rect(clip);
            });
        focus.borrow_mut().end(tc.ctx);
        self.lock.focus = focus.into_inner();
        let turned = ok && self.turn_lock(cvars);
        if turned || cancel {
            self.lock.open = false;
        }
        turned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_password_opens_the_lock_again() {
        let mut opts = OptionsUi::default();
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("violence_hblood", "1");
        let mut press = |opts: &mut OptionsUi, first: &str, second: &str| {
            opts.lock.typed = [first.into(), second.into()];
            let turned = opts.turn_lock(&mut cvars);
            let error = opts.lock.error.map(|(token, _)| token);
            (turned, error, cvars.get_bool("violence_hblood"))
        };
        let error = Some("#GameUI_MustEnterPassword");
        assert_eq!(press(&mut opts, "", ""), (false, error, true));
        let error = Some("#GameUI_PasswordsDontMatch");
        assert_eq!(press(&mut opts, "a", "b"), (false, error, true));
        // The two are compared first (GameUI.dll 0x1001dae0).
        assert_eq!(press(&mut opts, "", "b"), (false, error, true));
        assert_eq!(press(&mut opts, "a", "a"), (true, None, false));
        assert!(opts.content_locked);
        let error = Some("#GameUI_IncorrectPassword");
        assert_eq!(press(&mut opts, "b", ""), (false, error, false));
        assert_eq!(press(&mut opts, "a", ""), (true, None, true));
        assert!(!opts.content_locked);
    }
}
