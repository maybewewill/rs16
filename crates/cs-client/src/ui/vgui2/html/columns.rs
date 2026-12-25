//! The widths of the columns of a table, by the rules of the old browser (WebKit's
//! `AutoTableLayout`), which are not those of today: whole pixels and a few habits of its own.

use super::boxes::Kind;
use super::layout::Layout;
use super::style::Size;
use super::table::Table;

/// The widest table that a percentage asks for.
pub(super) const MAX_WIDTH: f32 = 15_000.0;

/// A column while the widths are worked out.
#[derive(Clone, Copy)]
pub(super) struct Column {
    pub want: Size,
    pub min: i32,
    pub max: i32,
    /// No cell has anything in it.
    pub empty: bool,
}

/// `part` of `whole` as a share of `room`.
pub(super) fn share(room: i32, part: i32, whole: i32) -> i32 {
    match whole {
        0 => 0,
        _ => (i64::from(room) * i64::from(part) / i64::from(whole)) as i32,
    }
}

impl Layout<'_> {
    /// The cell's own widths with its border and padding, and the width that it asks for.
    fn cell_widths(&mut self, table: &Table, at: usize) -> (i32, i32, Size) {
        let cell = &table.cells[at];
        let style = &cell.inner.style;
        let sides = table.cell_edge(at, 1) + table.cell_edge(at, 3);
        let known = cell.inner.widths.get();
        let (min, mut max) = known.unwrap_or_else(|| self.content_widths(&cell.inner));
        cell.inner.widths.set(Some((min, max)));
        let mut want = match style.width {
            Size::Auto if cell.cols == 1 => table.wanted[cell.col],
            width => width,
        };
        if let Size::Px(width) = want {
            max = min.max(if width > 0 { width } else { max });
            want = if width > 0 {
                Size::Px(width + sides)
            } else {
                Size::Auto
            };
        }
        let min = min.max(style.min_width.of(0));
        let least = (min + sides).max(style.least_width);
        (least, (max + sides).max(least), want)
    }

    /// The columns with what their cells need (`computePreferredLogicalWidths`), and the width that
    /// percentages of joined cells ask for.
    pub(super) fn table_columns(&mut self, table: &Table, gap: i32) -> (Vec<Column>, i32) {
        let new = |want: &Size| Column {
            want: *want,
            min: 0,
            max: 0,
            empty: true,
        };
        let mut columns: Vec<Column> = table.wanted.iter().map(new).collect();
        // The cells that gave a column its width and its widest content.
        let mut fixed_by = vec![None; columns.len()];
        let mut widest = vec![None; columns.len()];
        let mut joined = Vec::new();
        for (at, cell) in table.cells.iter().enumerate() {
            let (min, max, want) = self.cell_widths(table, at);
            let style = &cell.inner.style;
            let has_edge = (0..4).any(|side| super::lines::edge(style, side, 0) > 0);
            let blank = matches!(&cell.inner.kind, Kind::Lines(l) if l.is_empty()) && !has_edge;
            for column in &mut columns[cell.col..cell.col + cell.cols] {
                column.empty &= blank;
            }
            if cell.cols > 1 {
                joined.push((at, min, max, want));
                continue;
            }
            let column = &mut columns[cell.col];
            column.min = column.min.max(min).max(i32::from(!blank));
            if max > column.max {
                column.max = max;
                widest[cell.col] = Some(at);
            }
            match (want, column.want) {
                (Size::Px(_), Size::Percent(_)) | (Size::Auto, _) => {}
                (Size::Px(width), Size::Px(have)) if fixed_by[cell.col].is_some() => {
                    if width > have || (width == have && widest[cell.col] == Some(at)) {
                        column.want = want;
                        fixed_by[cell.col] = Some(at);
                    }
                }
                (Size::Px(_), _) => {
                    column.want = want;
                    fixed_by[cell.col] = Some(at);
                }
                (Size::Percent(p), Size::Percent(have)) if p <= have => {}
                (Size::Percent(p), _) if p > 0.0 => column.want = want,
                _ => {}
            }
        }
        for (i, column) in columns.iter_mut().enumerate() {
            // Without a document type a width is dropped when another cell needs more.
            if let Size::Px(width) = column.want
                && self.quirks
                && column.max > width
                && fixed_by[i].is_some()
                && fixed_by[i] != widest[i]
            {
                column.want = Size::Auto;
            }
            column.max = column.max.max(column.min);
        }
        joined.sort_by_key(|(at, ..)| {
            let cell = &table.cells[*at];
            table.spans[cell.col..cell.col + cell.cols]
                .iter()
                .sum::<i32>()
        });
        let own = columns.clone();
        let mut asked = 0;
        for (at, min, max, want) in joined {
            let cell = &table.cells[at];
            let range = cell.col..cell.col + cell.cols;
            let gaps = gap * (cell.cols as i32 - 1);
            let part = &mut columns[range.clone()];
            asked = asked.max(join(part, &own[range], [min - gaps, max - gaps], want));
        }
        (columns, asked)
    }
}

