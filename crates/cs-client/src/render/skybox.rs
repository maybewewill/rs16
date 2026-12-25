//! GoldSrc 6-face skybox renderer (`gfx/env/<skyname>{rt,bk,lf,ft,up,dn}.tga`).
//!
//! `R_DrawSkyChain` (`hw.dll` `0x102513c0`): the sky surfaces of the map are not drawn. They only
//! say how much of each side is; the sides are real surfaces of a box around the eye, tested
//! against the depth of the world and written to it. So what stands behind a sky surface but inside
//! the box is seen, and what stands outside the box is covered.

use bytemuck::{Pod, Zeroable};
use cs_assets::scheme::SkyboxTextures;
use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

use crate::render::gamma::GammaTables;
use crate::render::lighting::{TextureFilterMode, count_texels, create_sampler, dither_byte};
use crate::render::sky_bounds::SideBounds;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SkyVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniforms {
    view_proj: [[f32; 4]; 4],
    params: [f32; 4],            // unused, unused, unused, software_mode
    fog_color_density: [f32; 4], // rgb, density
}

pub struct SkyboxRenderer {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipeline: wgpu::RenderPipeline,
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    face_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    filter_mode: TextureFilterMode,
    vertex_buf: wgpu::Buffer,
    face_views: Vec<wgpu::TextureView>,
    face_bgs: Vec<wgpu::BindGroup>,
}

impl SkyboxRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skybox.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/skybox.wgsl").into()),
        });

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky_uniform_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let face_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky_face_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("skybox_pipeline_layout"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&face_bgl)],
            immediate_size: 0,
        });

        let msaa_samples = 1;
        let pipeline = build_sky_pipeline(
            device,
            &pipeline_layout,
            &shader,
            color_format,
            msaa_samples,
        );

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sky_uniform_buf"),
            contents: bytemuck::bytes_of(&SkyUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                params: [0.0; 4],
                fog_color_density: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky_uniform_bg"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let filter_mode = TextureFilterMode::Linear;
        let sampler = create_sampler(device, "sky_sampler", filter_mode, 1, true);

        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sky_vertex_buf"),
            size: (36 * std::mem::size_of::<SkyVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            shader,
            pipeline_layout,
            pipeline,
            color_format,
            msaa_samples,
            uniform_buf,
            uniform_bg,
            face_bgl,
            sampler,
            filter_mode,
            vertex_buf,
            face_views: Vec::new(),
            face_bgs: Vec::new(),
        }
    }

    pub fn rebuild_pipelines(&mut self, device: &wgpu::Device, msaa_samples: u32) {
        let samples = if msaa_samples >= 4 { 4 } else { 1 };
        if self.msaa_samples == samples {
            return;
        }
        self.msaa_samples = samples;
        self.pipeline = build_sky_pipeline(
            device,
            &self.pipeline_layout,
            &self.shader,
            self.color_format,
            samples,
        );
    }

    pub fn set_texture_filter(&mut self, device: &wgpu::Device, mode: TextureFilterMode) {
        let mapped = match mode {
            TextureFilterMode::Nearest
            | TextureFilterMode::NearestMipmapNearest
            | TextureFilterMode::NearestMipmapLinear => TextureFilterMode::Nearest,
            _ => TextureFilterMode::Linear,
        };
        if self.filter_mode == mapped {
            return;
        }
        self.filter_mode = mapped;
        self.sampler = create_sampler(device, "sky_sampler", mapped, 1, true);
        self.face_bgs = self
            .face_views
            .iter()
            .enumerate()
            .map(|(idx, view)| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&format!("sky_face_bg_{idx}")),
                    layout: &self.face_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                })
            })
            .collect();
    }

    pub fn upload_skybox(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sky: &SkyboxTextures,
        gamma: &GammaTables,
    ) {
        self.face_views.clear();
        self.face_bgs.clear();
        for (idx, face) in sky.faces.iter().enumerate() {
            let size = wgpu::Extent3d {
                width: face.width.max(1),
                height: face.height.max(1),
                depth_or_array_layers: 1,
            };
            count_texels(size.width, size.height);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("sky_face_{idx}")),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &sky_picture(&face.rgba, gamma),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * face.width.max(1)),
                    rows_per_image: Some(face.height.max(1)),
                },
                size,
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("sky_face_bg_{idx}")),
                layout: &self.face_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.face_views.push(view);
            self.face_bgs.push(bg);
        }
    }

    pub fn draw<'a>(
        &'a self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'a>,
        view: &SkyView<'_>,
    ) {
        let _ = self.draw_counted(queue, pass, view);
    }

    /// Draw calls and uploaded bytes.
    pub(crate) fn draw_counted<'a>(
        &'a self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'a>,
        view: &SkyView<'_>,
    ) -> (usize, u64) {
        if self.face_bgs.len() != 6 {
            return (0, 0);
        }
        let mut vertices = Vec::with_capacity(36);
        let mut drawn = Vec::with_capacity(6);
        for (side, bounds) in view.sides.iter().enumerate() {
            if let Some(quad) = side_quad(side, bounds, view.forward, view.z_far) {
                drawn.push(side);
                vertices.extend_from_slice(&quad);
            }
        }
        if drawn.is_empty() {
            return (0, 0);
        }
        let uniforms = sky_uniforms(view.view_proj, view.software_mode, view.fog);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        let bytes = bytemuck::cast_slice(&vertices);
        queue.write_buffer(&self.vertex_buf, 0, bytes);

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        for (i, &side) in drawn.iter().enumerate() {
            pass.set_bind_group(1, &self.face_bgs[side], &[]);
            let start = (i * 6) as u32;
            pass.draw(start..start + 6, 0..1);
        }
        (
            drawn.len(),
            (std::mem::size_of::<SkyUniforms>() + bytes.len()) as u64,
        )
    }
}

