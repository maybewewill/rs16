//! The list with columns (`vgui2::ListPanel` of GameUI.dll and ServerBrowser.dll).

use std::borrow::Cow;
use std::cmp::Ordering;

use cs_assets::vgui_res::TextAlignment;
use egui::{Color32, CornerRadius, Key, Pos2, Rect, Sense, Vec2};

use super::controls::{
    ListSortDir, TrackerCtx, list_cell_cmp, paint_tracker_bevel_rect, paint_tracker_icon,
    paint_tracker_label_rect,
};
use super::focus::take_key;
use super::runtime::VguiRuntime;
use super::scroll_bar::{ScrollRange, WHEEL_ROWS, draw_tracker_scroll_bar, wheel_notches};

/// A column of a list (`AddColumnHeader`, ServerBrowser.dll 0x100288b0).
#[derive(Debug, Clone, Copy, Default)]
pub struct TrackerColumn<'a> {
    pub title: &'a str,
    /// Unscaled. The last column takes the rest of the list.
    pub width: f32,
    /// What the others leave free goes to it.
    pub grows: bool,
    pub hidden: bool,
    /// A picture file instead of the title.
    pub icon: &'a str,
    /// The cells are the numbers of these picture files; the first is 1. Without them the cells are
    /// texts.
    pub pictures: &'a [&'a str],
}

impl<'a> TrackerColumn<'a> {
    pub fn new(title: &'a str, width: f32) -> Self {
        Self {
            title,
            width,
            ..Default::default()
        }
    }
}

/// How two rows stand in a column.
pub type CompareRows<'a> = dyn Fn(usize, usize, usize) -> Ordering + 'a;

/// The columns, rows and look of a [`draw_tracker_list_view`].
pub struct TrackerListView<'a> {
    pub columns: &'a [TrackerColumn<'a>],
    pub rows: &'a [Vec<String>],
    /// Shown while there are no rows.
    pub empty_text: &'a str,
    /// Of the rows and the empty text.
    pub font: &'a str,
    /// Column, first row, second row. Without it the texts of the cells are compared.
    pub compare: Option<&'a CompareRows<'a>>,
    /// The columns whose titles its window presses when it is made.
    pub sorted_by: &'a [usize],
}

impl<'a> TrackerListView<'a> {
    pub fn new(columns: &'a [TrackerColumn<'a>], rows: &'a [Vec<String>]) -> Self {
        Self {
            columns,
            rows,
            empty_text: "",
            font: "Default",
            compare: None,
            sorted_by: &[],
        }
    }
}

/// What the mouse did with a list.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListEvents {
    /// The row that was clicked twice.
    pub opened: Option<usize>,
    /// Where the right button went down on the rows. The row below it is the selected one now.
    pub menu: Option<Pos2>,
    /// Where it went down on the titles.
    pub title_menu: Option<Pos2>,
}

/// The column the rows are sorted by, and the one before it for those that are equal there
/// (ServerBrowser.dll 0x1002cb60, 0x10029600).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ListSort {
    first: (usize, ListSortDir),
    then: Option<(usize, ListSortDir)>,
}

impl ListSort {
    /// A press on a title: the same one turns the order around, another one keeps its direction.
    fn press(now: Option<Self>, column: usize) -> Self {
        let Some(mut sort) = now else {
            return Self {
                first: (column, ListSortDir::Ascending),
                then: None,
            };
        };
        if sort.first.0 == column {
            sort.first.1 = match sort.first.1 {
                ListSortDir::Ascending => ListSortDir::Descending,
                ListSortDir::Descending => ListSortDir::Ascending,
            };
        } else {
            sort.then = Some(sort.first);
            sort.first.0 = column;
        }
        sort
    }

    fn order(self, rows: usize, compare: &CompareRows<'_>) -> Vec<usize> {
        let by = |(column, dir): (usize, ListSortDir), a, b| match dir {
            ListSortDir::Ascending => compare(column, a, b),
            ListSortDir::Descending => compare(column, b, a),
        };
        let mut order: Vec<usize> = (0..rows).collect();
        order.sort_by(|&a, &b| {
            let second = || self.then.map_or(Ordering::Equal, |then| by(then, a, b));
            by(self.first, a, b).then_with(second)
        });
        order
    }
}