/// Gives a cell over several columns its room (`calcEffectiveLogicalWidth`). `own` has the columns
/// before any such cell. The answer is the width of the table that a percentage asks for.
fn join(columns: &mut [Column], own: &[Column], need: [i32; 2], want: Size) -> i32 {
    let [mut min, mut max] = need;
    let mut want = want;
    let (mut percent, mut fixed) = (0.0_f32, 0);
    let (mut all_percent, mut all_fixed, mut some_auto) = (true, true, false);
    for (column, own) in columns.iter_mut().zip(own) {
        match own.want {
            Size::Percent(p) => {
                percent += p;
                all_fixed = false;
            }
            Size::Px(width) if width > 0 => {
                fixed += width;
                all_percent = false;
            }
            _ => {
                some_auto = true;
                all_fixed = false;
                match column.want {
                    Size::Percent(p) => percent += p,
                    _ => {
                        column.want = Size::Auto;
                        all_percent = false;
                    }
                }
            }
        }
    }
    let mut span_min: i32 = columns.iter().map(|c| c.min).sum();
    let mut span_max: i32 = columns.iter().map(|c| c.max).sum();
    let mut asked = 0;
    if let Size::Percent(p) = want {
        if p <= 0.0 || percent > p || all_percent {
            want = Size::Auto;
        } else {
            asked = (span_max.max(max) as f32 * 100.0 / p).min(MAX_WIDTH) as i32;
            let mut missing = p - percent;
            let is_percent = |c: &Column| matches!(c.want, Size::Percent(_));
            let mut rest: i32 = columns
                .iter()
                .filter(|c| !is_percent(c))
                .map(|c| c.max)
                .sum();
            for column in columns.iter_mut().filter(|c| !is_percent(c)) {
                if rest <= 0 {
                    break;
                }
                let part = missing * column.max as f32 / rest as f32;
                rest -= column.max;
                missing -= part;
                column.want = if part > 0.0 {
                    Size::Percent(part)
                } else {
                    Size::Auto
                };
            }
        }
    }
    if min > span_min {
        if all_fixed {
            for (column, own) in columns.iter_mut().zip(own) {
                if fixed <= 0 {
                    break;
                }
                let width = own.want.of(0);
                let part = column.min.max(share(min, width, fixed));
                fixed -= width;
                min -= part;
                column.min = part;
            }
        } else if all_percent && percent > 0.0 {
            let (all, all_max) = (min as f32, max as f32);
            for column in columns.iter_mut() {
                if let Size::Percent(p) = column.want {
                    column.min = column.min.max((p * all / percent) as i32);
                    column.max = (p * all_max / percent) as i32;
                }
            }
        } else {
            let mut rest_max = span_max;
            // First the columns with a width, then the others.
            let mut given = vec![false; columns.len()];
            for (i, (column, own)) in columns.iter_mut().zip(own).enumerate() {
                if let Size::Px(width) = own.want
                    && width > 0
                    && some_auto
                    && fixed <= min
                    && rest_max >= 0
                {
                    let part = column.min.max(width);
                    fixed -= width;
                    span_min -= column.min;
                    rest_max -= column.max;
                    min -= part;
                    column.min = part;
                    given[i] = true;
                }
            }
            for (i, column) in columns.iter_mut().enumerate() {
                if given[i] || rest_max < 0 || span_min >= min {
                    continue;
                }
                let part = if rest_max == 0 {
                    min
                } else {
                    share(min, column.max, rest_max)
                };
                let part = part.max(column.min).min(column.min + (min - span_min));
                rest_max -= column.max;
                span_min -= column.min;
                min -= part;
                column.min = part;
            }
        }
    }
    if !matches!(want, Size::Percent(_)) && max > span_max {
        for column in columns.iter_mut() {
            if span_max < 0 {
                break;
            }
            let part = if span_max == 0 {
                max
            } else {
                share(max, column.max, span_max)
            };
            let part = part.max(column.max);
            span_max -= column.max;
            max -= part;
            column.max = part;
        }
    }
    for column in columns {
        column.max = column.max.max(column.min);
    }
    asked
}

