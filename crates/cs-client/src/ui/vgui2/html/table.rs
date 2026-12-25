//! Tables: the places of the cells, their borders and the rows.

use std::rc::Rc;

use super::boxes::{Boxed, Builder};
use super::color::{self, Rgba};
use super::columns::{MAX_WIDTH, share, share_out};
use super::css::{Line, VAlign};
use super::hints::attr_int;
use super::layout::{Area, LIMIT, Layout};
use super::style::{Border, Size, Style};

/// The widest `colspan` that counts.
const MAX_SPAN: i32 = 1000;
/// Places of a table: rows times columns. What is beyond is left out.
const MAX_PLACES: usize = 100_000;
const LEAST_PERCENT: f32 = 1.0 / 128.0;

pub(super) struct Cell {
    pub inner: Boxed,
    row: usize,
    /// The columns, and the rows that it covers from `row` on.
    pub col: usize,
    pub cols: usize,
    rows: usize,
}

struct Row {
    style: Rc<Style>,
    /// The `tbody` around it.
    group: Rc<Style>,
    first_of_group: bool,
}

pub(super) struct Table {
    captions: Vec<Boxed>,
    rows: Vec<Row>,
    pub cells: Vec<Cell>,
    /// Widths of `<col>` for each column.
    pub wanted: Vec<Size>,
    /// How many columns of the page each column stands for.
    pub spans: Vec<i32>,
    /// The cell at each place, by rows.
    places: Vec<Option<usize>>,
    borders: Option<Collapsed>,
}

/// The borders of a table where neighbours share one.
struct Collapsed {
    cells: Vec<[Border; 4]>,
    /// Width of the table's own border on each side.
    outside: [i32; 4],
}

/// A cell as it is found in the page, with columns of the page.
struct Found {
    inner: Boxed,
    row: usize,
    from: i32,
    to: i32,
    rows: usize,
}

