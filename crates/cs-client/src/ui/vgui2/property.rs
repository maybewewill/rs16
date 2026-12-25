//! A window with pages (`vgui2::PropertyDialog` and `PropertySheet` of GameUI.dll).

use cs_assets::vgui_res::TextAlignment;
use egui::{Pos2, Rect, Sense, TextureHandle, Vec2};

use super::border::{TrackerBorder, paint_tracker_border, paint_tracker_focus_frame};
use super::controls::{
    TrackerCtx, draw_tracker_close_button, paint_tracker_label_rect, paint_tracker_size_grip,
    paint_tracker_title, tracker_close_button_rect, whole,
};
use super::runtime::VguiRuntime;

/// The buttons of a property dialog with their places in the order of TAB. The first is the one
/// that ENTER presses.
pub const PROPERTY_BUTTONS: [(&str, i32); 3] = [("OK", 2), ("Cancel", 3), ("Apply", 4)];

/// How wide a tab is at least, unless its window says something else.
pub const TAB_WIDTH: f32 = 64.0;

/// What the mouse does with a window.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowEvents {
    pub closed: bool,
    /// How far its caption was dragged.
    pub dragged: Vec2,
}

/// What a window has besides its caption.
#[derive(Debug, Clone, Copy)]
pub struct WindowParts {
    /// The button that closes it.
    pub close: bool,
    /// The dots in the corner of a window with a size of its own.
    pub grip: bool,
}

/// The ground, the caption and the frame of a window with a close button.
pub fn draw_tracker_window(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    window: Rect,
    title: &str,
    icon: Option<&TextureHandle>,
) -> WindowEvents {
    let parts = WindowParts {
        close: true,
        grip: false,
    };
    draw_tracker_window_with(ui, rt, tc, window, title, icon, parts)
}

/// The ground, the caption and the frame of a window (`Frame::Paint`, 0x10055090).
pub fn draw_tracker_window_with(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    window: Rect,
    title: &str,
    icon: Option<&TextureHandle>,
    parts: WindowParts,
) -> WindowEvents {
    ui.painter().rect_filled(window, 0.0, tc.palette.control_bg);
    let caption = Rect::from_min_max(
        window.min,
        Pos2::new(window.right() - tc.t(28.0), window.top() + tc.t(28.0)),
    );
    let id = ui.make_persistent_id("caption");
    let grip = ui.interact(caption, id, Sense::DRAG);
    paint_tracker_title(ui.painter(), rt, tc, window, title, icon);
    if parts.grip {
        // Its picture has the size of the file here.
        paint_tracker_size_grip(ui.painter(), rt, tc, window, 14.0);
    }
    let close = tracker_close_button_rect(window, tc.scale);
    let closed = parts.close && draw_tracker_close_button(ui, rt, tc, "close", close);
    paint_tracker_border(ui.painter(), rt, tc, TrackerBorder::Raised, window, None);
    WindowEvents {
        closed,
        dragged: if grip.dragged() {
            grip.drag_delta()
        } else {
            Vec2::ZERO
        },
    }
}

/// The inside of a window below its caption (`Frame::GetClientArea`, 0x10053fd0).
pub fn tracker_client_area(rt: &mut VguiRuntime, tc: &TrackerCtx<'_>, window: Rect) -> Rect {
    let edge = tc.t(5.0);
    let top = rt.tracker_font_tall(tc, "DefaultBold") + tc.t(8.0) + edge;
    Rect::from_min_max(
        window.min + Vec2::new(edge, top),
        window.max - Vec2::splat(edge),
    )
}

/// Where the parts of a property dialog stand (0x100726a0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropertyPlaces {
    /// The tabs with the pages below them.
    pub sheet: Rect,
    client: Rect,
    button: Vec2,
    step: f32,
    lift: f32,
}

impl PropertyPlaces {
    pub fn new(rt: &mut VguiRuntime, tc: &TrackerCtx<'_>, window: Rect) -> Self {
        let client = tracker_client_area(rt, tc, window);
        let mut sheet = client;
        sheet.max.y -= tc.t(32.0);
        Self {
            sheet,
            client,
            button: Vec2::new(tc.t(72.0), tc.t(24.0)),
            step: tc.t(80.0),
            lift: tc.t(28.0),
        }
    }

