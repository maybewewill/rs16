//! The custom radar (`cl_radar_custom 1`): the overview picture of the map under signs in the
//! manner of CS2: coloured discs with a white point to where the player looks, triangles on the
//! rim, and rings as wide as the noise the player makes. It shows the things the original radar
//! shows at that moment, and enemies while they are to be seen in the picture of the game
//! ([`crate::player_sight`]) and for a moment after: [`marks::blips`] is the only place that
//! decides it. Of a teammate it shows more: the way between two messages of the server and where
//! they look while they are in sight, the place where they died, and with a small `cl_radar_scale`
//! also those further away.

mod edge;
mod ink;
mod lens;
mod map;
mod marks;
mod motion;
mod noise;
mod picture;
mod places;
mod plan;
#[cfg(test)]
mod tests;

use cs_cvar::CVarRegistry;
use egui::{Color32, Pos2, Rect, Vec2};

use super::hud::{HudExtrasContext, HudView, screen_fade_alpha};
use super::hud_color::AMBER;
use edge::Edges;
use ink::{Ink, around, corners};
use lens::{Lens, NORTH, panel_rect, picture_half};
pub use map::RadarMap;
use marks::{Team, blips, draw_blip, draw_player, draw_sites};
pub use motion::{Eyes, RadarMotion};
pub use picture::Prepared;

/// The cvars besides `cl_radar_custom` with their limits.
pub const CVARS: [(&str, f32, f32); 23] = [
    ("cl_radar_scale", 0.25, 3.0),
    ("cl_radar_scale_alternate", 0.25, 1.0),
    ("cl_radar_scale_dynamic", 0.0, 1.0),
    ("cl_radar_always_centered", 0.0, 1.0),
    ("cl_radar_rotate", 0.0, 1.0),
    ("cl_radar_square", 0.0, 1.0),
    ("cl_radar_square_with_scoreboard", 0.0, 1.0),
    ("cl_radar_icon_scale_min", 0.4, 1.0),
    ("cl_radar_icon_scale", 0.5, 3.0),
    ("cl_radar_map_alpha", 0.0, 1.0),
    ("cl_radar_map_edge", 0.0, 1.0),
    ("cl_radar_view_cone", 0.0, 1.0),
    ("cl_radar_north", 0.0, 1.0),
    ("cl_radar_noise", 0.0, 1.0),
    ("cl_radar_sites", 0.0, 1.0),
    ("cl_radar_place_name", 0.0, 1.0),
    ("cl_radar_enemies", 0.0, 1.0),
    ("cl_teammate_colors_show", 0.0, 2.0),
    ("cl_hud_radar_scale", 0.5, 3.0),
    ("cl_hud_radar_x", 0.0, 1.0),
    ("cl_hud_radar_y", 0.0, 1.0),
    ("cl_hud_radar_alpha", 0.1, 1.0),
    ("cl_hud_radar_background_alpha", 0.0, 1.0),
];
/// What is left of the radar while the weapon list is over it, or where it covers the crosshair or
/// a line of the scope.
const FAINT: f32 = 0.35;
/// The line around the map: its width in halves of the panel (2 pixels at 1080p, of which the
/// picture covers one), and how strong it is.
const EDGE: f32 = 2.0 / 146.0;
const EDGE_ALPHA: f32 = 0.45;
/// The opacity of the dark line under a noise ring, of 255.
const RING_SHADE: u8 = 110;
/// The space around the middle of the screen it does not cover fully.
const MIDDLE: Vec2 = Vec2::splat(48.0);
/// The radius of an icon: on a panel twice as wide it is not quite twice as large.
const ICON: f32 = 0.064;
const ICON_GROWTH: f32 = 0.85;
/// How much larger the panel is while the scoreboard is open.
const WITH_SCOREBOARD: f32 = 1.25;
/// The height of the bars of a spectator, of the screen (64 of 480).
const SPECTATOR_BAR: f32 = 64.0 / 480.0;

