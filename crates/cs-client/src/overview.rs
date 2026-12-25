//! The overview map of the spectator modes: where its camera stands, what lies on it, and how it
//! falls on the screen.
//!
//! Retail draws the map as a flat picture in the world, below a camera of its own, in a picture
//! without the world and its entities (`client.dll` `0x1006d270`, `0x1006d120`, `0x10056240`,
//! `0x10055750`). Everything on it is squeezed in height by [`height_scale`], so that it lies flat
//! when the camera looks straight down.

use cs_assets::vgui_scripts::OverviewSpec;
use glam::{Mat4, Vec3, Vec4};

use crate::camera::Camera;
use crate::render::scene::angle_vectors;
use crate::spectator_keys::SpecKey;

/// Half the side of an icon, in world units.
const ICON_HALF: f32 = 64.0;
/// Half the width of the line from an icon down to the map.
const LINE_HALF: f32 = 4.0;
/// Length of the sides of the cone that shows where the spectator's camera looks.
const CONE_LENGTH: f32 = 512.0;
/// The near plane of the view.
const NEAR: f32 = 4.0;
/// Retail moves the map by one step in every picture. The steps here belong to its usual
/// `fps_max` of 100, so that a faster client does not move it faster.
const STEPS_PER_SECOND: f32 = 100.0;
/// Seconds a player's icon stays as a skull after the death (`0x10054b00`).
pub const DEAD_ICON_SECONDS: f64 = 4.0;
/// How many things can lie on the map (`0x100548d0`).
const MAP_PLACES: usize = 128;
/// How far behind an icon something may lie and still be seen, for the rounding.
const HIDDEN_BEHIND: f32 = 0.01;
/// Columns and rows of the tiles of a map picture; each has the whole of `sprites/tile.spr` when
/// the map has no picture.
pub const TILES: (u32, u32) = (8, 6);
/// Width and height of a tile of a map picture in texels.
const TILE_TEXELS: u32 = 128;

/// The pitch of the map camera for the pitch of the spectator's own view: from 12.5 degrees at
/// straight up to 90 at straight down.
pub fn map_pitch(pitch: f32) -> f32 {
    pitch / 90.0 * 38.75 + 51.25
}

/// How much height is left on the map for a camera of pitch `pitch`.
pub fn height_scale(pitch: f32) -> f32 {
    (90.0 - pitch) / 90.0
}

/// Where a map camera stands and looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapView {
    pub eye: Vec3,
    pub angles: Vec3,
    /// How much height is left on the map. In a demo it belongs to the client's own camera, not to
    /// the recorded one it is seen from (`0x10134af8`).
    pub scale: f32,
}

impl MapView {
    fn looking_at(focus: Vec3, angles: Vec3, distance: f32) -> Self {
        let scale = height_scale(angles.x);
        let focus = Vec3::new(focus.x, focus.y, focus.z * scale);
        let (forward, _, _) = angle_vectors(angles);
        Self {
            eye: focus - forward * distance,
            angles,
            scale,
        }
    }

    /// The chase map (`0x1006d120`): 1536 units from `focus`, the watched player. `own` are the
    /// spectator's view angles; the director looks down at 45 degrees.
    pub fn chase(focus: Vec3, own: Vec3, director: bool) -> Self {
        let pitch = if director { 45.0 } else { map_pitch(own.x) };
        Self::looking_at(focus, Vec3::new(pitch, own.y, 0.0), 1536.0)
    }
}

/// The movement keys that move the free map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapKeys {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
}

/// The free map camera: its zoom and the point it looks at.
#[derive(Debug, Clone, PartialEq)]
pub struct MapCamera {
    pub zoom: f32,
    pub origin: Vec3,
    zoom_step: f32,
    side_step: f32,
    held: MapKeys,
}

impl Default for MapCamera {
    fn default() -> Self {
        Self::new(&OverviewSpec::parse(""))
    }
}

impl MapCamera {
    /// At the start of a map: as its overview file says.
    pub fn new(spec: &OverviewSpec) -> Self {
        Self {
            zoom: spec.zoom,
            origin: Vec3::from(spec.origin),
            zoom_step: 0.0,
            side_step: 0.0,
            held: MapKeys::default(),
        }
    }

    /// A key that `SpecKeys` let through goes down in the free map (`0x10057070`).
    pub fn press(&mut self, key: SpecKey) {
        match key {
            SpecKey::Forward => self.zoom_step = 0.01,
            SpecKey::Back => self.zoom_step = -0.01,
            SpecKey::MoveLeft => self.side_step = -12.0,
            SpecKey::MoveRight => self.side_step = 12.0,
            _ => {}
        }
    }

    /// Letting go of either key of a pair ends its step (`0x100572b0`).
    fn releases(&mut self, held: MapKeys) {
        let was = std::mem::replace(&mut self.held, held);
        let ends = |was: [bool; 2], held: [bool; 2]| {
            held == [false; 2] || (was[0] && !held[0]) || (was[1] && !held[1])
        };
        if ends([was.forward, was.back], [held.forward, held.back]) {
            self.zoom_step = 0.0;
        }
        if ends([was.left, was.right], [held.left, held.right]) {
            self.side_step = 0.0;
        }
    }

