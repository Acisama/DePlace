//! Draws the pictures of shared screens with a shader of our own.
//!
//! The image widget copies each picture into one big shared texture, which made
//! a share flicker. This one keeps a texture pair per share and writes each new
//! picture over it, while the graphics card turns the planes into pixels.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use deplace_core::screen_share::{ScreenShareFrame, ScreenShareSlot};
use iced::wgpu;
use iced::widget::shader::{Pipeline, Primitive, Viewport};
use iced::{Rectangle, Size};

/// What the card we draw into looks like: its size and its rounded corners,
/// both in pixels.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 4],
}

/// Everything the graphics card needs for one shared screen.
struct Share {
    /// Brightness plane, one byte per pixel
    luma: wgpu::Texture,
    /// Colour plane, two bytes per pixel pair
    chroma: wgpu::Texture,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The size of the textures, which follows the picture
    size: (u32, u32),
    /// Which picture of the slot the textures hold
    generation: u64,
    /// Only a weak handle, so a share that nobody shows anymore is cleaned up
    slot: Weak<ScreenShareSlot>,
}

pub(crate) struct ScreenSharePipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    shares: HashMap<u64, Share>,
}

impl Pipeline for ScreenSharePipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("screen share shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../assets/screen_share.wgsl"
                ))
                .into(),
            ),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen share bind group layout"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("screen share pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("screen share pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // The shader fades its rounded corners out instead of
                    // cutting them off
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("screen share sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: 1.0,
            compare: None,
            anisotropy_clamp: 1,
            border_color: None,
        });

        Self {
            pipeline,
            bind_group_layout,
            sampler,
            shares: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        // Keep the textures while this share is on screen, and free the memory
        // once nobody shows it
        self.shares
            .retain(|_, share| share.slot.upgrade().is_some_and(|slot| slot.has_frame()));
    }
}

impl ScreenSharePipeline {
    /// Writes the newest picture of this slot into its textures. Skips it when
    /// they already hold that picture.
    fn show(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &Arc<ScreenShareSlot>,
        frame: &ScreenShareFrame,
    ) {
        let textures = match self.shares.get(&slot.id()) {
            Some(share) if share.size == (frame.width, frame.height) => None,
            _ => Some(self.create_textures(device, (frame.width, frame.height))),
        };

        if let Some(textures) = textures {
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("screen share uniforms"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });

            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("screen share bind group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&textures.luma_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&textures.chroma_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: uniforms.as_entire_binding(),
                    },
                ],
            });

            let _ = self.shares.insert(
                slot.id(),
                Share {
                    luma: textures.luma,
                    chroma: textures.chroma,
                    uniforms,
                    bind_group,
                    size: (frame.width, frame.height),
                    // Filled in below, when the picture is written
                    generation: 0,
                    slot: Arc::downgrade(slot),
                },
            );
        }

        let Some(share) = self.shares.get_mut(&slot.id()) else {
            return;
        };

        if share.generation == frame.generation {
            return;
        }

        share.generation = frame.generation;

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &share.luma,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.luma,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width),
                rows_per_image: Some(frame.height),
            },
            wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &share.chroma,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.chroma,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width),
                rows_per_image: Some(frame.height / 2),
            },
            wgpu::Extent3d {
                width: frame.width / 2,
                height: frame.height / 2,
                depth_or_array_layers: 1,
            },
        );
    }

    fn prepare(&mut self, queue: &wgpu::Queue, id: u64, size: Size<f32>, radius: f32) {
        let Some(share) = self.shares.get(&id) else {
            return;
        };

        let uniforms = Uniforms {
            size: [size.width, size.height, radius, 0.0],
        };

        queue.write_buffer(&share.uniforms, 0, bytemuck::bytes_of(&uniforms));
    }

    fn draw(&self, id: u64, render_pass: &mut wgpu::RenderPass<'_>) {
        let Some(share) = self.shares.get(&id) else {
            return;
        };

        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, &share.bind_group, &[]);
        render_pass.draw(0..6, 0..1);
    }

    fn create_textures(&self, device: &wgpu::Device, (width, height): (u32, u32)) -> Textures {
        let luma = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screen share brightness"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let chroma = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screen share colour"),
            size: wgpu::Extent3d {
                width: width / 2,
                height: height / 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        Textures {
            luma_view: luma.create_view(&wgpu::TextureViewDescriptor::default()),
            chroma_view: chroma.create_view(&wgpu::TextureViewDescriptor::default()),
            luma,
            chroma,
        }
    }
}

/// The two textures of one share, before they are put together with their
/// bind group.
struct Textures {
    luma: wgpu::Texture,
    chroma: wgpu::Texture,
    luma_view: wgpu::TextureView,
    chroma_view: wgpu::TextureView,
}

/// What one card of a shared screen hands to the renderer.
#[derive(Debug)]
pub(crate) struct ScreenSharePrimitive {
    pub(crate) slot: Arc<ScreenShareSlot>,
    /// Corner radius in pixels
    pub(crate) radius: f32,
}

impl Primitive for ScreenSharePrimitive {
    type Pipeline = ScreenSharePipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        if let Some(frame) = self.slot.frame() {
            pipeline.show(device, queue, &self.slot, &frame);
        }

        let scale = viewport.scale_factor();
        let size = Size::new(bounds.width * scale, bounds.height * scale);

        pipeline.prepare(queue, self.slot.id(), size, self.radius * scale);
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        pipeline.draw(self.slot.id(), render_pass);

        true
    }
}