/// `cl_teammate_colors_show`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// One for the whole team.
    Team,
    Each,
    /// One for each player, with its first letter.
    Letters,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarSettings {
    /// Zoom, 1 shows the least of the map. It is that of `toggleradarscale` while that is on.
    pub zoom: f32,
    /// Zooms out for teammates and the bomb.
    pub dynamic: bool,
    pub centered: bool,
    pub rotate: bool,
    pub icon_min: f32,
    pub square: bool,
    pub square_with_scoreboard: bool,
    pub size: f32,
    /// From the left and the upper edge (0) to the others (1).
    pub place: Vec2,
    pub alpha: f32,
    pub ground_alpha: f32,
    pub map_alpha: f32,
    pub edge_alpha: f32,
    pub icon: f32,
    pub cone_alpha: f32,
    pub north: bool,
    pub noise_alpha: f32,
    pub sites: bool,
    pub place_name: bool,
    pub enemies: bool,
    pub colors: Colors,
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
            zoom: if cvars.radar_scale_alternate() {
                number("cl_radar_scale_alternate", 1.0)
            } else {
                number("cl_radar_scale", 0.7)
            },
            dynamic: cvars.get_bool("cl_radar_scale_dynamic"),
            centered: cvars.get_bool("cl_radar_always_centered"),
            rotate: cvars.get_bool("cl_radar_rotate"),
            icon_min: number("cl_radar_icon_scale_min", 0.6),
            square: cvars.get_bool("cl_radar_square"),
            square_with_scoreboard: cvars.get_bool("cl_radar_square_with_scoreboard"),
            size: number("cl_hud_radar_scale", 1.0),
            place: Vec2::new(number("cl_hud_radar_x", 0.0), number("cl_hud_radar_y", 0.0)),
            alpha: number("cl_hud_radar_alpha", 1.0),
            ground_alpha: number("cl_hud_radar_background_alpha", 0.85),
            map_alpha: number("cl_radar_map_alpha", 1.0),
            edge_alpha: number("cl_radar_map_edge", 1.0),
            icon: number("cl_radar_icon_scale", 1.0),
            cone_alpha: number("cl_radar_view_cone", 1.0),
            north: cvars.get_bool("cl_radar_north"),
            noise_alpha: number("cl_radar_noise", 1.0),
            sites: cvars.get_bool("cl_radar_sites"),
            place_name: cvars.get_bool("cl_radar_place_name"),
            enemies: cvars.get_bool("cl_radar_enemies"),
            colors: match number("cl_teammate_colors_show", 1.0) as i32 {
                0 => Colors::Team,
                1 => Colors::Each,
                _ => Colors::Letters,
            },
        })
    }
}

/// What the player sees, brightest at their sign and soft at the end.
fn draw_cone(ink: &mut Ink, lens: &Lens, from: Pos2, ahead: Vec2, alpha: f32) {
    const RAYS: usize = 16;
    let light = |far: f32| {
        let left = 1.0 - far;
        Color32::from_white_alpha((104.0 * alpha * left * left.sqrt()) as u8)
    };
    let length = lens.half * 0.5;
    let mut fan = ink.fan((from, light(0.0)));
    for i in 0..=RAYS {
        let side = (i as f32 / RAYS as f32 - 0.5) * std::f32::consts::FRAC_PI_2;
        let ray = egui::emath::Rot2::from_angle(side) * ahead;
        let reach = lens.way_to_rim(from - lens.center, ray).min(length);
        let part = reach / length;
        fan.ray(
            (from + ray * reach * 0.5, light(part * 0.5)),
            (from + ray * reach, light(part)),
        );
    }
}

/// The rings of the noise the player made, up to the rim.
fn draw_noises(
    ink: &mut Ink,
    lens: &Lens,
    from: Pos2,
    rings: impl Iterator<Item = (f32, f32)>,
    color: Color32,
    alpha: f32,
) {
    let from = from - lens.center;
    let inside = |at: Vec2| lens.beyond(at, 0.0) <= 1.0;
    for (radius, left) in rings {
        let radius = radius / lens.units_per_pixel;
        if radius < 1.0 || radius > lens.half * 3.0 + from.length() {
            continue;
        }
        let count = corners(radius);
        // The dark one holds it on a bright floor, and is not to be seen on a dark one.
        let dark = Color32::from_black_alpha(RING_SHADE).gamma_multiply(alpha * left);
        for (width, color) in [(3.0, dark), (1.0, color.gamma_multiply(0.5 * alpha * left))] {
            let mut turn = around(count);
            ink.line(count, true, width, color, |i| {
                let out = turn(i);
                let at = from + out * radius;
                inside(at).then(|| (lens.center + at, out))
            });
        }
    }
}