    /// One picture (`CHudSpectator::Draw`, `0x100552d0`) in observer mode `mode`, for a view that
    /// looks along `yaw`.
    pub fn frame(&mut self, held: MapKeys, mode: i32, yaw: f32, frametime: f32) {
        self.releases(held);
        let steps = if frametime.is_finite() {
            frametime.clamp(0.0, 0.25) * STEPS_PER_SECOND
        } else {
            0.0
        };
        if self.zoom_step != 0.0 && mode == 5 {
            self.zoom = (self.zoom + self.zoom_step * steps).clamp(0.5, 3.0);
        }
        if self.side_step != 0.0 && mode != 0 && mode != 3 {
            let (_, right, _) = angle_vectors(Vec3::new(0.0, yaw, 0.0));
            self.origin += right * self.side_step * steps;
        }
    }

    /// The free map (`0x1006d270`) for the spectator's view angles `own`.
    pub fn view(&self, own: Vec3) -> MapView {
        let angles = Vec3::new(map_pitch(own.x), own.y, own.z);
        MapView::looking_at(self.origin, angles, 4096.0 / self.zoom.max(0.05))
    }
}

/// The sprite of something on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapSprite {
    /// A player of no team.
    Player,
    CounterTerrorist,
    Terrorist,
    Vip,
    BombCarrier,
    Dead,
    Bomb,
    Backpack,
    Hostage,
}

impl MapSprite {
    pub const ALL: [Self; 9] = [
        Self::Player,
        Self::CounterTerrorist,
        Self::Terrorist,
        Self::Vip,
        Self::BombCarrier,
        Self::Dead,
        Self::Bomb,
        Self::Backpack,
        Self::Hostage,
    ];

    pub fn path(self) -> &'static str {
        match self {
            Self::Player => "sprites/iplayer.spr",
            Self::CounterTerrorist => "sprites/iplayerblue.spr",
            Self::Terrorist => "sprites/iplayerred.spr",
            Self::Vip => "sprites/iplayervip.spr",
            Self::BombCarrier => "sprites/iplayerc4.spr",
            Self::Dead => "sprites/iplayerdead.spr",
            Self::Bomb => "sprites/ic4.spr",
            Self::Backpack => "sprites/ibackpack.spr",
            Self::Hostage => "sprites/ihostage.spr",
        }
    }

    /// The icon of a living player (`0x10054770`) from its team name and `ScoreAttrib` bits.
    pub fn of_player(team: &str, attrib: u8) -> Self {
        if attrib & 2 != 0 {
            Self::BombCarrier
        } else if attrib & 4 != 0 {
            Self::Vip
        } else {
            match team {
                "TERRORIST" => Self::Terrorist,
                "CT" => Self::CounterTerrorist,
                _ => Self::Player,
            }
        }
    }

    /// The icon of an entity that is no player, by its model.
    pub fn of_model(model: &str) -> Option<Self> {
        match model {
            "models/w_c4.mdl" => Some(Self::Bomb),
            "models/w_backpack.mdl" => Some(Self::Backpack),
            m if m.starts_with("models/hostage") || m.starts_with("models/scientist") => {
                Some(Self::Hostage)
            }
            _ => None,
        }
    }
}

/// Something on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapIcon {
    pub sprite: MapSprite,
    pub origin: Vec3,
    pub angles: Vec3,
    /// The number of the player it stands for.
    pub player: Option<u16>,
}

/// One of the things on the map and the time until which it stays.
#[derive(Debug, Clone)]
struct MapPlace {
    number: u16,
    icon: MapIcon,
    until: f64,
}

/// What lies on the map (`m_OverviewEntities`), in the order in which it is drawn. A thing takes
/// the first free place and gives it back when the map was drawn after its time. So the list runs
/// full while a spectator looks at the world, and the first picture of the map shows it all.
#[derive(Debug, Clone, Default)]
pub struct MapList {
    places: Vec<Option<MapPlace>>,
}

impl MapList {
    /// `0x100548d0`: without a free place the thing is left out.
    pub fn add(&mut self, number: u16, icon: MapIcon, until: f64) {
        let place = Some(MapPlace {
            number,
            icon,
            until,
        });
        if let Some(free) = self.places.iter_mut().find(|p| p.is_none()) {
            *free = place;
        } else if self.places.len() < MAP_PLACES {
            self.places.push(place);
        }
    }

    /// Entity `number` is in the picture and stands here.
    pub fn follow(&mut self, number: u16, origin: Vec3, angles: Vec3) {
        for place in self.places.iter_mut().flatten() {
            if place.number == number {
                (place.icon.origin, place.icon.angles) = (origin, angles);
            }
        }
    }

    pub fn icons(&self) -> impl Iterator<Item = &MapIcon> {
        self.places.iter().flatten().map(|p| &p.icon)
    }

    /// `0x100556a0`: the map was drawn at the time `now`.
    pub fn drawn(&mut self, now: f64) {
        for place in &mut self.places {
            if place.as_ref().is_some_and(|p| now > p.until) {
                *place = None;
            }
        }
    }

    pub fn clear(&mut self) {
        self.places.clear();
    }
}

/// What a spectator sees of the map in one picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapFrame {
    /// The camera of the main picture (observer modes 5 and 6).
    pub main: Option<MapView>,
    /// The world is not in the main picture (`onlyClientDraw`): with the map, and in a demo
    /// when the recording client drew none.
    pub no_world: bool,
    /// The camera of the map in the inset.
    pub inset: Option<MapView>,
    pub icons: Vec<MapIcon>,
    /// Where the camera cone starts, and its yaw.
    pub cone: Option<(Vec3, f32)>,
}

/// A flat piece of texture in the world: its corners with their texture coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch(pub Vec<(Vec3, [f32; 2])>, pub Edges);

