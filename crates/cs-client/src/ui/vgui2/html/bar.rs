//! A page in a window of its own, with the scroll bars of the original's `HTML` control. The bars
//! lie over the page. The rules are from client.dll `0x100b7120` (news of the page), `0x100b6d60`
//! (its size), `0x100b7220` (the bars) and `0x100a9100` (the thumb).

use cs_vfs::Vfs;
use egui::{Color32, Id, Pos2, Rect, Sense, Vec2};

use super::HtmlDoc;
use super::fonts::{Fonts, Loader};
use super::paint::{Shown, color32, link_at, show};

/// Colours of the scroll bars.
#[derive(Debug, Clone, Copy)]
pub struct HtmlBarColors {
    pub border: Color32,
    pub back: Color32,
}

/// The room of a bar and the length of its buttons.
const BAR: i32 = 22;
/// What the browser takes for a bar of its own.
const INNER_BAR: i32 = 17;
/// One step of a button, and the seconds until it steps again while it is held.
const STEP: i32 = 5;
const FIRST_WAIT: f64 = 0.4;
const NEXT_WAIT: f64 = 0.05;
/// One step of the mouse wheel.
const WHEEL: f64 = 100.0 / 3.0;
const ARROW: Color32 = Color32::from_rgb(176, 174, 174);

/// The arrow of Marlett at 14 pixels with an empty edge. The original stretches these pixels to the
/// screen, so the edges are soft.
fn arrow(ctx: &egui::Context) -> egui::TextureHandle {
    const SIZE: [usize; 2] = [9, 6];
    let id = Id::unique("cs16_page_arrow");
    if let Some(done) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return done;
    }
    let mut pixels = vec![Color32::TRANSPARENT; SIZE[0] * SIZE[1]];
    for (row, width) in [1, 3, 5, 7].into_iter().enumerate() {
        let x = (SIZE[0] - width) / 2;
        pixels[(row + 1) * SIZE[0] + x..][..width].fill(Color32::WHITE);
    }
    let image = egui::ColorImage::new(SIZE, pixels);
    let made = ctx.load_texture("page_arrow", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, made.clone()));
    made
}

/// One bar: the range it goes over, the part of it that the thumb stands for, and where it is.
#[derive(Default)]
struct Bar {
    on: bool,
    range: i32,
    window: i32,
    value: i32,
    drag: Option<Drag>,
    /// A button that is held steps again after this time.
    next: f64,
    ready: bool,
}

/// The thumb in the hand: where the mouse took it, its ends then, and the last place of the mouse.
struct Drag {
    from: i32,
    thumb: [i32; 2],
    last: i32,
}

impl Bar {
    fn set(&mut self, value: i32) {
        self.value = value.min(self.range - self.window).max(0);
    }

    /// The ends of the thumb on a track of `length` pixels.
    fn thumb(&self, length: i32) -> [i32; 2] {
        let (range, window) = (self.range as f32, self.window as f32);
        let length = length as f32;
        let thumb = (window / range.max(1.0) * length).max(BAR as f32);
        let from = (length - thumb) * (self.value as f32 / (range - window).max(1.0));
        if (from + thumb).trunc() > length {
            return [(length - thumb) as i32, length as i32];
        }
        [from as i32, (from + thumb) as i32]
    }

    /// The value for a thumb that starts at `from`.
    fn value_at(&self, from: i32, length: i32) -> i32 {
        let (range, window) = (self.range as f32, self.window as f32);
        let length = length as f32;
        let thumb = (window / range.max(1.0) * length).max(BAR as f32);
        let value = from as f32 / (length - thumb).max(1.0) * (range - window);
        if (window + value - range).abs() < range * 0.01 {
            return self.range - self.window;
        }
        (value + 0.5) as i32
    }