/// The thin line around the panel and the white triangle in the north of it.
fn draw_rim(ink: &mut Ink, lens: &Lens, north: bool, color: Color32) {
    let width = (lens.half * 0.0125).max(1.25);
    if lens.square {
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let corners = corners.map(|(x, y)| lens.center + Vec2::new(x, y) * lens.half);
        ink.path(&corners, true, width, color);
    } else {
        ink.ring(lens.center, lens.half, width, color);
    }
    if north {
        let ahead = lens.turn(glam::Vec2::Y);
        let far = NORTH * lens.half;
        let far = if lens.square {
            far / ahead.x.abs().max(ahead.y.abs())
        } else {
            far
        };
        let at = lens.center + ahead * far;
        let (long, side) = (ahead * lens.half * 0.045, ahead.rot90() * lens.half * 0.038);
        let corners = [at + long, at - long + side, at - long - side];
        ink.area(&corners, 1.0, Color32::from_black_alpha(130));
        ink.area(&corners, 0.0, Color32::WHITE);
    }
}

/// The soft outlines of the bomb places and rescue zones on the map.
fn draw_zones(ink: &mut Ink, lens: &Lens, places: &places::MapPlaces) {
    let width = (lens.half * 0.011).max(1.2);
    for zone in &places.zones {
        let color = match zone.purpose {
            places::Purpose::Bomb => Color32::from_rgb(224, 72, 64),
            places::Purpose::Rescue => Color32::from_rgb(104, 190, 132),
        };
        for outline in &zone.outline {
            ink.line(
                outline.len(),
                true,
                width,
                color.gamma_multiply(0.75),
                |i| {
                    let [at, out] = outline[i];
                    let at = lens.offset(at.extend(0.0));
                    (lens.beyond(at, 0.0) <= 1.0).then(|| (lens.center + at, lens.turn(out)))
                },
            );
        }
    }
}

/// A short text the caller draws with the font of the HUD: its upper middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceName {
    pub at: Pos2,
    pub text: &'static str,
    pub color: Color32,
}

/// The colour of the HUD, pale.
fn line_color(hud: Color32) -> Color32 {
    let pale = |v: u8| (u16::from(v) * 2 / 5 + 150) as u8;
    Color32::from_rgb(pale(hud.r()), pale(hud.g()), pale(hud.b()))
}

