//! The combo box of the menu with its list (`vgui2::ComboBox` and `Menu` of GameUI.dll).

use cs_assets::vgui_res::TextAlignment;
use egui::{Key, Pos2, Rect, Sense, Vec2};

use super::border::{TrackerBorder, paint_tracker_border, tracker_color};
use super::controls::{
    EntryLine, TrackerCtx, paint_entry_line, paint_tracker_icon, paint_tracker_label_rect, whole,
};
use super::focus::take_key;
use super::runtime::VguiRuntime;
use super::scroll_bar::{ScrollRange, WHEEL_ROWS, draw_tracker_scroll_bar, wheel_notches};
use crate::ui::SizedArea;

/// So many rows of a list are in sight at once, unless the box says something else.
const LIST_ROWS: usize = 6;

/// The rows of a combo box.
#[derive(Debug, Clone, Copy)]
pub struct ComboRows<'a> {
    pub items: &'a [String],
    /// How many of them its list shows at once.
    pub page: usize,
    pub enabled: bool,
    /// The first row stands for no choice, and the box is empty then.
    pub first_is_none: bool,
}

impl<'a> ComboRows<'a> {
    pub fn new(items: &'a [String], page: usize) -> Self {
        Self {
            items,
            page,
            enabled: true,
            first_is_none: false,
        }
    }
}

/// What an open list keeps from picture to picture.
#[derive(Debug, Clone, Copy, Default)]
struct OpenList {
    armed: usize,
    first: usize,
    /// Where the pointer was. The row under it is armed when it moves.
    pointer: Option<Pos2>,
}

/// Where the parts of an open list stand (`Menu::PerformLayout`, 0x10076a40).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ListPlaces {
    menu: Rect,
    row: Vec2,
    /// The bar is there only if not all rows are in sight.
    bar: Option<Rect>,
}

impl ListPlaces {
    fn new(tc: &TrackerCtx<'_>, combo: Rect, rows: usize, page: usize) -> Self {
        let row_h = tc.t(22.0);
        let min = Pos2::new(combo.left(), combo.bottom() + tc.t(1.0));
        // The insets of its border on the right and below; the original takes both for the height.
        let tall = row_h * rows.min(page) as f32 + 2.0;
        let menu = Rect::from_min_size(min, Vec2::new(combo.width() + tc.t(5.0), tall));
        // The bar of a menu does not grow with the screen (0x10073f79).
        let wide = 18.0;
        let bar = (rows > page).then(|| {
            Rect::from_min_max(
                Pos2::new(menu.right() - wide, menu.top() + 1.0),
                Pos2::new(menu.right(), menu.bottom() - 1.0),
            )
        });
        let taken = if bar.is_some() { wide } else { 0.0 };
        Self {
            menu,
            row: Vec2::new(combo.width() - taken, row_h),
            bar,
        }
    }

