//! Works out how each element looks: the browser's own sheet, the attributes of the tag, the
//! sheets of the page and `style`, in this order.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use super::color::{self, Rgba};
use super::css::{
    self, Align, Case, Decl, Display, FontSize, Inherit, Length, Line, LineHeight, Lines, Marker,
    Paint, Space, VAlign,
};
use super::dom::{BODY, Dom, HTML};
use super::hints::Hints;
use super::selector::{self, Compound, Pseudo, Rule, Selector, Step};

/// The sheet of the browser of build 10210 (Chromium 18), as far as it matters here. `qem` is its
/// `__qem`: a margin that is dropped at the edge of a cell or the page.
const BROWSER: &str = "
html,body,div,center,p,h1,h2,h3,h4,h5,h6,ul,ol,dir,menu,dl,dt,dd,blockquote,address,form,fieldset,
legend,pre,xmp,listing,plaintext,article,aside,footer,header,hgroup,nav,section,figure,figcaption,
summary,details,hr{display:block}
body{margin:8px} p{margin:1qem 0} center{text-align:-webkit-center}
b,strong,h1,h2,h3,h4,h5,h6,th{font-weight:bold}
h1{font-size:2em;margin:.67qem 0 .67em} h2{font-size:1.5em;margin:.83qem 0 .83em}
h3{font-size:1.17em;margin:1qem 0 1em} h4{margin:1.33qem 0 1.33em}
h5{font-size:.83em;margin:1.67qem 0 1.67em} h6{font-size:.67em;margin:2.33qem 0 2.33em}
ul,ol,dir,menu{margin:1qem 0 1em;padding-left:40px;list-style-type:disc} ol{list-style-type:decimal}
dl{margin:1qem 0 1em} dd{margin-left:40px} blockquote{margin:1qem 40px 1em 40px}
ul ul,ul ol,ol ul,ol ol{margin-top:0;margin-bottom:0}
ul ul,ol ul{list-style-type:circle} ul ul ul,ul ol ul,ol ul ul,ol ol ul{list-style-type:square}
li{display:list-item} hr{margin:.5em auto;border:1px inset #eee}
pre,xmp,listing,plaintext{font-family:monospace;white-space:pre;margin:1qem 0}
tt,code,kbd,samp{font-family:monospace} big{font-size:larger} small{font-size:smaller}
i,em,cite,var,dfn,address{font-style:italic} u,ins{text-decoration:underline}
s,strike,del{text-decoration:line-through} nobr{white-space:nowrap}
sub{vertical-align:sub;font-size:smaller} sup{vertical-align:super;font-size:smaller}
fieldset{margin:0 2px;padding:.35em .75em .625em;border:2px groove #fff} legend{padding:0 2px}
table{display:table;border-spacing:2px;border-collapse:separate;border-color:gray;text-indent:0}
tr,td,th,tbody,thead,tfoot,caption,col,colgroup{display:table-part;border-color:inherit}
tbody,thead,tfoot{vertical-align:middle} tr,td,th{vertical-align:inherit} td,th{padding:1px}
caption{text-align:-webkit-center}
select,option,input,textarea,button,rp,rt,area,param{display:none}
";

/// What it adds for a page without a document type.
const BROWSER_QUIRKS: &str = "
table{white-space:normal;line-height:normal;font-weight:normal;font-size:medium;
font-style:normal;color:-webkit-text;text-align:-webkit-auto} form{margin-bottom:1em}
";

/// Where a page is shown; this gives it its first colours and its first font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Base {
    /// The browser of the message window.
    Page,
    /// A panel in the colours of the game.
    Panel,
}
pub(super) const LINK: Rgba = [0, 0, 0xee, 255];
/// Larger letters than this are drawn at this size.
const MAX_FONT: f32 = 200.0;
const MAX_LENGTH: f32 = 100_000.0;
/// Tests of a selector on an element, for the whole page.
const MAX_TESTS: usize = 4_000_000;

/// The sizes of `font size=1` to `7`, after the one of `xx-small`: normal text, then fixed text
/// without and with a document type.
const SIZES: [[u8; 8]; 3] = [
    [9, 10, 13, 16, 18, 24, 32, 48],
    [9, 9, 10, 13, 16, 20, 26, 40],
    [9, 10, 12, 13, 16, 20, 26, 39],
];

/// A length in whole pixels, as the browser rounds it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Size {
    Auto,
    Px(i32),
    Percent(f32),
}