/// How much of the black border around its texture (`GL_CLAMP`) a patch shows at its corners.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Edges {
    /// The texture alone.
    #[default]
    None,
    /// The part of the texture's own colour at each of four corners, the rest is border.
    Shaded([f32; 4]),
}

impl Patch {
    fn plain(corners: Vec<(Vec3, [f32; 2])>) -> Self {
        Self(corners, Edges::None)
    }

    fn shade(&self, corner: usize) -> f32 {
        match self.1 {
            Edges::None => 1.0,
            Edges::Shaded(shades) => shades.get(corner).copied().unwrap_or(1.0),
        }
    }
}

/// What the map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapGround {
    /// The picture of the map with its size in texels.
    Picture([u32; 2]),
    /// `sprites/tile.spr`, for a map without a picture.
    Tile,
}

/// The point of the map under place `u`, `v` of its picture on a screen of width/height `aspect`;
/// the way back of [`OverviewSpec::world_to_overview_uv_aspect`].
fn picture_to_world(spec: &OverviewSpec, aspect: f32, u: f32, v: f32) -> [f32; 2] {
    let zoom = spec.zoom.max(0.05);
    let (half, high_half) = (4096.0 / zoom, 4096.0 / (aspect * zoom));
    let (columns, rows) = (TILES.0 as f32, TILES.1 as f32);
    let [x, y, _] = spec.origin;
    if spec.rotated {
        [
            x - half + u * 2.0 * half,
            y + high_half - v * 2.0 * high_half,
        ]
    } else {
        [
            x + high_half - v * rows * 2.0 * half / columns,
            y + half - u * columns * 2.0 * high_half / rows,
        ]
    }
}

/// The ground of the map (`0x10056240`) at the height that `scale` leaves of it, tile by tile.
/// Retail cuts the picture into textures of 128 texels with a black border, and half of the border
/// shows in the outermost half texel of each: a fine dark line between the tiles.
pub fn layer_patches(
    spec: &OverviewSpec,
    aspect: f32,
    scale: f32,
    ground: MapGround,
) -> Vec<Patch> {
    let z = spec.height * scale;
    let at = |u: f32, v: f32| {
        let [x, y] = picture_to_world(spec, aspect, u, v);
        Vec3::new(x, y, z)
    };
    let MapGround::Picture([width, height]) = ground else {
        let (columns, rows) = TILES;
        let tile = |i: u32| {
            let (column, row) = (i % columns, i / columns);
            let corner = |du: u32, dv: u32| {
                let u = (column + du) as f32 / columns as f32;
                let v = (row + dv) as f32 / rows as f32;
                (at(u, v), [du as f32, dv as f32])
            };
            Patch::plain(vec![corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)])
        };
        return (0..columns * rows).map(tile).collect();
    };
    // The places of a tile's strips along one side: where, the texel shown there, and how much of
    // it. In the outer strips it is the outermost texel all the way.
    let strips = |size: u32| {
        let side = size as f32;
        (0..size.div_ceil(TILE_TEXELS)).flat_map(move |i| {
            let start = (i * TILE_TEXELS) as f32;
            let end = (start + TILE_TEXELS as f32).min(side);
            let (first, last) = (start + 0.5, end - 0.5);
            [
                [(start, first, 0.5), (first, first, 1.0)],
                [(first, first, 1.0), (last, last, 1.0)],
                [(last, last, 1.0), (end, last, 0.5)],
            ]
            .map(|s| s.map(|(place, texel, shade)| (place / side, texel / side, shade)))
        })
    };
    let mut out = Vec::new();
    for [top, bottom] in strips(height) {
        for [left, right] in strips(width) {
            let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
            out.push(Patch(
                corners
                    .iter()
                    .map(|(u, v)| (at(u.0, v.0), [u.1, v.1]))
                    .collect(),
                Edges::Shaded(corners.map(|(u, v)| u.2 * v.2)),
            ));
        }
    }
    out
}

/// The icon itself: 128 units wide, turned with the entity.
pub fn icon_patch(icon: &MapIcon, scale: f32) -> Patch {
    let (forward, right, _) = angle_vectors(icon.angles);
    let corner = |r: f32, f: f32, uv: [f32; 2]| {
        let at = icon.origin + right * (r * ICON_HALF) + forward * (f * ICON_HALF);
        (Vec3::new(at.x, at.y, at.z * scale), uv)
    };
    Patch::plain(vec![
        corner(1.0, 1.0, [1.0, 0.0]),
        corner(1.0, -1.0, [0.0, 0.0]),
        corner(-1.0, -1.0, [0.0, 1.0]),
        corner(-1.0, 1.0, [1.0, 1.0]),
    ])
}

/// The two crossed strips from a player's icon down to the map at height `ground`.
pub fn line_patches(icon: &MapIcon, scale: f32, ground: f32) -> [Patch; 2] {
    let o = icon.origin;
    let top = o.z * scale - scale;
    [LINE_HALF, -LINE_HALF].map(|x| {
        let y = LINE_HALF;
        Patch::plain(vec![
            (Vec3::new(o.x + x, o.y + y, top), [1.0, 0.0]),
            (Vec3::new(o.x - x, o.y - y, top), [0.0, 0.0]),
            (Vec3::new(o.x - x, o.y - y, ground), [0.0, 1.0]),
            (Vec3::new(o.x + x, o.y + y, ground), [1.0, 1.0]),
        ])
    })
}

