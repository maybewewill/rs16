//! Plain coloured lines and boxes over the scene: the outlines of `gl_wireframe` and the bones and
//! hit boxes of `r_drawentities` 2, 3 and 4.

use cs_assets::bsp::FaceOutline;
use cs_assets::gamma::GammaTables;
use cs_assets::mdl::StudioModel;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::bsp_renderer::water_wave_offset;

const SHADER: &str = r"
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

struct Corner {
    @builtin(position) at: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@vertex
fn vs_main(@location(0) at: vec3<f32>, @location(1) color: vec3<f32>) -> Corner {
    return Corner(view_proj * vec4<f32>(at, 1.0), color);
}

@fragment
fn fs_main(in: Corner) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
";

/// The colours of the hit groups (hw.dll `0x1031c180`).
const HIT_GROUP_COLORS: [[f32; 3]; 8] = [
    [1.0, 1.0, 1.0],
    [1.0, 0.5, 0.5],
    [0.5, 1.0, 0.5],
    [1.0, 1.0, 0.5],
    [0.5, 0.5, 1.0],
    [1.0, 0.5, 1.0],
    [0.5, 1.0, 1.0],
    [1.0, 1.0, 1.0],
];

/// The corners of the sides of a box (hw.dll `0x1031c120`), clockwise seen from outside. Bit 0, 1
/// and 2 of a corner stand for the low end of x, y and z. The first three sides look along the
/// axes, the others against them.
const BOX_SIDES: [[usize; 4]; 6] = [
    [0, 4, 6, 2],
    [0, 1, 5, 4],
    [0, 2, 3, 1],
    [7, 5, 1, 3],
    [7, 3, 2, 6],
    [7, 6, 4, 5],
];

/// What `r_drawentities` leaves of the studio models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum StudioShapes {
    #[default]
    None,
    Bones,
    HitBoxes,
    /// Added to the picture, over the model.
    HitBoxesOver,
}

impl StudioShapes {
    /// client.dll `0x100683b0` compares with the whole numbers only.
    pub(super) fn of(r_drawentities: f32) -> Self {
        if r_drawentities == 2.0 {
            Self::Bones
        } else if r_drawentities == 3.0 {
            Self::HitBoxes
        } else if r_drawentities == 4.0 {
            Self::HitBoxesOver
        } else {
            Self::None
        }
    }

    pub(super) fn replaces_model(self) -> bool {
        matches!(self, Self::Bones | Self::HitBoxes)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct ShapeVertex {
    at: [f32; 3],
    color: [f32; 3],
}

/// The light of a studio model (`R_StudioLighting`, hw.dll `0x101f2ee0` and `0x101f28d0`).
pub(super) struct BoxLight<'a> {
    pub ambient: f32,
    pub shade: f32,
    pub dir: Vec3,
    pub tables: &'a GammaTables,
}

impl BoxLight<'_> {
    fn on(&self, normal: Vec3) -> f32 {
        super::mdl_renderer::r_studio_lighting(
            self.tables,
            0,
            normal,
            self.ambient,
            self.shade,
            self.dir,
        )
    }
}

fn push_box(
    out: &mut Vec<ShapeVertex>,
    corners: &[Vec3; 8],
    axes: [Vec3; 3],
    color: [f32; 3],
    light: &BoxLight<'_>,
) {
    for (i, side) in BOX_SIDES.iter().enumerate() {
        let normal = if i < 3 { axes[i] } else { -axes[i - 3] };
        let bright = light.on(normal);
        let color = color.map(|c| c * bright);
        // Counter-clockwise, as everything else here. A mirrored model (the gun with `cl_righthand`)
        // turns them round, as in the original: its boxes are seen from inside.
        out.extend([0, 2, 1, 0, 3, 2].map(|k| ShapeVertex {
            at: corners[side[k]].to_array(),
            color,
        }));
    }
}

