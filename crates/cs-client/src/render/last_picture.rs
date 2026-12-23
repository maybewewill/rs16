//! The picture that stays: the original never clears the colour of a game with other players.
//!
//! `hw.dll` `0x102435a0` forces `gl_clear 0` when `maxclients` is above 1, and then `R_Clear`
//! (`0x10244610`) and `GL_BeginRendering` (`0x1024dad0`) clear only the depth. World, screen fade
//! and HUD are all drawn into one frame buffer, so where no surface covers a pixel (the eye in a
//! wall or outside of the map) it still shows the last frame, HUD included.
//!
//! Here the finished picture is a texture without multisampling. With four samples the world has
//! its own target, and this puts the last picture into it before the world is drawn.

const SHADER: &str = r"
@group(0) @binding(0) var last: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle covers the whole target.
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(last, vec2<i32>(at.xy), 0);
}
";

pub(super) struct LastPicture {
    format: wgpu::TextureFormat,
    shader: wgpu::ShaderModule,
    bind_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    /// The pipeline and the sample count it is for.
    pipeline: Option<(wgpu::RenderPipeline, u32)>,
    bind: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl LastPicture {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("last_picture_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        Self {
            format,
            shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("last_picture_shader"),
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            }),
            layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("last_picture_pl"),
                bind_group_layouts: &[Some(&bind_layout)],
                immediate_size: 0,
            }),
            bind_layout,
            pipeline: None,
            bind: None,
        }
    }

    /// Fills `target` (`samples` per pixel, the size of `picture`) with `picture`.
    pub(super) fn restore(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        picture: &wgpu::Texture,
        target: &wgpu::TextureView,
        samples: u32,
    ) {
        if self.pipeline.as_ref().is_none_or(|(_, s)| *s != samples) {
            self.pipeline = Some((self.build(device, samples), samples));
        }
        if self.bind.as_ref().is_none_or(|(of, _)| of != picture) {
            let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("last_picture_bg"),
                layout: &self.bind_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            self.bind = Some((picture.clone(), group));
        }
        let (Some((pipeline, _)), Some((_, bind))) = (&self.pipeline, &self.bind) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cs16_last_picture_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }

    fn build(&self, device: &wgpu::Device, samples: u32) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("last_picture"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(self.format.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use glam::Vec3;

    use crate::render::{RenderSettings, Renderer, SceneDynamicData};

    const SIZE: u32 = 64;

    struct Film {
        renderer: Renderer,
        egui: egui::Context,
        settings: RenderSettings<'static>,
    }

    impl Film {
        /// A frame seen from `eye` with a HUD that is one `bar` over the upper half.
        fn shoot(&mut self, eye: Vec3, bar: egui::Color32) -> Vec<u8> {
            let area = |h: u32| {
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE as f32, h as f32))
            };
            let input = egui::RawInput {
                screen_rect: Some(area(SIZE)),
                ..Default::default()
            };
            let hud = self.egui.run_ui(input, |ui| {
                ui.painter().rect_filled(area(SIZE / 2), 0.0, bar);
            });
            let jobs = self.egui.tessellate(hud.shapes, 1.0);
            let camera = crate::camera::Camera {
                position: eye,
                yaw_deg: 30.0,
                pitch_deg: 10.0,
                roll_deg: 0.0,
            };
            self.renderer
                .render_frame(
                    &camera,
                    &self.settings,
                    &SceneDynamicData::default(),
                    hud.textures_delta,
                    &jobs,
                    1.0,
                    None,
                )
                .expect("frame");
            self.renderer.readback_offscreen_rgba().expect("picture").2
        }
    }

    fn halves(picture: &[u8]) -> (&[u8], &[u8]) {
        picture.split_at(picture.len() / 2)
    }

    #[test]
    fn what_nothing_covers_shows_the_last_frame_with_its_hud() {
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let map = cs_assets::bsp::BspMap::load(&vfs, "dm_rusthouse").expect("map");
        let sky = cs_assets::scheme::SkyboxTextures::load(&vfs, &map.skyname);
        let inside = map.spawns.first().expect("spawn").position;
        let outside = Vec3::new(0.0, 0.0, 20_000.0);
        for msaa_samples in [1, 4] {
            let Ok(mut renderer) = Renderer::new_headless(SIZE, SIZE) else {
                eprintln!("skipped: no GPU");
                return;
            };
            renderer.load_map(&map, &sky);
            let mut film = Film {
                renderer,
                egui: egui::Context::default(),
                settings: RenderSettings {
                    msaa_samples,
                    ..Default::default()
                },
            };
            let black = |p: &[u8]| p.as_chunks::<4>().0.iter().all(|c| c[..3] == [0; 3]);
            let none = egui::Color32::TRANSPARENT;
            assert!(
                black(&film.shoot(outside, none)),
                "a new picture starts black"
            );

            let first = film.shoot(inside, egui::Color32::from_rgb(200, 100, 40));
            let (bar, world) = halves(&first);
            assert_eq!(bar[..3], [200, 100, 40]);
            assert!(!black(world), "the map is seen");

            // Half black over it, again and again: the bar gets darker, the rest stays.
            let shade = egui::Color32::from_black_alpha(128);
            for expected in [100, 50, 25] {
                let next = film.shoot(outside, shade);
                let (bar, rest) = halves(&next);
                assert!(rest == world, "{msaa_samples} samples: the rest changed");
                assert!(
                    bar[0].abs_diff(expected) <= 1,
                    "{msaa_samples} samples: {} instead of {expected}",
                    bar[0]
                );
            }

            // Another size or another map is another picture.
            film.renderer.resize(SIZE, SIZE);
            assert!(black(&film.shoot(outside, none)));
            film.shoot(inside, none);
            film.renderer.unload_map();
            assert!(black(&film.shoot(outside, none)), "no map, no last frame");
        }
    }

    /// The bars of `4:3_bars` lie outside of the world and are black in every frame.
    #[test]
    fn the_bars_beside_the_picture_do_not_keep_the_hud() {
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let map = cs_assets::bsp::BspMap::load(&vfs, "dm_rusthouse").expect("map");
        let sky = cs_assets::scheme::SkyboxTextures::load(&vfs, &map.skyname);
        let Ok(mut renderer) = Renderer::new_headless(SIZE, SIZE) else {
            eprintln!("skipped: no GPU");
            return;
        };
        renderer.load_map(&map, &sky);
        let mut film = Film {
            renderer,
            egui: egui::Context::default(),
            settings: RenderSettings {
                aspect_mode: "4:3_bars",
                ..Default::default()
            },
        };
        film.shoot(Vec3::ZERO, egui::Color32::WHITE);
        let next = film.shoot(Vec3::ZERO, egui::Color32::TRANSPARENT);
        assert_eq!(next[..3], [0; 3], "the bar above the picture");
    }
}
