//! Pages in a window: what is painted, links and scroll bars.

use super::super::canvas::Canvas;
use super::*;
use crate::ui::vgui2::VguiRuntime;

/// Runs `draw` in one pass and tells whether there is text of egui, and how many pictures.
fn paint_pass(mut draw: impl FnMut(&mut egui::Ui)) -> (bool, usize) {
    let ctx = egui::Context::default();
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));
    let raw = egui::RawInput {
        screen_rect: Some(area),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| draw(ui));
    out.textures_delta.clear();
    let is_text = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Text(text) => !text.galley.job.text.is_empty(),
        _ => false,
    };
    let is_picture = |s: &&egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Mesh(mesh) => mesh.texture_id != egui::TextureId::Managed(0),
        egui::Shape::Rect(rect) => rect.brush.is_some(),
        _ => false,
    };
    (
        out.shapes.iter().any(is_text),
        out.shapes.iter().filter(is_picture).count(),
    )
}

#[test]
fn gap_162_html_bullets_and_paragraphs_use_hinted_scheme_fonts_only() {
    let doc = parse_html_doc("<ul><li>First rule</li><li>Second rule</li></ul><p>Body</p>");
    let page = doc.page(600, &mut Tahoma);
    let dots = page
        .items
        .iter()
        .filter(|item| matches!(item, Item::Dot(..)));
    assert_eq!(dots.count(), 2);
    let mut rt = VguiRuntime::new();
    let (has_text, pictures) = paint_pass(|ui| {
        paint_html_doc_vgui(ui, &doc, &mut rt, None);
    });
    assert!(!has_text, "no text may be painted with the fonts of egui");
    assert_eq!(pictures, 1, "the page is one picture");
}

/// Frames of a window with something in it, with the mouse.
struct Hand {
    ctx: egui::Context,
    time: f64,
    /// The first pixels of the pictures that were made in the last frame, with their sizes.
    pictures: Vec<([usize; 2], egui::Color32)>,
}

impl Hand {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 0.0,
            pictures: Vec::new(),
        }
    }

    fn frame<T>(
        &mut self,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut egui::Ui) -> T,
    ) -> (T, Vec<egui::epaint::ClippedShape>) {
        self.time += 0.1;
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
        let raw = egui::RawInput {
            screen_rect: Some(area),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut got = None;
        let mut out = self.ctx.run_ui(raw, |ui| got = Some(draw(ui)));
        let made = out.textures_delta.set.values().flatten();
        let made = made.map(|delta| {
            let egui::ImageData::Color(image) = &delta.image;
            (image.size, image.pixels[0])
        });
        self.pictures = made.collect();
        out.textures_delta.clear();
        (got.unwrap(), out.shapes)
    }

    fn button(at: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    /// Clicks at `at` and gives what the last frame gave.
    fn click<T>(&mut self, at: egui::Pos2, mut draw: impl FnMut(&mut egui::Ui) -> T) -> T {
        self.frame(vec![egui::Event::PointerMoved(at)], &mut draw);
        self.frame(Self::button(at, true), &mut draw);
        self.frame(Self::button(at, false), &mut draw).0
    }
}

fn painted_size(doc: &HtmlDoc, width: f32) -> egui::Vec2 {
    let mut rt = VguiRuntime::new();
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(width, 480.0));
    let mut size = egui::Vec2::ZERO;
    paint_pass(|ui| {
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            paint_html_doc_vgui(ui, doc, &mut rt, None);
            size = ui.min_rect().size();
        });
    });
    size
}

#[test]
fn gap_282_long_multiword_span_wraps_inside_the_panel_width() {
    let words = "the quick brown fox jumps over the lazy dog ".repeat(6);
    let doc = parse_html_doc(&format!("<p>{words}</p>"));
    let narrow = painted_size(&doc, 220.0);
    assert!(
        narrow.x <= 221.0,
        "wrapped text must stay inside 220px, used {}",
        narrow.x
    );
    let texts = doc.texts(220);
    assert!(
        texts
            .iter()
            .all(|t| t.x + t.width <= 220 - 8 || t.text == " "),
        "{texts:?}"
    );
    let wide = painted_size(&doc, 4000.0);
    assert!(
        narrow.y > wide.y * 2.0,
        "narrow: {}, wide: {}",
        narrow.y,
        wide.y
    );
}