impl Size {
    /// The length inside of `whole`; `auto` is 0.
    pub(super) fn of(self, whole: i32) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Px(v) => v,
            Self::Percent(p) => (whole as f32 * p / 100.0) as i32,
        }
    }
}

/// Font of a run of text. The first family that exists is used.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Font {
    pub families: Arc<[String]>,
    pub pixels: u32,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Border {
    pub width: i32,
    pub line: Line,
    pub color: Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Look {
    pub color: Rgba,
    pub lines: Lines,
    pub line_color: Rgba,
}

/// The style of one element. The first part goes on to the elements inside.
#[derive(Debug, Clone)]
pub(super) struct Style {
    pub font: Font,
    /// The size before it is rounded, and the keyword it came from.
    size: f32,
    keyword: Option<u8>,
    /// Text now, and while the mouse is over its link.
    pub look: [Look; 2],
    pub line_height: LineHeight,
    pub align: Align,
    pub space: Space,
    pub letter_spacing: i32,
    pub indent: Size,
    pub case: Case,
    pub marker: Marker,
    pub collapse: bool,
    pub spacing: [i32; 2],
    pub visible: bool,
    pub link: Option<usize>,

    pub display: Display,
    pub background: Rgba,
    pub margin: [Size; 4],
    /// The margin above and below is dropped at the edge of a cell or the page.
    pub quirk: [bool; 2],
    pub padding: [Size; 4],
    pub border: [Border; 4],
    pub width: Size,
    pub min_width: Size,
    pub least_width: i32,
    pub max_width: Size,
    pub height: Size,
    pub valign: VAlign,
}

/// A border before its colour is known.
#[derive(Clone, Copy)]
struct RawBorder {
    width: f32,
    line: Line,
    color: Paint,
}

fn whole(value: f32) -> i32 {
    (value + 0.01_f32.copysign(value)).clamp(-MAX_LENGTH, MAX_LENGTH) as i32
}

impl Style {
    fn initial(quirks: bool) -> Self {
        let look = Look {
            color: color::BLACK,
            lines: Lines::default(),
            line_color: color::BLACK,
        };
        let border = Border {
            width: 0,
            line: Line::None,
            color: color::BLACK,
        };
        Self {
            font: Font {
                families: Arc::new(["times new roman".to_string()]),
                pixels: 16,
                bold: false,
                italic: false,
            },
            size: 16.0,
            keyword: Some(3),
            look: [look; 2],
            line_height: LineHeight::Normal,
            align: Align::Auto,
            space: Space::Normal,
            letter_spacing: 0,
            indent: Size::Px(0),
            case: Case::None,
            marker: Marker::Disc,
            collapse: false,
            spacing: [0; 2],
            visible: true,
            link: None,
            display: Display::Inline,
            background: [0; 4],
            margin: [Size::Px(0); 4],
            quirk: [quirks; 2],
            padding: [Size::Px(0); 4],
            border: [border; 4],
            width: Size::Auto,
            min_width: Size::Auto,
            least_width: 0,
            max_width: Size::Auto,
            height: Size::Auto,
            valign: VAlign::Baseline,
        }
    }

    fn root(base: Base) -> Self {
        let mut root = Self::initial(false);
        if base == Base::Panel {
            root.font.families = Arc::new(["verdana".to_string()]);
            (root.size, root.keyword) = (14.0, None);
            for look in &mut root.look {
                (look.color, look.line_color) = ([255, 176, 0, 255], [255, 176, 0, 255]);
            }
        }
        root
    }

    /// The style of a box without an element of its own inside `self`.
    pub(super) fn inner(&self) -> Self {
        let plain = Self::initial(false);
        Self {
            display: plain.display,
            background: plain.background,
            margin: plain.margin,
            quirk: plain.quirk,
            padding: plain.padding,
            border: plain.border,
            width: plain.width,
            min_width: plain.min_width,
            least_width: plain.least_width,
            max_width: plain.max_width,
            height: plain.height,
            valign: plain.valign,
            ..self.clone()
        }
    }

    fn is_mono(&self) -> bool {
        matches!(&self.font.families[..], [only] if only == "monospace")
    }

    fn em(&self, value: f32) -> f32 {
        self.size * value
    }

    fn pixels(&self, length: Length) -> f32 {
        match length {
            Length::Px(v) => v,
            Length::Em(v) | Length::Quirk(v) => self.em(v),
            Length::Auto | Length::Percent(_) => 0.0,
        }
    }

    fn sized(&self, length: Length) -> Size {
        match length {
            Length::Auto => Size::Auto,
            Length::Percent(p) => Size::Percent(p),
            other => Size::Px(whole(self.pixels(other))),
        }
    }

    pub(super) fn wraps(&self) -> bool {
        !matches!(self.space, Space::Pre | Space::NoWrap)
    }

    pub(super) fn keeps_spaces(&self) -> bool {
        matches!(self.space, Space::Pre | Space::PreWrap)
    }

    pub(super) fn keeps_newlines(&self) -> bool {
        self.keeps_spaces() || self.space == Space::PreLine
    }
}

fn keyword_size(keyword: u8, mono: bool, quirks: bool) -> f32 {
    let table = match (mono, quirks) {
        (false, _) => &SIZES[0],
        (true, true) => &SIZES[1],
        (true, false) => &SIZES[2],
    };
    f32::from(table[usize::from(keyword.min(7))])
}

/// Finds the rules for elements. The number of tests is bounded: a page can have many rules that
/// each look at many elements.
struct Matcher<'a> {
    dom: &'a Dom,
    tests: usize,
}