/// The triangle that shows what the camera at `origin` sees when it looks along `yaw`.
pub fn cone_patch(origin: Vec3, yaw: f32, scale: f32) -> Patch {
    let z = origin.z * scale;
    let corner = |side: f32, uv: [f32; 2]| {
        let (forward, _, _) = angle_vectors(Vec3::new(0.0, yaw + side, 0.0));
        let at = origin + forward * CONE_LENGTH;
        (Vec3::new(at.x, at.y, z), uv)
    };
    Patch::plain(vec![
        corner(45.0, [0.0, 0.0]),
        (Vec3::new(origin.x, origin.y, z), [0.0, 1.0]),
        corner(-45.0, [1.0, 1.0]),
    ])
}

/// A corner on the screen with its texture coordinates and how much of the texture it shows.
pub type ScreenVertex = ([f32; 2], [f32; 2], f32);

/// A flat piece in the depth buffer: what lies behind it is not seen.
#[derive(Debug, Clone, Copy)]
pub struct Hider {
    /// Planes through the eye and the edges of the piece, positive inside.
    sides: [Vec4; 4],
    /// The plane of the piece, positive on the side of the eye.
    face: Vec4,
}

impl Hider {
    /// `patch` has four corners.
    pub fn new(eye: Vec3, patch: &Patch) -> Option<Self> {
        let [a, b, c, d] = <[_; 4]>::try_from(patch.0.as_slice()).ok()?;
        let corners = [a.0, b.0, c.0, d.0];
        let plane = |normal: Vec3, through: Vec3, inside: Vec3| {
            let normal = normal.normalize_or_zero();
            let plane = normal.extend(-normal.dot(through));
            plane * plane.dot(inside.extend(1.0)).signum()
        };
        let middle = (corners[0] + corners[2]) * 0.5;
        let sides = std::array::from_fn(|i| {
            let (p, q) = (corners[i], corners[(i + 1) % 4]);
            plane((p - eye).cross(q - eye), eye, middle)
        });
        let across = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        Some(Self {
            sides,
            face: plane(across, corners[0], eye),
        })
    }

    /// The parts of a polygon that are still seen.
    fn rest(&self, mut poly: Vec<Corner>, out: &mut Vec<Vec<Corner>>) {
        let before = |c: &Corner| self.face.dot(c.at.extend(1.0)) + HIDDEN_BEHIND;
        if poly.iter().all(|c| before(c) >= 0.0) {
            out.push(poly);
            return;
        }
        for side in self.sides {
            out.push(cut(&poly, |c| -side.dot(c.at.extend(1.0))));
            poly = cut(&poly, |c| side.dot(c.at.extend(1.0)));
        }
        out.push(cut(&poly, before));
        out.retain(|p| p.len() > 2);
    }
}

/// Puts the pieces of the map on the screen.
#[derive(Debug, Clone, Copy)]
pub struct MapProjection {
    clip: Mat4,
    /// Left, top, width and height of the picture on the screen.
    rect: [f32; 4],
}

impl MapProjection {
    pub fn new(view: MapView, rect: [f32; 4], fov: f32, aspect_mode: &str, yfov: bool) -> Self {
        let camera = Camera {
            position: view.eye,
            yaw_deg: view.angles.y,
            pitch_deg: view.angles.x,
            roll_deg: view.angles.z,
        };
        let [_, _, w, h] = rect;
        let projection = camera.proj_matrix_ex_yfov(w, h, fov, aspect_mode, yfov, NEAR, 16000.0);
        Self {
            clip: projection * camera.view_matrix(),
            rect,
        }
    }

    fn on_screen(&self, c: Vec4) -> [f32; 2] {
        let [l, t, w, h] = self.rect;
        [
            l + (c.x / c.w + 1.0) * 0.5 * w,
            t + (1.0 - c.y / c.w) * 0.5 * h,
        ]
    }

    /// The place of a point on the screen, `None` behind the camera.
    pub fn point(&self, at: Vec3) -> Option<[f32; 2]> {
        let c = self.clip * at.extend(1.0);
        (c.w > 0.0).then(|| self.on_screen(c))
    }

    /// The triangles of `patch` on the screen, three corners each. On the screen a texture runs
    /// evenly between the corners of a triangle, in depth it does not, so every edge is halved
    /// until its middle is within `tolerance` of the right place. Neighbours halve a common edge
    /// alike and stay without gaps. `ground` cuts away what lies below that height, `hiders` what
    /// lies behind them.
    pub fn triangles(
        &self,
        patch: &Patch,
        ground: Option<f32>,
        hiders: &[Hider],
        tolerance: f32,
    ) -> Vec<ScreenVertex> {
        let mut poly: Vec<Corner> = patch
            .0
            .iter()
            .enumerate()
            .map(|(i, &(at, uv))| Corner {
                clip: self.clip * at.extend(1.0),
                at,
                uv,
                shade: patch.shade(i),
            })
            .collect();
        if let Some(ground) = ground {
            poly = cut(&poly, |c| c.at.z - ground);
        }
        let mut seen = vec![cut(&poly, |c| c.clip.w - NEAR)];
        for hider in hiders {
            let mut rest = Vec::with_capacity(seen.len());
            for poly in seen {
                hider.rest(poly, &mut rest);
            }
            seen = rest;
        }
        let mut out = Vec::new();
        for poly in &seen {
            for i in 2..poly.len() {
                self.split([poly[0], poly[i - 1], poly[i]], tolerance, 0, &mut out);
            }
        }
        out
    }

