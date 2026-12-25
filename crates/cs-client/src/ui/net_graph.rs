//! `net_graph` (hw.dll `0x101e04f0`): the last updates of the server, the last commands to it and
//! the numbers over them.

use cs_clientcore::{NetGraphTelemetry, UPDATE_BACKUP};
use cs_cvar::CVarRegistry;
use cs_proto48::messages::UpdateLoad;
use egui::{Color32, Pos2, Rect, Vec2};

use crate::ui::hud::{HudFontCtx, fill_additive_color, hud_paint_engine_text};

/// So many columns stay from one picture to the next.
const COLUMNS: u32 = 1024;
/// The strip of the commands at the bottom.
const LERP_HEIGHT: i32 = 24;
/// Above this row of the strip the picture is ahead of the server.
const LERP_LIMIT: i32 = 8;
const TEXT: Color32 = Color32::from_rgb(229, 229, 178);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrival {
    /// How high its latency reaches.
    Taken(i32),
    Refused,
    Lost,
}

/// An update as it is drawn.
#[derive(Debug, Clone, Copy)]
struct Update {
    arrival: Arrival,
    choked: bool,
    load: UpdateLoad,
    bytes: u16,
}

/// A command as it is drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Command {
    lerp: f32,
    held: bool,
}

/// What `net_graph` keeps between two pictures.
#[derive(Debug, Clone)]
pub struct NetGraph {
    updates: Vec<Update>,
    commands: Vec<Command>,
    /// Eased from picture to picture.
    frametime: f64,
    loss: f32,
    choke: f32,
    /// The size of the last command that went out.
    sent: u32,
}

impl Default for NetGraph {
    fn default() -> Self {
        let update = Update {
            arrival: Arrival::Taken(0),
            choked: false,
            load: UpdateLoad::default(),
            bytes: 0,
        };
        Self {
            updates: vec![update; COLUMNS as usize],
            commands: vec![Command::default(); COLUMNS as usize],
            frametime: 0.0,
            loss: 0.0,
            choke: 0.0,
            sent: 0,
        }
    }
}

/// `Draw_FillRGBA` of the graph: many small boxes in one mesh.
struct Fills<'a>(&'a mut egui::Mesh);

impl Fills<'_> {
    fn fill(&mut self, x: i32, y: i32, size: (i32, i32), [r, g, b, a]: [u8; 4]) {
        let at = Pos2::new(x as f32, y as f32);
        let rect = Rect::from_min_size(at, Vec2::new(size.0 as f32, size.1 as f32));
        let color = fill_additive_color(Color32::from_rgb(r, g, b), a);
        self.0.add_colored_rect(rect, color);
    }

    fn dot(&mut self, x: i32, y: i32, color: [u8; 4]) {
        self.fill(x, y, (1, 1), color);
    }
}

/// Where the graph stands.
#[derive(Debug, Clone, Copy)]
struct Place {
    x: i32,
    wide: i32,
    /// The row of an update without latency.
    base: i32,
    /// `graphheight`.
    high: f32,
    /// The height of the screen.
    screen: i32,
}

impl Place {
    fn new(cvars: &CVarRegistry, screen: Vec2) -> Self {
        let (width, height) = (screen.x as i32, screen.y as i32);
        let mut wide = (cvars.get_f32("net_graphwidth") as i32).min(COLUMNS as i32);
        if width < wide + 10 {
            wide = width - 10;
        }
        let x = match cvars.get_f32("net_graphpos") as i32 {
            1 => width - wide - 5,
            2 => (width - wide - 10) / 2,
            _ => 5,
        };
        Self {
            x,
            wide,
            base: height - LERP_HEIGHT - 5,
            high: cvars.get_f32("graphheight"),
            screen: height,
        }
    }

    /// The columns from the newest, at the right, to the oldest.
    fn columns(self) -> impl Iterator<Item = (u32, i32)> {
        (0..self.wide).map(move |i| (i as u32, self.x + self.wide - 1 - i))
    }

    /// The first and the last four columns are marked.
    fn at_edge(self, i: u32) -> bool {
        i <= 3 || i as i32 >= self.wide - 4
    }

    /// The upper edge of the updates.
    fn top(self) -> i32 {
        (self.base as f32 - self.high) as i32
    }
}