    /// The mouse at `at` on a track of `length` pixels. A press beside the thumb goes on by a page.
    fn hold(&mut self, at: i32, pressed: bool, length: i32) {
        let thumb = self.thumb(length);
        if pressed {
            self.drag = None;
            if at < thumb[0] {
                self.set(self.value - self.window);
            } else if at >= thumb[1] {
                self.set(self.value + self.window);
            } else {
                self.drag = Some(Drag {
                    from: at,
                    thumb,
                    last: at,
                });
            }
        } else if let Some(drag) = &mut self.drag
            && drag.last != at
        {
            drag.last = at;
            let size = drag.thumb[1] - drag.thumb[0];
            let from = (drag.thumb[0] + at - drag.from).min(length - size).max(0);
            self.set(self.value_at(from, length));
        }
    }

    /// The buttons: `way` is -1 or 1 while one is held.
    fn press(&mut self, way: i32, now: f64) {
        if way == 0 {
            self.next = now + FIRST_WAIT;
            self.ready = true;
            return;
        }
        if self.ready {
            self.set(self.value + way * STEP);
        }
        self.ready = self.next < now;
        if self.ready {
            self.next = now + NEXT_WAIT;
        }
    }
}

/// Where a bar is in its window. `along` is 1 for the one at the right and 0 for the one below.
struct Place {
    along: usize,
    area: Rect,
}

impl Place {
    /// `seen` is the size of the page's window, `other` whether the other bar is there, too.
    fn new(window: Rect, along: usize, seen: [i32; 2], other: bool) -> Self {
        let bar = BAR as f32;
        let inner = seen[along] - if other { INNER_BAR } else { 0 };
        let (min, size) = if along == 1 {
            let length = inner + if other { 16 } else { -2 };
            (
                Pos2::new(window.right() - bar, window.top()),
                Vec2::new(bar, length as f32),
            )
        } else {
            // It goes on beyond the window when it is alone.
            (
                Pos2::new(window.left(), window.bottom() - bar - 1.0),
                Vec2::new((inner + 14) as f32, bar),
            )
        };
        Self {
            along,
            area: Rect::from_min_size(min, size),
        }
    }

    /// The part of the bar from `from` on. The one at the right leaves the last pixel free.
    fn part(&self, from: i32, length: i32) -> Rect {
        let (mut min, mut size) = (self.area.min, self.area.size());
        min[self.along] += from as f32;
        size[self.along] = length as f32;
        if self.along == 1 {
            size.x -= 1.0;
        }
        Rect::from_min_size(min, size)
    }

    fn frame(painter: &egui::Painter, area: Rect, color: Color32) {
        let line = 1.0;
        let (flat, tall) = (
            Vec2::new(area.width(), line),
            Vec2::new(line, area.height()),
        );
        // Two of the corners are painted twice.
        for (corner, size) in [
            (area.min, flat - Vec2::new(line, 0.0)),
            (area.min, tall - Vec2::new(0.0, line)),
            (area.max - flat, flat),
            (area.max - tall, tall),
        ] {
            painter.rect_filled(Rect::from_min_size(corner, size), 0.0, color);
        }
    }

    fn show(&self, ui: &egui::Ui, id: Id, colors: HtmlBarColors, bar: &mut Bar) {
        let painter = ui.painter();
        let length = self.area.size()[self.along] as i32;
        let track = length - 2 * BAR;
        let mut back = self.part(BAR, track);
        if self.along == 0 {
            back.max.y -= 1.0;
        }
        painter.rect_filled(back, 0.0, colors.back);

        let slider = ui.interact(back, id.with("track"), Sense::drag());
        let (now, pressed) = ui.input(|i| (i.time, i.pointer.primary_pressed()));
        // The slider is a pixel longer than its picture.
        let held = slider.is_pointer_button_down_on();
        match slider.interact_pointer_pos().filter(|_| held) {
            Some(at) => {
                let at = at[self.along] - back.min[self.along];
                bar.hold(at.floor() as i32, pressed, track + 1);
            }
            None => bar.drag = None,
        }
        let mut way = 0;
        for (first, name) in [(true, "less"), (false, "more")] {
            let area = self.part(if first { 0 } else { length - BAR }, BAR);
            let button = ui.interact(area, id.with(name), Sense::drag());
            if button.is_pointer_button_down_on() && button.contains_pointer() {
                way = if first { -1 } else { 1 };
            }
            Self::frame(painter, area, colors.border);
            self.arrow(ui, area, first);
        }
        bar.press(way, now);
        if way != 0 {
            ui.request_repaint();
        }

        let [from, to] = bar.thumb(track + i32::from(self.along == 0));
        let mut thumb = self.part(BAR + from, to - from);
        if self.along == 0 {
            // Its left line is one pixel before it, and hidden at the start of the track.
            thumb.min.x -= 1.0;
        }
        let track = painter.clip_rect().intersect(self.part(BAR, track + 1));
        Self::frame(&painter.with_clip_rect(track), thumb, colors.border);
    }