    fn row(&self, at: usize) -> Rect {
        let top = self.menu.top() + at as f32 * self.row.y;
        Rect::from_min_size(Pos2::new(self.menu.left(), top), self.row)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_combo_box_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    items: &[String],
    selected: &mut usize,
    enabled: bool,
) -> bool {
    let rows = ComboRows {
        enabled,
        ..ComboRows::new(items, LIST_ROWS)
    };
    draw_tracker_combo_box_with_rows(ui, rt, tc, id_salt, rect, &rows, selected)
}

/// `vgui2::ComboBox` (0x10067d70). Gives whether a row was chosen.
pub fn draw_tracker_combo_box_with_rows(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    rows: &ComboRows<'_>,
    selected: &mut usize,
) -> bool {
    let ComboRows {
        items,
        page,
        enabled,
        first_is_none,
    } = *rows;
    let r = whole(rect);
    let id = ui.make_persistent_id(id_salt);
    let open_id = id.with("combo_open");
    let sense = if enabled {
        Sense::CLICK
    } else {
        Sense::empty()
    };
    let response = ui.interact(r, id, sense);
    let has_focus = tc.keyboard(id_salt, false, enabled).has;
    let kept: Option<OpenList> = tc.ctx.data(|d| d.get_temp(open_id));
    let was_open = enabled
        && !items.is_empty()
        && tc
            .focus
            .map_or(kept.is_some(), |focus| focus.borrow().list_open(id_salt));
    let mut open = was_open;

    // A press takes the focus and opens the list or closes it (0x10067b30).
    let pressed = tc.ctx.input(|i| i.pointer.primary_pressed());
    if enabled && pressed && response.contains_pointer() {
        if let Some(focus) = tc.focus {
            focus.borrow_mut().give(id_salt);
        }
        open = !open;
    }
    let plain_id = id.with("plain");
    let mut plain = has_focus && tc.ctx.data(|d| d.get_temp(plain_id)).unwrap_or(false);
    if has_focus && !was_open {
        // The blank that SPACE types closes the list again at once.
        if take_key(tc.ctx, Key::Space)
            && let Some(focus) = tc.focus
        {
            focus.borrow_mut().flash_list();
        }
        open |= take_key(tc.ctx, Key::Enter);
        // These move the cursor in the text, which nobody sees, and nothing is marked any more
        // (0x10064380).
        for key in [Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End] {
            plain |= take_key(tc.ctx, key);
        }
    }
    tc.ctx.data_mut(|d| d.insert_temp(plain_id, plain));
    open &= !items.is_empty();

    let p = ui.painter();
    p.rect_filled(r, 0.0, tc.palette.window_bg);
    let button = Rect::from_min_size(
        Pos2::new(r.right() - tc.t(20.0), r.top() + tc.t(2.0)),
        Vec2::new(tc.t(16.0), r.height() - tc.t(2.0)),
    );
    let shown = items
        .get(*selected)
        .filter(|_| !first_is_none || *selected > 0);
    let text = shown.map_or("", String::as_str);
    let line = EntryLine {
        text,
        selected: has_focus && !open && !plain,
        enabled,
    };
    paint_entry_line(ui, rt, tc, r, button.left(), &line);
    let icon = Vec2::new(tc.t(9.0), tc.t(6.0));
    // The picture stands behind an empty text that takes the rest of the button and is one pixel
    // taller than a line (0x1004e980, 0x1004dd50).
    let line = rt.tracker_font_tall(tc, "Default").max(icon.y);
    let place = Pos2::new(
        button.right() - icon.x - 1.0,
        button.top()
            + ((button.height() - line - 1.0) * 0.5).trunc()
            + ((line - icon.y) * 0.5).trunc(),
    );
    paint_tracker_icon(p, rt, tc, "resource/icon_down", place, icon);
    paint_tracker_border(p, rt, tc, TrackerBorder::Inset, r, None);

    let mut chosen = None;
    if open {
        let mut list = match kept {
            Some(list) if was_open => list,
            _ => OpenList {
                armed: *selected,
                // Only as far down as it takes to have the chosen row in sight.
                first: (*selected + 1).saturating_sub(page),
                pointer: tc.ctx.input(|i| i.pointer.hover_pos()),
            },
        };
        let places = ListPlaces::new(tc, r, items.len(), page);
        if tc.focus.is_some() && was_open {
            chosen = list_keys(tc.ctx, &mut list, items.len(), page);
        }
        let clicked = show_list(rt, tc, open_id, &places, items, &mut list, page);
        chosen = clicked.or(chosen);
        let away = pressed
            && !response.contains_pointer()
            && tc
                .ctx
                .input(|i| i.pointer.interact_pos())
                .is_none_or(|at| !places.menu.contains(at));
        if chosen.is_some() || away {
            open = false;
        }
        tc.ctx.data_mut(|d| d.insert_temp(open_id, list));
    }
    if let Some(at) = chosen {
        *selected = at;
    }
    if open != was_open {
        tc.ctx.request_repaint();
        if let Some(focus) = tc.focus {
            let mut focus = focus.borrow_mut();
            if open {
                focus.open_list(id_salt);
            } else if focus.list_open(id_salt) {
                focus.close_list();
            }
        }
    }
    if !open {
        tc.ctx.data_mut(|d| d.remove::<OpenList>(open_id));
    }
    chosen.is_some()
}

/// `Menu::OnKeyCodeTyped` (0x10076080): up and down go around, ENTER takes the row, and nothing
/// else reaches the window. Gives the row that was taken.
fn list_keys(ctx: &egui::Context, list: &mut OpenList, rows: usize, page: usize) -> Option<usize> {
    let mut chosen = None;
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            let egui::Event::Key { key, pressed, .. } = event else {
                return true;
            };
            match key {
                _ if !pressed => {}
                Key::ArrowUp => list.armed = (list.armed + rows - 1) % rows,
                Key::ArrowDown => list.armed = (list.armed + 1) % rows,
                Key::Enter => chosen = Some(list.armed),
                _ => {}
            }
            !pressed
        });
    });
    if list.armed < list.first {
        list.first = list.armed;
    } else if list.armed >= list.first + page {
        list.first = list.armed + 1 - page;
    }
    chosen
}

