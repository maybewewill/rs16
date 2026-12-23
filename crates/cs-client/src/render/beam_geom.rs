//! Where the beams of entities (`ET_BEAM`) start and end and what they look like (GAP-152). Their
//! outline is made in [`beam_shape`](crate::render::beam_shape) when the picture is drawn.

use cs_clientcore::interp::VisibleEntity;
use glam::Vec3;

use crate::render::beam_shape::{BeamKind, BeamShape};
use crate::render::fx_renderer::{FxBeam, FxTex};
use crate::render::scene::{ModelHandle, RenderEntity, ViewBasis, fx_blend};

/// `kRenderFx` style beam type decoded from `entity.rendermode & 0x0F`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeamType {
    Points,
    EntPoint,
    Ents,
    Hose,
}

impl BeamType {
    pub fn from_rendermode(rendermode: u8) -> Self {
        match rendermode & 0x0F {
            0 => Self::Points,
            1 => Self::EntPoint,
            2 => Self::Ents,
            _ => Self::Hose,
        }
    }
}

/// `BEAM_FSINE` (`rendermode & 0xF0`): sine instead of fractal displacement.
pub const BEAM_FSINE: u8 = 0x10;
/// `BEAM_FSOLID`: no blending (`hw.dll` `0x101e95d0`).
pub const BEAM_FSOLID: u8 = 0x20;
/// `BEAM_FSHADEIN`: from black at the start to full at the end (`hw.dll` `0x101ecb60`).
pub const BEAM_FSHADEIN: u8 = 0x40;
/// `BEAM_FSHADEOUT`: the other way round; `BEAM_FSHADEIN` wins over it.
pub const BEAM_FSHADEOUT: u8 = 0x80;

/// Entity number and attachment of a beam endpoint field (`sub_101EA7B0`, hw.dll): the entity is
/// the low 12 bits, the attachment `1..=15` the next four (`0` = the entity origin itself).
pub fn decode_beam_attachment(raw: u16) -> (u16, u8) {
    (raw & 0x0FFF, (raw >> 12) as u8)
}

/// [`decode_beam_attachment`] of a signed field (`entity.skin` is an `int`): retail takes the
/// attachment of a negative value from `-raw >> 12`.
pub fn decode_signed_beam_attachment(raw: i32) -> (u16, u8) {
    let att = if raw < 0 { (-raw) >> 12 } else { raw >> 12 };
    ((raw & 0x0FFF) as u16, (att & 0xF) as u8)
}

/// Where an endpoint `(entity, attachment)` is: an attachment `1..=4` of a posed model
/// (`attach`), or for attachment `0` the entity origin, except for the local player whose
/// attachment `0` is the view origin (`dword_11282B68`, `sub_101EA7B0`).
pub fn beam_endpoint(
    positions: &[Option<Vec3>],
    local_entity: Option<u16>,
    view_origin: Vec3,
    entity: u16,
    attachment: u8,
    attach: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
) -> Option<Vec3> {
    let origin = positions.get(usize::from(entity)).copied().flatten();
    if attachment == 0 {
        if Some(entity) == local_entity {
            return Some(view_origin);
        }
        return origin;
    }
    attach(entity, attachment).or(origin)
}

