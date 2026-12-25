//! Buttons, check boxes and radio buttons of the menu (`vgui2::Button`, `ToggleButton`,
//! `CheckButton` and `RadioButton` of GameUI.dll).

use cs_assets::vgui_res::TextAlignment;
use egui::response::Flags;
use egui::{Color32, Key, Pos2, Rect, Sense, Vec2};

use super::border::{
    TrackerBorder, paint_tracker_border, paint_tracker_focus_frame, tracker_border_inside,
    tracker_color,
};
use super::controls::{DISABLED_SHADOW, DISABLED_TEXT, TrackerCtx, paint_tracker_icon, whole};
use super::focus::{Control, take_key};
use super::runtime::VguiRuntime;

/// How far a text stands from the edge of its label, or from the picture before it.
const TEXT_INSET: f32 = 6.0;

/// What mouse and keyboard do with a button in this picture.
pub struct Press {
    pub response: egui::Response,
    /// It is drawn pressed in.
    pub down: bool,
    /// It has the keyboard.
    pub has_focus: bool,
    /// ENTER presses it.
    pub default: bool,
}

impl Press {
    pub fn clicked(&self) -> bool {
        self.response.clicked()
    }
}

/// `Button::OnMousePressed` (0x1004ff10) and its keys (0x1004fe10, 0x1004fe80): a press takes the
/// focus, and letting go over the button clicks it, however long that took.
pub fn press_button(
    ui: &egui::Ui,
    tc: &TrackerCtx<'_>,
    name: &str,
    rect: Rect,
    enabled: bool,
    control: Control,
) -> Press {
    let id = ui.make_persistent_id(name);
    let sense = if enabled {
        Sense::CLICK
    } else {
        Sense::empty()
    };
    let mut response = ui.interact(rect, id, sense);
    let keyboard = tc.keyboard(name, control, enabled);
    let over = enabled && response.contains_pointer();
    let (pressed, released) = tc
        .ctx
        .input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
    let mut caught: bool = tc.ctx.data(|d| d.get_temp(id)).unwrap_or(false);
    let was = caught;
    if pressed && over {
        caught = true;
        if let Some(focus) = tc.focus {
            focus.borrow_mut().give(name);
        }
    }
    let mut clicked = keyboard.pressed;
    if caught && released {
        clicked |= over;
        caught = false;
    }
    if caught != was {
        tc.ctx.data_mut(|d| d.insert_temp(id, caught));
    }
    let mut down = caught && over;
    if let Some(focus) = tc.focus.filter(|_| keyboard.has) {
        let mut focus = focus.borrow_mut();
        if take_key(tc.ctx, Key::Space) {
            focus.hold(name, Key::Space);
        }
        if let Some(key) = focus.held(name) {
            down = tc.ctx.input(|i| i.key_down(key));
            if !down {
                // ENTER has pressed it when it went down.
                clicked |= key == Key::Space;
                focus.let_go();
            }
        }
    }
    response.flags.set(Flags::CLICKED, false);
    response.flags.set(Flags::FAKE_PRIMARY_CLICKED, clicked);
    Press {
        response,
        down,
        has_focus: keyboard.has,
        default: keyboard.default,
    }
}

/// The text of a button or a check box, behind its picture.
struct Content<'a> {
    icon: Option<&'a str>,
    text: &'a str,
    align: TextAlignment,
    color: Color32,
    enabled: bool,
}