/// The colour steps of a sky picture (`R_LoadSkys`, `hw.dll:0x10251740`, `gl_dither 1`): unlike an
/// opaque texture it gets the `gl_dither` step first and the gamma table after it.
fn sky_picture(rgba: &[u8], gamma: &GammaTables) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        for b in &mut px[..3] {
            // 0xFC and up keep their value, without the table too.
            if *b < 0xFC {
                *b = gamma.texture_to_gamma(dither_byte(*b));
            }
        }
    }
    out
}

fn build_sky_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("skybox_pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SkyVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: msaa_samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

/// How the sky is seen in one picture.
pub struct SkyView<'a> {
    /// Projection of the world times the rotation of the view ([`crate::camera::Camera::sky_view_matrix`]).
    pub view_proj: Mat4,
    pub forward: Vec3,
    /// `movevars.zmax`; it sets the size of the box.
    pub z_far: f32,
    pub sides: &'a [SideBounds; 6],
    pub software_mode: bool,
    pub fog: Option<([f32; 3], f32)>,
}

/// Where the sides of the box point, in [`cs_assets::scheme::SKYBOX_SUFFIXES`] order.
const SIDE_AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::Y,
    Vec3::NEG_X,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

/// Half the size of the box the sky is painted on.
pub(super) fn box_scale(z_far: f32) -> f32 {
    z_far * 0.577_35
}

/// The visible part of one side, relative to the eye (`0x102513c0`, `0x102510f0`). `None` when no
/// sky surface shows it or the view looks away from it.
fn side_quad(
    side: usize,
    bounds: &SideBounds,
    forward: Vec3,
    z_far: f32,
) -> Option<[SkyVertex; 6]> {
    if bounds.min.cmpge(bounds.max).any() || SIDE_AXES[side].dot(forward) < -0.292_893_22 {
        return None;
    }
    let (min, max) = (
        bounds.min.clamp(Vec2::ZERO, Vec2::ONE),
        bounds.max.clamp(Vec2::ZERO, Vec2::ONE),
    );
    let [ou, ov, su, sv] = bounds.uv_map();
    let [tl, tr, _, bl] = goldsrc_sky_face_quads()[side].map(|p| Vec3::from(p) / 100.0);
    let scale = box_scale(z_far);
    let corner = |u: f32, v: f32| SkyVertex {
        position: ((tl + (tr - tl) * u + (bl - tl) * v) * scale).to_array(),
        uv: [ou + u * su, ov + v * sv],
    };
    let (tl, tr, br, bl) = (
        corner(min.x, min.y),
        corner(max.x, min.y),
        corner(max.x, max.y),
        corner(min.x, max.y),
    );
    Some([tl, bl, br, tl, br, tr])
}

/// Export skybox cube face corner coordinates `(tl, tr, br, bl)` for the 6 GoldSrc faces
/// `[rt, bk, lf, ft, up, dn]` (used by seam verification tests).
pub fn goldsrc_sky_face_quads() -> [[[f32; 3]; 4]; 6] {
    let s = 100.0f32;
    [
        [[s, s, s], [s, -s, s], [s, -s, -s], [s, s, -s]], // rt
        [[-s, s, s], [s, s, s], [s, s, -s], [-s, s, -s]], // bk
        [[-s, -s, s], [-s, s, s], [-s, s, -s], [-s, -s, -s]], // lf
        [[s, -s, s], [-s, -s, s], [-s, -s, -s], [s, -s, -s]], // ft
        [[-s, s, s], [-s, -s, s], [s, -s, s], [s, s, s]], // up
        [[s, s, -s], [s, -s, -s], [-s, -s, -s], [-s, s, -s]], // dn
    ]
}