/// Shares `room` out between the columns (`AutoTableLayout::layout`).
pub(super) fn share_out(columns: &[Column], room: i32) -> Vec<i32> {
    let mut out: Vec<i32> = columns.iter().map(|c| c.min).collect();
    let mut left = room - out.iter().sum::<i32>();
    let is_auto = |c: &Column| c.want == Size::Auto || c.want == Size::Px(0);
    let is_free = |c: &Column| is_auto(c) && !c.empty;
    let fixed = |c: &Column| match c.want {
        Size::Px(width) if width > 0 => Some(width),
        _ => None,
    };
    let percent = |c: &Column| match c.want {
        Size::Percent(p) => Some(p),
        _ => None,
    };
    let mut all_percent: f32 = columns.iter().filter_map(percent).sum();
    if left > 0 {
        for (column, width) in columns.iter().zip(&mut out) {
            if let Some(p) = percent(column) {
                let part = column.min.max(Size::Percent(p).of(room));
                left += *width - part;
                *width = part;
            }
        }
        if all_percent > 100.0 {
            let mut excess = (room as f32 * (all_percent - 100.0) / 100.0) as i32;
            for (column, width) in columns.iter().zip(&mut out).rev() {
                if percent(column).is_some() {
                    let less = (*width).min(excess);
                    excess -= less;
                    let part = column.min.max(*width - less);
                    left += *width - part;
                    *width = part;
                }
            }
        }
    }
    if left > 0 {
        for (column, width) in columns.iter().zip(&mut out) {
            if let Some(part) = fixed(column).filter(|w| *w > *width) {
                left += *width - part;
                *width = part;
            }
        }
    }
    let free = columns.iter().filter(|c| is_free(c));
    let mut total: i32 = free.clone().map(|c| c.max).sum();
    if left > 0 && total > 0 {
        left += free.map(|c| c.min).sum::<i32>();
        for (column, width) in columns.iter().zip(&mut out) {
            if is_free(column) && total > 0 {
                let part = (*width).max(share(left, column.max, total));
                left -= part;
                total -= column.max;
                *width = part;
            }
        }
    }
    let mut total: i32 = columns
        .iter()
        .filter(|c| fixed(c).is_some())
        .map(|c| c.max)
        .sum();
    if left > 0 && total > 0 {
        for (column, width) in columns.iter().zip(&mut out) {
            if fixed(column).is_some() {
                let part = share(left, column.max, total);
                left -= part;
                total -= column.max;
                *width += part;
            }
        }
    }
    if left > 0 && all_percent > 0.0 && all_percent < 100.0 {
        for (column, width) in columns.iter().zip(&mut out) {
            if let Some(p) = percent(column).filter(|_| all_percent > 0.0 && left > 0) {
                let part = (left as f32 * p / all_percent) as i32;
                left -= part;
                all_percent -= p;
                *width += part;
            }
        }
    }
    let blank = |c: &Column| is_auto(c) && c.empty;
    let mut count = columns.iter().filter(|c| !blank(c)).count() as i32;
    if left > 0 && count > 0 {
        for (column, width) in columns.iter().zip(&mut out).rev() {
            if !blank(column) {
                let part = left / count;
                left -= part;
                count -= 1;
                *width += part;
            }
        }
    }
    // Too wide: first the free columns give something back, then the others.
    let kinds: [&dyn Fn(&Column) -> bool; 3] =
        [&is_auto, &|c| fixed(c).is_some(), &|c| percent(c).is_some()];
    for kind in kinds {
        let over = |(c, w): (&Column, &i32)| if kind(c) { w - c.min } else { 0 };
        let mut beyond: i32 = columns.iter().zip(&out).map(over).sum();
        for (column, width) in columns.iter().zip(&mut out).rev() {
            if left >= 0 || beyond <= 0 {
                break;
            }
            if kind(column) {
                let more = *width - column.min;
                let less = share(left, more, beyond);
                *width += less;
                left -= less;
                beyond -= more;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(want: Size, min: i32, max: i32) -> Column {
        Column {
            want,
            min,
            max,
            empty: false,
        }
    }

    /// Two columns of 80 % in 100 pixels: the last one gives back what is too much.
    #[test]
    fn percentages_over_a_hundred_are_taken_from_the_last_column() {
        let columns = [column(Size::Percent(80.0), 36, 36); 2];
        assert_eq!(share_out(&columns, 88), [52, 36]);
    }

    #[test]
    fn free_columns_share_by_their_widest_content() {
        let columns = [
            column(Size::Auto, 10, 30),
            column(Size::Px(50), 10, 50),
            column(Size::Auto, 10, 70),
        ];
        assert_eq!(share_out(&columns, 250), [60, 50, 140]);
        // Nothing left: every column has at least its smallest width.
        assert_eq!(share_out(&columns, 5), [10, 10, 10]);
    }
}