impl Matcher<'_> {
    /// Whether one element fits; `hover` tells that the mouse is over it.
    fn fits(&mut self, id: usize, part: &Compound, hover: bool) -> bool {
        self.tests = self.tests.saturating_add(1);
        if self.tests > MAX_TESTS {
            return false;
        }
        let node = &self.dom.nodes[id];
        // Without a document type the names count in any case.
        let same = |a: &str, b: &str| match self.dom.quirks {
            true => a.eq_ignore_ascii_case(b),
            false => a == b,
        };
        let link = || node.tag == "a" && node.attr("href").is_some();
        part.tag.as_ref().is_none_or(|tag| *tag == node.tag)
            && (part.id.as_ref()).is_none_or(|id| node.attr("id").is_some_and(|v| same(v, id)))
            && part.classes.iter().all(|class| {
                let have = node.attr("class").unwrap_or("");
                have.split_whitespace().any(|c| same(c, class))
            })
            && part.attrs.iter().all(|(key, value)| {
                let have = node.attr(key);
                have.is_some_and(|have| value.as_ref().is_none_or(|v| v == have))
            })
            && part.pseudo.iter().all(|pseudo| match *pseudo {
                Pseudo::Hover => hover && link(),
                Pseudo::Link => link(),
                Pseudo::Last => node.last,
                Pseudo::Nth(0, first) => node.nth == first,
                Pseudo::Nth(step, first) => {
                    let turns = node.nth - first;
                    turns % step == 0 && turns / step >= 0
                }
                Pseudo::Never => false,
            })
    }

    fn matches(&mut self, id: usize, parts: &[(Step, Compound)], hover: bool) -> bool {
        let Some(((step, part), rest)) = parts.split_first() else {
            return true;
        };
        if !self.fits(id, part, hover) {
            return false;
        }
        if rest.is_empty() {
            return true;
        }
        let parent = |id: usize| (id != HTML).then(|| self.dom.nodes[id].parent);
        let mut others = Vec::new();
        match step {
            Step::Inside | Step::Child => {
                let mut at = parent(id);
                while let Some(id) = at {
                    others.push(id);
                    at = parent(id).filter(|_| *step == Step::Inside);
                }
            }
            Step::Next | Step::Later => {
                let kids = parent(id).map_or(&[][..], |p| &self.dom.nodes[p].kids);
                let before = kids.iter().take_while(|k| **k != id);
                others.extend(before.filter(|k| !self.dom.nodes[**k].tag.is_empty()));
                others.reverse();
                others.truncate(if *step == Step::Next { 1 } else { usize::MAX });
            }
        }
        others.into_iter().any(|id| self.matches(id, rest, hover))
    }

    /// The strongest selector of `rule` for the element, and whether it needs the mouse.
    fn weight(&mut self, id: usize, rule: &Rule) -> Option<(u32, bool)> {
        for hover in [false, true] {
            let fit = |s: &&Selector| self.matches(id, &s.parts, hover);
            let best = rule.selectors.iter().filter(fit).map(|s| s.weight).max();
            if let Some(weight) = best {
                return Some((weight, hover));
            }
        }
        None
    }
}

