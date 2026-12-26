//! What `r_speeds` says about a picture (`hw.dll` `0x10244a57`).

use cs_assets::bsp::BspMap;
use glam::{Mat4, Vec3};

use super::scene::{BrushDraw, EntRenderMode};
use super::sky_bounds::{Frustum, SurfaceTree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureCounts {
    /// Faces of the world and of brush entities.
    pub faces: usize,
    /// Triangles of the models.
    pub triangles: usize,
    /// How long the picture took, in whole milliseconds.
    pub ms: u128,
}

impl PictureCounts {
    /// The line for the console; `step` is how far the clock went since the last picture.
    pub fn line(&self, step: f64) -> String {
        let step = step as f32;
        let fps = if step > 0.0 { 1.0 / step } else { step };
        format!(
            "{:3}fps {:3} ms  {:4} wpoly {:4} epoly\n",
            (f64::from(fps) + 0.5) as i32,
            self.ms,
            self.faces,
            self.triangles
        )
    }
}

struct ModelFaces {
    mins: Vec3,
    maxs: Vec3,
    /// The normal points out of the face.
    planes: Vec<(Vec3, f32)>,
}

/// Counts the faces a picture shows as the original does (`c_brush_polys`): those in sight that
/// look at the eye, without sky and water.
pub(super) struct FaceCounter {
    world: SurfaceTree,
    models: Vec<ModelFaces>,
}

impl FaceCounter {
    pub(super) fn new(map: &BspMap) -> Self {
        let mut models = map.models.iter().enumerate().map(|(i, model)| {
            let first = usize::try_from(model.first_face).unwrap_or(0);
            let count = usize::try_from(model.num_faces).unwrap_or(0);
            let end = first.saturating_add(count).min(map.faces.len());
            let faces: Vec<usize> = (first.min(end)..end)
                .filter(|&f| map.is_plain_face(f))
                .collect();
            (i, model, faces)
        });
        let world = models.next().map(|(_, _, faces)| faces);
        let models = models.map(|(_, model, faces)| {
            let out = |&f: &usize| {
                let face = &map.faces[f];
                let plane = map.planes.get(usize::from(face.plane))?;
                let side = if face.plane_side == 0 { 1.0 } else { -1.0 };
                Some((plane.normal * side, plane.dist * side))
            };
            ModelFaces {
                mins: model.mins - 1.0,
                maxs: model.maxs + 1.0,
                planes: faces.iter().filter_map(out).collect(),
            }
        });
        Self {
            models: models.collect(),
            world: SurfaceTree::new(map, &world.unwrap_or_default()),
        }
    }

    /// `novis`: `r_novis`, the world is drawn whole.
    pub(super) fn count<'a>(
        &mut self,
        eye: Vec3,
        view_proj: Mat4,
        novis: bool,
        brushes: impl Iterator<Item = &'a BrushDraw>,
    ) -> usize {
        let mut count = 0;
        self.world.see_all(novis);
        self.world.visit(eye, view_proj, &mut |_| count += 1);
        let frustum = Frustum::new(view_proj);
        // `hw.dll` `0x10249960`, and `0x1024a408` for the mode that is not counted.
        for draw in brushes.filter(|d| d.mode != EntRenderMode::TransColor) {
            let Some(model) = (draw.submodel as usize)
                .checked_sub(1)
                .and_then(|i| self.models.get(i))
            else {
                continue;
            };
            let (mins, maxs) = super::bsp_renderer::placed_box(model.mins, model.maxs, draw.matrix);
            if frustum.culls_box(mins, maxs) {
                continue;
            }
            let eye = draw.matrix.inverse().transform_point3(eye);
            let faces = model.planes.iter();
            count += faces.filter(|(n, d)| n.dot(eye) - d > 0.01).count();
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::super::sky_bounds::tests::{two_waters, view};
    use super::*;

    #[test]
    fn the_faces_in_sight_that_look_at_the_eye_count() {
        // Its two faces lie side by side in the plane z = 0 and look up; no texture is water.
        let mut map = two_waters();
        // A brush entity: a plate, seen from above and from below.
        let mut plate = map.models[0];
        (plate.first_face, plate.num_faces) = (2, 2);
        (plate.mins, plate.maxs) = (Vec3::new(-16.0, -16.0, 0.0), Vec3::new(16.0, 16.0, 0.0));
        map.models.push(plate);
        for plane_side in [0, 1] {
            let face = cs_assets::bsp::Face {
                plane_side,
                ..map.faces[0]
            };
            map.faces.push(face);
        }
        let draw = |at: Vec3, mode| BrushDraw {
            entity_index: 1,
            submodel: 1,
            matrix: Mat4::from_translation(at),
            mode,
            blend: 1.0,
            amt: 1.0,
            color: [1.0; 3],
            solid: mode == EntRenderMode::Normal,
            distance_sq: 0.0,
            order: 0,
            frame: 0.0,
            scroll_speed: 0.0,
            wave: 0.0,
        };
        let mut counter = FaceCounter::new(&map);
        let mut count = |eye: Vec3, dir: Vec3, draws: &[BrushDraw]| {
            counter.count(eye, view(eye, eye + dir), false, draws.iter())
        };
        let eye = Vec3::new(50.0, -400.0, 100.0);
        assert_eq!(count(eye, Vec3::Y, &[]), 2);
        let right = Vec3::new(300.0, 0.0, 100.0);
        assert_eq!(count(right, Vec3::X, &[]), 1, "one lies behind");
        assert_eq!(
            count(eye - Vec3::Z * 200.0, Vec3::Y, &[]),
            0,
            "from the back"
        );

        let normal = EntRenderMode::Normal;
        let at = Vec3::new(50.0, 0.0, 200.0);
        assert_eq!(count(eye, Vec3::Y, &[draw(at, normal)]), 3);
        // The plate is behind the eye; the leafs of the floor reach to y = -500.
        assert_eq!(count(eye, Vec3::NEG_Y, &[draw(at, normal)]), 2);
        let both = [draw(at, normal), draw(at, EntRenderMode::TransTexture)];
        assert_eq!(count(eye, Vec3::Y, &both), 4);
        assert_eq!(
            count(eye, Vec3::Y, &[draw(at, EntRenderMode::TransColor)]),
            2
        );
    }

    #[test]
    fn the_line_is_the_one_of_the_original() {
        let counts = PictureCounts {
            faces: 306,
            triangles: 882,
            ms: 0,
        };
        assert_eq!(counts.line(0.01), "100fps   0 ms   306 wpoly  882 epoly\n");
        let counts = PictureCounts {
            faces: 12_345,
            triangles: 7,
            ms: 14,
        };
        assert_eq!(
            counts.line(0.0114),
            " 88fps  14 ms  12345 wpoly    7 epoly\n"
        );
        // A clock that stands still.
        assert!(counts.line(0.0).starts_with("  0fps "));
    }
}