/// The colour of row `i` of the command strip (the table at hw.dll `0x104c7ad8`).
fn lerp_color(i: i32) -> [u8; 4] {
    let mix = |from: [f32; 3], step: [f32; 3], part: f32| {
        let [r, g, b] = std::array::from_fn(|k| (from[k] + part * step[k]) as u8);
        [r, g, b, 255]
    };
    let i = i.clamp(0, LERP_HEIGHT - 1);
    if i < LERP_LIMIT {
        mix([63.0, 0.0, 100.0], [-63.0, 63.0, 155.0], i as f32 * 0.125)
    } else {
        let part = (i - LERP_LIMIT) as f32 * 0.0625;
        mix([255.0, 127.0, 0.0], [-5.0, -127.0, 0.0], part)
    }
}

impl NetGraph {
    fn update(&self, sequence: u32) -> &Update {
        &self.updates[(sequence % COLUMNS) as usize]
    }

    /// Takes over what the connection knows; the largest of its updates comes back.
    fn follow(&mut self, net: &NetGraphTelemetry, high: f32) -> i32 {
        let (mut lost, mut choked, mut largest) = (0, 0, 0);
        for back in 0..UPDATE_BACKUP {
            let sequence = net.incoming().wrapping_sub(back);
            let seen = net.update(sequence);
            let arrival = if seen.refused {
                Arrival::Refused
            } else if seen.lost {
                Arrival::Lost
            } else {
                let latency = (seen.latency.min(1.0) + 0.1) / 1.1;
                Arrival::Taken((latency * f64::from(high - LERP_HEIGHT as f32 - 2.0)) as i32)
            };
            lost += u32::from(seen.lost);
            choked += u32::from(seen.choked);
            largest = largest.max(i32::from(seen.bytes));
            self.updates[(sequence % COLUMNS) as usize] = Update {
                arrival,
                choked: seen.choked,
                load: seen.load,
                bytes: seen.bytes,
            };

            let sequence = net.outgoing().wrapping_sub(back);
            let made = net.command(sequence);
            self.commands[(sequence % COLUMNS) as usize] = Command {
                lerp: made.lerp,
                held: made.held,
            };
        }
        let percent = |count: u32| count as f32 * 100.0 / UPDATE_BACKUP as f32;
        self.loss = 0.5 * percent(lost) + 0.5 * self.loss;
        self.choke = 0.5 * percent(choked) + 0.5 * self.choke;
        largest.min(1000)
    }

    /// The numbers, in every mode.
    fn texts(
        &mut self,
        cvars: &CVarRegistry,
        net: &NetGraphTelemetry,
        place: Place,
        frametime: f64,
        mode: i32,
    ) -> Vec<(i32, i32, String)> {
        self.frametime = 0.5 * self.frametime + 0.5 * frametime;
        if self.frametime <= 0.0 {
            return Vec::new();
        }
        let (x, y) = (place.x, place.top());
        let mut texts = vec![(x, y, format!("{:.1} fps", 1.0 / self.frametime))];
        let updaterate = cvars.get_f32("cl_updaterate");
        let mut ping = f64::from(net.ping_ms());
        if ping > 0.0 {
            ping -= 0.5 * frametime;
            if updaterate > 0.0 {
                ping -= f64::from((1000.0 / updaterate).trunc());
            }
        }
        if ping > 1.0 {
            texts.push((x + 75, y, format!("{} ms ", ping as i32)));
        }
        let bytes = net.update(net.incoming()).bytes;
        let rate = net.in_rate();
        texts.push((x, y + 15, format!("in :  {bytes} {rate:.2} k/s")));
        let sent = net.command(net.outgoing().wrapping_sub(1)).bytes;
        if sent != 0 {
            self.sent = sent;
        }
        let (bytes, rate) = (self.sent, net.out_rate());
        texts.push((x, y + 30, format!("out:  {bytes} {rate:.2} k/s")));
        if mode >= 3 {
            let whole = |percent: f32| (percent.trunc() + 0.49) as i32;
            let (loss, choke) = (whole(self.loss), whole(self.choke));
            texts.push((x, y + 45, format!("loss: {loss} choke:  {choke}")));
        }
        texts
    }

    /// The latency of every update.
    fn latencies(&self, fills: &mut Fills<'_>, place: Place, newest: u32) {
        let limit = (place.high - LERP_HEIGHT as f32 - 2.0) as i32;
        let mut before = 0;
        for (i, x) in place.columns() {
            let update = self.update(newest.wrapping_sub(i));
            let color = match update.arrival {
                Arrival::Taken(high) => {
                    before = high;
                    let color = if update.choked {
                        [255, 255, 0, 255]
                    } else {
                        [63, 255, 63, 150]
                    };
                    fills.dot(x, place.base - high.min(limit), color);
                    None
                }
                Arrival::Lost => Some([255, 0, 0, 255]),
                Arrival::Refused => Some([0, 0, 255, 255]),
            };
            if let Some(color) = color {
                let high = before.min(limit);
                if high >= 4 {
                    fills.fill(x, place.base - high, (1, 2), color);
                    fills.fill(x, place.base - 2, (1, 2), color);
                } else {
                    fills.fill(x, place.base - high, (1, high), color);
                }
            }
            if place.at_edge(i) {
                fills.dot(x, place.base, [0, 255, 0, 160]);
            }
        }
    }

