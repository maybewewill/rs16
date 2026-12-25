//! What the attributes of a tag mean for its style: `bgcolor`, `width`, `align` and so on.

use super::color::{self, Rgba};
use super::css::{self, Align, Decl, FontSize, Length, Line, Marker, Paint, Space, VAlign};
use super::dom::Node;

/// The declarations that attributes of a tag stand for.
pub(super) struct Hints<'a> {
    node: &'a Node,
    out: Vec<Decl>,
}

/// The number at the start of an attribute: pages write `10px` and `50%` there.
fn attr_length(text: &str) -> Option<Length> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (digits, unit) = text.split_at(end.unwrap_or(text.len()));
    let value = css::number(digits)?;
    Some(match unit.trim_start().starts_with('%') {
        true => Length::Percent(value),
        false => Length::Px(value.trunc()),
    })
}

pub(super) fn attr_int(text: &str) -> Option<i32> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    let value = css::number(&digits[..len])? as i32;
    Some(if text.starts_with('-') { -value } else { value })
}

impl Hints<'_> {
    fn color(&self, name: &str) -> Option<Rgba> {
        self.node.attr(name).and_then(color::attribute)
    }

    /// A length that has to be more than 0.
    fn length(&self, name: &str) -> Option<Length> {
        let length = attr_length(self.node.attr(name)?);
        length.filter(|l| !matches!(l, Length::Px(v) | Length::Percent(v) if *v <= 0.0))
    }

    fn number(&self, name: &str) -> Option<f32> {
        self.node.attr(name).and_then(attr_int).map(|v| v as f32)
    }

    fn borders(&mut self, width: f32, line: Line) {
        for side in 0..4 {
            self.out.push(Decl::BorderWidth(side, Length::Px(width)));
            self.out.push(Decl::BorderStyle(side, line));
        }
    }

    fn box_align(&mut self) {
        let align = self.node.attr("align").unwrap_or("").to_ascii_lowercase();
        self.out.extend(match align.as_str() {
            "center" | "middle" => Some(Decl::Align(Align::BoxCenter)),
            "left" => Some(Decl::Align(Align::BoxLeft)),
            "right" => Some(Decl::Align(Align::BoxRight)),
            _ => None,
        });
    }

    fn sizes(&mut self) {
        self.out.extend(self.length("width").map(Decl::Width));
        self.out.extend(self.length("height").map(Decl::Height));
    }

    fn table_part(&mut self) {
        self.out.extend(self.color("bgcolor").map(Decl::Background));
        self.box_align();
        let valign = self.node.attr("valign").unwrap_or("").to_ascii_lowercase();
        self.out.extend(match valign.as_str() {
            "top" => Some(Decl::VAlign(VAlign::Top)),
            "middle" => Some(Decl::VAlign(VAlign::Middle)),
            "bottom" => Some(Decl::VAlign(VAlign::Bottom)),
            "baseline" => Some(Decl::VAlign(VAlign::Baseline)),
            _ => None,
        });
    }

    fn table(&mut self) {
        self.sizes();
        self.out.extend(self.color("bgcolor").map(Decl::Background));
        let color = self.color("bordercolor");
        if let Some(width) = border_attr(self.node) {
            let line = if color.is_some() {
                Line::Solid
            } else {
                Line::Outset
            };
            self.borders(width as f32, line);
        }
        if let Some(color) = color {
            let side = |side| Decl::BorderColor(side, Paint::Is(color));
            self.out.extend((0..4).map(side));
        }
        if let Some(gap) = self.number("cellspacing").filter(|v| *v >= 0.0) {
            self.out
                .push(Decl::Spacing(Length::Px(gap), Length::Px(gap)));
        }
        let align = self.node.attr("align").unwrap_or("").to_ascii_lowercase();
        // The original lets the text flow around the other two; here they only stand at a side.
        let (left, right) = match align.as_str() {
            "center" => (Length::Auto, Length::Auto),
            "right" => (Length::Auto, Length::Px(0.0)),
            _ => return,
        };
        self.out.push(Decl::Margin(3, left));
        self.out.push(Decl::Margin(1, right));
    }

    /// `td` and `th`, with what their table says about all of them.
    fn cell(&mut self, table: Option<&Node>) {
        if let Some(table) = table {
            if border_attr(table).is_some_and(|w| w > 0) {
                let solid = table
                    .attr("bordercolor")
                    .and_then(color::attribute)
                    .is_some();
                self.borders(1.0, if solid { Line::Solid } else { Line::Inset });
            }
            let padding = table.attr("cellpadding").and_then(attr_int);
            if let Some(padding) = padding.filter(|p| *p >= 0) {
                let side = |side| Decl::Padding(side, Length::Px(padding as f32));
                self.out.extend((0..4).map(side));
            }
        }
        self.sizes();
        self.table_part();
        if self.node.attr("nowrap").is_some() {
            // With a width in pixels `nowrap` only keeps the cell from getting smaller than that.
            self.out.push(match self.length("width") {
                Some(Length::Px(width)) => Decl::LeastWidth(width as i32),
                _ => Decl::Space(Space::NoWrap),
            });
        }
    }

    fn rule(&mut self) {
        self.out.extend(self.length("width").map(Decl::Width));
        let color = self.color("color");
        let plain = self.node.attr("noshade").map(|_| [128, 128, 128, 255]);
        if let Some(color) = color.or(plain) {
            for side in 0..4 {
                self.out.push(Decl::BorderStyle(side, Line::Solid));
                self.out.push(Decl::BorderColor(side, Paint::Is(color)));
            }
            self.out.push(Decl::Background(color));
        }
        match self.number("size") {
            Some(size) if size > 1.0 => self.out.push(Decl::Height(Length::Px(size - 2.0))),
            Some(_) => self.out.push(Decl::BorderWidth(2, Length::Px(0.0))),
            None => {}
        }
        let align = self.node.attr("align").unwrap_or("").to_ascii_lowercase();
        match align.as_str() {
            "left" => self.out.push(Decl::Margin(3, Length::Px(0.0))),
            "right" => self.out.push(Decl::Margin(1, Length::Px(0.0))),
            _ => {}
        }
    }

    fn body(&mut self) {
        self.out.extend(self.color("bgcolor").map(Decl::Background));
        let text = self.color("text").map(Paint::Is).map(Decl::Color);
        self.out.extend(text);
        for (names, sides) in [
            (["topmargin", "marginheight"], [0, 2]),
            (["leftmargin", "marginwidth"], [3, 1]),
        ] {
            let margin = names.iter().find_map(|n| self.number(n));
            let margin = margin.filter(|m| *m >= 0.0).map(Length::Px);
            let both = margin.map(|m| sides.map(|side| Decl::Margin(side, m)));
            self.out.extend(both.into_iter().flatten());
        }
    }

    fn font(&mut self) {
        let color = self.color("color").map(Paint::Is).map(Decl::Color);
        self.out.extend(color);
        let face = self.node.attr("face").map(css::families);
        let face = face.filter(|f| !f.is_empty()).map(Decl::Families);
        self.out.extend(face);
        let size = self.node.attr("size").unwrap_or("").trim();
        if let Some(value) = attr_int(size) {
            // `+1` counts from the size 3.
            let relative = size.starts_with(['+', '-']);
            let value = if relative {
                value.saturating_add(3)
            } else {
                value
            };
            let keyword = FontSize::Keyword(value.clamp(1, 7) as u8);
            self.out.push(Decl::FontSize(keyword));
        }
    }

    /// All of them for `node`; `table` is the one around it.
    pub(super) fn all(node: &Node, table: Option<&Node>) -> Vec<Decl> {
        let mut hints = Hints {
            node,
            out: Vec::new(),
        };
        match node.tag.as_str() {
            "body" => hints.body(),
            "font" => hints.font(),
            "table" => hints.table(),
            "td" | "th" => hints.cell(table),
            "tr" | "tbody" | "thead" | "tfoot" => {
                hints.out.extend(hints.length("height").map(Decl::Height));
                hints.table_part();
            }
            "col" | "colgroup" => hints.sizes(),
            "p" | "div" => hints.box_align(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                hints.box_align();
                for decl in &mut hints.out {
                    *decl = Decl::Align(match decl {
                        Decl::Align(Align::BoxCenter) => Align::Center,
                        Decl::Align(Align::BoxRight) => Align::Right,
                        _ => Align::Left,
                    });
                }
            }
            "hr" => hints.rule(),
            "img" => hints.sizes(),
            "ul" | "ol" | "li" => {
                let marker = match node.attr("type").unwrap_or("").trim() {
                    "a" => Some(Marker::LowerAlpha),
                    "A" => Some(Marker::UpperAlpha),
                    "i" => Some(Marker::LowerRoman),
                    "I" => Some(Marker::UpperRoman),
                    "1" => Some(Marker::Decimal),
                    other => css::marker(other),
                };
                hints.out.extend(marker.map(Decl::Marker));
            }
            _ => {}
        }
        hints.out
    }
}

/// The width that `border` of a table asks for; the word alone means 1.
fn border_attr(table: &Node) -> Option<i32> {
    let text = table.attr("border")?;
    Some(match text.trim() {
        "" => 1,
        text => attr_int(text).unwrap_or(0).max(0),
    })
}