    /// The button number `at`, counted from the right.
    pub fn button(&self, at: usize) -> Rect {
        let min = self.client.max - Vec2::new(self.step * (at + 1) as f32, self.lift);
        Rect::from_min_size(min, self.button)
    }
}

/// What [`draw_property_sheet`] has drawn.
#[derive(Debug, Clone, Copy)]
pub struct SheetPage {
    /// The place of the page.
    pub rect: Rect,
    /// The tab that was pressed.
    pub turned: Option<usize>,
    /// Where the tab interrupts the frame.
    gap: Option<(f32, f32)>,
}

impl SheetPage {
    /// The frame of the page. It lies over what stands on the page.
    pub fn paint_frame(&self, ui: &egui::Ui, rt: &VguiRuntime, tc: &TrackerCtx<'_>) {
        let raised = TrackerBorder::Raised;
        paint_tracker_border(ui.painter(), rt, tc, raised, self.rect, self.gap);
    }
}

fn tab_width(rt: &mut VguiRuntime, tc: &TrackerCtx<'_>, title: &str, least: f32) -> f32 {
    (rt.tracker_text_width(tc, "Default", title) + tc.t(6.0) + tc.t(10.0)).max(tc.t(least))
}

/// How wide the row of these tabs is.
pub fn property_tabs_width(
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    tabs: &[String],
    least: f32,
) -> f32 {
    let tabs = tabs.iter();
    tabs.map(|title| tab_width(rt, tc, title, least) + 1.0)
        .sum()
}

/// Draws the tabs and the frame of the open page (0x10086ac0, 0x10072090). A tab is at least
/// `least` wide.
pub fn draw_property_sheet(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    sheet: Rect,
    tabs: &[String],
    active: Option<usize>,
    least: f32,
) -> SheetPage {
    let mut page = sheet;
    page.min.y += tc.t(28.0);
    let mut turned = None;
    let mut gap = None;
    let mut left = sheet.left();
    let pressed = tc.ctx.input(|i| i.pointer.primary_pressed());
    let has_focus = tc.focus.is_some_and(|focus| focus.borrow().tab_has());
    for (i, title) in tabs.iter().enumerate() {
        let open = active == Some(i);
        let wide = tab_width(rt, tc, title, least);
        let (top, tall) = if open { (2.0, 27.0) } else { (4.0, 25.0) };
        let tab = whole(Rect::from_min_size(
            Pos2::new(left, sheet.top() + tc.t(top)),
            Vec2::new(wide, tc.t(tall)),
        ));
        let id = ui.make_persistent_id(("tab", i));
        // egui knows what is under the pointer from the picture before: the tab has to be in each.
        let over = ui.interact(tab, id, Sense::CLICK).contains_pointer();
        // The page turns when the button goes down (0x10086800).
        if pressed && over {
            turned = Some(i);
            if let Some(focus) = tc.focus {
                focus.borrow_mut().give_tab();
            }
        }
        let (border, color) = if open {
            gap = Some((left - page.left() + 1.0, left - page.left() + wide - 1.0));
            (TrackerBorder::TabActive, tc.palette.bright_control_text)
        } else {
            (TrackerBorder::Tab, tc.palette.bright_text)
        };
        let mut text = tab;
        text.min.x += tc.t(6.0);
        if !open {
            // The border of the other tabs takes a line at the bottom from them.
            text.max.y -= 1.0;
        }
        let p = ui.painter();
        paint_tracker_label_rect(
            p,
            rt,
            tc,
            text,
            title,
            "Default",
            TextAlignment::West,
            color,
            false,
            true,
        );
        if open && has_focus {
            paint_tracker_focus_frame(p, tc, tab);
        }
        paint_tracker_border(p, rt, tc, border, tab, None);
        left += wide + 1.0;
    }
    let page = SheetPage {
        rect: page,
        turned,
        gap,
    };
    page.paint_frame(ui, rt, tc);
    page
}