    /// The sign on a button. It is not in the middle, and the button cuts it.
    fn arrow(&self, ui: &egui::Ui, button: Rect, first: bool) {
        let texture = arrow(ui.ctx());
        let scale = ui.ctx().content_rect().height() / 480.0;
        let size = texture.size_vec2() * scale;
        let painter = ui
            .painter()
            .with_clip_rect(button.intersect(ui.clip_rect()));
        let mut mesh = egui::Mesh::with_texture(texture.id());
        let middle = match self.along {
            1 => Pos2::new(button.right() - 13.5, button.center().y),
            _ => Pos2::new(button.left() + 17.5, button.center().y - 0.5),
        };
        let tip = if first { -1.0 } else { 1.0 };
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let across = (x - 0.5) * size.x;
            let along = (0.5 - y) * size.y * tip;
            let corner = match self.along {
                1 => Vec2::new(across, along),
                _ => Vec2::new(along, across),
            };
            mesh.vertices.push(egui::epaint::Vertex {
                pos: middle + corner,
                uv: Pos2::new(x, y),
                color: ARROW,
            });
        }
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        painter.add(mesh);
    }
}

/// How a window shows its page. The window keeps this when it gets another page.
#[derive(Default)]
pub struct HtmlView {
    /// The size of the browser's own window. The game stretches its picture to the real one.
    size: [i32; 2],
    /// The corner of the page that is seen.
    scroll: [i32; 2],
    /// The last news: the window, the size that the page has in it, all of it, and the corner.
    known: Option<[[i32; 2]; 4]>,
    bars: [Bar; 2],
    /// Parts of a step of the wheel.
    wheel: f32,
}

impl HtmlView {
    /// Another page starts at its top.
    pub fn restart(&mut self) {
        self.scroll = [0; 2];
    }

    #[cfg(test)]
    pub(super) fn scroll(&self) -> [i32; 2] {
        self.scroll
    }

    #[cfg(test)]
    pub(super) fn size(&self) -> [i32; 2] {
        self.size
    }

    /// The page tells its sizes. As in the original, the browser then gives room to the bars that
    /// were there before. So a page keeps the whole width under its first bar until it moves. A
    /// second bar, or one that takes the place of another, changes the size and so brings more news:
    /// then all bars get their room at once.
    fn hear(&mut self, window: [i32; 2], whole: [i32; 2]) {
        let seen = self.size;
        let scroll = self.scroll;
        self.known = Some([window, seen, whole, scroll]);
        let on = [0, 1].map(|along| whole[along] > seen[along]);
        let more = self.bars.iter().any(|bar| bar.on) || on == [true; 2];
        for along in 0..2 {
            let room = if more && on[1 - along] { BAR } else { 0 };
            self.size[along] = window[along] - room;
            if self.size[along] <= 0 {
                self.size[along] = 64;
            }
        }
        if self.size != seen {
            // `0x100b6d60` moves the page to its bars again, even to those of the last page.
            self.scroll = [self.bars[0].value, self.bars[1].value];
        }
        let inner = |along: usize| if on[along] { INNER_BAR } else { 0 };
        let most = |along: usize| if on[along] { whole[along] } else { 0 };
        let ranges = [most(0) + inner(1), most(1) + seen[1] - inner(0)];
        for (along, bar) in self.bars.iter_mut().enumerate() {
            bar.on = on[along];
            bar.range = ranges[along];
            bar.window = window[along] - BAR;
            // The bar may go on after the end of the page, until the page moves again.
            if (scroll[along] - bar.value).abs() > 5 {
                bar.set(scroll[along]);
            }
        }
    }