#[test]
fn gap_282_clicking_any_word_of_a_link_reports_its_href() {
    let doc = parse_html_doc("<a href=\"http://example.com/rules\">Read the full server rules</a>");
    let words: Vec<HtmlText> = doc.texts(1000);
    assert!(words.len() >= 5);
    for word in words {
        let (x, y) = (word.x + word.width / 2, word.y - 4);
        let mut rt = VguiRuntime::new();
        let clicked = Hand::new().click(egui::Pos2::new(x as f32, y as f32), |ui| {
            paint_html_doc_vgui(ui, &doc, &mut rt, None)
        });
        assert_eq!(
            clicked.as_deref(),
            Some("http://example.com/rules"),
            "{word:?}"
        );
    }
}

const COLORS: HtmlBarColors = HtmlBarColors {
    border: egui::Color32::RED,
    back: egui::Color32::BLACK,
};

fn window() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::new(100.0, 50.0), egui::Vec2::new(800.0, 400.0))
}

fn wheel(steps: f32) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::Vec2::new(0.0, steps),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A window with a page, and the mouse.
struct Shown {
    doc: HtmlDoc,
    view: HtmlView,
    hand: Hand,
}

impl Shown {
    fn new(html: &str) -> Self {
        let mut shown = Self {
            doc: parse_html_page(html),
            view: HtmlView::default(),
            hand: Hand::new(),
        };
        shown.frame(Vec::new());
        shown
    }

    /// One frame; it gives the first corner that is seen then.
    fn frame(&mut self, events: Vec<egui::Event>) -> [i32; 2] {
        let (doc, view) = (&self.doc, &mut self.view);
        self.hand.frame(events, |ui| {
            show_html_page(ui, window(), doc, None, COLORS, view);
        });
        self.view.scroll()
    }

    fn open(&mut self, html: &str) {
        self.doc = parse_html_page(html);
        self.view.restart();
    }

    fn click(&mut self, x: f32, y: f32) -> [i32; 2] {
        let at = egui::Pos2::new(x, y);
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(Hand::button(at, true));
        self.frame(Hand::button(at, false))
    }

    fn turn(&mut self, steps: f32) -> [i32; 2] {
        let middle = egui::Event::PointerMoved(window().center());
        self.frame(vec![middle]);
        self.frame(vec![wheel(steps)]);
        self.frame(Vec::new())
    }

    fn height(&self) -> i32 {
        self.doc.done.borrow().as_ref().unwrap().1.height
    }
}

#[test]
fn a_long_page_scrolls_by_wheel_button_and_thumb() {
    let mut page = Shown::new(&"<p>line".repeat(60));
    let end = page.height() - 400;
    assert!(end > 1100);
    // The button at the lower end, then the one at the upper end.
    page.click(888.0, 437.0);
    assert_eq!(page.click(888.0, 437.0), [0, 10]);
    assert_eq!(page.click(888.0, 60.0), [0, 5]);
    assert_eq!(page.click(888.0, 60.0), [0, 0]);
    // Seen in the original: 33, then 66.
    assert_eq!(page.turn(-1.0), [0, 33]);
    assert_eq!(page.turn(-1.0), [0, 66]);
    assert_eq!(page.turn(2.0), [0, 0]);
    // Beside the thumb it goes on by the length of the window without a bar.
    assert_eq!(page.click(888.0, 420.0), [0, 378]);
    assert_eq!(page.click(888.0, 74.0), [0, 0]);
    // The thumb goes to the end and not beyond.
    let thumb = egui::Pos2::new(888.0, 90.0);
    page.frame(vec![egui::Event::PointerMoved(thumb)]);
    page.frame(Hand::button(thumb, true));
    let mut last = 0;
    for y in [100.0, 200.0, 590.0] {
        page.frame(vec![egui::Event::PointerMoved(egui::Pos2::new(888.0, y))]);
        let now = page.frame(Vec::new())[1];
        assert!(now > last, "{y}: {now}");
        last = now;
    }
    assert_eq!(last, end);
    page.frame(Hand::button(egui::Pos2::new(888.0, 590.0), false));
    assert_eq!(page.turn(-1.0), [0, end]);
}

