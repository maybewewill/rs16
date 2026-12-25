//! How the world lies under the radar.

use cs_assets::vgui_scripts::OverviewSpec;
use egui::{Pos2, Rect, Vec2};
use glam::Vec3;

use super::RadarSettings;

/// Half the width of the panel in world units at `cl_radar_scale 1`.
pub(super) const RANGE: f32 = 1100.0;
/// Width of the panel in screen heights at `cl_hud_radar_scale 1`.
const PANEL: f32 = 0.27;
/// The sign for north goes round this far from the middle, in halves of the panel, and ends here.
pub(super) const NORTH: f32 = 1.1;
const NORTH_END: f32 = 1.145;

/// Half the sides of the overview picture in the world, `x` and `y`.
pub(super) fn picture_half(spec: &OverviewSpec) -> [f32; 2] {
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
pub(super) struct Lens {
    pub center: Pos2,
    /// Half the width of the panel.
    pub half: f32,
    pub square: bool,
    /// The point of the world in the middle of the panel.
    pub middle: glam::Vec2,
    /// The direction that is up on the panel.
    up: glam::Vec2,
    pub units_per_pixel: f32,
}

impl Lens {
    pub fn new(
        settings: &RadarSettings,
        panel: Rect,
        me: Vec3,
        yaw_deg: f32,
        picture: Option<(glam::Vec2, [f32; 2])>,
    ) -> Self {
        let range = RANGE / settings.zoom;
        let mut middle = me.truncate();
        if !settings.centered
            && let Some((at, half)) = picture.filter(|(at, _)| at.is_finite())
        {
            for (axis, half) in half.into_iter().enumerate() {
                let room = (half - range).max(0.0);
                middle[axis] = middle[axis].clamp(at[axis] - room, at[axis] + room);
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
    pub fn turn(&self, d: glam::Vec2) -> Vec2 {
        let right = -self.up.perp();
        Vec2::new(d.dot(right), -d.dot(self.up))
    }

    pub fn offset(&self, at: Vec3) -> Vec2 {
        self.turn(at.truncate() - self.middle) / self.units_per_pixel
    }

    pub fn world(&self, offset: Vec2) -> [f32; 2] {
        let right = -self.up.perp();
        let at = self.middle + (right * offset.x - self.up * offset.y) * self.units_per_pixel;
        at.to_array()
    }

    /// What `offset` must be divided by to lie on the rim that is `inset` further in.
    pub fn beyond(&self, offset: Vec2, inset: f32) -> f32 {
        let far = if self.square {
            offset.x.abs().max(offset.y.abs())
        } else {
            offset.length()
        };
        far / (self.half - inset).max(1.0)
    }

    /// `offset`, or the place on the rim towards it for a thing `size` large that is outside.
    pub fn hold(&self, offset: Vec2, size: f32) -> Vec2 {
        offset / self.beyond(offset, size + 2.0).max(1.0)
    }

    /// Where a thing `size` large is drawn, and whether it was drawn in to the rim.
    pub fn place(&self, at: Vec3, size: f32) -> (Pos2, bool) {
        let offset = self.offset(at);
        let beyond = self.beyond(offset, size + 2.0);
        (self.center + offset / beyond.max(1.0), beyond > 1.0)
    }

    /// From a point `offset` from the centre, how far along `ahead` the rim is; 0 from outside.
    pub fn way_to_rim(&self, offset: Vec2, ahead: Vec2) -> f32 {
        if self.square {
            let way = |at: f32, to: f32| {
                if to.abs() < 1e-6 {
                    f32::INFINITY
                } else {
                    (self.half * to.signum() - at) / to
                }
            };
            way(offset.x, ahead.x).min(way(offset.y, ahead.y)).max(0.0)
        } else {
            let along = offset.dot(ahead);
            let inside = along * along - offset.length_sq() + self.half * self.half;
            (inside.max(0.0).sqrt() - along).max(0.0)
        }
    }

    /// The part of the way between two offsets that is on the panel, from 0 to 1.
    pub fn clip(&self, from: Vec2, to: Vec2) -> Option<(f32, f32)> {
        let way = to - from;
        let (mut start, mut end) = (0.0_f32, 1.0_f32);
        if self.square {
            for axis in 0..2 {
                let (at, way) = (from[axis], way[axis]);
                if way.abs() < 1e-6 {
                    if at.abs() > self.half {
                        return None;
                    }
                    continue;
                }
                let (a, b) = ((-self.half - at) / way, (self.half - at) / way);
                (start, end) = (start.max(a.min(b)), end.min(a.max(b)));
            }
        } else {
            let outside = from.length_sq() - self.half * self.half;
            let (long, along) = (way.length_sq(), from.dot(way));
            if long < 1e-9 {
                return (outside <= 0.0).then_some((0.0, 1.0));
            }
            let root = along * along - long * outside;
            if root < 0.0 {
                return None;
            }
            let root = root.sqrt();
            (start, end) = (
                start.max((-along - root) / long),
                end.min((-along + root) / long),
            );
        }
        (start < end).then_some((start, end))
    }

    /// Where a thing outside the panel is drawn on its rim; `None` inside.
    pub fn on_rim(&self, at: Vec3) -> Option<(Pos2, Vec2)> {
        let offset = self.offset(at);
        let beyond = self.beyond(offset, 0.0);
        (beyond > 1.0).then(|| (self.center + offset / beyond, offset.normalized()))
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

    /// The part of the picture of the map under the panel: corners on the screen and in the
    /// picture. `uv` tells where a point of the world is in it.
    pub fn picture(&self, uv: impl Fn([f32; 2]) -> [f32; 2]) -> Vec<(Pos2, [f32; 2])> {
        let mut poly: Vec<(Pos2, [f32; 2])> = self
            .outline()
            .into_iter()
            .map(|o| (self.center + o, uv(self.world(o))))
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

/// The square of the panel. Around it is room for the sign for north.
pub(super) fn panel_rect(screen: Rect, size: f32, place: Vec2) -> Rect {
    let width = screen.height() * PANEL * size;
    let width = width.min(screen.size().min_elem() / NORTH_END).round();
    let margin = (width * 0.5 * (NORTH_END - 1.0)).floor();
    let free = screen.shrink(margin);
    let room = free.size() - Vec2::splat(width);
    Rect::from_min_size((free.min + room * place).round(), Vec2::splat(width))
}