/// Draws the radar. The caller has asked whether there is one now, and draws the rest of the HUD
/// over it. `list` is the place of the weapon list while it is open. Gives the name of the place
/// the player is at, if it has one.
pub fn draw(
    painter: &egui::Painter,
    settings: &RadarSettings,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    vfs: Option<&cs_vfs::Vfs>,
    list: Option<Rect>,
) -> Option<PlaceName> {
    let ctx = painter.ctx();
    let mut settings = *settings;
    if extras.scoreboard_open && settings.square_with_scoreboard {
        settings.square = true;
        settings.size *= WITH_SCOREBOARD;
    }
    if let Some(zoom) = extras.anim.and_then(|a| a.radar.zoom)
        && settings.dynamic
    {
        settings.zoom = zoom;
    }
    let settings = &settings;
    let mut free = ctx.content_rect();
    if extras.spectator_bars {
        free = free.shrink2(Vec2::new(0.0, free.height() * SPECTATOR_BAR));
    }
    let panel = panel_rect(free, settings.size, settings.place);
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
    let mut hud = HudView { ..*hud };
    if let Some(watched) = extras.watched {
        (hud.origin, hud.yaw_deg) = (watched.origin, watched.yaw);
        // Where the server hides the picture from the dead, it hides this too.
        if let Some(fade) = &hud.hud.screen_fade {
            painter.multiply_opacity(1.0 - screen_fade_alpha(fade, hud.now) / 255.0);
        }
    }
    let (painter, hud) = (&painter, &hud);
    let team = Team::of(hud, extras, settings);
    let map = extras.overview;
    let known = extras.radar_map;
    let plan = known.and_then(|m| m.plan.as_ref()?.picture());
    let lies = match (map, &plan) {
        (Some(map), _) => {
            let [x, y, _] = map.spec.origin;
            Some((glam::Vec2::new(x, y), picture_half(&map.spec)))
        }
        (None, Some((_, frame, _))) => Some((frame.middle(), frame.half().to_array())),
        (None, None) => None,
    };
    let lens = Lens::new(settings, panel, hud.origin, hud.yaw_deg, lies);
    let ground = Color32::from_rgb(14, 17, 21).gamma_multiply(settings.ground_alpha);
    if settings.square {
        painter.rect_filled(panel, 0.0, ground);
    } else {
        painter.circle_filled(lens.center, lens.half, ground);
    }
    let color = extras.hud_color.chosen(Some(team.name)).unwrap_or(AMBER);
    let line = line_color(color);
    let edge = |edges: &Edges| {
        let color = line.gamma_multiply(EDGE_ALPHA * settings.edge_alpha);
        if color.a() > 0 {
            let mut ink = Ink::new();
            // The picture covers the inner half.
            edges.draw(&mut ink, &lens, lens.half * EDGE, color);
            painter.add(ink.into_shape());
        }
    };
    if let Some(map) = map {
        let ready = map.prepared.get(ctx, vfs, &map.spec);
        if let Some(ready) = ready {
            edge(&ready.edges);
        }
        picture::draw_overview(painter, &lens, map, ready, settings.map_alpha);
    } else if let Some((texture, frame, edges)) = plan {
        edge(edges);
        let uv = |at| frame.uv(at);
        picture::draw_picture(painter, &lens, texture, uv, settings.map_alpha);
    }
    let ahead = lens.turn(glam::Vec2::from_angle(hud.yaw_deg.to_radians()));
    // Zoomed in further than CS2 can, the icons do not grow any more.
    let icon = settings.zoom.clamp(settings.icon_min, 1.0) / 0.7 * panel.width().powf(ICON_GROWTH);
    let icon = icon * ICON * settings.icon;
    let (me, _) = lens.place(hud.origin, icon * 1.5);
    let mut ink = Ink::new();
    let places = known.map(|m| &m.places);
    let sites = places.filter(|_| settings.sites);
    if let Some(places) = sites {
        draw_zones(&mut ink, &lens, places);
    }
    draw_cone(&mut ink, &lens, me, ahead, settings.cone_alpha);
    if let Some(anim) = extras.anim {
        let rings = anim.radar.rings(hud.now);
        draw_noises(&mut ink, &lens, me, rings, line, settings.noise_alpha);
    }
    draw_rim(&mut ink, &lens, settings.north, line.gamma_multiply(0.9));
    let letters = sites.iter().flat_map(|p| &p.zones);
    let letters = letters.filter_map(|zone| Some((zone.middle, zone.letter?)));
    draw_sites(&mut ink, &lens, letters);
    blips(hud, extras, &team, |blip| {
        draw_blip(&mut ink, &lens, hud, &blip, icon);
    });
    let own = team.mate(team.me, None, hud.now);
    draw_player(&mut ink, me, icon * 1.05, &own, Some(ahead));
    painter.add(ink.into_shape());
    let buys = || {
        let icons = &hud.hud.status_icons;
        let icon = icons.get("buyzone").filter(|_| extras.watched.is_none());
        icon.map(|_| "Buy zone")
    };
    let text = places
        .filter(|_| settings.place_name)
        .and_then(|places| places.name_at(hud.origin).or_else(buys))?;
    // Under the mark for north too.
    let at = panel.center_bottom() + Vec2::new(0.0, panel.width() * 0.08);
    Some(PlaceName {
        at: at.round(),
        text,
        color: color.gamma_multiply(painter.opacity()),
    })
}