/// Where the keys of a list go from the row `at` (0x1006c890). `top` is the first row on a page of
/// `page` rows.
fn list_key_target(key: Key, at: Option<usize>, top: usize, page: usize) -> Option<usize> {
    let at = at.unwrap_or(0);
    let bottom = (top + page).saturating_sub(1);
    Some(match key {
        Key::Home => 0,
        Key::End => usize::MAX,
        Key::PageUp if at > top => top,
        Key::PageUp => (at + 1).saturating_sub(page),
        Key::PageDown if at < bottom => bottom,
        Key::PageDown => (at + page).saturating_sub(1),
        Key::ArrowUp => at.saturating_sub(1),
        Key::ArrowDown => at + 1,
        _ => return None,
    })
}

/// How wide the columns are in a list with `room` pixels for them (0x1006da10). A hidden one has no
/// width.
fn column_widths(tc: &TrackerCtx<'_>, columns: &[TrackerColumn<'_>], room: f32) -> Vec<f32> {
    let least = tc.t(20.0);
    let own = |c: &TrackerColumn<'_>| if c.hidden { 0.0 } else { tc.t(c.width) };
    let mut wide: Vec<f32> = columns.iter().map(own).collect();
    let shown = |c: &TrackerColumn<'_>| !c.hidden;
    let growing = columns.iter().filter(|c| shown(c) && c.grows).count();
    if growing > 0 {
        let free = ((room - wide.iter().sum::<f32>()) / growing as f32).trunc();
        for (w, _) in (wide.iter_mut().zip(columns)).filter(|(_, c)| shown(c) && c.grows) {
            *w = (*w + free).max(least);
        }
    }
    let Some(last) = columns.iter().rposition(shown) else {
        return wide;
    };
    let before: f32 = wide[..last].iter().sum();
    if before + least <= room {
        wide[last] = room - before;
        return wide;
    }
    // Too many of them: from the right each gives up what it can.
    for at in (0..=last).rev().filter(|&at| shown(&columns[at])) {
        let before: f32 = wide[..at].iter().sum();
        let after: f32 = wide[at + 1..].iter().sum();
        wide[at] = (room - before - after).max(least.min(wide[at]));
        if before + wide[at] + after <= room {
            break;
        }
    }
    wide
}