    /// What every update was made of, one kind over the other, and the marks for the size.
    fn sizes(&self, fills: &mut Fills<'_>, place: Place, newest: u32, scale: f32, largest: i32) {
        let bottom = (place.base as f32 - place.high - 1.0) as i32;
        let rows = |bytes: u16| (f32::from(bytes) / scale) as i32;
        for (i, x) in place.columns() {
            if place.at_edge(i) {
                fills.dot(x, bottom, [255, 255, 255, 255]);
            }
            let update = self.update(newest.wrapping_sub(i));
            if !matches!(update.arrival, Arrival::Taken(_)) {
                continue;
            }
            let load = &update.load;
            let kinds = [
                (load.client, [255, 0, 0, 128]),
                (load.players, [255, 255, 0, 128]),
                (load.entities, [255, 0, 255, 128]),
                (load.temp_entities, [0, 0, 255, 128]),
                (load.sounds, [0, 255, 0, 128]),
                (load.events, [0, 255, 255, 128]),
                (load.user_messages, [200, 200, 200, 128]),
                (load.voice, [255, 255, 255, 255]),
            ];
            let mut y = bottom - 1;
            let fits = kinds.into_iter().all(|(bytes, color)| {
                y -= rows(bytes);
                if y >= 2 {
                    fills.dot(x, y, color);
                }
                y >= 2
            });
            let all = bottom - rows(update.bytes);
            if fits && all >= 2 {
                fills.dot(x, all, [240, 240, 240, 128]);
            }
        }

        let step = ((10.0 / scale) as i32).max(1);
        let mut y = bottom;
        while y > 0 {
            let bytes = (bottom - y) as f32 * scale;
            if bytes >= (largest + 50) as f32 {
                break;
            }
            if bytes as i32 % 50 == 0 {
                fills.fill(place.x, y, (3, 1), [0, 200, 0, 255]);
            } else if step > 5 {
                fills.fill(place.x, y, (3, 1), [63, 63, 0, 200]);
            }
            y -= step;
        }
    }

    /// How far every picture was between two updates, and the commands that waited.
    fn lerps(&self, fills: &mut Fills<'_>, place: Place, newest: u32) {
        let bottom = place.screen - 4;
        for (i, x) in place.columns() {
            let command = self.commands[(newest.wrapping_sub(i) % COLUMNS) as usize];
            let row = (command.lerp / 3.0 * LERP_HEIGHT as f32).min(LERP_HEIGHT as f32) as i32;
            if row < LERP_LIMIT {
                fills.dot(x, bottom - row, lerp_color(row));
            } else {
                fills.dot(x, bottom + 1 - row, lerp_color(row - 1));
            }
            if place.at_edge(i) {
                fills.dot(x, bottom - LERP_LIMIT, [255, 255, 255, 255]);
            }
            if command.held {
                fills.dot(x, bottom + 1, [255, 0, 0, 200]);
            }
        }
    }