/// client.dll `0x100966e0`: a held button steps at once, after 0.4 seconds, and then all the time.
#[test]
fn a_button_that_is_held_goes_on() {
    let mut page = Shown::new(&"<p>line".repeat(60));
    let at = egui::Pos2::new(888.0, 437.0);
    page.frame(vec![egui::Event::PointerMoved(at)]);
    // A frame takes 0.1 seconds.
    let mut seen = vec![page.frame(Hand::button(at, true))[1]];
    seen.extend((0..8).map(|_| page.frame(Vec::new())[1]));
    assert_eq!(seen, [5, 5, 5, 5, 5, 10, 15, 20, 25]);
}

/// Seen in the original: the page is as wide as the window under its new bar, and gets narrower,
/// stretched to the window, when it moves. The next page starts with that size.
#[test]
fn a_page_gives_room_to_its_bar_when_it_moves() {
    let mut page = Shown::new(&"<p>line".repeat(60));
    assert_eq!(page.view.size(), [800, 400]);
    page.turn(-1.0);
    assert_eq!(page.view.size(), [778, 400]);
    page.turn(1.0);
    assert_eq!(page.view.size(), [778, 400]);
    page.open(&"<p>text".repeat(50));
    assert_eq!(page.frame(Vec::new()), [0, 0]);
    assert_eq!(page.view.size(), [778, 400]);
    page.open("short");
    page.frame(Vec::new());
    assert_eq!(page.view.size(), [800, 400]);
    // A bar that takes the place of another one gets its room at once.
    page.open(&"<p>line".repeat(60));
    page.frame(Vec::new());
    assert_eq!(page.view.size(), [800, 400]);
    page.open("<table width=1200><td>x</table>");
    page.frame(Vec::new());
    assert_eq!(page.view.size(), [800, 378]);
}

#[test]
fn bars_are_there_only_for_a_page_that_does_not_fit() {
    let red = |html: &str| {
        let doc = parse_html_page(html);
        let mut view = HtmlView::default();
        let (_, shapes) = Hand::new().frame(Vec::new(), |ui| {
            show_html_page(ui, window(), &doc, None, COLORS, &mut view)
        });
        let areas = shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == egui::Color32::RED => Some(r.rect),
            _ => None,
        });
        areas.reduce(|a, b| a.union(b))
    };
    assert_eq!(red("short"), None);
    // One pixel is free at the right side, two are below.
    let tall = red(&"<p>line".repeat(60)).unwrap();
    assert_eq!(
        (tall.min, tall.max),
        (egui::pos2(878.0, 50.0), egui::pos2(899.0, 448.0))
    );
    let wide = red("<table width=1200><td>x</table>").unwrap();
    assert_eq!(
        (wide.left(), wide.top(), wide.bottom()),
        (100.0, 427.0, 449.0)
    );
}

/// The same message again starts at its top, and another window gives the page another size.
#[test]
fn a_page_starts_at_its_top_and_follows_its_window() {
    let text = "<p>line".repeat(60);
    let mut page = Shown::new(&text);
    page.turn(-3.0);
    page.open(&text);
    assert_eq!(page.frame(Vec::new()), [0, 0]);
    let wide = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 500.0));
    let (doc, view) = (&page.doc, &mut page.view);
    page.hand.frame(Vec::new(), |ui| {
        show_html_page(ui, wide, doc, None, COLORS, view);
    });
    assert_eq!(page.view.size(), [878, 500]);
}

/// Seen in the original: a page with two new bars gives room to both at once, and the next one
/// starts where the last one ended when the window of the browser changes its size.
#[test]
fn two_bars_get_their_room_at_once() {
    let mut page = Shown::new(&format!(
        "<table width=1200><td>x</table>{}",
        "<p>line".repeat(40)
    ));
    assert_eq!(page.view.size(), [778, 378]);
    page.turn(-60.0);
    assert_eq!(page.view.scroll(), [0, page.height() - 378]);
    page.open(&"<p>line".repeat(40));
    let end = page.frame(Vec::new());
    assert_eq!(page.view.size(), [778, 400]);
    assert_eq!(end, [0, page.height() - 400]);
}