impl Table {
    pub(super) fn new(b: &Builder<'_>, id: usize, style: &Rc<Style>) -> Self {
        let nodes = &b.dom.nodes;
        let mut table = Self {
            captions: Vec::new(),
            rows: Vec::new(),
            cells: Vec::new(),
            wanted: Vec::new(),
            spans: Vec::new(),
            places: Vec::new(),
            borders: None,
        };
        let mut cols: Vec<(i32, Size)> = Vec::new();
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        for &kid in &nodes[id].kids {
            let Some(own) = b.style(kid) else { continue };
            match nodes[kid].tag.as_str() {
                "caption" => table.captions.push(b.block(kid, own)),
                "colgroup" => {
                    for &col in &nodes[kid].kids {
                        if let Some(style) = b.style(col).filter(|_| nodes[col].tag == "col") {
                            cols.push((span(nodes[col].attr("span")), style.width));
                        }
                    }
                }
                "thead" => groups[0].push((kid, own)),
                "tfoot" => groups[2].push((kid, own)),
                "tbody" => groups[1].push((kid, own)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for (group, group_style) in groups.into_iter().flatten() {
            table.group(b, group, &group_style, &mut found);
        }
        table.columns(found, &cols);
        if style.collapse {
            table.collapse(style);
        }
        table
    }

    fn group(&mut self, b: &Builder<'_>, id: usize, style: &Rc<Style>, found: &mut Vec<Found>) {
        let nodes = &b.dom.nodes;
        let first = self.rows.len();
        let kids = nodes[id].kids.iter().copied();
        let rows: Vec<_> = kids
            .filter(|r| nodes[*r].tag == "tr")
            .filter_map(|r| Some((r, b.style(r)?)))
            .collect();
        let end = first + rows.len();
        // Cells of earlier rows that reach into this one: their columns and the row they end at.
        let mut covers: Vec<(i32, i32, usize)> = Vec::new();
        for (row, (id, row_style)) in (first..).zip(rows) {
            self.rows.push(Row {
                style: row_style,
                group: style.clone(),
                first_of_group: row == first,
            });
            covers.retain(|(.., last)| *last > row);
            covers.sort_unstable();
            let mut col = 0;
            for &kid in &nodes[id].kids {
                let node = &nodes[kid];
                if !matches!(node.tag.as_str(), "td" | "th") {
                    continue;
                }
                let Some(own) = b.style(kid) else { continue };
                for (from, to, _) in &covers {
                    if (*from..*to).contains(&col) {
                        col = *to;
                    }
                }
                let to = col + span(node.attr("colspan"));
                let rows = match node.attr("rowspan").and_then(attr_int) {
                    Some(0) => end - row,
                    Some(rows) => (rows.max(1) as usize).min(end - row),
                    None => 1,
                };
                if rows > 1 {
                    covers.push((col, to, row + rows));
                }
                found.push(Found {
                    inner: b.block(kid, own),
                    row,
                    from: col,
                    to,
                    rows,
                });
                col = to;
            }
        }
    }

    /// Joins the columns of the page that no cell tells apart.
    fn columns(&mut self, found: Vec<Found>, cols: &[(i32, Size)]) {
        let mut edges: Vec<i32> = found.iter().flat_map(|c| [c.from, c.to]).collect();
        let last = edges.iter().copied().max().unwrap_or(0);
        let mut at = 0;
        for (span, _) in cols {
            at = (at + span).min(last);
            edges.push(at);
        }
        edges.push(0);
        edges.sort_unstable();
        edges.dedup();
        edges.truncate(MAX_PLACES / self.rows.len().max(1) + 1);
        self.spans = edges.windows(2).map(|e| e[1] - e[0]).collect();
        let count = self.spans.len();
        self.wanted = vec![Size::Auto; count];
        let mut at = 0;
        for (span, want) in cols {
            if let Ok(column) = edges.binary_search(&at)
                && column < count
                && *span == self.spans[column]
            {
                self.wanted[column] = *want;
            }
            at += span;
        }
        self.places = vec![None; count * self.rows.len()];
        for cell in found {
            let find = |edge| edges.binary_search(&edge).unwrap_or(count).min(count);
            let (col, to) = (find(cell.from), find(cell.to));
            if col >= to {
                continue;
            }
            for row in cell.row..cell.row + cell.rows {
                for place in &mut self.places[row * count..][col..to] {
                    place.get_or_insert(self.cells.len());
                }
            }
            self.cells.push(Cell {
                inner: cell.inner,
                row: cell.row,
                col,
                cols: to - col,
                rows: cell.rows,
            });
        }
    }

    /// The cell at a place beside the table is none.
    fn at(&self, row: Option<usize>, col: Option<usize>) -> Option<usize> {
        let count = self.spans.len();
        let (row, col) = (row?, col.filter(|c| *c < count)?);
        *self.places.get(row * count + col)?
    }

    /// Finds the border that wins on each side of each cell.
    fn collapse(&mut self, style: &Style) {
        let (rows, count) = (self.rows.len(), self.spans.len());
        let mut cells = Vec::with_capacity(self.cells.len());
        for cell in &self.cells {
            let own = &cell.inner.style.border;
            let (last_row, last_col) = (cell.row + cell.rows, cell.col + cell.cols);
            let row = &self.rows[cell.row];
            let end = &self.rows[last_row - 1];
            let next = |row: Option<usize>, col: Option<usize>, side: usize| {
                let other = self.at(row, col)?;
                Some(self.cells[other].inner.style.border[side])
            };
            let mut all = [own[0]; 4];
            // Of equal borders the one of the earlier cell counts.
            let above = next(cell.row.checked_sub(1), Some(cell.col), 2);
            all[0] = stronger(above, own[0]);
            all[0] = stronger(Some(all[0]), row.style.border[0]);
            if let Some(above) = cell.row.checked_sub(1).map(|r| &self.rows[r]) {
                all[0] = stronger(Some(all[0]), above.style.border[2]);
                if row.first_of_group {
                    all[0] = stronger(Some(all[0]), above.group.border[2]);
                }
            }
            if row.first_of_group {
                all[0] = stronger(Some(all[0]), row.group.border[0]);
            }
            let below = next(Some(last_row), Some(cell.col), 0);
            all[2] = below.map_or(own[2], |b| stronger(Some(own[2]), b));
            all[2] = stronger(Some(all[2]), end.style.border[2]);
            if let Some(below) = self.rows.get(last_row) {
                all[2] = stronger(Some(all[2]), below.style.border[0]);
                if below.first_of_group {
                    all[2] = stronger(Some(all[2]), end.group.border[2]);
                    all[2] = stronger(Some(all[2]), below.group.border[0]);
                }
            } else {
                all[2] = stronger(Some(all[2]), end.group.border[2]);
            }
            all[3] = stronger(next(Some(cell.row), cell.col.checked_sub(1), 1), own[3]);
            let right = next(Some(cell.row), Some(last_col), 3);
            all[1] = right.map_or(own[1], |b| stronger(Some(own[1]), b));
            for (side, is_edge) in [
                (0, cell.row == 0),
                (1, last_col == count),
                (2, last_row == rows),
                (3, cell.col == 0),
            ] {
                if side % 2 == 1 && is_edge {
                    all[side] = stronger(Some(all[side]), row.style.border[side]);
                    all[side] = stronger(Some(all[side]), row.group.border[side]);
                }
                if is_edge {
                    all[side] = stronger(Some(all[side]), style.border[side]);
                }
            }
            cells.push(all);
        }
        let mut outside = [0; 4];
        for (cell, all) in self.cells.iter().zip(&cells) {
            let (last_row, last_col) = (cell.row + cell.rows, cell.col + cell.cols);
            // The half that is outside of the cells. For the sides the first row counts.
            if cell.row == 0 {
                outside[0] = outside[0].max(all[0].width / 2);
                if cell.col == 0 {
                    outside[3] = all[3].width / 2;
                }
                if last_col == count {
                    outside[1] = (all[1].width + 1) / 2;
                }
            }
            if last_row == rows {
                outside[2] = outside[2].max((all[2].width + 1) / 2);
            }
        }
        self.borders = Some(Collapsed { cells, outside });
    }

    /// Border and padding of a cell: all of it, and the part above the content.
    pub(super) fn cell_edge(&self, at: usize, side: usize) -> i32 {
        let style = &self.cells[at].inner.style;
        let border = match &self.borders {
            Some(shared) => {
                let width = shared.cells[at][side].width;
                (width + i32::from(side == 0 || side == 3)) / 2
            }
            None => style.border[side].width,
        };
        border + style.padding[side].of(0)
    }

    fn table_edge(&self, style: &Style, side: usize) -> i32 {
        match &self.borders {
            Some(shared) => shared.outside[side],
            None => style.border[side].width + style.padding[side].of(0),
        }
    }

    fn gaps(&self, style: &Style) -> [i32; 2] {
        if self.borders.is_some() {
            [0; 2]
        } else {
            style.spacing
        }
    }

    /// What the table needs beside its columns.
    fn around(&self, style: &Style) -> i32 {
        let gaps = self.gaps(style)[0] * (self.spans.len() as i32 + 1);
        let gaps = if self.spans.is_empty() { 0 } else { gaps };
        self.table_edge(style, 1) + self.table_edge(style, 3) + gaps
    }
}

fn span(attr: Option<&str>) -> i32 {
    attr.and_then(attr_int).unwrap_or(1).clamp(1, MAX_SPAN)
}

/// Which of two borders is painted; of equal ones the first.
fn stronger(first: Option<Border>, second: Border) -> Border {
    let Some(first) = first else { return second };
    match (first.line, second.line) {
        (Line::Hidden, _) => first,
        (_, Line::Hidden) => second,
        _ if first.width != second.width => {
            if first.width > second.width {
                first
            } else {
                second
            }
        }
        _ if second.line > first.line => second,
        _ => first,
    }
}

impl Layout<'_> {
    /// The smallest and the widest width of the table with its border.
    pub(super) fn table_widths(&mut self, table: &Table, style: &Style) -> (i32, i32) {
        let gap = table.gaps(style)[0];
        let (columns, asked) = self.table_columns(table, gap);
        let around = table.around(style);
        let min: i32 = columns.iter().map(|c| c.min).sum();
        let mut max: i32 = columns.iter().map(|c| c.max).sum();
        let (mut left, mut most, mut rest) = (100.0_f32, 0.0_f32, 0.0_f32);
        for column in &columns {
            if let Size::Percent(p) = column.want {
                let percent = p.min(left);
                most = most.max(column.max as f32 * 100.0 / percent.max(LEAST_PERCENT));
                left -= percent;
            } else {
                rest += column.max as f32;
            }
        }
        rest = rest * 100.0 / left.max(LEAST_PERCENT);
        max = max.max(rest.min(MAX_WIDTH) as i32);
        max = max.max(most.min(MAX_WIDTH) as i32).max(asked);
        let (mut min, mut max) = (min + around, max + around);
        for caption in &table.captions {
            min = min.max(self.widths(caption).0);
        }
        if let Size::Px(width) = style.width
            && width > 0
        {
            min = min.max(width);
            max = min;
        }
        (min.min(LIMIT), max.max(min).min(LIMIT))
    }

    /// The width that the table takes in `room`.
    pub(super) fn table_width(
        &mut self,
        table: &Table,
        style: &Style,
        room: i32,
        margins: i32,
    ) -> i32 {
        let (min, max) = self.table_widths(table, style);
        let width = match style.width {
            Size::Px(width) if width > 0 => width,
            Size::Percent(p) if p > 0.0 => Size::Percent(p).of(room),
            _ => (room - margins).max(0).min(max),
        };
        width.max(min).min(LIMIT)
    }

    /// Lays the table out at `x`, `y` with this width and gives its height.
    pub(super) fn table(
        &mut self,
        table: &Table,
        style: &Rc<Style>,
        [x, y, width]: [i32; 3],
        under: Rgba,
    ) -> i32 {
        let order = self.next_order();
        let mut top = y;
        for caption in &table.captions {
            let from = self.items.len();
            let margins = [0, 2].map(|side| caption.style.margin[side].of(width));
            let sides = [0, 1, 2, 3].map(|side| super::lines::edge(&caption.style, side, width));
            let area = Area {
                x: x + sides[3],
                w: (width - sides[1] - sides[3]).max(0),
                under: color::over(caption.style.background, under),
            };
            let own = self.next_order();
            let height = self.cell(caption, area) + sides[0] + sides[2];
            let items = from..self.items.len();
            top += margins[0];
            self.move_items(&items, 0, top + sides[0]);
            let border = caption.style.border;
            self.frame(
                [x, top, width, height],
                caption.style.background,
                &border,
                own,
            );
            top += height + margins[1];
        }
        let [gap_x, gap_y] = table.gaps(style);
        let (columns, _) = self.table_columns(table, gap_x);
        let widths = share_out(&columns, width - table.around(style));
        // The left side of each column, and one more at the end.
        let mut lefts = vec![x + table.table_edge(style, 3) + gap_x];
        for width in &widths {
            lefts.push(lefts[lefts.len() - 1] + width + gap_x);
        }
        let under = color::over(style.background, under);
        let first = top + table.table_edge(style, 0) + gap_y;

        // Every cell is laid out at the place 0; the rows follow from the heights.
        let mut done = Vec::with_capacity(table.cells.len());
        for (at, cell) in table.cells.iter().enumerate() {
            let own = &cell.inner.style;
            let row = &table.rows[cell.row];
            let mut back = under;
            for layer in [&row.group, &row.style, own] {
                back = color::over(layer.background, back);
            }
            let left = lefts[cell.col];
            let width = lefts[cell.col + cell.cols] - gap_x - left;
            let [above, right, below, before] = [0, 1, 2, 3].map(|side| table.cell_edge(at, side));
            let own_order = self.next_order();
            let from = self.items.len();
            let area = Area {
                x: left + before,
                w: (width - before - right).max(0),
                under: back,
            };
            let height = self.cell(&cell.inner, area) + above + below;
            done.push((from..self.items.len(), own_order, [left, width], height));
        }
        let mut ends_in = vec![Vec::new(); table.rows.len()];
        for (at, cell) in table.cells.iter().enumerate() {
            ends_in[cell.row + cell.rows - 1].push(at);
        }
        let mut tops = vec![0];
        for (at, row) in table.rows.iter().enumerate() {
            let mut bottom = tops[at] + row.style.height.of(0).max(0);
            for &cell in &ends_in[at] {
                let mut height = done[cell].3;
                if let Size::Px(asked) = table.cells[cell].inner.style.height {
                    let edges = table.cell_edge(cell, 0) + table.cell_edge(cell, 2);
                    height = height.max(asked + if self.quirks { 0 } else { edges });
                }
                bottom = bottom.max(tops[table.cells[cell].row] + height);
            }
            tops.push((bottom + gap_y).max(tops[at]).min(LIMIT));
        }
        if let Size::Px(asked) = style.height {
            let edges = table.table_edge(style, 0) + table.table_edge(style, 2) + gap_y;
            stretch(&mut tops, asked - edges, &table.rows);
        }

        for (at, (items, own_order, [left, width], height)) in done.into_iter().enumerate() {
            let cell = &table.cells[at];
            let own = &cell.inner.style;
            let row = &table.rows[cell.row];
            let place = first + tops[cell.row];
            let full = tops[cell.row + cell.rows] - gap_y - tops[cell.row];
            let down = match own.valign {
                VAlign::Middle => (full - height) / 2,
                VAlign::Bottom => full - height,
                _ => 0,
            };
            let above = table.cell_edge(at, 0);
            self.move_items(&items, 0, place + above + down.max(0));
            if !own.visible {
                continue;
            }
            let area = [left, place, width, full];
            let none = [Border {
                width: 0,
                line: Line::None,
                color: color::BLACK,
            }; 4];
            // The colours of a row and its group show in the cells only.
            for layer in [&row.group, &row.style] {
                self.frame(area, layer.background, &none, own_order);
            }
            let border = if table.borders.is_some() {
                none
            } else {
                own.border
            };
            self.frame(area, own.background, &border, own_order);
        }
        let height = first + tops[tops.len() - 1] + table.table_edge(style, 2) - top;
        let border = if table.borders.is_some() {
            let edge = |side: usize| Border {
                width: 0,
                ..style.border[side]
            };
            [edge(0), edge(1), edge(2), edge(3)]
        } else {
            style.border
        };
        if style.visible {
            self.frame([x, top, width, height], style.background, &border, order);
        }
        if let Some(shared) = &table.borders {
            self.shared_borders(table, shared, &lefts, first, &tops);
        }
        top + height - y
    }

    /// Paints the borders of a table whose cells share them, the weaker ones first.
    fn shared_borders(
        &mut self,
        table: &Table,
        shared: &Collapsed,
        lefts: &[i32],
        first: i32,
        tops: &[i32],
    ) {
        let mut lines = Vec::new();
        for (cell, all) in table.cells.iter().zip(&shared.cells) {
            let (x0, x1) = (lefts[cell.col], lefts[cell.col + cell.cols]);
            let y0 = first + tops[cell.row];
            let y1 = first + tops[cell.row + cell.rows];
            // Each line has its middle on the edge of the cell and fills the corners.
            let half = |side: usize| (all[side].width / 2, (all[side].width + 1) / 2);
            let (w, e) = (half(3).0, half(1).1);
            let (n, s) = (half(0).0, half(2).1);
            for (side, border) in all.iter().enumerate() {
                let width = border.width;
                let area = match side {
                    0 => [x0 - w, y0 - width / 2, x1 - x0 + w + e, width],
                    2 => [x0 - w, y1 - width / 2, x1 - x0 + w + e, width],
                    3 => [x0 - width / 2, y0 - n, width, y1 - y0 + n + s],
                    _ => [x1 - width / 2, y0 - n, width, y1 - y0 + n + s],
                };
                if width > 0 {
                    lines.push((side, area, *border));
                }
            }
        }
        lines.sort_by_key(|(.., b)| (b.width, b.line));
        let order = self.next_order();
        for (side, [x, y, w, h], border) in lines {
            let mut only = [Border { width: 0, ..border }; 4];
            // Inset and outset look like ridge and groove here.
            let line = match border.line {
                Line::Inset => Line::Ridge,
                Line::Outset => Line::Groove,
                line => line,
            };
            let side = if side % 2 == 0 { 0 } else { 3 };
            only[side] = Border { line, ..border };
            self.frame([x, y, w, h], [0; 4], &only, order);
        }
    }
}

/// Makes the rows of a table higher that has a height of its own.
fn stretch(tops: &mut [i32], height: i32, rows: &[Row]) {
    let mut more = height - tops[tops.len() - 1];
    if more <= 0 || rows.is_empty() {
        return;
    }
    let free = |row: &Row| row.style.height == Size::Auto;
    let mut left = rows.iter().filter(|r| free(r)).count() as i32;
    let whole = tops[tops.len() - 1].max(1);
    let (all, share_all, mut add) = (more, left == 0, 0);
    let old = tops.to_vec();
    for (at, row) in rows.iter().enumerate() {
        if share_all {
            add += share(all, old[at + 1] - old[at], whole);
        } else if free(row) {
            let part = more / left;
            add += part;
            more -= part;
            left -= 1;
        }
        tops[at + 1] += add;
    }
}
