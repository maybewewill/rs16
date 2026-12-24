//! The custom radar (`cl_radar_custom 1`): the overview picture of the map under the dots of the
//! original radar, in the manner of CS2. It shows the things the original radar shows at that
//! moment and nothing else: [`blips`] is the only place that decides it. Of a teammate it shows
//! more: the way between two messages of the server and where they look while they are in sight,
//! the place where they died, and with a small `cl_radar_scale` also those further away.

use std::collections::BTreeMap;

use cs_assets::vgui_scripts::OverviewSpec;
use cs_clientcore::HudState;
use cs_cvar::CVarRegistry;
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, Vec2};
use glam::Vec3;

use super::hud::{
    HudExtrasContext, HudView, RADAR_BLINK_SECS, RADAR_FAST_BLINK_SECS, radar_is_bomb_or_vip_blip,
};
use super::hud_extras::OverviewMapTex;
use crate::view::PlayerPose;

/// The cvars besides `cl_radar_custom` with their limits.
pub const CVARS: [(&str, f32, f32); 13] = [
    ("cl_radar_scale", 0.25, 3.0),
    ("cl_radar_always_centered", 0.0, 1.0),
    ("cl_radar_rotate", 0.0, 1.0),
    ("cl_radar_square", 0.0, 1.0),
    ("cl_radar_icon_scale_min", 0.4, 1.0),
    ("cl_radar_icon_scale", 0.5, 3.0),
    ("cl_radar_map_alpha", 0.0, 1.0),
    ("cl_radar_view_cone", 0.0, 1.0),
    ("cl_hud_radar_scale", 0.5, 3.0),
    ("cl_hud_radar_x", 0.0, 1.0),
    ("cl_hud_radar_y", 0.0, 1.0),
    ("cl_hud_radar_alpha", 0.1, 1.0),
    ("cl_hud_radar_background_alpha", 0.0, 1.0),
];
/// Half the width of the panel in world units at `cl_radar_scale 1`.
const RANGE: f32 = 1100.0;
/// Width of the panel in screen heights at `cl_hud_radar_scale 1`.
const PANEL: f32 = 0.27;
/// What is left of the radar while the weapon list is over it, or where it covers the crosshair or
/// a line of the scope.
const FAINT: f32 = 0.35;
/// The space around the middle of the screen it does not cover fully.
const MIDDLE: Vec2 = Vec2::splat(48.0);
/// The radius of an icon: on a panel twice as wide it is not quite twice as large.
const ICON: f32 = 0.064;
const ICON_GROWTH: f32 = 0.85;
/// Another height than the player's from here on, as on the original radar.
const OTHER_FLOOR: f32 = 128.0;
/// Seconds without a step after which the dots start anew.
const FORGET_SECS: f64 = 1.5;
/// Seconds until the cross of a dead teammate is gone.
const CROSS_SECS: f64 = 7.0;
/// Seconds the server leaves at least between two positions of a teammate.
const MESSAGE_SECS: f64 = 1.0;
/// A teammate who moved this far since the last message is due for the next one (the server sends
/// one after 64 units), and this many seconds later the server no longer tells about them.
const SILENT_WAY: f32 = 128.0;
const SILENT_SECS: f64 = 2.5;
/// Seconds in which a dot goes over to the entity of its player.
const CATCH_UP_SECS: f64 = 0.06;
/// A dot that is further off than this was not carried there by its player's feet.
const JUMP: f32 = 700.0;

const MATES: [Color32; 5] = [
    Color32::from_rgb(92, 168, 255),
    Color32::from_rgb(64, 200, 130),
    Color32::from_rgb(240, 214, 70),
    Color32::from_rgb(178, 112, 240),
    Color32::from_rgb(70, 214, 224),
];
const CARRIER: Color32 = Color32::from_rgb(255, 120, 40);
const VIP: Color32 = Color32::from_rgb(255, 214, 90);
const BOMB: Color32 = Color32::from_rgb(255, 62, 48);
const HOSTAGE: Color32 = Color32::from_rgb(90, 150, 255);
const EDGE: Color32 = Color32::from_black_alpha(210);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarSettings {
    /// Zoom, 1 shows the least of the map.
    pub zoom: f32,
    pub centered: bool,
    pub rotate: bool,
    pub icon_min: f32,
    pub square: bool,
    pub size: f32,
    /// From the left and the upper edge (0) to the others (1).
    pub place: Vec2,
    pub alpha: f32,
    pub ground_alpha: f32,
    pub map_alpha: f32,
    pub icon: f32,
    pub cone_alpha: f32,
}

impl RadarSettings {
    /// `None` while the original radar is on.
    pub fn from_cvars(cvars: &CVarRegistry) -> Option<Self> {
        let number = |name: &str, standard: f32| {
            let limits = CVARS.iter().find(|(cvar, ..)| *cvar == name);
            debug_assert!(limits.is_some(), "{name}");
            let v = cvars.get_str(name).trim().parse::<f32>().ok();
            v.filter(|v| v.is_finite())
                .zip(limits)
                .map_or(standard, |(v, (_, min, max))| v.clamp(*min, *max))
        };
        cvars.get_bool("cl_radar_custom").then(|| Self {
            zoom: number("cl_radar_scale", 0.7),
            centered: cvars.get_bool("cl_radar_always_centered"),
            rotate: cvars.get_bool("cl_radar_rotate"),
            icon_min: number("cl_radar_icon_scale_min", 0.6),
            square: cvars.get_bool("cl_radar_square"),
            size: number("cl_hud_radar_scale", 1.0),
            place: Vec2::new(number("cl_hud_radar_x", 0.0), number("cl_hud_radar_y", 0.0)),
            alpha: number("cl_hud_radar_alpha", 1.0),
            ground_alpha: number("cl_hud_radar_background_alpha", 0.62),
            map_alpha: number("cl_radar_map_alpha", 1.0),
            icon: number("cl_radar_icon_scale", 1.0),
            cone_alpha: number("cl_radar_view_cone", 1.0),
        })
    }
}

/// Where the dot of a teammate is on its way.
#[derive(Debug, Clone, PartialEq)]
struct Track {
    at: Vec3,
    /// Known while the player is in the frame.
    yaw: Option<f32>,
    /// The last position the server told.
    told: Vec3,
    from: Vec3,
    to: Vec3,
    started: f64,
    takes: f64,
    /// When the entity was last where the server had told, or the server told something new.
    agreed: f64,
}

impl Track {
    fn new(at: Vec3, told: Vec3, now: f64) -> Self {
        Self {
            at,
            yaw: None,
            told,
            from: at,
            to: at,
            started: now,
            takes: MESSAGE_SECS,
            agreed: now,
        }
    }