/// The page fills its window with its colour, white when it has none.
#[test]
fn the_window_of_a_page_is_white_without_a_colour() {
    for (html, [r, g, b]) in [
        ("x", [255, 255, 255]),
        ("<body bgcolor=#102030>x", [16, 32, 48]),
    ] {
        let page = Shown::new(html);
        let picture = ([800, 400], egui::Color32::from_rgb(r, g, b));
        let made = &page.hand.pictures;
        assert!(made.contains(&picture), "{html}: {made:?}");
    }
}

/// Draws a page without a window and gives its pixels as a function of the place.
fn drawn(html: &str, size: [i32; 2]) -> impl Fn(i32, i32) -> egui::Color32 + use<> {
    let doc = parse_html_page(html);
    let mut fonts = fonts::Fonts::default();
    let mut loader = fonts::Loader {
        fonts: &mut fonts,
        vfs: None,
    };
    let page = doc.page(size[0], &mut loader);
    let mut canvas = Canvas::new(size, egui::Color32::WHITE);
    canvas.page(&page, [0; 2], &mut loader, None);
    move |x, y| canvas.pixels[(y * size[0] + x) as usize]
}

/// A graphics card does not take a picture of any size.
#[test]
fn a_window_that_is_wider_than_a_texture_gets_more_pictures() {
    let mut page = Shown::new("<body bgcolor=#102030>x");
    let wide = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(5000.0, 300.0));
    let (doc, view) = (&page.doc, &mut page.view);
    let (_, shapes) = page.hand.frame(Vec::new(), |ui| {
        show_html_page(ui, wide, doc, None, COLORS, view);
    });
    let mut sizes: Vec<_> = page.hand.pictures.iter().map(|p| p.0).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [[904, 300], [2048, 300], [2048, 300]]);
    let areas = shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::Managed(0) => {
            Some(mesh.calc_bounds())
        }
        _ => None,
    });
    assert_eq!(areas.reduce(|a, b| a.union(b)), Some(wide));
}

/// Lines of the original: a first dash that is cut, and filled squares at both ends.
#[test]
fn dashed_lines_start_like_the_ones_of_the_original() {
    let runs = |width: i32, style: &str| {
        let at = drawn(
            &format!(
                "<body style='margin:0'><div style='width:{width}px;border-top:{style} #000'>"
            ),
            [500, 20],
        );
        let mut runs: Vec<[i32; 2]> = Vec::new();
        for x in (0..width).filter(|x| at(*x, 0) == egui::Color32::BLACK) {
            match runs.last_mut() {
                Some(run) if run[1] + 1 == x => run[1] = x,
                _ => runs.push([x, x]),
            }
        }
        runs
    };
    let wide = runs(405, "3px dashed");
    assert_eq!(wide[..3], [[0, 8], [18, 26], [36, 44]]);
    assert_eq!(wide.last(), Some(&[396, 404]));
    // Each second pixel, with both ends.
    let fine = runs(61, "1px dotted");
    assert_eq!((fine[0], fine[1]), ([0, 0], [2, 2]));
    assert_eq!((fine.len(), fine[30]), (31, [60, 60]));
}

/// Seen in the original: the pixel that two sides share belongs to the upper one at the top and to
/// the upright one below.
#[test]
fn the_sides_of_a_border_meet_like_in_the_original() {
    let at = drawn(
        "<body style='margin:0'><div style='width:20px;height:10px;border:1px solid;\
         border-color:#f00 #0f0 #00f #ff0'>",
        [40, 20],
    );
    let red = egui::Color32::from_rgb(255, 0, 0);
    let green = egui::Color32::from_rgb(0, 255, 0);
    let yellow = egui::Color32::from_rgb(255, 255, 0);
    assert_eq!((at(0, 0), at(21, 0)), (red, red));
    assert_eq!((at(0, 11), at(21, 11)), (yellow, green));
    assert_eq!(at(1, 11), egui::Color32::from_rgb(0, 0, 255));
}

/// A page from a server must not keep the game busy, however often it paints over itself.
#[test]
fn a_page_that_paints_over_itself_for_ever_ends_soon() {
    let start = std::time::Instant::now();
    let html = "<div style='background:#123;height:9999px;margin-top:-9999px'>x</div>".repeat(5000);
    let _ = drawn(&html, [800, 400]);
    let _ = drawn(&"<li style='font-size:9999px'>".repeat(5000), [800, 400]);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