/// [`push_bones`] or [`push_hit_boxes`].
pub(super) type PushShapes = fn(&mut Vec<ShapeVertex>, &StudioModel, Mat4, &[Mat4], &BoxLight<'_>);

/// A white box from every bone to its parent, four units thick (hw.dll `0x101f2ee0`).
pub(super) fn push_bones(
    out: &mut Vec<ShapeVertex>,
    model: &StudioModel,
    transform: Mat4,
    bones: &[Mat4],
    light: &BoxLight<'_>,
) {
    let at = |bone: usize| bones.get(bone).map(|b| (transform * *b).w_axis.truncate());
    for (i, bone) in model.bones.iter().enumerate() {
        let parent = usize::try_from(bone.parent).ok().and_then(at);
        let (Some(from), Some(to)) = (parent, at(i)) else {
            continue;
        };
        let along = to - from;
        let mut other = Vec3::ONE;
        if along.x <= along.y {
            if along.y > along.z {
                other.y = 0.0;
            } else {
                other.z = 0.0;
            }
        } else if along.x > along.z {
            other.x = 0.0;
        } else {
            other.z = 0.0;
        }
        let right = along.cross(other).normalize_or_zero();
        let up = along.cross(right).normalize_or_zero();
        let corners = std::array::from_fn(|k| {
            let side = |bit: usize, axis: Vec3| if k & bit != 0 { -axis } else { axis };
            let end = if k & 4 == 0 { along } else { Vec3::ZERO };
            from + side(1, right * 2.0) + side(2, up * 2.0) + end
        });
        let axes = [right, up, along.normalize_or_zero()];
        push_box(out, &corners, axes, [1.0; 3], light);
    }
}

/// The hit boxes in the colours of their groups (hw.dll `0x101f28d0`).
pub(super) fn push_hit_boxes(
    out: &mut Vec<ShapeVertex>,
    model: &StudioModel,
    transform: Mat4,
    bones: &[Mat4],
    light: &BoxLight<'_>,
) {
    for hit in &model.hitboxes {
        let Some(bone) = bones.get(hit.bone) else {
            continue;
        };
        let place = transform * *bone;
        let corners = std::array::from_fn(|k| {
            let end = |axis: usize| {
                if k & (1 << axis) != 0 {
                    hit.bbmin[axis]
                } else {
                    hit.bbmax[axis]
                }
            };
            place.transform_point3(Vec3::new(end(0), end(1), end(2)))
        });
        let axes = [place.x_axis, place.y_axis, place.z_axis].map(|a| a.truncate());
        let color = HIT_GROUP_COLORS[hit.group.rem_euclid(8) as usize];
        push_box(out, &corners, axes, color, light);
    }
}

/// The water of a brush model on its way into the lines.
#[derive(Debug, Clone, Copy)]
pub(super) struct Waves {
    pub height: f32,
    pub time: f32,
    pub eye_z: f32,
}

/// Lines around the faces that look at the eye, in the colour `color` gives (hw.dll `0x1024a3f0`, `0x10246e10`, and
/// `0x102505f0` for water).
pub(super) fn push_outlines<'a>(
    out: &mut Vec<ShapeVertex>,
    faces: impl Iterator<Item = &'a FaceOutline>,
    transform: Mat4,
    eye: Vec3,
    waves: Waves,
    color: impl Fn(&FaceOutline) -> [f32; 3],
) {
    let local_eye = transform.inverse().transform_point3(eye);
    for face in faces {
        if !face.water && face.normal.dot(local_eye) <= face.dist {
            continue;
        }
        let color = color(face);
        for ring in &face.loops {
            let corner = |p: Vec3| {
                let mut p = p;
                if face.water {
                    p.z += water_wave_offset(p.to_array(), waves.time, waves.height, waves.eye_z);
                }
                ShapeVertex {
                    at: transform.transform_point3(p).to_array(),
                    color,
                }
            };
            for (i, &p) in ring.iter().enumerate() {
                out.extend([corner(p), corner(ring[(i + 1) % ring.len()])]);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Lines,
    LinesOnTop,
    Boxes,
    BoxesAdded,
}

/// The shapes of one frame.
#[derive(Debug, Default)]
pub(super) struct ShapeLists {
    pub lines: Vec<ShapeVertex>,
    /// `gl_wireframe 2`: nothing covers the lines.
    pub on_top: bool,
    pub boxes: Vec<ShapeVertex>,
    /// The boxes come over the models.
    pub added: bool,
    /// Those of the gun, with the projection of the gun.
    pub gun_boxes: Vec<ShapeVertex>,
}

impl ShapeLists {
    pub(super) fn clear(&mut self) {
        self.lines.clear();
        self.boxes.clear();
        self.gun_boxes.clear();
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.boxes.is_empty() && self.gun_boxes.is_empty()
    }
}

struct Ready {
    vertices: wgpu::Buffer,
    scene: wgpu::BindGroup,
    gun: wgpu::BindGroup,
    lines: u32,
    boxes: u32,
    gun_boxes: u32,
    on_top: bool,
    added: bool,
}

/// Draws [`ShapeLists`]. Nothing is made before the first shape.
pub(super) struct ShapeRenderer {
    format: wgpu::TextureFormat,
    pipelines: Option<(u32, wgpu::BindGroupLayout, [wgpu::RenderPipeline; 4])>,
    ready: Option<Ready>,
}

impl ShapeRenderer {
    pub(super) fn new(format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            pipelines: None,
            ready: None,
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        lists: &ShapeLists,
        samples: u32,
        view_proj: Mat4,
        gun_view_proj: Mat4,
    ) {
        self.ready = None;
        if lists.is_empty() {
            return;
        }
        if self.pipelines.as_ref().is_none_or(|(s, ..)| *s != samples) {
            self.pipelines = Some(self.build(device, samples));
        }
        let Some((_, layout, _)) = &self.pipelines else {
            return;
        };
        let camera = |matrix: Mat4| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("shapes_camera"),
                contents: bytemuck::bytes_of(&matrix.to_cols_array()),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shapes_bg"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        };
        let all = [&lists.lines[..], &lists.boxes, &lists.gun_boxes].concat();
        self.ready = Some(Ready {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("shapes_vertices"),
                contents: bytemuck::cast_slice(&all),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            scene: camera(view_proj),
            gun: camera(gun_view_proj),
            lines: lists.lines.len() as u32,
            boxes: lists.boxes.len() as u32,
            gun_boxes: lists.gun_boxes.len() as u32,
            on_top: lists.on_top,
            added: lists.added,
        });
    }

    pub(super) fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(r) = &self.ready {
            let kind = if r.on_top {
                Kind::LinesOnTop
            } else {
                Kind::Lines
            };
            self.draw(pass, kind, &r.scene, 0..r.lines);
        }
    }

    pub(super) fn draw_boxes(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(r) = &self.ready {
            self.draw(pass, r.box_kind(), &r.scene, r.lines..r.lines + r.boxes);
        }
    }

    pub(super) fn draw_gun_boxes(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(r) = &self.ready {
            let first = r.lines + r.boxes;
            self.draw(pass, r.box_kind(), &r.gun, first..first + r.gun_boxes);
        }
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        kind: Kind,
        camera: &wgpu::BindGroup,
        vertices: std::ops::Range<u32>,
    ) {
        if let (Some((.., pipelines)), Some(ready), false) =
            (&self.pipelines, &self.ready, vertices.is_empty())
        {
            pass.set_pipeline(&pipelines[kind as usize]);
            pass.set_bind_group(0, camera, &[]);
            pass.set_vertex_buffer(0, ready.vertices.slice(..));
            pass.draw(vertices, 0..1);
        }
    }

    fn build(
        &self,
        device: &wgpu::Device,
        samples: u32,
    ) -> (u32, wgpu::BindGroupLayout, [wgpu::RenderPipeline; 4]) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shapes_shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shapes_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shapes_pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let kinds = [Kind::Lines, Kind::LinesOnTop, Kind::Boxes, Kind::BoxesAdded];
        let pipelines = kinds.map(|kind| {
            let lines = matches!(kind, Kind::Lines | Kind::LinesOnTop);
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shapes"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<ShapeVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: (kind == Kind::BoxesAdded).then_some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: if lines {
                        wgpu::PrimitiveTopology::LineList
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    cull_mode: (!lines).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: super::DEPTH_FORMAT,
                    depth_write_enabled: Some(kind == Kind::Boxes),
                    depth_compare: Some(if kind == Kind::LinesOnTop {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
        (samples, bind_layout, pipelines)
    }
}

impl Ready {
    fn box_kind(&self) -> Kind {
        if self.added {
            Kind::BoxesAdded
        } else {
            Kind::Boxes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK_SIDE: f32 = 40.0;

    fn light(tables: &GammaTables) -> BoxLight<'_> {
        BoxLight {
            ambient: DARK_SIDE,
            shade: 100.0,
            dir: Vec3::NEG_Z,
            tables,
        }
    }

    fn player() -> StudioModel {
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let bytes = vfs.read_bytes("models/player.mdl").expect("model");
        let mut model = StudioModel::parse(&bytes).expect("a studio model");
        model.hitboxes = vec![cs_assets::mdl::MdlHitbox {
            bone: 0,
            group: 9,
            bbmin: Vec3::new(-1.0, -2.0, -3.0),
            bbmax: Vec3::new(1.0, 2.0, 3.0),
        }];
        model
    }

    /// Every triangle turns counter-clockwise around the middle of its box.
    fn faces_out(boxes: &[ShapeVertex]) -> bool {
        boxes.chunks(36).all(|one| {
            let at = |v: &ShapeVertex| Vec3::from(v.at);
            let middle = one.iter().map(at).sum::<Vec3>() / one.len() as f32;
            one.chunks(3).all(|t| {
                let (a, b, c) = (at(&t[0]), at(&t[1]), at(&t[2]));
                (b - a).cross(c - a).dot(a - middle) > 0.0
            })
        })
    }

    #[test]
    fn hit_boxes_have_the_colour_of_their_group_and_the_light_of_the_model() {
        let tables = GammaTables::default();
        let model = player();
        let bones = vec![Mat4::IDENTITY; model.bones.len()];
        for flip in [1.0, -1.0] {
            let transform = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0))
                * Mat4::from_scale(Vec3::new(1.0, flip, 1.0));
            let mut out = Vec::new();
            push_hit_boxes(&mut out, &model, transform, &bones, &light(&tables));
            assert_eq!(out.len(), 36);
            assert_eq!(
                faces_out(&out),
                flip > 0.0,
                "a mirrored box is seen from inside"
            );
            let xs = out.iter().map(|v| v.at[0]);
            assert_eq!(xs.clone().fold(f32::MIN, f32::max), 11.0);
            assert_eq!(xs.fold(f32::MAX, f32::min), 9.0);
            // Group 9 is group 1 again: red. The light comes from above.
            let of_side = |z: f32| {
                let mut corners = out.chunks(6).filter(|s| s.iter().all(|v| v.at[2] == z));
                corners.next().expect("side")[0].color
            };
            let (top, bottom) = (of_side(3.0), of_side(-3.0));
            assert_eq!(top[1], top[0] * 0.5);
            assert_eq!(top[2], top[0] * 0.5);
            assert!(top[0] > bottom[0], "{top:?} {bottom:?}");
            assert_eq!(
                bottom[0],
                tables.light_to_tex_gamma_unit((DARK_SIDE * 4.0) as u32)
            );
        }
    }

    #[test]
    fn a_bone_is_a_white_box_to_its_parent() {
        let tables = GammaTables::default();
        let model = player();
        let with_parent = model.bones.iter().filter(|b| b.parent >= 0).count();
        assert!(with_parent > 0);
        let bones: Vec<Mat4> = (0..model.bones.len())
            .map(|i| Mat4::from_translation(Vec3::new(i as f32 * 20.0, 5.0, i as f32)))
            .collect();
        let mut out = Vec::new();
        push_bones(&mut out, &model, Mat4::IDENTITY, &bones, &light(&tables));
        assert_eq!(out.len(), with_parent * 36);
        assert!(faces_out(&out));
        assert!(
            out.iter()
                .all(|v| v.color[0] == v.color[1] && v.color[1] == v.color[2])
        );
        let widest = out
            .iter()
            .map(|v| (v.at[1] - 5.0).abs())
            .fold(0.0, f32::max);
        assert!((1.9..=2.9).contains(&widest), "{widest}");
    }

    #[test]
    fn a_line_runs_around_every_face_that_looks_at_the_eye() {
        let ring = vec![Vec3::ZERO, Vec3::X, Vec3::Y];
        let face = |water| FaceOutline {
            face_index: 0,
            water,
            normal: Vec3::Z,
            dist: 0.0,
            loops: vec![ring.clone()],
            texture: 0,
            last_uv: [0.0; 2],
        };
        let lines = |water, eye_z| {
            let waves = Waves {
                height: 2.0,
                time: 1.0,
                eye_z,
            };
            let mut out = Vec::new();
            let eye = Vec3::new(0.0, 0.0, eye_z);
            let faces = [face(water)];
            push_outlines(&mut out, faces.iter(), Mat4::IDENTITY, eye, waves, |_| {
                [0.5, 1.0, 0.0]
            });
            out
        };
        let above = lines(false, 10.0);
        let corners: Vec<Vec3> = above.iter().map(|v| v.at.into()).collect();
        assert_eq!(
            corners,
            [Vec3::ZERO, Vec3::X, Vec3::X, Vec3::Y, Vec3::Y, Vec3::ZERO]
        );
        assert!(above.iter().all(|v| v.color == [0.5, 1.0, 0.0]));
        assert!(lines(false, -10.0).is_empty(), "seen from behind");
        // Water is seen from both sides and its lines move with the waves.
        for eye in [10.0, -10.0] {
            let water = lines(true, eye);
            assert_eq!(water.len(), 6);
            let up = water_wave_offset([0.0; 3], 1.0, 2.0, eye);
            assert_eq!(water[0].at, [0.0, 0.0, up]);
            assert_ne!(up, 0.0);
        }
    }

    #[test]
    fn r_drawentities_takes_whole_numbers_only() {
        for (value, shapes) in [
            (0.0, StudioShapes::None),
            (1.0, StudioShapes::None),
            (2.0, StudioShapes::Bones),
            (2.5, StudioShapes::None),
            (3.0, StudioShapes::HitBoxes),
            (4.0, StudioShapes::HitBoxesOver),
            (5.0, StudioShapes::None),
        ] {
            assert_eq!(StudioShapes::of(value), shapes, "{value}");
        }
    }
}