    /// `held`: the key of `+graph` is down, which shows the second graph where none is chosen.
    /// The numbers that go over it come back.
    fn graph(
        &mut self,
        cvars: &CVarRegistry,
        net: &NetGraphTelemetry,
        screen: Vec2,
        frametime: f64,
        held: bool,
        mesh: &mut egui::Mesh,
    ) -> Vec<(i32, i32, String)> {
        let mode = match cvars.get_f32("net_graph") as i32 {
            0 if held => 2,
            0 => return Vec::new(),
            mode => mode,
        };
        let scale = match cvars.get_f32("net_scale") {
            scale if scale > 0.0 => scale,
            _ => 1.0,
        };
        let place = Place::new(cvars, screen);
        let largest = self.follow(net, place.high);
        let mut texts = self.texts(cvars, net, place, frametime, mode);
        if mode < 3 {
            let mut fills = Fills(mesh);
            self.latencies(&mut fills, place, net.incoming());
            if mode == 2 {
                self.sizes(&mut fills, place, net.incoming(), scale, largest);
            }
            self.lerps(&mut fills, place, net.outgoing());
            let right = place.x + place.wide;
            let rate = |name: &str| format!("{}/s", cvars.get_f32(name) as i32);
            let y = place.top().max(1);
            texts.push(((right - 25).max(1), y, rate("cl_updaterate")));
            let y = (place.screen - LERP_HEIGHT - 3).max(1);
            texts.push(((right - 26).max(1), y, rate("cl_cmdrate")));
        }
        texts
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        cvars: &CVarRegistry,
        net: &NetGraphTelemetry,
        frametime: f64,
        held: bool,
        font: &mut Option<HudFontCtx<'_>>,
    ) {
        let screen = ctx.content_rect();
        let mut mesh = egui::Mesh::default();
        let texts = self.graph(cvars, net, screen.size(), frametime, held, &mut mesh);
        if !mesh.is_empty() {
            mesh.translate(screen.min.to_vec2());
            painter.add(mesh);
        }
        for (x, y, text) in texts {
            let at = screen.min + Vec2::new(x as f32, y as f32);
            hud_paint_engine_text(ctx, painter, font, at, &text, TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const SCREEN: Vec2 = Vec2::new(1280.0, 800.0);

    fn cvars(set: &[(&str, &str)]) -> CVarRegistry {
        let mut cvars = CVarRegistry::new_with_defaults();
        for (name, value) in set {
            cvars.set(name, *value);
        }
        cvars
    }

    /// The boxes of the graph by their upper left corner, with the size and the colour of the last
    /// one there, and the texts.
    type Boxes = BTreeMap<(i32, i32), (i32, i32, [u8; 3])>;

    fn drawn(
        graph: &mut NetGraph,
        cvars: &CVarRegistry,
        net: &NetGraphTelemetry,
        held: bool,
    ) -> (Boxes, Vec<(i32, i32, String)>) {
        let mut mesh = egui::Mesh::default();
        let texts = graph.graph(cvars, net, SCREEN, 0.01, held, &mut mesh);
        let boxes = mesh.vertices.chunks(4).map(|corner| {
            let (from, to) = (corner[0].pos, corner[3].pos);
            let [r, g, b, _] = corner[0].color.to_array();
            let size = to - from;
            (
                (from.x as i32, from.y as i32),
                (size.x as i32, size.y as i32, [r, g, b]),
            )
        });
        (boxes.collect(), texts)
    }

    /// Update 100, 45 ms after its command; 99 lost, 98 refused, 97 behind a choked one.
    fn played() -> NetGraphTelemetry {
        let mut net = NetGraphTelemetry::default();
        for sequence in 1..=150 {
            let sent = (sequence != 149).then_some(18);
            net.command_made(sequence, 0.955, sent);
            net.picture(if sequence == 148 { 1.5 } else { 0.5 });
        }
        for sequence in (1..=100).filter(|n| *n != 99) {
            net.begin_update(sequence, true);
            if sequence == 97 {
                net.mark_choked();
            }
            net.client_data(150, 1.0);
            net.entities(sequence != 98);
            let load = UpdateLoad {
                client: 20,
                players: 7,
                sounds: 5,
                ..UpdateLoad::default()
            };
            net.end_update(&load, 60, true);
        }
        net
    }

    /// 1280x800, `net_graphwidth 150`, `graphheight 64`: the base is at 771, the right column at
    /// 1274.
    #[test]
    fn every_update_and_command_has_its_column() {
        let cvars = cvars(&[
            ("net_graph", "1"),
            ("net_graphpos", "1"),
            ("net_graphwidth", "150"),
        ]);
        let mut graph = NetGraph::default();
        let (boxes, _) = drawn(&mut graph, &cvars, &played(), false);
        // (0.045 + 0.1) / 1.1 * 38 = 5.
        assert_eq!(boxes[&(1274, 766)], (1, 1, [37, 150, 37]));
        assert_eq!(boxes[&(1273, 766)], (1, 2, [255, 0, 0]), "lost");
        assert_eq!(boxes[&(1273, 769)], (1, 2, [255, 0, 0]));
        assert_eq!(boxes[&(1272, 766)], (1, 2, [0, 0, 255]), "refused");
        assert_eq!(boxes[&(1271, 766)], (1, 1, [255, 255, 0]), "choked");
        // The first and the last four columns.
        let marked = |x: i32, y: i32| boxes.contains_key(&(x, y));
        assert!(marked(1271, 771) && !marked(1270, 771));
        assert!(marked(1128, 771) && marked(1125, 771));
        // What was before the 64 updates the client keeps has no latency.
        assert_eq!(boxes[&(1200, 771)], (1, 1, [37, 150, 37]));

        // The newest column is the command that is not made yet: the one 64 before it.
        assert_eq!(boxes[&(1274, 792)], (1, 1, lerp_rgb(4)));
        assert_eq!(boxes[&(1272, 799 - 2)], (1, 1, [200, 0, 0]), "held back");
        assert_eq!(boxes[&(1271, 785)], (1, 1, lerp_rgb(11)), "ahead");
        assert_eq!(boxes[&(1274, 788)], (1, 1, [255, 255, 255]));
    }

    fn lerp_rgb(i: i32) -> [u8; 3] {
        let [r, g, b, _] = lerp_color(i);
        [r, g, b]
    }

    #[test]
    fn the_colours_of_the_command_strip() {
        let colors = [0, 1, 7, 8, 9, 23].map(lerp_rgb);
        assert_eq!(
            colors,
            [
                [63, 0, 100],
                [55, 7, 119],
                [7, 55, 235],
                [255, 127, 0],
                [254, 119, 0],
                [250, 7, 0]
            ]
        );
    }

    #[test]
    fn the_second_graph_stacks_what_an_update_is_made_of() {
        let set = [
            ("net_graphpos", "1"),
            ("net_graphwidth", "150"),
            ("net_scale", "5"),
        ];
        let cvars = cvars(&set);
        let mut graph = NetGraph::default();
        let (none, texts) = drawn(&mut graph, &cvars, &played(), false);
        assert!(none.is_empty() && texts.is_empty());
        let (boxes, _) = drawn(&mut graph, &cvars, &played(), true);
        // 771 - 64 - 1 = 706: 20 bytes are 4 rows, 7 one and 5 one.
        assert_eq!(boxes[&(1274, 706)], (1, 1, [255, 255, 255]));
        assert_eq!(boxes[&(1274, 701)], (1, 1, [128, 0, 0]));
        assert_eq!(boxes[&(1274, 694)], (1, 1, [120, 120, 120]), "all of it");
        assert!(!boxes.contains_key(&(1273, 701)), "lost");
        // A mark every ten bytes, green at 0, 50 and 100: up to 50 over the largest.
        let marks: Vec<_> = (650..=706).filter_map(|y| boxes.get(&(1125, y))).collect();
        assert_eq!(marks.iter().filter(|m| m.2 == [0, 200, 0]).count(), 3);
    }

    #[test]
    fn the_numbers_stand_over_the_graph() {
        let set = [("net_graph", "3"), ("net_graphwidth", "150")];
        let mut cvars = cvars(&set);
        cvars.set("net_graphpos", "1");
        cvars.set("cl_updaterate", "60");
        cvars.set("cl_cmdrate", "100");
        let mut graph = NetGraph::default();
        let net = played();
        let (boxes, texts) = drawn(&mut graph, &cvars, &net, false);
        assert!(boxes.is_empty(), "only numbers");
        // 45 ms, less the 16 between two updates.
        let shown: Vec<_> = texts.iter().map(|(x, y, t)| (*x, *y, t.as_str())).collect();
        let rates = format!("in :  60 {:.2} k/s", net.in_rate());
        assert_eq!(
            shown,
            [
                (1125, 707, "200.0 fps"),
                (1200, 707, "28 ms "),
                (1125, 722, rates.as_str()),
                (1125, 737, "out:  18 0.00 k/s"),
                (1125, 752, "loss: 0 choke:  0"),
            ]
        );
        cvars.set("net_graph", "1");
        let (_, texts) = drawn(&mut graph, &cvars, &net, false);
        let last: Vec<_> = texts[4..]
            .iter()
            .map(|(x, y, t)| (*x, *y, t.as_str()))
            .collect();
        assert_eq!(texts.len(), 6);
        assert_eq!(last, [(1250, 707, "60/s"), (1249, 773, "100/s")]);
    }

    #[test]
    fn the_place_follows_the_cvars_and_the_screen() {
        let x = |pos: &str, width: &str, screen: f32| {
            let cvars = cvars(&[("net_graphpos", pos), ("net_graphwidth", width)]);
            let place = Place::new(&cvars, Vec2::new(screen, 800.0));
            (place.x, place.wide)
        };
        assert_eq!(x("1", "150", 1280.0), (1125, 150));
        assert_eq!(x("2", "150", 1280.0), (560, 150));
        assert_eq!(x("0", "150", 1280.0), (5, 150));
        assert_eq!(x("3", "2000", 1280.0), (5, 1024));
        assert_eq!(x("1", "900", 800.0), (5, 790));
    }
}