/// Start and end point of an `ET_BEAM` entity (`hw.dll` `0x101ea110`, `0x101e95d0`):
/// - `BEAM_POINTS` / `BEAM_HOSE`: `origin` -> `angles`.
/// - `BEAM_ENTPOINT`: `origin` -> the end entity (`skin`).
/// - `BEAM_ENTS`: the start entity (`sequence`) -> the end entity (`skin`).
///
/// `point(entity, attachment)` resolves an endpoint ([`beam_endpoint`]). A beam without its start
/// entity starts at its own origin; one without its end entity is not drawn.
pub fn entity_beam_endpoints(
    e: &VisibleEntity,
    point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
) -> Option<(Vec3, Vec3)> {
    let (start_ent, start_att) = decode_signed_beam_attachment(i32::from(e.state.sequence));
    let (end_ent, end_att) = decode_signed_beam_attachment(i32::from(e.state.skin));
    let own_end = e.state.angles;
    let (start, end) = match BeamType::from_rendermode(e.rendermode) {
        BeamType::Points | BeamType::Hose => return Some((e.origin, own_end)),
        BeamType::EntPoint => (e.origin, point(end_ent, end_att)?),
        BeamType::Ents => (
            point(start_ent, start_att).unwrap_or(e.origin),
            point(end_ent, end_att)?,
        ),
    };
    // Two points on the same spot leave the way as it was set up before.
    if (end - start).length() > 1e-7 {
        Some((start, end))
    } else {
        Some((start, start + (own_end - e.origin)))
    }
}

/// The clock and the eye of the picture an entity's beam is drawn in.
#[derive(Debug, Clone, Copy)]
pub struct BeamClock {
    /// `cl.time`.
    pub time: f64,
    /// `cl.time - cl.oldtime`.
    pub frame_time: f64,
    pub view: ViewBasis,
}

/// The original draws the beams of this many entities at most.
const MAX_ENTITY_BEAMS: usize = 64;

/// [`entity_beam`] for a caller that does not know how long the last frame took. The picture on
/// the beam is then `speed * frame_time` further back, and a hologram beam does not fade with the
/// distance.
pub fn entity_beam_fx(
    e: &VisibleEntity,
    point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
    time: f64,
    out: &mut Vec<FxBeam>,
) {
    let clock = BeamClock {
        time,
        frame_time: 0.0,
        view: ViewBasis::from_angles(e.origin - Vec3::X, Vec3::ZERO),
    };
    entity_beam(e, point, &clock, out);
}