/// Everything about the page that its elements share.
struct Page<'a> {
    dom: &'a Dom,
    matcher: Matcher<'a>,
    own: Vec<Rule>,
    links: Vec<String>,
    text: Rgba,
    link: Rgba,
}

fn browser_rules(quirks: bool) -> [&'static [Rule]; 2] {
    static RULES: OnceLock<[Vec<Rule>; 2]> = OnceLock::new();
    let [plain, more] = RULES.get_or_init(|| {
        [
            selector::sheet(BROWSER, false),
            selector::sheet(BROWSER_QUIRKS, false),
        ]
    });
    [plain, if quirks { more } else { &[] }]
}

struct Found {
    decl: Decl,
    /// Only while the mouse is over the link.
    hot: bool,
}

impl Page<'_> {
    /// The declarations for one element, the ones that win last.
    fn declarations(&mut self, id: usize, table: Option<usize>) -> Vec<Found> {
        let mut out = Vec::new();
        let found = |decl: &Decl, hot| Found {
            decl: decl.clone(),
            hot,
        };
        let mut ranked = Vec::new();
        for rules in browser_rules(self.dom.quirks) {
            for rule in rules {
                if let Some((weight, _)) = self.matcher.weight(id, rule) {
                    ranked.push((weight, rule));
                }
            }
            ranked.sort_by_key(|(weight, _)| *weight);
            for (_, rule) in ranked.drain(..) {
                out.extend(rule.decls.iter().map(|(decl, _)| found(decl, false)));
            }
        }
        let node = &self.dom.nodes[id];
        let table = table.map(|t| &self.dom.nodes[t]);
        let hints = Hints::all(node, table).into_iter();
        out.extend(hints.map(|decl| Found { decl, hot: false }));
        let mut own = Vec::new();
        for rule in &self.own {
            if let Some((weight, hot)) = self.matcher.weight(id, rule) {
                own.push((weight, hot, &rule.decls));
            }
        }
        own.sort_by_key(|(weight, ..)| *weight);
        let inline = node.attr("style").unwrap_or("");
        let inline = css::declarations(inline, self.dom.quirks);
        own.push((u32::MAX, false, &inline));
        for important in [false, true] {
            for (_, hot, decls) in &own {
                let now = decls.iter().filter(|(_, i)| *i == important);
                out.extend(now.map(|(decl, _)| found(decl, *hot)));
            }
        }
        out
    }

    fn font(&self, style: &mut Style, parent: &Style, decl: &Decl) {
        let quirks = self.dom.quirks;
        match decl {
            Decl::Families(families) => {
                let mono = style.is_mono();
                style.font.families = families.clone();
                let now = style.is_mono();
                // Fixed text is smaller unless the page gives a size.
                if mono != now {
                    style.size = match style.keyword {
                        Some(keyword) => keyword_size(keyword, now, quirks),
                        None if now => style.size * 13.0 / 16.0,
                        None => style.size * 16.0 / 13.0,
                    };
                }
            }
            Decl::Inherit(Inherit::Families) => {
                self.font(style, parent, &Decl::Families(parent.font.families.clone()));
            }
            Decl::Inherit(Inherit::FontSize) => {
                (style.size, style.keyword) = (parent.size, parent.keyword);
            }
            Decl::FontSize(size) => {
                style.keyword = None;
                style.size = match *size {
                    FontSize::Keyword(keyword) => {
                        style.keyword = Some(keyword);
                        keyword_size(keyword, style.is_mono(), quirks)
                    }
                    FontSize::Larger => parent.size * 1.2,
                    FontSize::Smaller => parent.size / 1.2,
                    FontSize::Length(Length::Percent(p)) => parent.size * p / 100.0,
                    FontSize::Length(length) => parent.pixels(length),
                };
            }
            Decl::Bold(bold) => style.font.bold = *bold,
            Decl::Italic(italic) => style.font.italic = *italic,
            Decl::Inherit(Inherit::Bold) => style.font.bold = parent.font.bold,
            Decl::Inherit(Inherit::Italic) => style.font.italic = parent.font.italic,
            _ => {}
        }
        style.size = style.size.clamp(0.0, MAX_FONT);
    }

    fn color(&self, paint: Paint, parent: Rgba) -> Rgba {
        match paint {
            Paint::Is(color) => color,
            Paint::Text | Paint::Inherit => parent,
            Paint::Page => self.text,
        }
    }

    fn apply(&self, s: &mut Style, parent: &Style, borders: &mut [RawBorder; 4], decl: &Decl) {
        match *decl {
            Decl::Background(color) => s.background = color,
            Decl::LineHeight(LineHeight::Length(Length::Percent(p))) => {
                let height = Length::Px(s.size * p / 100.0);
                s.line_height = LineHeight::Length(height);
            }
            Decl::LineHeight(LineHeight::Length(length)) => {
                s.line_height = LineHeight::Length(Length::Px(s.pixels(length)));
            }
            Decl::LineHeight(height) => s.line_height = height,
            Decl::Align(align) => s.align = align,
            Decl::VAlign(valign) => s.valign = valign,
            Decl::Space(space) => s.space = space,
            Decl::Margin(side, length) => {
                s.margin[side] = s.sized(length);
                if side % 2 == 0 {
                    s.quirk[side / 2] = matches!(length, Length::Quirk(_));
                }
            }
            Decl::Padding(side, length) => s.padding[side] = s.sized(length),
            Decl::BorderWidth(side, length) => borders[side].width = s.pixels(length),
            Decl::BorderStyle(side, line) => borders[side].line = line,
            Decl::BorderColor(side, Paint::Inherit) => {
                borders[side].color = Paint::Is(parent.border[side].color);
            }
            Decl::BorderColor(side, color) => borders[side].color = color,
            Decl::Width(length) => s.width = s.sized(length),
            Decl::MinWidth(length) => s.min_width = s.sized(length),
            Decl::LeastWidth(width) => s.least_width = width,
            Decl::MaxWidth(length) => s.max_width = s.sized(length),
            Decl::Height(length) => s.height = s.sized(length),
            Decl::LetterSpacing(length) => s.letter_spacing = whole(s.pixels(length)),
            Decl::Indent(length) => s.indent = s.sized(length),
            Decl::Case(case) => s.case = case,
            Decl::Display(display) => s.display = display,
            Decl::Marker(marker) => s.marker = marker,
            Decl::Collapse(collapse) => s.collapse = collapse,
            Decl::Spacing(x, y) => s.spacing = [x, y].map(|v| whole(s.pixels(v)).max(0)),
            Decl::Visible(visible) => s.visible = visible,
            Decl::Inherit(Inherit::Align) => s.align = parent.align,
            Decl::Inherit(Inherit::VAlign) => s.valign = parent.valign,
            Decl::Inherit(Inherit::LineHeight) => s.line_height = parent.line_height,
            Decl::Inherit(Inherit::Space) => s.space = parent.space,
            Decl::Inherit(Inherit::Background) => s.background = parent.background,
            Decl::Color(_) | Decl::Lines(_) => {}
            _ => {}
        }
    }

    fn style(&mut self, id: usize, parent: &Style, table: Option<usize>) -> Style {
        let mut s = parent.inner();
        let node = &self.dom.nodes[id];
        let is_link = node.tag == "a" && node.attr("href").is_some();
        if is_link {
            let href = node.attr("href").unwrap_or("").to_string();
            s.link = Some(self.links.len());
            self.links.push(href);
        }
        let decls = self.declarations(id, table);
        let cold = decls.iter().filter(|f| !f.hot).map(|f| &f.decl);
        for decl in cold.clone().filter(|d| d.is_font()) {
            self.font(&mut s, parent, decl);
        }
        // The size 0 stays: such text takes no place.
        s.font.pixels = match s.size {
            size if size <= 0.0 => 0,
            size => size.max(6.0).round() as u32,
        };
        let mut borders = [RawBorder {
            width: 3.0,
            line: Line::None,
            color: Paint::Text,
        }; 4];
        for decl in cold.filter(|d| !d.is_font()) {
            self.apply(&mut s, parent, &mut borders, decl);
        }
        if self.dom.nodes[id].tag == "th" && s.align == Align::Auto {
            s.align = Align::Center;
        }
        let quirks = self.dom.quirks;
        let (tag, display) = (self.dom.nodes[id].tag.as_str(), s.display);
        // `<center>` moves a table, but not the text in its cells.
        if tag == "table" && matches!(s.align, Align::BoxLeft | Align::BoxCenter | Align::BoxRight)
        {
            s.align = Align::Auto;
        }
        for (hot, look) in s.look.iter_mut().enumerate() {
            let outer = parent.look[hot];
            let mut own = Lines::default();
            if is_link {
                look.color = self.link;
                own.under = true;
            }
            for found in decls.iter().filter(|f| hot == 1 || !f.hot) {
                match found.decl {
                    Decl::Color(color) => look.color = self.color(color, outer.color),
                    Decl::Lines(lines) => own = lines,
                    _ => {}
                }
            }
            let inside = matches!(display, Display::Table | Display::InlineBlock);
            let from = if inside {
                Lines::default()
            } else {
                outer.lines
            };
            look.lines = Lines {
                under: own.under || from.under,
                through: own.through || from.through,
                over: own.over || from.over,
            };
            // A line has the colour of the element that draws it, or of the last `<font>`.
            let own = own != Lines::default() || (quirks && matches!(tag, "font" | "a"));
            look.line_color = if own { look.color } else { outer.line_color };
        }
        for (border, raw) in s.border.iter_mut().zip(borders) {
            let none = matches!(raw.line, Line::None | Line::Hidden);
            // The thinnest line has one pixel.
            let width = match raw.width {
                w if none || w <= 0.0 => 0,
                w => whole(w).max(1),
            };
            *border = Border {
                width,
                line: raw.line,
                color: self.color(raw.color, s.look[0].color),
            };
        }
        s
    }
}