/// A `vgui2::ListPanel` as GameUI.dll draws it (0x1006da10, 0x1006d670). ServerBrowser.dll has the
/// same one (0x1002d2b0, 0x1002cf10).
pub fn draw_tracker_list_view(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    list: &TrackerListView<'_>,
    selected_row: &mut Option<usize>,
) -> ListEvents {
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::ZERO, tc.palette.window_bg);
    let list_id = ui.make_persistent_id(id_salt);
    let mut events = ListEvents::default();
    let right_press = tc.ctx.input(|i| {
        let right = i.pointer.button_pressed(egui::PointerButton::Secondary);
        i.pointer.interact_pos().filter(|_| right)
    });

    // The rows and the last title end two pixels before the scroll bar's column would.
    let right = rect.left() + 2.0 + rect.width() - tc.t(20.0);
    let sort_id = list_id.with("sort");
    let mut sort: Option<ListSort> = tc.ctx.data(|d| d.get_temp(sort_id));
    let at_first = || {
        let press = |sort, column: &usize| Some(ListSort::press(sort, *column));
        list.sorted_by.iter().fold(None, press)
    };
    sort = sort.or_else(at_first);
    let wide = column_widths(tc, list.columns, right - rect.left() - 1.0);
    // Left and right edge of each column.
    let mut edges = Vec::with_capacity(list.columns.len());
    let mut x = rect.left() + 1.0;
    for (i, (column, wide)) in list.columns.iter().zip(wide).enumerate() {
        edges.push((x, x + wide));
        if column.hidden {
            continue;
        }
        let head = Rect::from_min_size(Pos2::new(x, rect.top() + 1.0), Vec2::new(wide, tc.t(18.0)));
        x += wide;
        let hit = ui.interact(head, list_id.with(("title", i)), Sense::click());
        if hit.clicked() {
            let pressed = ListSort::press(sort, i);
            tc.ctx.data_mut(|d| d.insert_temp(sort_id, pressed));
            sort = Some(pressed);
        }
        events.title_menu = (events.title_menu)
            .or(right_press.filter(|at| hit.contains_pointer() && head.contains(*at)));
        p.rect_filled(head, CornerRadius::ZERO, tc.palette.control_bg);
        paint_tracker_bevel_rect(&p, head, !hit.is_pointer_button_down_on(), tc.palette);
        if !column.icon.is_empty() {
            paint_picture(&p, rt, tc, column.icon, head);
            continue;
        }
        paint_tracker_label_rect(
            &p.with_clip_rect(head.shrink(1.0).intersect(p.clip_rect())),
            rt,
            tc,
            Rect::from_min_max(head.min + Vec2::new(tc.t(5.0), 0.0), head.max),
            column.title,
            "DefaultSmall",
            TextAlignment::West,
            tc.palette.bright_text,
            false,
            true,
        );
    }

    let row_h = rt.tracker_font_tall(tc, list.font) + 2.0;
    let first = rect.top() + 1.0 + tc.t(20.0) + tc.t(1.0);
    let on_page = (((rect.height() - tc.t(20.0)) / row_h).floor() as usize).max(1);
    let off_id = list_id.with("offset");
    let mut offset: usize = tc.ctx.data(|d| d.get_temp(off_id)).unwrap_or(0);

    let body = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, first),
        Pos2::new(right, rect.bottom() - 1.0),
    );
    let hit = ui.interact(body, list_id.with("body"), Sense::click());
    if ui.rect_contains_pointer(rect) {
        offset = offset.saturating_add_signed(-wheel_notches(tc.ctx) * WHEEL_ROWS);
    }

    let by_text =
        |column: usize, a: usize, b: usize| list_cell_cmp(&list.rows[a], &list.rows[b], column);
    let compare = list.compare.unwrap_or(&by_text);
    let order = sort.map_or_else(
        || (0..list.rows.len()).collect(),
        |sort| sort.order(list.rows.len(), compare),
    );
    let at = |selected: Option<usize>| order.iter().position(|&row| Some(row) == selected);
    let right_press = right_press.filter(|at| hit.contains_pointer() && body.contains(*at));
    // The marked row is bright while the keyboard is anywhere in the panel around the list
    // (GameUI.dll 0x1006a8e0).
    let mut bright = false;
    let has_keys = tc.focus.is_some_and(|focus| {
        let mut focus = focus.borrow_mut();
        focus.stop(id_salt, false, true);
        if hit.is_pointer_button_down_on() || right_press.is_some() {
            focus.give(id_salt);
        }
        bright = focus.page_has();
        focus.has(id_salt)
    });
    if has_keys && !order.is_empty() {
        for key in [
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::ArrowUp,
            Key::ArrowDown,
        ] {
            while take_key(tc.ctx, key) {
                if let Some(row) = list_key_target(key, at(*selected_row), offset, on_page) {
                    let row = row.min(order.len() - 1);
                    *selected_row = Some(order[row]);
                    offset = offset.clamp((row + 1).saturating_sub(on_page), row);
                }
            }
        }
    }

    let bar = Rect::from_min_max(
        Pos2::new(right, rect.top() + 1.0),
        Pos2::new(right + tc.t(18.0), rect.bottom() - 1.0),
    );
    let range = ScrollRange {
        first: offset,
        page: on_page,
        all: list.rows.len(),
    };
    offset = draw_tracker_scroll_bar(ui, rt, tc, id_salt, bar, range);
    tc.ctx.data_mut(|d| d.insert_temp(off_id, offset));

    let rows = p.with_clip_rect(body.intersect(p.clip_rect()));
    let double = hit
        .is_pointer_button_down_on()
        .then(|| crate::ui::double_click::double_press(tc.ctx))
        .flatten();
    for (line, &row) in order.iter().skip(offset).take(on_page + 1).enumerate() {
        let top = first + line as f32 * row_h;
        let ground = Rect::from_min_max(
            Pos2::new(rect.left() + 2.0 + tc.t(2.0), top),
            Pos2::new(right, top + row_h - 1.0),
        );
        let whole = Rect::from_min_max(
            Pos2::new(body.left(), top),
            Pos2::new(body.right(), top + row_h),
        );
        let pressed = hit.is_pointer_button_down_on()
            && hit
                .interact_pointer_pos()
                .is_some_and(|pos| whole.contains(pos));
        if pressed || right_press.is_some_and(|pos| whole.contains(pos)) {
            *selected_row = Some(row);
        }
        if double.is_some_and(|pos| whole.contains(pos)) {
            events.opened = Some(row);
        }
        let selected = *selected_row == Some(row);
        if selected {
            let color = if bright {
                tc.palette.selection_bg
            } else {
                Color32::from_rgb(40, 46, 34)
            };
            rows.rect_filled(ground, CornerRadius::ZERO, color);
        }
        for ((text, column), (left, end)) in list.rows[row].iter().zip(list.columns).zip(&edges) {
            if column.hidden {
                continue;
            }
            let left = left + 1.0 + tc.t(2.0);
            if !column.pictures.is_empty() {
                let number: usize = text.parse().unwrap_or(0);
                let file = number.checked_sub(1).and_then(|at| column.pictures.get(at));
                if let Some(file) = file {
                    let cell = Rect::from_min_max(
                        Pos2::new(left, top),
                        Pos2::new(end + tc.t(2.0), top + row_h - 1.0),
                    );
                    let clip = cell.intersect(rows.clip_rect());
                    paint_picture(&rows.with_clip_rect(clip), rt, tc, file, cell);
                }
                continue;
            }
            let place = Rect::from_min_max(
                Pos2::new(left + 3.0, top),
                Pos2::new((end - tc.t(5.0)).max(left), top + row_h - 1.0),
            );
            let text = fitting(rt, tc, list.font, text, place.width());
            paint_tracker_label_rect(
                &rows.with_clip_rect(place.intersect(rows.clip_rect())),
                rt,
                tc,
                place,
                &text,
                list.font,
                TextAlignment::West,
                if selected {
                    tc.palette.bright_text
                } else {
                    tc.palette.base_text
                },
                false,
                true,
            );
        }
    }
    if list.rows.is_empty() {
        let place = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0 + tc.t(8.0), first + tc.t(4.0)),
            body.max,
        );
        paint_tracker_label_rect(
            &p,
            rt,
            tc,
            place,
            list.empty_text,
            "Default",
            TextAlignment::NorthWest,
            tc.palette.dim_text,
            false,
            true,
        );
    }
    events.menu = right_press;
    paint_tracker_bevel_rect(&p, rect, false, tc.palette);
    events
}