/// `Label::Paint` (0x1004e650) for the pictures of a button. `rect` is moved by its border.
fn paint_content(
    ui: &egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    rect: Rect,
    content: &Content<'_>,
) {
    let p = ui.painter();
    let mut text = rect;
    if let Some(icon) = content.icon {
        let side = tc.t(21.0);
        let tall = side.max(rt.tracker_font_tall(tc, "Default"));
        let top =
            rect.top() + ((rect.height() - tall) * 0.5).trunc() + ((tall - side) * 0.5).trunc();
        paint_tracker_icon(
            p,
            rt,
            tc,
            icon,
            Pos2::new(rect.left(), top),
            Vec2::splat(side),
        );
        text.min.x += side;
    }
    text.min.x += tc.t(TEXT_INSET);
    let text = if content.icon.is_none() && content.align != TextAlignment::West {
        rect.shrink2(Vec2::new(tc.t(TEXT_INSET), 0.0))
    } else {
        text
    };
    let sunken = Vec2::splat(tc.t(1.0));
    let layers = if content.enabled {
        [None, Some((content.color, Vec2::ZERO))]
    } else {
        [
            Some((DISABLED_SHADOW, sunken)),
            Some((DISABLED_TEXT, Vec2::ZERO)),
        ]
    };
    let fonts = rt.tracker_scheme.fonts.clone();
    for (color, offset) in layers.into_iter().flatten() {
        rt.font_atlas.paint_text_with_scale(
            p,
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "Default",
            tc.screen_h,
            text.translate(offset),
            content.text,
            color,
            content.align,
            true,
            tc.scale,
        );
    }
}

/// `vgui2::Button`. Without the keyboard of a window `default_btn` gives it the black frame.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_button_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    label: &str,
    align: TextAlignment,
    default_btn: bool,
    enabled: bool,
) -> egui::Response {
    let face = ButtonFace {
        default: default_btn,
        enabled,
        on: false,
        control: Control::Button,
    };
    draw_button(ui, rt, tc, id_salt, rect, face, |ui, rt, inside, color| {
        let content = Content {
            icon: None,
            text: label,
            align,
            color,
            enabled,
        };
        paint_content(ui, rt, tc, inside, &content);
    })
}

/// `vgui2::ToggleButton` (ServerBrowser.dll 0x1001f700): it stays pressed in while it is `on`.
/// Gives whether it was turned.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_toggle_button_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    on: &mut bool,
    label: &str,
    align: TextAlignment,
) -> bool {
    let has = tc.focus.is_some_and(|focus| focus.borrow().has(id_salt));
    let key = has && take_key(tc.ctx, Key::Space);
    *on ^= key;
    let face = ButtonFace {
        default: false,
        enabled: true,
        on: *on,
        control: Control::Toggle,
    };
    let response = draw_button(ui, rt, tc, id_salt, rect, face, |ui, rt, inside, color| {
        let content = Content {
            icon: None,
            text: label,
            align,
            color,
            enabled: true,
        };
        paint_content(ui, rt, tc, inside, &content);
    });
    let clicked = response.clicked();
    *on ^= clicked;
    key || clicked
}

/// A button with the picture `file` and no text. Gives whether it was pressed.
pub fn draw_tracker_icon_button_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    file: &str,
) -> bool {
    let face = ButtonFace {
        default: false,
        enabled: true,
        on: false,
        control: Control::Button,
    };
    draw_button(ui, rt, tc, id_salt, rect, face, |ui, rt, inside, _| {
        let Some(texture) = rt.ensure_texture(tc.ctx, tc.vfs, file) else {
            return;
        };
        let size = (texture.size_vec2() * tc.scale).floor();
        let left = inside.left() + tc.t(TEXT_INSET);
        let top = inside.top() + ((inside.height() - size.y) * 0.5).trunc();
        paint_tracker_icon(ui.painter(), rt, tc, file, Pos2::new(left, top), size);
    })
    .clicked()
}

struct ButtonFace {
    default: bool,
    enabled: bool,
    /// It stays pressed in.
    on: bool,
    control: Control,
}

/// The ground, the frames and the presses of a button. `content` gets the place inside its border
/// and the colour of its text.
fn draw_button(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    face: ButtonFace,
    content: impl FnOnce(&egui::Ui, &mut VguiRuntime, Rect, Color32),
) -> egui::Response {
    let r = whole(rect);
    let press = press_button(ui, tc, id_salt, r, face.enabled, face.control);
    let default = press.default || (face.default && tc.focus.is_none());
    // `Button::GetBorder` (0x1004f8e0).
    let border = if press.down || face.on {
        TrackerBorder::ButtonDepressed
    } else if press.has_focus || (default && face.enabled) {
        TrackerBorder::ButtonKeyFocus
    } else {
        TrackerBorder::Button
    };
    let (mut fg, bg) = button_colors(rt, tc, &press);
    if face.on {
        fg = tc.palette.bright_control_text;
    }
    ui.painter().rect_filled(r, 0.0, bg);
    let inside = tracker_border_inside(rt, border, r);
    content(ui, rt, inside, fg);
    if press.has_focus {
        // It is as large as the button and goes with the contents.
        let frame = r.translate(inside.min - r.min);
        let clip = inside.intersect(ui.clip_rect());
        paint_tracker_focus_frame(&ui.painter().with_clip_rect(clip), tc, frame);
    }
    paint_tracker_border(ui.painter(), rt, tc, border, r, None);
    press.response
}