pub(super) struct Styles {
    pub of: Vec<Option<Rc<Style>>>,
    pub links: Vec<String>,
}

/// The style of every element that is part of the page.
pub(super) fn compute(dom: &Dom, base: Base) -> Styles {
    let body = &dom.nodes[BODY];
    let link = body.attr("link").and_then(color::attribute).unwrap_or(LINK);
    let mut page = Page {
        dom,
        matcher: Matcher { dom, tests: 0 },
        own: selector::sheet(&dom.sheet, dom.quirks),
        links: Vec::new(),
        text: color::BLACK,
        link,
    };
    let mut of: Vec<Option<Rc<Style>>> = vec![None; dom.nodes.len()];
    let root = Style::root(base);
    page.text = root.look[0].color;
    let mut todo = vec![(HTML, None, None)];
    while let Some((id, parent, table)) = todo.pop() {
        let parent: Option<Rc<Style>> = parent;
        let style = page.style(id, parent.as_deref().unwrap_or(&root), table);
        if id == BODY {
            page.text = style.look[0].color;
        }
        let style = Rc::new(style);
        let node = &dom.nodes[id];
        let table = if node.tag == "table" { Some(id) } else { table };
        // The last one goes first onto the pile, so that links count in the order of the page.
        for kid in node.kids.iter().rev() {
            if !dom.nodes[*kid].tag.is_empty() {
                todo.push((*kid, Some(style.clone()), table));
            }
        }
        of[id] = Some(style);
    }
    Styles {
        of,
        links: page.links,
    }
}