/// Where a text that is too long for `room` goes on with three dots (`TextImage`,
/// 0x1005a250). `wide` holds the widths of its letters. The original does not count the first one.
fn dots_from(wide: &[f32], dots: f32, room: f32) -> Option<usize> {
    let mut rest: f32 = wide.iter().skip(1).sum();
    let mut used = 0.0;
    for (at, wide) in wide.iter().enumerate().skip(1) {
        if used + wide + dots > room && used + rest > room {
            return Some(at);
        }
        used += wide;
        rest -= wide;
    }
    None
}

/// The text of a cell, or its beginning and three dots.
fn fitting<'t>(
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    font: &str,
    text: &'t str,
    room: f32,
) -> Cow<'t, str> {
    if rt.tracker_text_width(tc, font, text) <= room {
        return Cow::Borrowed(text);
    }
    let mut letter = [0; 4];
    let wide: Vec<f32> = text
        .chars()
        .map(|c| rt.tracker_text_width(tc, font, c.encode_utf8(&mut letter)))
        .collect();
    let dots = rt.tracker_text_width(tc, font, "...");
    match dots_from(&wide, dots, room) {
        Some(at) => {
            let mut short: String = text.chars().take(at).collect();
            short.push_str("...");
            Cow::Owned(short)
        }
        None => Cow::Borrowed(text),
    }
}