    /// Turns the wheel by `steps`, up when they are positive.
    fn turn(&mut self, steps: f32) {
        self.wheel += steps;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        let bar = &mut self.bars[1];
        if whole != 0.0 {
            bar.set((f64::from(bar.value) - f64::from(whole) * WHEEL) as i32);
            if bar.on {
                self.scroll[1] = bar.value;
            }
        }
    }
}

/// The steps of the mouse wheel in this frame.
fn wheel(ui: &egui::Ui) -> f32 {
    ui.input(|i| {
        let steps = i.events.iter().map(|event| match event {
            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                egui::MouseWheelUnit::Point => delta.y / 40.0,
                _ => delta.y,
            },
            _ => 0.0,
        });
        steps.sum()
    })
}

/// Shows `doc` in `window` and gives the address of a link that was clicked.
pub fn show_html_page(
    ui: &mut egui::Ui,
    window: Rect,
    doc: &HtmlDoc,
    vfs: Option<&Vfs>,
    colors: HtmlBarColors,
    view: &mut HtmlView,
) -> Option<String> {
    let window = Rect::from_min_max(window.min.round(), window.max.round());
    let ctx = ui.ctx().clone();
    let id = ui.scope_id().with("cs16_page");
    let shared = Fonts::of(&ctx);
    let mut fonts = shared.lock().ok()?;
    let mut loader = Loader {
        fonts: &mut fonts,
        vfs,
    };
    let size = [window.width() as i32, window.height() as i32].map(|side| side.clamp(1, 16_384));
    if view.known.is_none() {
        view.size = size;
    }
    let response = ui.interact(window, id, Sense::click());
    if response.contains_pointer() {
        view.turn(wheel(ui));
    }
    let mut page = doc.page(view.size[0], &mut loader);
    // The size of the page may change its bars, and those the size. It ends after three times.
    for _ in 0..4 {
        let whole = [page.width, page.height];
        for along in 0..2 {
            let most = (whole[along] - view.size[along]).max(0);
            view.scroll[along] = view.scroll[along].clamp(0, most);
        }
        if view.known == Some([size, view.size, whole, view.scroll]) {
            break;
        }
        view.hear(size, whole);
        page = doc.page(view.size[0], &mut loader);
    }

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(window));
    child.set_clip_rect(window.intersect(ui.clip_rect()));
    let ui = &mut child;
    let corner = Vec2::new(view.scroll[0] as f32, view.scroll[1] as f32);
    // The original does not stretch the place of the mouse.
    let mouse = response
        .hover_pos()
        .map(|at| at - window.min.to_vec2() + corner);
    let hot = mouse.and_then(|at| link_at(&page, at, &mut loader));
    let shown = Shown {
        page: doc.number,
        width: view.size[0],
        from: view.scroll,
        size: view.size,
        hot,
    };
    let back = color32(doc.background().unwrap_or([255; 4]));
    show(ui.painter(), id, window, shown, back, &page, &mut loader);
    let on = [view.bars[0].on, view.bars[1].on];
    for along in [0, 1] {
        if on[along] {
            let place = Place::new(window, along, view.size, on[1 - along]);
            let bar = &mut view.bars[along];
            let before = bar.value;
            place.show(ui, id.with(along), colors, bar);
            if bar.value != before {
                view.scroll[along] = bar.value;
                ui.request_repaint();
            }
        }
    }
    let link = hot.filter(|_| response.clicked())?;
    doc.links.get(link).cloned()
}