    /// Whether the server has stopped telling where the player is, for example when everybody
    /// became everybody's enemy. Then the entity gives nothing away either.
    fn is_silent(&mut self, pose: &PlayerPose, told: Vec3, now: f64) -> bool {
        if told != self.told || (pose.origin - told).length() < SILENT_WAY {
            self.agreed = now;
        }
        now - self.agreed > SILENT_SECS
    }

    fn follow(&mut self, pose: &PlayerPose, told: Vec3, now: f64, dt: f64) {
        let way = pose.origin - self.at;
        self.at = if way.length() > JUMP {
            pose.origin
        } else {
            pose.origin - way * (-dt / CATCH_UP_SECS).exp() as f32
        };
        self.yaw = Some(pose.yaw);
        // Without the entity the dot goes on from here, and only with a newer message.
        (self.told, self.from, self.to, self.started) = (told, self.at, self.at, now);
    }

    fn listen(&mut self, told: Vec3, now: f64) {
        self.yaw = None;
        if told != self.told {
            self.told = told;
            if (told - self.at).length() > JUMP {
                self.at = told;
            }
            // The next message comes about as late as this one.
            self.takes = (now - self.started).clamp(0.1, MESSAGE_SECS);
            (self.from, self.to, self.started) = (self.at, told, now);
        }
        let done = ((now - self.started) / self.takes).clamp(0.0, 1.0) as f32;
        self.at = self.from.lerp(self.to, done);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Cross {
    number: u8,
    at: Vec3,
    since: f64,
}

/// The dots of the teammates between two pictures: the server tells where one is once a second,
/// and only what is in sight has an entity.
#[derive(Debug, Clone, Default)]
pub struct RadarMotion {
    tracks: BTreeMap<u8, Track>,
    crosses: Vec<Cross>,
    hud_resets: u32,
    last: f64,
}

impl RadarMotion {
    pub fn step(&mut self, hud: &HudState, local_number: u8, poses: &[PlayerPose], now: f64) {
        // Also after a time without the radar: what it knew is old.
        if !(self.last..self.last + FORGET_SECS).contains(&now) || self.hud_resets != hud.hud_resets
        {
            *self = Self {
                hud_resets: hud.hud_resets,
                ..Self::default()
            };
        }
        let dt = now - std::mem::replace(&mut self.last, now);
        let team = hud.players.get(&local_number).map_or("", |p| &p.team);
        let mates = mates(hud, local_number, team);
        self.tracks.retain(|n, _| mates.contains(n));
        for number in mates {
            if hud.players[&number].attrib & 1 != 0 {
                if let Some(track) = self.tracks.remove(&number) {
                    self.crosses.push(Cross {
                        number,
                        at: track.at,
                        since: now,
                    });
                }
                continue;
            }
            // A server that does not tell where teammates are wants no radar.
            let Some(told) = hud.radar.get(&number).copied() else {
                continue;
            };
            let pose = poses.iter().find(|p| p.number == number);
            let first = pose.map_or(told, |p| p.origin);
            let track = self
                .tracks
                .entry(number)
                .or_insert_with(|| Track::new(first, told, now));
            match pose {
                Some(pose) if track.is_silent(pose, told, now) => {
                    let agreed = track.agreed;
                    *track = Track::new(told, told, now);
                    track.agreed = agreed;
                }
                Some(pose) => track.follow(pose, told, now, dt),
                None => track.listen(told, now),
            }
        }
        self.crosses.retain(|c| now - c.since < CROSS_SECS);
    }
}

/// The numbers of the other players of `team`, dead ones too.
fn mates(hud: &HudState, local_number: u8, team: &str) -> Vec<u8> {
    hud.players
        .iter()
        .filter(|(number, player)| {
            **number != local_number && !team.is_empty() && player.team.eq_ignore_ascii_case(team)
        })
        .map(|(number, _)| *number)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BlipKind {
    Mate {
        color: Color32,
        yaw: Option<f32>,
        carrier: bool,
        /// Marked with `trackplayer`.
        marked: bool,
        /// On the radio or talking, the lit half of the blinking.
        speaks: bool,
    },
    /// A teammate died here; `left` goes from 1 to 0.
    Cross {
        color: Color32,
        left: f32,
    },
    Hostage,
    KilledHostage,
    Bomb {
        planted: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Blip {
    kind: BlipKind,
    at: Vec3,
}

/// Everything the radar shows besides the player: living teammates, the bomb on the ground for
/// Terrorists, hostages for Counter-Terrorists and killed ones for all, like the original
/// (`client.dll` `0x1004d9e0`), and the crosses of teammates.
fn blips(hud: &HudView<'_>, extras: &HudExtrasContext<'_>) -> Vec<Blip> {
    let state = hud.hud;
    let motion = extras.anim.map(|a| &a.radar);
    let team = extras.local_team.unwrap_or_default();
    let mates = mates(state, extras.local_number, team);
    let color = |number: u8| {
        let place = mates.iter().position(|n| *n == number).unwrap_or(0);
        MATES[place % MATES.len()]
    };
    let mut out = Vec::new();
    for cross in motion.iter().flat_map(|m| &m.crosses) {
        let left = 1.0 - (hud.now - cross.since) / CROSS_SECS;
        if mates.contains(&cross.number) && left > 0.0 {
            out.push(Blip {
                kind: BlipKind::Cross {
                    color: color(cross.number),
                    left: left.min(1.0) as f32,
                },
                at: cross.at,
            });
        }
    }
    for dot in state.hostages.values() {
        let kind = if dot.killed {
            let lit = dot.blink.step(hud.now, RADAR_FAST_BLINK_SECS);
            lit.then_some(BlipKind::KilledHostage)
        } else {
            (team.eq_ignore_ascii_case("CT") && dot.blink.is_running()).then_some(BlipKind::Hostage)
        };
        out.extend(kind.map(|kind| Blip {
            kind,
            at: dot.origin,
        }));
    }
    if let Some((at, planted)) = state.bomb
        && team.eq_ignore_ascii_case("TERRORIST")
        && state.bomb_blink.is_running()
    {
        out.push(Blip {
            kind: BlipKind::Bomb { planted },
            at,
        });
    }
    for number in &mates {
        let player = &state.players[number];
        let track = motion.and_then(|m| m.tracks.get(number));
        let told = state.radar.get(number).copied();
        let Some(at) = track.map(|t| t.at).or(told) else {
            continue;
        };
        if player.attrib & 1 != 0 {
            continue;
        }
        let special = radar_is_bomb_or_vip_blip(player.attrib, extras.local_team);
        let carrier = special && player.attrib & 2 != 0;
        let bit = u32::from(*number).wrapping_sub(1);
        let blink = state.player_blinks.get(number);
        out.push(Blip {
            kind: BlipKind::Mate {
                color: match (carrier, special) {
                    (true, _) => CARRIER,
                    (false, true) => VIP,
                    _ => color(*number),
                },
                yaw: track.and_then(|t| t.yaw),
                carrier,
                marked: extras.tracked_players.checked_shr(bit).unwrap_or(0) & 1 != 0,
                speaks: blink.is_some_and(|b| b.step(hud.now, RADAR_BLINK_SECS)),
            },
            at,
        });
    }
    out
}

/// Half the sides of the overview picture in the world, `x` and `y`.
fn picture_half(spec: &OverviewSpec) -> [f32; 2] {
    let zoom = spec.zoom.max(0.05);
    let (long, short) = (4096.0 / zoom, 3072.0 / zoom);
    if spec.rotated {
        [long, short]
    } else {
        [short, long]
    }
}

/// How the world lies under the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lens {
    center: Pos2,
    /// Half the width of the panel.
    half: f32,
    square: bool,
    /// The point of the world in the middle of the panel.
    middle: glam::Vec2,
    /// The direction that is up on the panel.
    up: glam::Vec2,
    units_per_pixel: f32,
}

impl Lens {
    fn new(
        settings: &RadarSettings,
        panel: Rect,
        me: Vec3,
        yaw_deg: f32,
        spec: Option<&OverviewSpec>,
    ) -> Self {
        let range = RANGE / settings.zoom;
        let mut middle = me.truncate();
        if !settings.centered
            && let Some(spec) = spec.filter(|s| s.origin.iter().all(|v| v.is_finite()))
        {
            for (axis, half) in picture_half(spec).into_iter().enumerate() {
                let room = (half - range).max(0.0);
                middle[axis] =
                    middle[axis].clamp(spec.origin[axis] - room, spec.origin[axis] + room);
            }
        }
        Self {
            center: panel.center(),
            half: panel.width() * 0.5,
            square: settings.square,
            middle,
            up: if settings.rotate {
                glam::Vec2::from_angle(yaw_deg.to_radians())
            } else {
                glam::Vec2::Y
            },
            units_per_pixel: range / (panel.width() * 0.5),
        }
    }

    /// From the centre of the panel to a direction in the world.
    fn turn(&self, d: glam::Vec2) -> Vec2 {
        let right = -self.up.perp();
        Vec2::new(d.dot(right), -d.dot(self.up))
    }

    fn offset(&self, at: Vec3) -> Vec2 {
        self.turn(at.truncate() - self.middle) / self.units_per_pixel
    }

    fn world(&self, offset: Vec2) -> [f32; 2] {
        let right = -self.up.perp();
        let at = self.middle + (right * offset.x - self.up * offset.y) * self.units_per_pixel;
        at.to_array()
    }

    /// What `offset` must be divided by to lie on the rim that is `inset` further in.
    fn beyond(&self, offset: Vec2, inset: f32) -> f32 {
        let far = if self.square {
            offset.x.abs().max(offset.y.abs())
        } else {
            offset.length()
        };
        far / (self.half - inset).max(1.0)
    }

    /// Where a thing `size` large is drawn, and whether it was drawn in to the rim.
    fn place(&self, at: Vec3, size: f32) -> (Pos2, bool) {
        let offset = self.offset(at);
        let beyond = self.beyond(offset, size + 2.0);
        (self.center + offset / beyond.max(1.0), beyond > 1.0)
    }

    /// The corners of the panel, from its centre.
    fn outline(&self) -> Vec<Vec2> {
        if self.square {
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| Vec2::new(x, y) * self.half)
                .to_vec()
        } else {
            const CORNERS: usize = 96;
            (0..CORNERS)
                .map(|i| {
                    Vec2::angled(std::f32::consts::TAU * i as f32 / CORNERS as f32) * self.half
                })
                .collect()
        }
    }

    /// The part of the overview picture under the panel: corners on the screen and in the picture.
    fn picture(&self, spec: &OverviewSpec) -> Vec<(Pos2, [f32; 2])> {
        let mut poly: Vec<(Pos2, [f32; 2])> = self
            .outline()
            .into_iter()
            .map(|o| (self.center + o, spec.world_to_overview_uv(self.world(o))))
            .collect();
        for (axis, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)] {
            // Inside from 0 on: `u` and `1 - u`.
            let inside = |uv: [f32; 2]| if sign > 0.0 { uv[axis] } else { 1.0 - uv[axis] };
            let mut cut = Vec::with_capacity(poly.len() + 2);
            for (i, &(p, uv)) in poly.iter().enumerate() {
                let (q, next) = poly[(i + 1) % poly.len()];
                let (a, b) = (inside(uv), inside(next));
                if a >= 0.0 {
                    cut.push((p, uv));
                }
                if (a >= 0.0) != (b >= 0.0) {
                    let t = a / (a - b);
                    let mix = |k: usize| uv[k] + (next[k] - uv[k]) * t;
                    cut.push((p + (q - p) * t, [mix(0), mix(1)]));
                }
            }
            poly = cut;
        }
        poly
    }
}

/// The square of the panel.
fn panel_rect(screen: Rect, size: f32, place: Vec2) -> Rect {
    let h = screen.height();
    let margin = (h * 0.0125).round().max(4.0);
    let free = screen.shrink(margin);
    let width = (h * PANEL * size)
        .min(free.width())
        .min(free.height())
        .round();
    let room = free.size() - Vec2::splat(width);
    Rect::from_min_size((free.min + room * place).round(), Vec2::splat(width))
}

/// The picture of the map in halves of its size, for a panel that shows more than one texel on a
/// pixel.
pub fn smaller_pictures(
    ctx: &egui::Context,
    picture: &cs_assets::scheme::RgbaImageData,
) -> Vec<TextureHandle> {
    let mut size = [picture.width as usize, picture.height as usize];
    let mut texels: Vec<Color32> = picture
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
        .collect();
    let mut out = Vec::new();
    while size[0].min(size[1]) >= 128 && texels.len() == size[0] * size[1] {
        let half = [size[0] / 2, size[1] / 2];
        let mut smaller = Vec::with_capacity(half[0] * half[1]);
        for y in 0..half[1] {
            for x in 0..half[0] {
                let mut sum = [2u16; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let texel = texels[(y * 2 + dy) * size[0] + x * 2 + dx].to_array();
                    for (s, c) in sum.iter_mut().zip(texel) {
                        *s += u16::from(c);
                    }
                }
                let [r, g, b, a] = sum.map(|s| (s / 4) as u8);
                smaller.push(Color32::from_rgba_premultiplied(r, g, b, a));
            }
        }
        (size, texels) = (half, smaller);
        out.push(ctx.load_texture(
            format!("cs16_radar_{}", size[0]),
            egui::ColorImage::new(size, texels.clone()),
            egui::TextureOptions::LINEAR,
        ));
    }
    out
}

fn faded(color: Color32, alpha: f32) -> Color32 {
    color.gamma_multiply(alpha)
}

fn draw_picture(
    painter: &egui::Painter,
    lens: &Lens,
    map: &OverviewMapTex,
    smaller: &[TextureHandle],
    alpha: f32,
) {
    let spec = &map.spec;
    let texels = |t: &TextureHandle| {
        let world = picture_half(spec);
        t.size()[0] as f32 / (world[0].max(world[1]) * 2.0) * lens.units_per_pixel
    };
    // The smallest one that still has nearly a texel for every pixel.
    let texture = smaller
        .iter()
        .rev()
        .find(|t| texels(t) >= 0.8)
        .unwrap_or(&map.texture);
    let mut mesh = Mesh::with_texture(texture.id());
    for (pos, uv) in lens.picture(spec) {
        mesh.vertices.push(Vertex {
            pos,
            uv: Pos2::from(uv),
            color: faded(Color32::from_gray(225), alpha),
        });
    }
    for i in 2..mesh.vertices.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    painter.add(Shape::mesh(mesh));
}

/// What the player sees, brightest at the marker.
fn draw_cone(painter: &egui::Painter, lens: &Lens, from: Pos2, ahead: Vec2, alpha: f32) {
    const RAYS: u32 = 16;
    let strength = 95.0 * alpha;
    let length = lens.half * 0.62;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(from, Color32::from_white_alpha(strength as u8));
    for i in 0..=RAYS {
        let side = (i as f32 / RAYS as f32 - 0.5) * std::f32::consts::FRAC_PI_2;
        let ray = egui::emath::Rot2::from_angle(side) * ahead;
        // To the rim at most.
        let reach = (0..=16)
            .rev()
            .map(|s| s as f32 / 16.0 * length)
            .find(|l| lens.beyond(from + ray * *l - lens.center, 1.0) <= 1.0)
            .unwrap_or(0.0);
        let alpha = (strength * (1.0 - reach / length)) as u8;
        mesh.colored_vertex(from + ray * reach, Color32::from_white_alpha(alpha));
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// The arrow of the player.
fn draw_me(painter: &egui::Painter, at: Pos2, ahead: Vec2, r: f32) {
    let side = ahead.rot90();
    for (grow, color) in [(1.5, EDGE), (0.0, Color32::WHITE)] {
        let r = r + grow;
        let tip = at + ahead * r * 1.45;
        let back = at - ahead * r * 0.45;
        for s in [-1.0, 1.0] {
            let wing = at - ahead * r + side * r * s;
            painter.add(Shape::convex_polygon(
                vec![tip, wing, back],
                color,
                Stroke::NONE,
            ));
        }
    }
}

/// A dot, with a tip to where its player looks.
fn draw_dot(painter: &egui::Painter, at: Pos2, r: f32, color: Color32, ahead: Option<Vec2>) {
    for (grow, color) in [
        (1.3, faded(EDGE, f32::from(color.a()) / 255.0)),
        (0.0, color),
    ] {
        let r = r + grow;
        if let Some(ahead) = ahead {
            let side = ahead.rot90() * r * 0.8;
            let base = at + ahead * r * 0.6;
            painter.add(Shape::convex_polygon(
                vec![at + ahead * r * 1.75, base + side, base - side],
                color,
                Stroke::NONE,
            ));
        }
        painter.circle_filled(at, r, color);
    }
}

/// A small arrow over or under a dot: its player is on another floor.
fn draw_floor(painter: &egui::Painter, at: Pos2, r: f32, dz: f32) {
    if dz.abs() <= OTHER_FLOOR {
        return;
    }
    let up = -dz.signum();
    for (grow, color) in [(1.2, EDGE), (0.0, Color32::WHITE)] {
        let foot = at + Vec2::new(0.0, up * (r + 2.5 - grow));
        let half = r * 0.75 + grow;
        painter.add(Shape::convex_polygon(
            vec![
                foot - Vec2::new(half, 0.0),
                foot + Vec2::new(half, 0.0),
                foot + Vec2::new(0.0, up * (r * 0.8 + grow * 2.0)),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

/// The charge: its case with the display and the wire.
fn draw_charge(painter: &egui::Painter, at: Pos2, r: f32, color: Color32) {
    let case = Rect::from_center_size(at, Vec2::new(r * 2.3, r * 1.7));
    let wire = [
        case.right_top() + Vec2::new(-r * 0.5, 0.0),
        case.right_top() + Vec2::new(-r * 0.1, -r * 0.75),
    ];
    painter.line_segment(wire, Stroke::new(r * 0.35 + 2.0, EDGE));
    painter.rect_filled(case.expand(1.3), CornerRadius::same(2), EDGE);
    painter.line_segment(wire, Stroke::new(r * 0.35, color));
    painter.rect_filled(case, CornerRadius::same(1), color);
    painter.rect_filled(
        Rect::from_center_size(at - Vec2::new(0.0, r * 0.2), Vec2::new(r * 1.4, r * 0.6)),
        0.0,
        EDGE,
    );
}

fn draw_cross(painter: &egui::Painter, at: Pos2, r: f32, color: Color32, alpha: f32) {
    for (width, color) in [(r * 0.5 + 2.4, EDGE), (r * 0.5, color)] {
        for d in [Vec2::new(r, r), Vec2::new(r, -r)] {
            painter.line_segment([at - d, at + d], Stroke::new(width, faded(color, alpha)));
        }
    }
}

fn draw_blip(painter: &egui::Painter, lens: &Lens, hud: &HudView<'_>, blip: &Blip, r: f32) {
    let (at, outside) = lens.place(blip.at, r);
    let r = if outside { r * 0.8 } else { r };
    let dz = blip.at.z - hud.origin.z;
    match blip.kind {
        BlipKind::Mate {
            color,
            yaw,
            carrier,
            marked,
            speaks,
        } => {
            if speaks || marked {
                let ring = if speaks { Color32::WHITE } else { BOMB };
                painter.circle_filled(at, r + 3.0, ring);
            }
            let ahead = yaw.map(|yaw| lens.turn(glam::Vec2::from_angle(yaw.to_radians())));
            draw_dot(painter, at, r, color, ahead);
            if carrier {
                painter.rect_filled(
                    Rect::from_center_size(at, Vec2::new(r * 1.1, r * 0.75)),
                    1.0,
                    EDGE,
                );
            }
            draw_floor(painter, at, r, dz);
        }
        BlipKind::Cross { color, left } => {
            // Whole at first, gone in the last third.
            draw_cross(painter, at, r * 0.85, color, (left * 3.0).min(1.0) * 0.9);
        }
        BlipKind::Hostage => {
            draw_dot(painter, at, r * 0.9, HOSTAGE, None);
            painter.circle_filled(at, r * 0.35, Color32::WHITE);
            draw_floor(painter, at, r * 0.9, dz);
        }
        BlipKind::KilledHostage => draw_cross(painter, at, r * 0.85, BOMB, 1.0),
        BlipKind::Bomb { planted } => {
            let period = if planted { 1.0 } else { 2.0 };
            let beat = (hud.now / period).fract() as f32;
            let wave = r * (1.0 + beat * if planted { 2.6 } else { 1.4 });
            painter.circle_stroke(at, wave, Stroke::new(2.0, faded(BOMB, 1.0 - beat)));
            draw_charge(painter, at, r, if planted { BOMB } else { CARRIER });
            draw_floor(painter, at, r, dz);
        }
    }
}

/// Draws the radar. The caller has asked whether there is one now, and draws the rest of the HUD
/// over it. `list` is the place of the weapon list while it is open.
pub fn draw(
    painter: &egui::Painter,
    settings: &RadarSettings,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    vfs: Option<&cs_vfs::Vfs>,
    list: Option<Rect>,
) {
    let ctx = painter.ctx();
    let panel = panel_rect(ctx.content_rect(), settings.size, settings.place);
    let middle = Rect::from_center_size(ctx.content_rect().center(), MIDDLE);
    let center = middle.center();
    let on_scope = panel.x_range().contains(center.x) || panel.y_range().contains(center.y);
    let covered = panel.intersects(middle)
        || hud.scoped && on_scope
        || list.is_some_and(|list| list.intersects(panel));
    // Faint at once, for the list is there at once too, and slowly back.
    let under = ctx.animate_bool_with_time(egui::Id::unique("cs16_radar_list"), covered, 0.12);
    let under = if covered { 1.0 } else { under };
    let mut painter = painter.clone();
    painter.multiply_opacity(settings.alpha * (1.0 - under * (1.0 - FAINT)));
    let painter = &painter;
    let map = extras.overview;
    let lens = Lens::new(
        settings,
        panel,
        hud.origin,
        hud.yaw_deg,
        map.map(|m| &m.spec),
    );
    let ground = faded(Color32::from_rgb(14, 17, 21), settings.ground_alpha);
    if settings.square {
        painter.rect_filled(panel, 0.0, ground);
    } else {
        painter.circle_filled(lens.center, lens.half, ground);
    }
    if let Some(map) = map {
        let smaller = vfs.map_or(&[][..], |vfs| map.smaller(ctx, vfs));
        draw_picture(painter, &lens, map, smaller, settings.map_alpha);
    }
    let ahead = lens.turn(glam::Vec2::from_angle(hud.yaw_deg.to_radians()));
    // Zoomed in further than CS2 can, the icons do not grow any more.
    let icon = settings.zoom.clamp(settings.icon_min, 1.0) / 0.7 * panel.width().powf(ICON_GROWTH);
    let icon = icon * ICON * settings.icon;
    let (me, _) = lens.place(hud.origin, icon * 1.5);
    draw_cone(painter, &lens, me, ahead, settings.cone_alpha);
    for (width, color) in [
        (4.0, Color32::from_black_alpha(130)),
        (1.5, Color32::from_rgba_unmultiplied(205, 210, 215, 150)),
    ] {
        let stroke = Stroke::new(width, color);
        if settings.square {
            painter.rect_stroke(panel, 0.0, stroke, StrokeKind::Middle);
        } else {
            painter.circle_stroke(lens.center, lens.half, stroke);
        }
    }
    for blip in blips(hud, extras) {
        draw_blip(painter, &lens, hud, &blip, icon);
    }
    draw_me(painter, me, ahead, icon * 1.15);
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};

    use cs_clientcore::hud::PlayerScore;
    use cs_proto48::usermsg::CsUserMsg;

    use super::*;
    use crate::ui::hud::{HudAnimState, draw_cs16_hud_with_extras};

    const SETTINGS: RadarSettings = RadarSettings {
        zoom: 0.5,
        centered: true,
        rotate: true,
        icon_min: 0.6,
        square: false,
        size: 1.0,
        place: Vec2::ZERO,
        alpha: 1.0,
        ground_alpha: 0.62,
        map_alpha: 1.0,
        icon: 1.0,
        cone_alpha: 1.0,
    };

    fn panel() -> Rect {
        Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(200.0))
    }

    fn near(a: Vec2, b: Vec2) {
        assert!((a - b).length() < 0.01, "{a} {b}");
    }

    fn specs() -> [OverviewSpec; 2] {
        [false, true].map(|rotated| OverviewSpec {
            zoom: 1.5,
            origin: [-223.0, 1097.0, 0.0],
            rotated,
            image: "overviews/x.bmp".into(),
            ..OverviewSpec::parse("")
        })
    }

    fn player(team: &str, attrib: u8) -> PlayerScore {
        PlayerScore {
            team: team.into(),
            attrib,
            ..PlayerScore::default()
        }
    }

    fn send(hud: &mut HudState, decoded: CsUserMsg) {
        let msg = cs_proto48::messages::SvcMessage::UserMsg {
            id: 70,
            name: "x".into(),
            decoded,
        };
        hud.handle(&msg, 0.0);
    }

    /// Two of each team, one dead of each, and the player with number 1.
    fn round(team: &str) -> HudState {
        let mut hud = HudState {
            health_told: true,
            ..HudState::default()
        };
        hud.players.insert(1, player(team, 0));
        for (number, team, attrib) in [
            (2, "CT", 0),
            (3, "CT", 1),
            (4, "CT", 4),
            (5, "TERRORIST", 0),
            (6, "TERRORIST", 1),
            (7, "TERRORIST", 2),
        ] {
            hud.players.insert(number, player(team, attrib));
            let at = Vec3::new(f32::from(number) * 100.0, 0.0, 0.0);
            hud.radar.insert(number, at);
        }
        hud
    }

    fn with_view<R>(hud: &HudState, now: f64, f: impl FnOnce(&HudView<'_>) -> R) -> R {
        f(&HudView {
            hud,
            now,
            time_sec: 0.0,
            names: &BTreeMap::new(),
            owned: &HashSet::new(),
            feed: &[],
            chat: &[],
            center: None,
            weapon_switch_timer: 0.0,
            alive: true,
            suit: true,
            scoped: false,
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
        })
    }

    fn shown(hud: &HudState, team: &str, anim: Option<&HudAnimState>, now: f64) -> Vec<Blip> {
        let extras = HudExtrasContext {
            local_team: Some(team),
            local_number: 1,
            anim,
            ..HudExtrasContext::default()
        };
        with_view(hud, now, |view| blips(view, &extras))
    }

    fn shapes(hud: &HudState, extras: &HudExtrasContext<'_>) -> Vec<Shape> {
        shapes_scoped(hud, extras, false)
    }

    fn shapes_scoped(hud: &HudState, extras: &HudExtrasContext<'_>, scoped: bool) -> Vec<Shape> {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        });
        with_view(hud, 1.0, |view| {
            let view = HudView { scoped, ..*view };
            draw_cs16_hud_with_extras(&ctx, None, &view, extras);
        });
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    #[test]
    fn it_turns_with_the_view_or_has_north_up() {
        // Looking west, 1100 units away at zoom 0.5 is half way to the rim.
        let me = Vec3::new(100.0, 50.0, 0.0);
        let ahead = me - Vec3::X * 1100.0;
        let right = me + Vec3::Y * 1100.0;
        let lens = Lens::new(&SETTINGS, panel(), me, 180.0, None);
        near(lens.offset(ahead), Vec2::new(0.0, -50.0));
        near(lens.offset(right), Vec2::new(50.0, 0.0));
        let north_up = RadarSettings {
            rotate: false,
            ..SETTINGS
        };
        let lens = Lens::new(&north_up, panel(), me, 180.0, None);
        near(lens.offset(ahead), Vec2::new(-50.0, 0.0));
        near(lens.offset(right), Vec2::new(0.0, -50.0));
        // Twice the zoom, twice as far from the middle.
        let closer = RadarSettings {
            zoom: 1.0,
            ..SETTINGS
        };
        let lens = Lens::new(&closer, panel(), me, 180.0, None);
        near(lens.offset(ahead), Vec2::new(0.0, -100.0));
    }

    #[test]
    fn the_picture_lies_under_the_dots() {
        for spec in specs() {
            for (me, yaw) in [
                (Vec3::new(-300.0, 900.0, 0.0), 35.0),
                (Vec3::new(1500.0, 2900.0, 0.0), -110.0),
            ] {
                let lens = Lens::new(&SETTINGS, panel(), me, yaw, Some(&spec));
                for offset in [Vec2::ZERO, Vec2::new(30.0, -70.0), Vec2::new(-55.0, 12.0)] {
                    let [x, y] = lens.world(offset);
                    near(lens.offset(Vec3::new(x, y, 0.0)), offset);
                }
                let picture = lens.picture(&spec);
                assert!(picture.len() > 3);
                for (pos, uv) in picture {
                    let there = spec.world_to_overview_uv(lens.world(pos - lens.center));
                    for axis in [0, 1] {
                        assert!((there[axis] - uv[axis]).abs() < 1e-3, "{there:?} {uv:?}");
                        assert!((-1e-4..=1.0001).contains(&uv[axis]), "{uv:?}");
                    }
                }
            }
            // Far from the map there is nothing to draw.
            let far = Vec3::new(90_000.0, 0.0, 0.0);
            let lens = Lens::new(&SETTINGS, panel(), far, 0.0, Some(&spec));
            assert!(lens.picture(&spec).is_empty());
        }
    }

    #[test]
    fn far_dots_stay_on_the_rim_in_their_direction() {
        let far = Vec3::new(6000.0, -3000.0, 0.0);
        let round = Lens::new(&SETTINGS, panel(), Vec3::ZERO, 0.0, None);
        let (at, outside) = round.place(far, 5.0);
        let offset = at - round.center;
        assert!(outside);
        assert!((offset.length() - 93.0).abs() < 0.01, "{offset}");
        near(offset.normalized(), round.offset(far).normalized());
        let square = RadarSettings {
            square: true,
            ..SETTINGS
        };
        let square = Lens::new(&square, panel(), Vec3::ZERO, 0.0, None);
        near(
            square.place(far, 5.0).0 - square.center,
            Vec2::new(46.5, -93.0),
        );
        let (at, outside) = square.place(Vec3::new(1100.0, 0.0, 0.0), 5.0);
        assert!(!outside);
        near(at - square.center, Vec2::new(0.0, -50.0));
    }

    #[test]
    fn not_centered_it_stays_on_the_map() {
        let settings = RadarSettings {
            centered: false,
            zoom: 1.0,
            ..SETTINGS
        };
        let [spec, _] = specs();
        // Half the picture is 2048 by 2730 units, the panel shows 1100 to each side.
        let corner = Vec3::new(9000.0, -9000.0, 0.0);
        let lens = Lens::new(&settings, panel(), corner, 0.0, Some(&spec));
        let middle = lens.middle;
        assert!((middle.x - (-223.0 + 948.0)).abs() < 1.0, "{middle}");
        assert!((middle.y - (1097.0 - 1630.67)).abs() < 1.0, "{middle}");
        let inside = Vec3::new(0.0, 1000.0, 0.0);
        let lens = Lens::new(&settings, panel(), inside, 0.0, Some(&spec));
        assert_eq!(lens.middle, inside.truncate());
        // A broken overview file.
        let broken = OverviewSpec {
            zoom: f32::NAN,
            origin: [f32::NAN; 3],
            ..spec
        };
        let lens = Lens::new(&settings, panel(), corner, 0.0, Some(&broken));
        assert_eq!(lens.middle, corner.truncate());
    }

    #[test]
    fn it_shows_what_the_original_radar_shows_and_no_enemy() {
        let mates = |blips: &[Blip]| -> Vec<f32> {
            let mates = blips
                .iter()
                .filter(|b| matches!(b.kind, BlipKind::Mate { .. }));
            mates.map(|b| b.at.x).collect()
        };
        for (team, expected) in [("CT", [200.0, 400.0]), ("TERRORIST", [500.0, 700.0])] {
            let mut hud = round(team);
            let bomb = CsUserMsg::BombDrop {
                origin: Vec3::ONE,
                planted: false,
            };
            send(&mut hud, bomb);
            for hostage_id in [1, 2] {
                let hostage = CsUserMsg::HostagePos {
                    flag: 1,
                    hostage_id,
                    origin: Vec3::ONE,
                };
                send(&mut hud, hostage);
            }
            // Even with an entity in sight for everybody.
            let poses: Vec<_> = (1..=7)
                .map(|number| PlayerPose {
                    number,
                    origin: hud.radar.get(&number).copied().unwrap_or_default(),
                    yaw: 0.0,
                })
                .collect();
            let mut anim = HudAnimState::default();
            anim.radar.step(&hud, 1, &poses, 1.0);
            for anim in [None, Some(&anim)] {
                let blips = shown(&hud, team, anim, 1.0);
                assert_eq!(mates(&blips), expected, "{team}");
                let count = |f: fn(&BlipKind) -> bool| blips.iter().filter(|b| f(&b.kind)).count();
                let (ct, t) = (team == "CT", team == "TERRORIST");
                assert_eq!(
                    count(|k| matches!(k, BlipKind::Bomb { .. })),
                    usize::from(t)
                );
                assert_eq!(
                    count(|k| matches!(k, BlipKind::Hostage)),
                    2 * usize::from(ct)
                );
                assert_eq!(count(|k| matches!(k, BlipKind::Cross { .. })), 0);
                let carrier = |b: &&Blip| matches!(b.kind, BlipKind::Mate { carrier: true, .. });
                assert_eq!(blips.iter().filter(carrier).count(), usize::from(t));
            }
        }
        // The place of a killed hostage blinks for everybody.
        let mut hud = round("TERRORIST");
        let hostage = CsUserMsg::HostagePos {
            flag: 1,
            hostage_id: 1,
            origin: Vec3::ONE,
        };
        send(&mut hud, hostage);
        send(&mut hud, CsUserMsg::HostageK(1));
        let lit = (0..20)
            .filter(|i| {
                let blips = shown(&hud, "TERRORIST", None, 1.0 + f64::from(*i) * 0.1);
                blips.iter().any(|b| b.kind == BlipKind::KilledHostage)
            })
            .count();
        assert!((5..15).contains(&lit), "{lit}");
    }

    #[test]
    fn a_player_the_server_no_longer_tells_about_is_not_followed() {
        let mut hud = round("CT");
        let told = hud.radar[&2];
        let mut motion = RadarMotion::default();
        let mut now = 1.0;
        let mut walk = |hud: &HudState, from: Vec3, seconds: f64| {
            let start = now;
            while now < start + seconds {
                now += 0.05;
                let pose = PlayerPose {
                    number: 2,
                    origin: from + Vec3::X * ((now - start) * 250.0) as f32,
                    yaw: 30.0,
                };
                motion.step(hud, 1, &[pose], now);
            }
            (motion.tracks[&2].at.x, motion.tracks[&2].yaw)
        };
        // A second behind is what a server that tells every second is.
        let (x, yaw) = walk(&hud, told, 1.5);
        assert!(x > told.x + 300.0 && yaw == Some(30.0), "{x}");
        let (x, yaw) = walk(&hud, told + Vec3::X * 375.0, 2.0);
        assert_eq!((x, yaw), (told.x, None), "silent for too long");
        // The next message brings the dot back.
        let place = told + Vec3::X * 900.0;
        hud.radar.insert(2, place);
        let (x, yaw) = walk(&hud, place, 0.5);
        assert!(x > place.x && yaw == Some(30.0), "{x}");
    }

    #[test]
    fn it_is_gone_when_the_original_radar_is() {
        let hud = round("CT");
        let extras = || HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            custom_radar: Some(SETTINGS),
            ..HudExtrasContext::default()
        };
        let hidden = HudExtrasContext {
            radar_visible: false,
            ..extras()
        };
        let without = shapes(&hud, &hidden);
        assert!(shapes(&hud, &extras()).len() > without.len() + 10);
        let mut dead = round("CT");
        dead.players.insert(1, player("CT", 1));
        assert_eq!(shapes(&dead, &extras()), without);
        let no_hud = HudExtrasContext {
            hud_draw: false,
            ..extras()
        };
        let no_hud_without = HudExtrasContext {
            custom_radar: None,
            ..no_hud
        };
        assert_eq!(shapes(&hud, &no_hud), shapes(&hud, &no_hud_without));
        let watching = HudExtrasContext {
            observer_mode: 4,
            ..extras()
        };
        let watching_without = HudExtrasContext {
            observer_mode: 4,
            radar_visible: false,
            ..extras()
        };
        assert_eq!(shapes(&hud, &watching), shapes(&hud, &watching_without));
    }

    #[test]
    fn a_map_without_a_picture_has_a_plain_disc_with_dots() {
        let hud = round("CT");
        let extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            custom_radar: Some(SETTINGS),
            ..HudExtrasContext::default()
        };
        let painted = shapes(&hud, &extras);
        let disc = |s: &Shape| matches!(s, Shape::Circle(c) if c.radius == 108.0);
        assert!(painted.iter().any(disc));
        let corner = Rect::from_min_size(Pos2::ZERO, Vec2::splat(240.0));
        let picture = |s: &Shape| {
            matches!(s, Shape::Mesh(m) if m.texture_id != egui::TextureId::default())
                && corner.contains_rect(s.visual_bounding_rect())
        };
        assert!(!painted.iter().any(picture));
    }

    #[test]
    fn switched_off_the_original_radar_is_what_it_was() {
        let hud = round("CT");
        let painted = |cvars: &CVarRegistry| {
            let mut extras = HudExtrasContext {
                local_team: Some("CT"),
                local_number: 1,
                ..HudExtrasContext::default()
            };
            extras.apply_cvars(cvars);
            shapes(&hud, &extras)
        };
        let plain = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            ..HudExtrasContext::default()
        };
        let mut cvars = CVarRegistry::new_with_defaults();
        let before = painted(&cvars);
        assert_eq!(before, shapes(&hud, &plain));
        for (name, _, high) in CVARS {
            cvars.set(name, high.to_string());
        }
        assert_eq!(painted(&cvars), before);
        cvars.set("cl_radar_custom", "1");
        assert_ne!(painted(&cvars), before);
    }

    #[test]
    fn the_panel_is_large_and_stays_on_the_screen() {
        let hd = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let width = panel_rect(hd, 1.0, Vec2::ZERO).width();
        assert!((290.0..=300.0).contains(&width), "{width}");
        for (w, h) in [
            (1280.0, 800.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (640.0, 480.0),
            (480.0, 640.0),
        ] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            // It ends above the icons at the left edge, which begin in the middle of the screen.
            assert!(panel_rect(screen, 1.0, Vec2::ZERO).bottom() < h * 0.5 - 100.0);
            for size in [0.5, 1.0, 3.0] {
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.3, 0.8), (1.0, 1.0)] {
                    let panel = panel_rect(screen, size, Vec2::new(x, y));
                    assert!(screen.contains_rect(panel), "{screen} {size} {panel}");
                    assert_eq!(panel.width(), panel.height());
                }
            }
            let right = panel_rect(screen, 1.0, Vec2::ONE);
            assert!(screen.max.x - right.max.x < 20.0 && screen.max.y - right.max.y < 20.0);
        }
    }

    #[test]
    fn it_is_faint_over_the_crosshair_and_the_lines_of_a_scope() {
        let hud = round("CT");
        let ground = |x: f32, y: f32, scoped: bool| {
            let settings = RadarSettings {
                place: Vec2::new(x, y),
                ..SETTINGS
            };
            let extras = HudExtrasContext {
                local_team: Some("CT"),
                local_number: 1,
                custom_radar: Some(settings),
                ..HudExtrasContext::default()
            };
            let mut discs = shapes_scoped(&hud, &extras, scoped).into_iter();
            discs.find_map(|s| match s {
                Shape::Circle(c) if c.radius == 108.0 => Some(c.fill.a()),
                _ => None,
            })
        };
        let corner = ground(0.0, 0.0, false);
        let faint = ground(0.5, 0.5, false);
        assert!(faint > Some(0) && faint < corner.map(|a| a / 2));
        assert_eq!(ground(0.5, 0.0, false), corner);
        for (x, y) in [(0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
            assert_eq!(ground(x, y, true), faint);
        }
        assert_eq!(ground(0.0, 0.0, true), corner);
    }

    #[test]
    fn every_setting_can_be_seen_and_has_limits() {
        let hud = round("CT");
        let painted = |values: &[(&str, &str)]| {
            let mut cvars = CVarRegistry::new_with_defaults();
            for (name, value) in values {
                assert!(cvars.get(name).is_some(), "{name}");
                cvars.set(name, *value);
            }
            let ctx = egui::Context::default();
            let white = egui::ColorImage::filled([8, 8], Color32::WHITE);
            let texture = ctx.load_texture("map", white, egui::TextureOptions::LINEAR);
            let [spec, _] = specs();
            let map = OverviewMapTex::new(spec, texture);
            let mut extras = HudExtrasContext {
                local_team: Some("CT"),
                local_number: 1,
                overview: Some(&map),
                ..HudExtrasContext::default()
            };
            extras.apply_cvars(&cvars);
            let mut view = Vec::new();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            });
            with_view(&hud, 1.0, |v| {
                let turned = HudView {
                    yaw_deg: 30.0,
                    origin: Vec3::new(3000.0, 0.0, 0.0),
                    ..*v
                };
                draw_cs16_hud_with_extras(&ctx, None, &turned, &extras);
            });
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            view.extend(out.shapes.into_iter().map(|s| s.shape));
            view
        };
        let on = ("cl_radar_custom", "1");
        for (name, low, high) in CVARS {
            let at = |value: &str| painted(&[on, (name, value)]);
            let (least, most) = (at(&low.to_string()), at(&high.to_string()));
            assert_ne!(least, most, "{name}");
            // Beyond the limits nothing changes any more.
            if !matches!(
                name,
                "cl_radar_always_centered" | "cl_radar_rotate" | "cl_radar_square"
            ) {
                assert_eq!(at(&(low - 5.0).to_string()), least, "{name}");
                assert_eq!(at(&(high + 5.0).to_string()), most, "{name}");
            }
            // Switched off none of them does anything.
            let high = high.to_string();
            assert_eq!(painted(&[(name, high.as_str())]), painted(&[]), "{name}");
        }
    }

    #[test]
    fn dots_glide_between_the_messages() {
        let mut hud = round("CT");
        let mut radar = RadarMotion::default();
        let at = |radar: &RadarMotion| radar.tracks[&2].at.x;
        radar.step(&hud, 1, &[], 1.0);
        assert_eq!(at(&radar), 200.0);
        hud.radar.insert(2, Vec3::new(400.0, 0.0, 0.0));
        radar.step(&hud, 1, &[], 2.0);
        radar.step(&hud, 1, &[], 2.5);
        assert_eq!(at(&radar), 300.0);
        radar.step(&hud, 1, &[], 3.5);
        assert_eq!(at(&radar), 400.0);
        // In sight it follows the entity and knows the direction.
        let pose = PlayerPose {
            number: 2,
            origin: Vec3::new(460.0, 0.0, 0.0),
            yaw: 90.0,
        };
        radar.step(&hud, 1, &[pose], 3.52);
        assert!((401.0..459.0).contains(&at(&radar)), "{}", at(&radar));
        radar.step(&hud, 1, &[pose], 4.5);
        assert!((at(&radar) - 460.0).abs() < 0.1);
        assert_eq!(radar.tracks[&2].yaw, Some(90.0));
        // Out of sight it does not go back to the old message.
        radar.step(&hud, 1, &[], 5.0);
        assert!((at(&radar) - 460.0).abs() < 0.1);
        assert_eq!(radar.tracks[&2].yaw, None);
        // A new place on the other side of the map is no way to walk.
        hud.radar.insert(2, Vec3::new(3000.0, 0.0, 0.0));
        radar.step(&hud, 1, &[], 5.1);
        assert_eq!(at(&radar), 3000.0);
    }

    #[test]
    fn a_dead_teammate_leaves_a_cross_for_a_while() {
        let mut hud = round("CT");
        let mut anim = HudAnimState::default();
        anim.radar.step(&hud, 1, &[], 1.0);
        hud.players.insert(2, player("CT", 1));
        hud.players.insert(5, player("TERRORIST", 1));
        let mut crosses = |hud: &HudState, now| -> Vec<(f32, f32)> {
            anim.radar.step(hud, 1, &[], now);
            shown(hud, "CT", Some(&anim), now)
                .iter()
                .filter_map(|b| match b.kind {
                    BlipKind::Cross { left, .. } => Some((b.at.x, left)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(crosses(&hud, 2.0), [(200.0, 1.0)]);
        for quarter in 1..14 {
            crosses(&hud, 2.0 + f64::from(quarter) * 0.25);
        }
        assert_eq!(crosses(&hud, 2.0 + CROSS_SECS / 2.0), [(200.0, 0.5)]);
        // The next life clears it at once.
        let mut next = hud.clone();
        next.hud_resets += 1;
        assert!(crosses(&next, 2.0 + CROSS_SECS / 2.0).is_empty());
        assert!(crosses(&hud, 2.1 + CROSS_SECS).is_empty());
    }

    #[test]
    fn what_it_knew_before_a_pause_is_forgotten() {
        let mut hud = round("CT");
        let mut radar = RadarMotion::default();
        radar.step(&hud, 1, &[], 1.0);
        hud.players.insert(2, player("CT", 1));
        radar.step(&hud, 1, &[], 60.0);
        assert!(radar.crosses.is_empty());
        assert!(!radar.tracks.contains_key(&2));
    }

    #[test]
    fn without_a_message_a_teammate_in_sight_is_not_shown() {
        let mut hud = round("CT");
        hud.radar.clear();
        let pose = PlayerPose {
            number: 2,
            origin: Vec3::X,
            yaw: 0.0,
        };
        let mut anim = HudAnimState::default();
        anim.radar.step(&hud, 1, &[pose], 1.0);
        assert!(shown(&hud, "CT", Some(&anim), 1.0).is_empty());
    }
}