    fn split(&self, t: [Corner; 3], tolerance: f32, depth: u32, out: &mut Vec<ScreenVertex>) {
        let outside = |f: fn(Vec4) -> f32| t.iter().all(|c| f(c.clip) > c.clip.w);
        if outside(|c| c.x) || outside(|c| -c.x) || outside(|c| c.y) || outside(|c| -c.y) {
            return;
        }
        let [a, b, c] = t;
        let halve = |p: Corner, q: Corner| {
            let m = p.lerp(q, 0.5);
            let (sp, sq) = (self.on_screen(p.clip), self.on_screen(q.clip));
            let sm = self.on_screen(m.clip);
            let off = (0..2).any(|i| (sm[i] - (sp[i] + sq[i]) * 0.5).abs() > tolerance);
            (off && depth < 12).then_some(m)
        };
        let mut go = |a, b, c| self.split([a, b, c], tolerance, depth + 1, out);
        match (halve(a, b), halve(b, c), halve(c, a)) {
            (None, None, None) => {
                out.extend(t.iter().map(|c| (self.on_screen(c.clip), c.uv, c.shade)));
            }
            (Some(ab), Some(bc), Some(ca)) => {
                go(a, ab, ca);
                go(ab, b, bc);
                go(ca, bc, c);
                go(ab, bc, ca);
            }
            (Some(ab), Some(bc), None) => {
                go(ab, b, bc);
                go(a, ab, bc);
                go(a, bc, c);
            }
            (None, Some(bc), Some(ca)) => {
                go(bc, c, ca);
                go(b, bc, ca);
                go(b, ca, a);
            }
            (Some(ab), None, Some(ca)) => {
                go(ca, a, ab);
                go(c, ca, ab);
                go(c, ab, b);
            }
            (Some(ab), None, None) => {
                go(a, ab, c);
                go(ab, b, c);
            }
            (None, Some(bc), None) => {
                go(b, bc, a);
                go(bc, c, a);
            }
            (None, None, Some(ca)) => {
                go(c, ca, b);
                go(ca, a, b);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Corner {
    clip: Vec4,
    at: Vec3,
    uv: [f32; 2],
    shade: f32,
}

impl Corner {
    fn lerp(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            clip: self.clip.lerp(to.clip, t),
            at: self.at.lerp(to.at, t),
            uv: [mix(self.uv[0], to.uv[0]), mix(self.uv[1], to.uv[1])],
            shade: mix(self.shade, to.shade),
        }
    }
}

/// The part of a polygon where `side` is not negative.
fn cut(poly: &[Corner], side: impl Fn(&Corner) -> f32) -> Vec<Corner> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, a) in poly.iter().enumerate() {
        let b = &poly[(i + 1) % poly.len()];
        let (da, db) = (side(a), side(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a.lerp(*b, da / (da - db)));
        }
    }
    out
}

/// Where a player's name stands (`0x100552d0`, `0x10055750`): the middle of its top edge, below
/// the icon by the length of the way to a point 32 units further along both axes.
pub fn name_anchor(projection: &MapProjection, icon: &MapIcon, scale: f32) -> Option<[f32; 2]> {
    let o = icon.origin;
    let at = projection.point(Vec3::new(o.x, o.y, o.z * scale))?;
    let next = projection.point(Vec3::new(o.x + 32.0, o.y + 32.0, o.z * scale))?;
    Some([at[0], at[1] + (next[0] - at[0]).hypot(next[1] - at[1])])
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: MapGround = MapGround::Picture([1024, 768]);
    const DUST2: &str = "global { ZOOM 1.50 ORIGIN -223 1097 -192 ROTATED 0 }
        layer { IMAGE \"overviews/de_dust2.bmp\" HEIGHT -192 }";
    const RECT: [f32; 4] = [0.0, 0.0, 1280.0, 960.0];

    fn near(a: Vec3, b: [f32; 3]) {
        assert!((a - Vec3::from(b)).length() < 2e-3, "{a} is not {b:?}");
    }

    /// `client.dll` `0x1006d270`, evaluated for de_dust2.
    #[test]
    fn the_free_map_looks_at_the_map_origin() {
        let mut camera = MapCamera::new(&OverviewSpec::parse(DUST2));
        let view = camera.view(Vec3::new(30.0, 90.0, 0.0));
        near(view.angles, [64.166_67, 90.0, 0.0]);
        near(view.eye, [-223.0, -92.901_13, 2_402.667_5]);
        camera.zoom = 1.0;
        let view = camera.view(Vec3::new(-20.0, 215.0, 0.0));
        near(view.angles, [42.638_89, 215.0, 0.0]);
        near(view.eye, [2_245.245_3, 2_825.284, 2_673.492_7]);
        // Straight down the map is flat, straight up it is seen at 12.5 degrees.
        assert_eq!((map_pitch(90.0), map_pitch(-90.0)), (90.0, 12.5));
        assert_eq!(height_scale(90.0), 0.0);
    }

    /// `client.dll` `0x1006d120`.
    #[test]
    fn the_chase_map_stands_1536_units_from_the_player() {
        let player = Vec3::new(100.0, 200.0, 90.0);
        let view = MapView::chase(player, Vec3::new(0.0, 0.0, 7.0), false);
        assert_eq!(view.angles, Vec3::new(51.25, 0.0, 0.0));
        near(view.eye, [-861.418_45, 200.0, 1_236.652_6]);
        let view = MapView::chase(player, Vec3::new(0.0, 30.0, 0.0), true);
        assert_eq!(view.angles, Vec3::new(45.0, 30.0, 0.0));
        near(view.eye, [-840.604_06, -343.058, 1_131.116]);
    }

    /// `client.dll` `0x10057070`, `0x100572b0`, `0x100552d0`.
    #[test]
    fn the_movement_keys_zoom_and_move_the_free_map() {
        let mut camera = MapCamera::new(&OverviewSpec::parse(DUST2));
        let none = MapKeys::default();
        let forward = MapKeys {
            forward: true,
            ..none
        };
        let back = MapKeys { back: true, ..none };
        let right = MapKeys {
            right: true,
            ..none
        };
        // A key held without a press the original listens to does nothing.
        camera.frame(forward, 5, 90.0, 0.01);
        assert_eq!(camera.zoom, 1.5);
        camera.press(SpecKey::Forward);
        for _ in 0..10 {
            camera.frame(forward, 5, 90.0, 0.01);
        }
        assert!((camera.zoom - 1.6).abs() < 1e-4, "{}", camera.zoom);
        for _ in 0..500 {
            camera.frame(forward, 5, 90.0, 0.01);
        }
        assert_eq!(camera.zoom, 3.0);
        camera.frame(none, 5, 90.0, 0.01);
        camera.press(SpecKey::Back);
        for _ in 0..500 {
            camera.frame(back, 5, 90.0, 0.01);
        }
        assert_eq!(camera.zoom, 0.5);
        camera.frame(none, 5, 90.0, 0.01);
        // Looking along +Y, right is +X: 12 units in every picture at 100 pictures a second, and
        // the same way for any other rate.
        camera.press(SpecKey::MoveRight);
        for _ in 0..10 {
            camera.frame(right, 5, 90.0, 0.01);
        }
        near(camera.origin, [-103.0, 1097.0, -192.0]);
        for _ in 0..40 {
            camera.frame(right, 5, 90.0, 0.0025);
        }
        near(camera.origin, [17.0, 1097.0, -192.0]);
        camera.frame(none, 5, 90.0, 0.01);
        // A press and a release within one picture leave no step behind, and letting go of one key
        // stops the other one of the pair too.
        camera.press(SpecKey::MoveRight);
        for _ in 0..3 {
            camera.frame(none, 5, 90.0, 0.01);
        }
        near(camera.origin, [17.0, 1097.0, -192.0]);
        camera.press(SpecKey::MoveRight);
        camera.frame(right, 5, 90.0, 0.01);
        near(camera.origin, [29.0, 1097.0, -192.0]);
        let both = MapKeys {
            left: true,
            ..right
        };
        camera.press(SpecKey::MoveLeft);
        camera.frame(both, 5, 90.0, 0.01);
        near(camera.origin, [17.0, 1097.0, -192.0]);
        camera.frame(right, 5, 90.0, 0.01);
        near(camera.origin, [17.0, 1097.0, -192.0]);
        assert_eq!(camera.zoom, 0.5);
    }

    /// `client.dll` `0x10056240`: where its loops start for both ways a map can lie, and the size
    /// of a tile.
    #[test]
    fn the_map_picture_lies_where_retail_lays_its_tiles() {
        let mut spec = OverviewSpec::parse(DUST2);
        let (zoom, aspect) = (1.5f32, 1.6f32);
        let close = |a: Vec3, b: [f32; 3]| (a - Vec3::from(b)).length() < 0.02;
        // A picture of one tile lies as a whole where 48 tiles lie together.
        for (ground, columns, rows) in [
            (MapGround::Picture([1024, 768]), 1.0, 1.0),
            (MapGround::Tile, 8.0, 6.0),
        ] {
            // The first and the last corner of a tile, and its texture coordinates.
            let ends = |patches: &[Patch]| {
                let last = &patches[if ground == MapGround::Tile {
                    0
                } else {
                    patches.len() - 1
                }];
                (patches[0].0[0], last.0[2])
            };
            spec.rotated = false;
            let (x, y) = (4096.0 / (aspect * zoom) - 223.0, 4096.0 / zoom + 1097.0);
            let (tile_x, tile_y) = (8192.0 / zoom / 8.0, 8192.0 / (aspect * zoom) / 6.0);
            let patches = layer_patches(&spec, aspect, 0.5, ground);
            let count = if ground == MapGround::Tile {
                48
            } else {
                48 * 9
            };
            assert_eq!(patches.len(), count);
            let (first, last) = ends(&patches);
            assert!(
                first.1[0] < 0.001 && last.1[1] > 0.999,
                "{first:?} {last:?}"
            );
            assert!(close(first.0, [x, y, -96.0]), "{first:?}");
            let far = [x - tile_x * 6.0 / rows, y - tile_y * 8.0 / columns, -96.0];
            assert!(close(last.0, far), "{last:?} {far:?}");
            // The same place as the flat map gives it.
            let [u, v] = spec.world_to_overview_uv_aspect([far[0], far[1]], aspect);
            assert!((u - 1.0 / columns).abs() < 1e-4 && (v - 1.0 / rows).abs() < 1e-4);

            spec.rotated = true;
            let (x, y) = (-223.0 - 4096.0 / zoom, 4096.0 / (aspect * zoom) + 1097.0);
            let (first, last) = ends(&layer_patches(&spec, aspect, 0.5, ground));
            assert!(close(first.0, [x, y, -96.0]), "{first:?}");
            let far = [x + tile_x * 8.0 / columns, y - tile_y * 6.0 / rows, -96.0];
            assert!(close(last.0, far), "{last:?} {far:?}");
            let [u, v] = spec.world_to_overview_uv_aspect([far[0], far[1]], aspect);
            assert!((u - 1.0 / columns).abs() < 1e-4 && (v - 1.0 / rows).abs() < 1e-4);
        }
    }

    /// `client.dll` `0x10055750`.
    #[test]
    fn icons_turn_with_the_player_and_stand_on_a_line() {
        let icon = MapIcon {
            sprite: MapSprite::Terrorist,
            origin: Vec3::new(10.0, 20.0, 100.0),
            angles: Vec3::new(0.0, 90.0, 0.0),
            player: Some(3),
        };
        // Looking along +Y, right is +X.
        let p = icon_patch(&icon, 0.5).0;
        near(p[0].0, [74.0, 84.0, 50.0]);
        near(p[1].0, [74.0, -44.0, 50.0]);
        near(p[2].0, [-54.0, -44.0, 50.0]);
        near(p[3].0, [-54.0, 84.0, 50.0]);
        assert_eq!((p[0].1, p[2].1), ([1.0, 0.0], [0.0, 1.0]));
        let [a, b] = line_patches(&icon, 0.5, -96.0);
        near(a.0[0].0, [14.0, 24.0, 49.5]);
        near(a.0[2].0, [6.0, 16.0, -96.0]);
        near(b.0[0].0, [6.0, 24.0, 49.5]);
        near(b.0[2].0, [14.0, 16.0, -96.0]);
        let c = cone_patch(Vec3::new(10.0, 20.0, 100.0), 45.0, 0.5).0;
        near(c[0].0, [10.0, 532.0, 50.0]);
        near(c[1].0, [10.0, 20.0, 50.0]);
        near(c[2].0, [522.0, 20.0, 50.0]);
    }

    /// `client.dll` `0x100548d0` and `0x100556a0`.
    #[test]
    fn things_take_the_first_free_place_until_the_map_was_drawn_after_their_time() {
        let icon = |x: f32| MapIcon {
            sprite: MapSprite::Player,
            origin: Vec3::new(x, 0.0, 0.0),
            angles: Vec3::ZERO,
            player: None,
        };
        let order = |l: &MapList| l.icons().map(|i| i.origin.x).collect::<Vec<_>>();
        let mut list = MapList::default();
        // A dead player for four seconds, two living ones for this picture.
        list.add(1, icon(1.0), 14.0);
        list.add(2, icon(2.0), 9.0);
        list.add(3, icon(3.0), 9.0);
        list.follow(3, Vec3::new(33.0, 0.0, 0.0), Vec3::ZERO);
        assert_eq!(order(&list), [1.0, 2.0, 33.0]);
        list.drawn(10.0);
        list.add(2, icon(2.0), 13.0);
        assert_eq!(order(&list), [1.0, 2.0]);
        list.drawn(14.5);
        list.add(5, icon(5.0), 13.5);
        assert_eq!(order(&list), [5.0]);
        // Not drawn: the list runs full, and a death finds no place.
        for _ in 0..200 {
            list.add(2, icon(2.0), 13.0);
        }
        list.add(1, icon(1.0), 18.0);
        assert_eq!(list.icons().count(), MAP_PLACES);
        assert!(!order(&list).contains(&1.0));
        list.drawn(15.0);
        assert_eq!(list.icons().count(), 0);
    }

    /// What is behind a piece in the depth buffer is cut out, what is before or beside it stays.
    #[test]
    fn a_hider_covers_what_lies_behind_it() {
        let view = MapView {
            eye: Vec3::new(0.0, 0.0, 400.0),
            angles: Vec3::new(90.0, 0.0, 0.0),
            scale: 1.0,
        };
        let square = |half: f32, z: f32| {
            let at = |x: f32, y: f32| (Vec3::new(x * half, y * half, z), [0.0; 2]);
            Patch::plain(vec![
                at(1.0, 1.0),
                at(1.0, -1.0),
                at(-1.0, -1.0),
                at(-1.0, 1.0),
            ])
        };
        let projection = MapProjection::new(view, RECT, 90.0, "auto", true);
        let hider = [Hider::new(view.eye, &square(50.0, 200.0)).unwrap()];
        let area = |patch: &Patch, hiders: &[Hider]| -> f32 {
            let v = projection.triangles(patch, None, hiders, 0.1);
            let part = |t: &[ScreenVertex]| {
                let [a, b, c] = [t[0].0, t[1].0, t[2].0];
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5
            };
            v.chunks(3).map(part).sum()
        };
        // Half as far away it covers a square of twice its size on the plane 0.
        assert_eq!(area(&square(90.0, 0.0), &hider), 0.0);
        let whole = area(&square(200.0, 0.0), &[]);
        let rest = area(&square(200.0, 0.0), &hider);
        assert!((rest / whole - 0.75).abs() < 0.001, "{rest} {whole}");
        for z in [200.0, 300.0] {
            assert_eq!(area(&square(40.0, z), &hider), area(&square(40.0, z), &[]));
        }
    }

    /// `client.dll` `0x10054770`: the bomb goes before the VIP, both before the team.
    #[test]
    fn icons_show_team_vip_bomb_and_hostage() {
        use MapSprite::*;
        assert_eq!(MapSprite::of_player("TERRORIST", 0), Terrorist);
        assert_eq!(MapSprite::of_player("CT", 0), CounterTerrorist);
        assert_eq!(MapSprite::of_player("", 0), Player);
        assert_eq!(MapSprite::of_player("CT", 4), Vip);
        assert_eq!(MapSprite::of_player("TERRORIST", 2), BombCarrier);
        assert_eq!(MapSprite::of_player("CT", 6), BombCarrier);
        assert_eq!(MapSprite::of_model("models/w_c4.mdl"), Some(Bomb));
        assert_eq!(MapSprite::of_model("models/w_backpack.mdl"), Some(Backpack));
        assert_eq!(MapSprite::of_model("models/hostage02.mdl"), Some(Hostage));
        assert_eq!(MapSprite::of_model("models/w_ak47.mdl"), None);
    }

    /// The point the free map looks at is the middle of the picture, and every triangle shows the
    /// texture where the world has it.
    #[test]
    fn the_focus_is_in_the_middle_and_the_texture_keeps_its_place() {
        let spec = OverviewSpec::parse(DUST2);
        let view = MapCamera::new(&spec).view(Vec3::new(10.0, 40.0, 0.0));
        let scale = height_scale(view.angles.x);
        let projection = MapProjection::new(view, RECT, 90.0, "auto", true);
        let place = |xy: [f32; 2]| {
            projection
                .point(Vec3::new(xy[0], xy[1], -192.0 * scale))
                .unwrap()
        };
        let middle = place([-223.0, 1097.0]);
        assert!((middle[0] - 640.0).abs() < 0.05, "{middle:?}");
        assert!((middle[1] - 480.0).abs() < 0.05, "{middle:?}");

        let patches = layer_patches(&spec, 4.0 / 3.0, scale, PICTURE);
        let corners: Vec<_> = patches
            .iter()
            .filter(|p| p.1 == Edges::Shaded([1.0; 4]))
            .flat_map(|p| projection.triangles(p, None, &[], 0.1))
            .collect();
        assert!(corners.len() > 30, "{}", corners.len());
        for t in corners.chunks(3) {
            let mean = |f: fn(&ScreenVertex) -> [f32; 2]| {
                [0, 1].map(|i| t.iter().map(|c| f(c)[i]).sum::<f32>() / 3.0)
            };
            let uv = mean(|c| c.1);
            let want = place(picture_to_world(&spec, 4.0 / 3.0, uv[0], uv[1]));
            let at = mean(|c| c.0);
            let off = (at[0] - want[0]).hypot(at[1] - want[1]);
            assert!(off < 0.5, "{off} at {at:?}");
        }
    }

    /// `GL_CLAMP` on every texture of the picture: at the very edge of a tile half of what is
    /// shown is the black border, in its corner three quarters, and half a texel inside nothing.
    #[test]
    fn a_dark_line_runs_between_the_tiles() {
        let spec = OverviewSpec::parse(DUST2);
        let patches = layer_patches(&spec, 4.0 / 3.0, 0.5, PICTURE);
        let shades = |i: usize| match patches[i].1 {
            Edges::Shaded(shades) => shades,
            Edges::None => panic!("no border"),
        };
        // The first tile's corner, top edge and middle; 24 columns of strips make a row.
        assert_eq!(shades(0), [0.25, 0.5, 1.0, 0.5]);
        assert_eq!(shades(1), [0.5, 0.5, 1.0, 1.0]);
        assert_eq!(shades(25), [1.0; 4]);
        // In the strip the picture stands still at its outermost texel.
        assert_eq!(patches[24].0[0].1, patches[24].0[1].1);
        // The last strip of a tile ends where the first of the next begins, both half dark.
        assert_eq!(patches[26].0[1].0, patches[27].0[0].0);
        assert_eq!((shades(26)[1], shades(27)[0]), (0.5, 0.5));
    }

    /// In a demo the height of the map stays that of the client's own camera.
    #[test]
    fn a_recorded_camera_does_not_change_the_height_of_the_map() {
        let own = MapView::chase(Vec3::ZERO, Vec3::new(0.0, 30.0, 0.0), false);
        let seen = MapView {
            eye: Vec3::new(1.0, 2.0, 3.0),
            angles: Vec3::new(20.0, 0.0, 0.0),
            ..own
        };
        assert_eq!(seen.scale, height_scale(51.25));
    }

    /// The map goes on behind the chase camera: what is left covers the picture without gaps.
    #[test]
    fn the_part_behind_the_camera_is_cut_away() {
        let mut spec = OverviewSpec::parse(DUST2);
        spec.zoom = 0.5;
        let focus = Vec3::new(-223.0, 1097.0, 0.0);
        let view = MapView::chase(focus, Vec3::new(20.0, 30.0, 0.0), false);
        let scale = height_scale(view.angles.x);
        let projection = MapProjection::new(view, RECT, 90.0, "auto", true);
        let patches = layer_patches(&spec, 4.0 / 3.0, scale, PICTURE);
        let behind = |c: &(Vec3, [f32; 2])| projection.point(c.0).is_none();
        assert!(patches.iter().any(|p| p.0.iter().any(behind)));
        let shown = |ground: Option<f32>| -> Vec<ScreenVertex> {
            let of = |p| projection.triangles(p, ground, &[], 0.1);
            patches.iter().flat_map(of).collect()
        };
        let corners = shown(None);
        let mut checked = 0;
        for column in 0..40 {
            for row in 0..30 {
                let (x, y) = (column as f32 * 32.0 + 7.3, row as f32 * 32.0 + 5.7);
                let hit = corners.chunks(3).any(|t| {
                    let side = |a: [f32; 2], b: [f32; 2]| {
                        (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
                    };
                    let s = [
                        side(t[0].0, t[1].0),
                        side(t[1].0, t[2].0),
                        side(t[2].0, t[0].0),
                    ];
                    s.iter().all(|s| *s >= 0.0) || s.iter().all(|s| *s <= 0.0)
                });
                assert!(hit, "a gap at {x} {y}");
                checked += 1;
            }
        }
        assert_eq!(checked, 1200);
        // Below the ground there is nothing to draw.
        assert!(shown(Some(0.0)).is_empty());
    }
}