/// Text and ground of a button. The scheme of the original has no colours of its own for a button
/// under the pointer or pressed (0x1004f6f0), but another may.
fn button_colors(rt: &VguiRuntime, tc: &TrackerCtx<'_>, press: &Press) -> (Color32, Color32) {
    let fg = tracker_color(rt, "ButtonFgColor", tc.palette.bright_text);
    let bg = tracker_color(rt, "ButtonBgColor", tc.palette.control_bg);
    let own = |fg_name, bg_name| {
        (
            tracker_color(rt, fg_name, fg),
            tracker_color(rt, bg_name, bg),
        )
    };
    if press.down {
        own("ButtonDepressedFgColor", "ButtonDepressedBgColor")
    } else if press.response.hovered() {
        own("ButtonArmedFgColor", "ButtonArmedBgColor")
    } else {
        (fg, bg)
    }
}

/// The picture and the text of a check box or a radio button.
#[allow(clippy::too_many_arguments)]
fn paint_choice(
    ui: &egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    rect: Rect,
    icon: &str,
    label: &str,
    chosen: bool,
    enabled: bool,
    has_focus: bool,
) {
    let color = if chosen {
        tc.palette.bright_control_text
    } else {
        tc.palette.base_text
    };
    let content = Content {
        icon: Some(icon),
        text: label,
        align: TextAlignment::West,
        color,
        enabled,
    };
    paint_content(ui, rt, tc, rect, &content);
    if has_focus {
        paint_tracker_focus_frame(ui.painter(), tc, rect);
    }
}

/// `vgui2::CheckButton` (0x100718e0, 0x10071ab0). SPACE turns it at once, ENTER when it is let go
/// (0x100718a0).
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_check_button_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    checked: &mut bool,
    label: &str,
    enabled: bool,
) -> bool {
    let r = whole(rect);
    let turned = press_choice(ui, tc, id_salt, r, enabled);
    if turned.0 {
        *checked = !*checked;
    }
    let icon = if *checked {
        "resource/icon_checked"
    } else {
        "resource/icon_emptybox"
    };
    paint_choice(ui, rt, tc, r, icon, label, *checked, enabled, turned.1);
    turned.0
}

/// Whether a check box is pressed, and whether it has the keyboard.
fn press_choice(
    ui: &egui::Ui,
    tc: &TrackerCtx<'_>,
    name: &str,
    rect: Rect,
    enabled: bool,
) -> (bool, bool) {
    let has = tc.focus.is_some_and(|focus| focus.borrow().has(name)) && enabled;
    // Unlike a button it does not wait until the key is up again.
    let key = has && (take_key(tc.ctx, Key::Space) || take_key(tc.ctx, Key::Enter));
    let press = press_button(ui, tc, name, rect, enabled, Control::Toggle);
    (press.clicked() || key, press.has_focus)
}

/// `vgui2::RadioButton` (0x10078270, 0x10078500). Gives whether it is chosen now.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_radio_button_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    chosen: bool,
    label: &str,
    enabled: bool,
) -> bool {
    let r = whole(rect);
    let (pressed, has_focus) = press_choice(ui, tc, id_salt, r, enabled);
    let chosen_now = chosen || pressed;
    let icon = if chosen_now {
        "resource/icon_radiosel"
    } else {
        "resource/icon_radiounsel"
    };
    paint_choice(ui, rt, tc, r, icon, label, chosen_now, enabled, has_focus);
    pressed && !chosen
}