/// A picture as large as its file says, at the left edge of `place` and in the middle of its
/// height.
fn paint_picture(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    file: &str,
    place: Rect,
) {
    let Some(texture) = rt.ensure_texture(tc.ctx, tc.vfs, file) else {
        return;
    };
    let size = texture.size_vec2();
    let size = Vec2::new(tc.t(size.x), tc.t(size.y));
    let top = place.top() + ((place.height() - size.y) * 0.5).trunc();
    let min = Pos2::new(place.left(), top);
    paint_tracker_icon(painter, rt, tc, file, min, size);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui_theme::VguiPalette;

    fn wide(columns: &[TrackerColumn<'_>], screen_h: f32, room: f32) -> Vec<f32> {
        let ctx = egui::Context::default();
        let tc = TrackerCtx {
            ctx: &ctx,
            vfs: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            screen_h: screen_h as u32,
            scale: screen_h / 720.0,
            focus: None,
        };
        column_widths(&tc, columns, room)
    }

    #[test]
    fn a_long_text_ends_in_dots() {
        let ten = [10.0; 8];
        assert_eq!(dots_from(&ten, 9.0, 70.0), None, "the first letter is free");
        assert_eq!(dots_from(&ten, 9.0, 69.0), Some(7));
        assert_eq!(dots_from(&ten, 9.0, 68.0), Some(6));
        assert_eq!(dots_from(&ten, 9.0, 5.0), Some(1));
        assert_eq!(dots_from(&[], 9.0, 5.0), None);
    }

    #[test]
    fn a_growing_column_takes_what_the_others_leave_free() {
        let column = |width, grows| TrackerColumn {
            grows,
            ..TrackerColumn::new("", width)
        };
        let mut columns = [
            column(16.0, false),
            column(50.0, true),
            column(90.0, false),
            column(55.0, false),
            column(64.0, false),
        ];
        columns[4].hidden = true;
        assert_eq!(wide(&columns, 720.0, 600.0), [16.0, 439.0, 90.0, 55.0, 0.0]);
        // Read from the browser of the original at 1280x800.
        assert_eq!(
            wide(&columns, 800.0, 600.0),
            [17.0, 422.0, 100.0, 61.0, 0.0]
        );
        columns[4].hidden = false;
        assert_eq!(
            wide(&columns, 720.0, 600.0),
            [16.0, 375.0, 90.0, 55.0, 64.0]
        );
        // Without one the last column takes the rest.
        let plain = [column(128.0, false), column(80.0, false)];
        assert_eq!(wide(&plain, 720.0, 389.0), [128.0, 261.0]);
        // The columns on the right are the first to give up what they have too much of.
        assert_eq!(wide(&plain, 720.0, 140.0), [120.0, 20.0]);
    }

    /// The player list keeps its yellow row while "Mute" has the keyboard, a page of the server
    /// browser loses it to its tab.
    #[test]
    fn the_marked_row_is_bright_while_the_page_has_the_keys() {
        use crate::ui::vgui2::focus::WindowFocus;
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        let palette = VguiPalette::from(cs_assets::scheme::VguiColors::default());
        let focus = std::cell::RefCell::new(WindowFocus::default());
        let mut bright = |to: &dyn Fn(&mut WindowFocus)| {
            to(&mut focus.borrow_mut());
            let tc = TrackerCtx {
                ctx: &ctx,
                vfs: None,
                palette,
                screen_h: 720,
                scale: 1.0,
                focus: Some(&focus),
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                focus.borrow_mut().begin(&ctx, (2, 0), &[("OK", 1)]);
                let columns = [TrackerColumn::new("", 100.0)];
                let rows = [vec!["a".to_string()]];
                let list = TrackerListView::new(&columns, &rows);
                let place = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
                draw_tracker_list_view(ui, &mut rt, &tc, "list", place, &list, &mut Some(0));
                focus.borrow_mut().stop("Mute", true, true);
                focus.borrow_mut().stop("OK", true, true);
                focus.borrow_mut().end(&ctx);
            });
            out.textures_delta.clear();
            let yellow = palette.selection_bg;
            (out.shapes.iter())
                .any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == yellow))
        };
        assert!(bright(&|focus| focus.give("list")));
        assert!(bright(&|focus| focus.give("Mute")));
        assert!(!bright(&|focus| focus.give("OK")));
        assert!(!bright(&WindowFocus::give_tab));
    }

    #[test]
    fn a_title_sorts_and_the_one_before_it_decides_between_equals() {
        let rows = [[2, 1], [1, 1], [1, 2], [2, 0]];
        let compare = |column: usize, a: usize, b: usize| rows[a][column].cmp(&rows[b][column]);
        let order = |sort: ListSort| sort.order(rows.len(), &compare);
        let sort = ListSort::press(None, 1);
        assert_eq!(order(sort), [3, 0, 1, 2]);
        let sort = ListSort::press(Some(sort), 0);
        assert_eq!(order(sort), [1, 2, 3, 0]);
        let sort = ListSort::press(Some(sort), 0);
        assert_eq!(order(sort), [3, 0, 1, 2]);
        // Another title keeps the direction (0x1002cb60).
        let sort = ListSort::press(Some(sort), 1);
        assert_eq!(sort.first, (1, ListSortDir::Descending));
        assert_eq!(order(sort), [2, 0, 1, 3]);
    }

    #[test]
    fn the_keys_of_a_list_turn_whole_pages() {
        let go = |key, at, top| list_key_target(key, Some(at), top, 10);
        assert_eq!(go(Key::PageDown, 0, 0), Some(9));
        assert_eq!(go(Key::PageDown, 9, 0), Some(18));
        assert_eq!(go(Key::PageUp, 12, 9), Some(9));
        assert_eq!(go(Key::PageUp, 9, 9), Some(0));
        assert_eq!(go(Key::ArrowDown, 3, 0), Some(4));
        assert_eq!(go(Key::Enter, 3, 0), None);
    }
}