/// Draws the open list above everything. Gives the row that was clicked.
fn show_list(
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id: egui::Id,
    places: &ListPlaces,
    items: &[String],
    list: &mut OpenList,
    page: usize,
) -> Option<usize> {
    let bg = tracker_color(rt, "Menu/BgColor", tc.palette.window_bg);
    let fg = tracker_color(rt, "Menu/FgColor", tc.palette.dim_text);
    let armed_bg = tracker_color(rt, "Menu/ArmedBgColor", tc.palette.selection_bg);
    let armed_fg = tracker_color(rt, "Menu/ArmedFgColor", tc.palette.bright_text);
    let mut clicked = None;
    egui::Area::new(id.with("popup"))
        .order(egui::Order::Tooltip)
        .fixed_pos(places.menu.min)
        .show_sized(tc.ctx, places.menu.size(), |ui| {
            let hit = ui.interact(places.menu, id.with("rows"), Sense::CLICK);
            let (pointer, released, moved) = tc.ctx.input(|i| {
                let at = i.pointer.hover_pos();
                (at, i.pointer.primary_released(), at != list.pointer)
            });
            let mut range = ScrollRange {
                first: list.first,
                page,
                all: items.len(),
            };
            if hit.contains_pointer() {
                range.first = range.moved(-wheel_notches(tc.ctx) * WHEEL_ROWS);
            }
            let p = ui.painter().clone();
            p.rect_filled(places.menu, 0.0, bg);
            for at in 0..page.min(items.len()) {
                let index = range.first + at;
                let row = places.row(at);
                if hit.contains_pointer() && pointer.is_some_and(|at| row.contains(at)) {
                    if moved {
                        list.armed = index;
                    }
                    if released {
                        clicked = Some(index);
                    }
                }
                let armed = list.armed == index;
                if armed {
                    p.rect_filled(row, 0.0, armed_bg);
                }
                let mut text = row;
                text.min.x += tc.t(6.0);
                paint_tracker_label_rect(
                    &p,
                    rt,
                    tc,
                    text,
                    &items[index],
                    "Default",
                    TextAlignment::West,
                    if armed { armed_fg } else { fg },
                    false,
                    true,
                );
            }
            list.pointer = pointer;
            if let Some(bar) = places.bar {
                range.first = draw_tracker_scroll_bar(ui, rt, tc, "list_bar", bar, range);
            }
            list.first = range.first;
            paint_tracker_border(&p, rt, tc, TrackerBorder::Raised, places.menu, None);
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_a_list_go_around_and_scroll_it() {
        let ctx = egui::Context::default();
        let mut list = OpenList::default();
        let press = |list: &mut OpenList, key| {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            ctx.begin_pass(egui::RawInput {
                events: vec![event],
                ..Default::default()
            });
            let chosen = list_keys(&ctx, list, 9, 6);
            assert!(ctx.input(|i| i.events.is_empty()), "the list has all keys");
            ctx.end_pass().drop_without_applying_deltas();
            chosen
        };
        assert_eq!(press(&mut list, Key::ArrowUp), None);
        assert_eq!((list.armed, list.first), (8, 3));
        press(&mut list, Key::ArrowDown);
        assert_eq!((list.armed, list.first), (0, 0));
        press(&mut list, Key::Tab);
        assert_eq!(press(&mut list, Key::Enter), Some(0));
    }
}