/// Appends the beam of an `ET_BEAM` entity: `scale` wide to each side, noise `body / 100`, speed
/// `animtime`, colour `rendercolor`, brightness as `renderfx` makes it of `renderamt`, sprite
/// `modelindex`, frame `frame`; it adds to the picture unless it has [`BEAM_FSOLID`].
pub fn entity_beam(
    e: &VisibleEntity,
    point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
    clock: &BeamClock,
    out: &mut Vec<FxBeam>,
) {
    let solid = e.rendermode & BEAM_FSOLID != 0;
    let mut look = RenderEntity::new(e.number, ModelHandle(0), e.origin);
    look.renderamt = e.renderamt;
    look.renderfx = e.renderfx;
    let brightness = fx_blend(&look, clock.time as f32, &clock.view) as f32 / 255.0;
    if out.len() >= MAX_ENTITY_BEAMS || (brightness == 0.0 && !solid) || e.state.scale == 0.0 {
        return;
    }
    let Some((start, end)) = entity_beam_endpoints(e, point) else {
        return;
    };
    let [r, g, b] = e.rendercolor.map(|c| f32::from(c) / 255.0);
    let speed = e.state.animtime;
    out.push(FxBeam {
        tex: FxTex::Model(e.modelindex),
        frame: e.frame.trunc(),
        entity: true,
        solid,
        shape: Some(BeamShape {
            kind: BeamKind::Line,
            flags: e.rendermode & 0xF0,
            amplitude: (f64::from(e.state.body) * 0.01) as f32,
            speed,
            freq: (f64::from(speed) * clock.time) as f32 + clock.frame_time as f32,
        }),
        ..FxBeam::flat(start, end, e.state.scale, [r, g, b, brightness], true)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_152_entity_attachment_and_type_decoding() {
        // Entity 0x123 with attachment 3: `(attachment << 12) | entity`.
        assert_eq!(decode_beam_attachment((3 << 12) | 0x123), (0x123, 3));
        assert_eq!(BeamType::from_rendermode(0x12), BeamType::Ents);
        assert_eq!(BeamType::from_rendermode(0x01), BeamType::EntPoint);
    }

    fn beam_entity(rendermode: u8, sequence: u16, skin: i16) -> VisibleEntity {
        use cs_clientcore::entities::ModelKind;
        use cs_clientcore::interp::EntityKind;
        use cs_proto48::delta::GoldSrcEntityState;
        VisibleEntity {
            number: 5,
            kind: EntityKind::Beam,
            model: ModelKind::Sprite,
            modelindex: 9,
            origin: Vec3::new(1.0, 2.0, 3.0),
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode,
            renderamt: 200,
            renderfx: 0,
            rendercolor: [255, 128, 0],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                angles: Vec3::new(10.0, 20.0, 30.0),
                sequence,
                skin,
                scale: 6.0,
                body: 0,
                animtime: 10.0,
                ..Default::default()
            },
        }
    }

    /// A resolver over a flat origin table, attachment `n` of entity `e` at `(e, n, 7)` when
    /// `with_att`, the local player (entity 9) at view origin `(0, 0, 64)`.
    fn resolver(pos: Vec<Option<Vec3>>, with_att: bool) -> impl FnMut(u16, u8) -> Option<Vec3> {
        move |ent, att| {
            let mut attach =
                |e: u16, a: u8| with_att.then(|| Vec3::new(f32::from(e), f32::from(a), 7.0));
            beam_endpoint(
                &pos,
                Some(9),
                Vec3::new(0.0, 0.0, 64.0),
                ent,
                att,
                &mut attach,
            )
        }
    }

    fn positions() -> Vec<Option<Vec3>> {
        let mut pos = vec![None; 16];
        pos[3] = Some(Vec3::new(100.0, 0.0, 0.0));
        pos[4] = Some(Vec3::new(0.0, 100.0, 0.0));
        pos[9] = Some(Vec3::new(5.0, 5.0, 0.0));
        pos
    }

    #[test]
    fn gap_152_et_beam_endpoints_follow_the_beam_type_and_entity_fields() {
        let mut p = resolver(positions(), false);
        // BEAM_POINTS: origin -> angles.
        let e = beam_entity(0, 0, 0);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap(),
            (Vec3::new(1.0, 2.0, 3.0), Vec3::new(10.0, 20.0, 30.0))
        );
        // BEAM_ENTPOINT: origin -> end entity (skin); the attachment bits are decoded.
        let e = beam_entity(1, 0, ((2 << 12) | 4) as i16);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap(),
            (Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 100.0, 0.0))
        );
        // BEAM_ENTS: start entity (sequence) -> end entity (skin).
        let e = beam_entity(2, 3, 4);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap(),
            (Vec3::new(100.0, 0.0, 0.0), Vec3::new(0.0, 100.0, 0.0))
        );
        // Without its start entity it starts at its own origin, without its end it is not drawn.
        let e = beam_entity(2, 11, 4);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap().0,
            Vec3::new(1.0, 2.0, 3.0)
        );
        let e = beam_entity(2, 3, 11);
        assert_eq!(entity_beam_endpoints(&e, &mut p), None);
        // From an entity to itself it goes the way from its origin to its angles.
        let e = beam_entity(2, 3, 3);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap(),
            (Vec3::new(100.0, 0.0, 0.0), Vec3::new(109.0, 18.0, 27.0))
        );
    }

    #[test]
    fn gap_152_et_beam_endpoint_uses_the_entity_attachment_point() {
        let mut p = resolver(positions(), true);
        // BEAM_ENTS from entity 3 attachment 2 to entity 4 attachment 1.
        let e = beam_entity(2, (2 << 12) | 3, ((1 << 12) | 4) as i16);
        let (s, en) = entity_beam_endpoints(&e, &mut p).unwrap();
        assert_eq!(s, Vec3::new(3.0, 2.0, 7.0));
        assert_eq!(en, Vec3::new(4.0, 1.0, 7.0));
        // A model without that attachment falls back to the entity origin.
        let mut p = resolver(positions(), false);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap().0,
            Vec3::new(100.0, 0.0, 0.0)
        );
        // Attachment 0 never asks the model.
        let mut p = resolver(positions(), true);
        let e = beam_entity(2, 3, 4);
        assert_eq!(
            entity_beam_endpoints(&e, &mut p).unwrap().0,
            Vec3::new(100.0, 0.0, 0.0)
        );
    }

    #[test]
    fn gap_152_attachment_zero_of_the_local_player_is_the_view_origin() {
        let pos = positions();
        let mut none = |_: u16, _: u8| None;
        // Entity 9 is the local player: attachment 0 = view origin, other entities = origin.
        let v = Vec3::new(0.0, 0.0, 64.0);
        assert_eq!(beam_endpoint(&pos, Some(9), v, 9, 0, &mut none), Some(v));
        assert_eq!(
            beam_endpoint(&pos, Some(9), v, 3, 0, &mut none),
            Some(Vec3::new(100.0, 0.0, 0.0))
        );
        // An attachment of the local player is its posed attachment, not the view origin.
        let mut att = |_: u16, _: u8| Some(Vec3::splat(1.0));
        assert_eq!(
            beam_endpoint(&pos, Some(9), v, 9, 1, &mut att),
            Some(Vec3::splat(1.0))
        );
    }

    #[test]
    fn gap_152_signed_decode_matches_the_retail_quirk_for_negative_fields() {
        assert_eq!(decode_signed_beam_attachment((3 << 12) | 5), (5, 3));
        // -raw >> 12 for negatives (sub_101EA7B0).
        let raw = -((2 << 12) | 7);
        assert_eq!(decode_signed_beam_attachment(raw).1, 2);
        // Raw u16 TE fields: high bits are the attachment, never an entity index.
        assert_eq!(decode_beam_attachment(0x2005), (5, 2));
    }

    #[test]
    fn an_entity_beam_has_the_look_of_its_fields() {
        let drawn = |e: &VisibleEntity, frame_time: f64| {
            let mut out = Vec::new();
            let clock = BeamClock {
                time: 2.0,
                frame_time,
                view: ViewBasis::from_angles(Vec3::ZERO, Vec3::ZERO),
            };
            entity_beam(e, &mut resolver(Vec::new(), false), &clock, &mut out);
            out
        };
        let mut e = beam_entity(0xE0, 0, 0);
        e.state.body = 25;
        e.frame = 3.7;
        let b = drawn(&e, 0.5)[0];
        let shape = b.shape.unwrap();
        assert_eq!((b.tex, b.width, b.frame), (FxTex::Model(9), 6.0, 3.0));
        assert_eq!(
            (b.additive, b.solid, b.entity, shape.flags),
            (true, true, true, 0xE0)
        );
        assert_eq!((shape.amplitude, shape.speed), (0.25, 10.0));
        // Speed 10 for 2 seconds, and the half second of the frame just as it is.
        assert_eq!(shape.freq, 20.5);
        assert!((b.color[3] - 200.0 / 255.0).abs() < 1e-6);

        // Black is nothing where beams add up, but a solid beam is black then.
        e.renderamt = 0;
        assert_eq!(drawn(&e, 0.0).len(), 1);
        e.rendermode = 0;
        assert!(drawn(&e, 0.0).is_empty());
        // Render effects work: the slow wide pulse of 200 stays within 64 of it.
        e.renderamt = 200;
        e.renderfx = crate::render::scene::RENDERFX_PULSE_SLOW_WIDE;
        let pulse = drawn(&e, 0.0)[0].color[3] * 255.0;
        assert!((pulse - 200.0).abs() > 1.0 && (pulse - 200.0).abs() <= 64.0);
    }

    #[test]
    fn sixty_four_entities_have_a_beam_at_most() {
        let mut out = Vec::new();
        for _ in 0..70 {
            let e = beam_entity(0, 0, 0);
            entity_beam_fx(&e, &mut resolver(Vec::new(), false), 2.0, &mut out);
        }
        assert_eq!(out.len(), 64);
    }
}
