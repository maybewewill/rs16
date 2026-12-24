//! Blends the samples of an anti-aliased frame into the picture that is shown.
//!
//! The original does this in two ways. On the full screen it draws into a frame buffer of its own
//! (`hw.dll` `0x1024ebb0`) and `glBlitFramebuffer` (`0x1024e020`) makes the plain average of the
//! samples, like a `resolve_target`. In a window it asks for a window with four samples
//! (`0x10223ff0`), and there the graphics driver blends: NVIDIA's averages the light of the
//! samples, not their stored values, so an edge that is half bright is shown at 74 % of the bright
//! value. On 11,609 edge pixels of the original in a window the sRGB curve is right within the
//! rounding, while the plain average is 20 levels too dark. This is the way of the window.

const SHADER: &str = r"
@group(0) @binding(0) var frame: texture_multisampled_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle covers the whole target.
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

fn light(v: vec4<f32>) -> vec4<f32> {
    let c = v.rgb;
    let rgb = select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
    return vec4<f32>(rgb, v.a);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let a = textureLoad(frame, p, 0);
    let b = textureLoad(frame, p, 1);
    let c = textureLoad(frame, p, 2);
    let d = textureLoad(frame, p, 3);
    if all(a == b) && all(a == c) && all(a == d) {
        return a;
    }
    let mean = (light(a) + light(b) + light(c) + light(d)) * 0.25;
    let l = mean.rgb;
    let rgb = select(
        1.055 * pow(l, vec3<f32>(1.0 / 2.4)) - 0.055,
        l * 12.92,
        l <= vec3<f32>(0.0031308),
    );
    return vec4<f32>(rgb, mean.a);
}
";

/// OpenGL cannot read single samples everywhere (WebGL 2 never): there a window has the plain
/// average too.
fn reads_samples(device: &wgpu::Device) -> bool {
    device.adapter_info().backend != wgpu::Backend::Gl
}

/// The usage of a colour target with several samples.
pub(super) fn target_usage(device: &wgpu::Device) -> wgpu::TextureUsages {
    if reads_samples(device) {
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
    } else {
        wgpu::TextureUsages::RENDER_ATTACHMENT
    }
}

pub(super) struct SampleBlend {
    bind_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// The bind group of the last frame and the view it reads.
    bind: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl SampleBlend {
    /// `None` where the passes have to blend with a `resolve_target`.
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<Self> {
        if !reads_samples(device) {
            return None;
        }
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sample_blend_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sample_blend_shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sample_blend_pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sample_blend"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Some(Self {
            bind_layout,
            pipeline,
            bind: None,
        })
    }

    /// Gets ready to blend the four-sample `frame`.
    pub(super) fn prepare(&mut self, device: &wgpu::Device, frame: &wgpu::TextureView) {
        if self.bind.as_ref().is_some_and(|(of, _)| of == frame) {
            return;
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sample_blend_bg"),
            layout: &self.bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(frame),
            }],
        });
        self.bind = Some((frame.clone(), group));
    }

    /// Fills the target of `pass`, which has the size of the prepared frame, with its picture.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some((_, bind)) = &self.bind {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::render::Renderer;

    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// Draws the bright colour into the samples of `mask` over the dark one and blends them.
    fn edge(renderer: &Renderer, dark: [u8; 3], bright: [u8; 3], mask: u64) -> [u8; 3] {
        let (device, queue) = (&renderer.device, &renderer.queue);
        let mut blend = SampleBlend::new(device, FORMAT).expect("a backend that reads samples");
        let target = |samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let frame = target(4, target_usage(device));
        let picture = target(
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let value = |v: u8| f64::from(v) / 255.0;
        let paint = format!(
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
                return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
            }}
            @fragment fn fs() -> @location(0) vec4<f32> {{
                return vec4<f32>({:?}, {:?}, {:?}, 1.0);
            }}",
            value(bright[0]),
            value(bright[1]),
            value(bright[2]),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(paint.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 4,
                mask,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view(&frame),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: value(dark[0]),
                            g: value(dark[1]),
                            b: value(dark[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        blend.prepare(device, &view(&frame));
        blend.draw(&mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view(&picture),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations::default(),
            })],
            ..Default::default()
        }));
        encoder.copy_texture_to_buffer(
            picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            picture.size(),
        );
        queue.submit([encoder.finish()]);
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        let bytes = staging.slice(..4).get_mapped_range().expect("range");
        [bytes[0], bytes[1], bytes[2]]
    }

    /// The sky (blue 202) over the dark edge of a grate (blue 31) on de_vertigo: the original shows
    /// 111, 149 and 178 for one, two and three bright samples, the plain average 74, 117 and 159.
    #[test]
    fn an_edge_is_as_bright_as_in_the_original() {
        let _gpu = crate::render::headless_gpu_test_lock();
        let Ok(renderer) = Renderer::new_headless(8, 8) else {
            eprintln!("skipped: no GPU");
            return;
        };
        if !reads_samples(&renderer.device) {
            eprintln!("skipped: OpenGL blends by itself");
            return;
        }
        for (mask, original) in [(0b0001, 111), (0b0011, 149), (0b0111, 178)] {
            let [_, _, blue] = edge(&renderer, [31; 3], [160, 180, 202], mask);
            assert!(
                blue.abs_diff(original) <= 2,
                "{blue} instead of {original} with the samples {mask:04b}"
            );
        }
        // Where all samples agree nothing changes.
        for v in (0..=255).step_by(51) {
            let colour = [v, 255 - v, v / 2];
            assert_eq!(edge(&renderer, [0; 3], colour, 0b1111), colour);
        }
    }
}