/// Sky uniforms. Retail never fogs the sky box, so the fog density is always zero (GAP-143).
fn sky_uniforms(
    sky_view_proj: Mat4,
    software_mode: bool,
    fog: Option<([f32; 3], f32)>,
) -> SkyUniforms {
    SkyUniforms {
        view_proj: sky_view_proj.to_cols_array_2d(),
        params: [0.0, 0.0, 0.0, if software_mode { 1.0 } else { 0.0 }],
        fog_color_density: crate::render::fog::fog_uniform(
            fog,
            crate::render::fog::fog_application(crate::render::fog::FogDrawClass::Sky),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_skybox_up_and_dn_seams_align_on_desert_and_office() {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = cs_vfs::Vfs::discover(Some(root), cs_vfs::VfsConfig::default()) else {
            return;
        };

        let sample_edge = |img: &[u8], w: usize, h: usize, edge: usize, t: f32| -> [f32; 3] {
            let max_x = w.saturating_sub(1) as f32;
            let max_y = h.saturating_sub(1) as f32;
            let (u, v) = match edge {
                0 => (t, 0.0),       // top: tl -> tr
                1 => (1.0, t),       // right: tr -> br
                2 => (1.0 - t, 1.0), // bottom: br -> bl
                _ => (0.0, 1.0 - t), // left: bl -> tl
            };
            let px = (u * max_x).round() as usize;
            let py = (v * max_y).round() as usize;
            let off = (py * w + px) * 4;
            [
                f32::from(img[off]),
                f32::from(img[off + 1]),
                f32::from(img[off + 2]),
            ]
        };

        let edge_verts = |q: [[f32; 3]; 4], e: usize| [q[e], q[(e + 1) % 4]];
        let seam_mse = |sky: &SkyboxTextures, quads: &[[[f32; 3]; 4]; 6], cap_idx: usize| -> f64 {
            let cap = &sky.faces[cap_idx];
            let mut sum = 0.0f64;
            let mut n = 0usize;
            for side_idx in 0..4 {
                let side = &sky.faces[side_idx];
                // Find the shared edge between `cap_idx` and `side_idx`.
                for ce in 0..4 {
                    let [ca, cb] = edge_verts(quads[cap_idx], ce);
                    for se in 0..4 {
                        let [sa, sb] = edge_verts(quads[side_idx], se);
                        let same = ca == sa && cb == sb;
                        let rev = ca == sb && cb == sa;
                        if !same && !rev {
                            continue;
                        }
                        for k in 0..32 {
                            let t = k as f32 / 31.0;
                            let ts = if same { t } else { 1.0 - t };
                            let c0 = sample_edge(
                                &cap.rgba,
                                cap.width as usize,
                                cap.height as usize,
                                ce,
                                t,
                            );
                            let c1 = sample_edge(
                                &side.rgba,
                                side.width as usize,
                                side.height as usize,
                                se,
                                ts,
                            );
                            for ch in 0..3 {
                                let d = f64::from(c0[ch] - c1[ch]);
                                sum += d * d;
                            }
                            n += 3;
                        }
                    }
                }
            }
            assert!(n > 0, "expected 4 shared edges for cap {cap_idx}");
            sum / (n as f64)
        };

        let quads = goldsrc_sky_face_quads();
        let mut unrotated = quads;
        let s = 100.0f32;
        unrotated[4] = [[-s, -s, s], [s, -s, s], [s, s, s], [-s, s, s]];
        unrotated[5] = [[-s, s, -s], [s, s, -s], [s, -s, -s], [-s, -s, -s]];

        for (name, max_up_mse, max_dn_mse) in [("office", 25.0, 25.0), ("desert", 30.0, 150.0)] {
            let sky = SkyboxTextures::load(&vfs, name);
            let up_mse = seam_mse(&sky, &quads, 4);
            let dn_mse = seam_mse(&sky, &quads, 5);
            let bad_up = seam_mse(&sky, &unrotated, 4);
            let bad_dn = seam_mse(&sky, &unrotated, 5);
            assert!(
                up_mse < max_up_mse && up_mse < bad_up * 0.25,
                "{name} up seam MSE={up_mse:.2} (unrotated={bad_up:.2})"
            );
            assert!(
                dn_mse < max_dn_mse && dn_mse < bad_dn * 0.25,
                "{name} dn seam MSE={dn_mse:.2} (unrotated={bad_dn:.2})"
            );
        }
    }
}

#[cfg(test)]
mod gap_regress_c6_skybox;

#[cfg(test)]
mod gap_143_tests {
    use super::*;

    #[test]
    fn gap_143_sky_uniforms_carry_no_fog_so_no_horizon_haze_is_possible() {
        let u = sky_uniforms(Mat4::IDENTITY, false, Some(([0.5, 0.5, 0.5], 0.01)));
        assert_eq!(u.fog_color_density, [0.0; 4]);
    }
}
