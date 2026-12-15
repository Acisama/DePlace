//! Gaussian blur behind any widget.
//!
//! [`blur`] paints a blurred copy of whatever was drawn underneath a widget.
//! The copy comes from the window, so it blurs a video or a screen share too,
//! not just the app background.

use std::collections::HashMap;

use iced::advanced::Renderer as _;
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay};
use iced::border::Radius;
use iced::widget::shader::{Pipeline, Primitive, Viewport};
use iced::{Event, Length, Rectangle, Renderer, Size, Theme, Vector, wgpu};
use iced_wgpu::primitive::Renderer as _;

use crate::common::DePlaceWidget;

/// Largest area we keep textures for, in pixels per side.
const MAX_SIZE: u32 = 4096;

/// Strength used when nothing else is asked for, in pixels.
const DEFAULT_STRENGTH: f32 = 20.0;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniforms {
    texel_size: [f32; 2],
    direction: [f32; 2],
    radius: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct AreaUniforms {
    rect: [f32; 4],
    /// top_left, top_right, bottom_right, bottom_left, in pixels.
    corner_radii: [f32; 4],
}

/// Wraps `content` in a blurred copy of what is behind it.
pub fn blur<Message, Content: DePlaceWidget<Message>>(content: Content) -> Blur<Message, Content> {
    Blur {
        content,
        strength: DEFAULT_STRENGTH,
        radius: Radius::default(),
        _marker: std::marker::PhantomData,
    }
}

/// A widget drawn on top of a blurred copy of what is behind it.
pub struct Blur<Message, Content: DePlaceWidget<Message>> {
    content: Content,
    strength: f32,
    radius: Radius,
    _marker: std::marker::PhantomData<Message>,
}

impl<Message, Content: DePlaceWidget<Message>> Blur<Message, Content> {
    /// Sets how wide the blur smears the backdrop, in pixels. Nothing behind
    /// the widget stays sharp at 0.
    pub fn strength(mut self, strength: f32) -> Self {
        self.strength = strength;
        self
    }

    /// Rounds the corners of the blur, so it can match a widget that has a
    /// radius of its own. Square corners at 0.
    pub fn radius(mut self, radius: impl Into<Radius>) -> Self {
        self.radius = radius.into();
        self
    }

    /// Replaces the wrapped widget while keeping the blur settings, the way a
    /// wrapper can hand out `padding` or `width` on the widget inside.
    pub fn map_content<New: DePlaceWidget<Message>>(
        self,
        map: impl FnOnce(Content) -> New,
    ) -> Blur<Message, New> {
        Blur {
            content: map(self.content),
            strength: self.strength,
            radius: self.radius,
            _marker: std::marker::PhantomData,
        }
    }
}

impl<Message, Content: DePlaceWidget<Message>> Meta for Blur<Message, Content> {}

impl<Message, Content: DePlaceWidget<Message>> Widget<Message, Theme, Renderer>
    for Blur<Message, Content>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);

        tree.size = tree.children[0].size;
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();

        if bounds.width >= 1.0 && bounds.height >= 1.0 {
            renderer.draw_primitive(
                bounds,
                BlurPrimitive {
                    bounds,
                    strength: self.strength,
                    radius: self.radius,
                },
            );
        }

        // A layer draws its shader primitives after its plain shapes, so
        // `content` gets a layer of its own to land on top of the blur.
        renderer.with_layer(bounds, |renderer| {
            self.content.draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

impl<'a, Message, Content> From<Blur<Message, Content>> for iced::Element<'a, Message>
where
    Message: 'a,
    Content: DePlaceWidget<Message> + 'a,
{
    fn from(widget: Blur<Message, Content>) -> Self {
        use iced::Widget as _;

        widget.boxed()
    }
}

/// The blur as the renderer sees it.
#[derive(Debug)]
struct BlurPrimitive {
    bounds: Rectangle,
    strength: f32,
    radius: Radius,
}

impl Primitive for BlurPrimitive {
    type Pipeline = BlurPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        pipeline.prepare(device, queue, self, viewport.scale_factor());
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        pipeline.render(encoder, target, clip_bounds, self.bounds);
    }
}

/// Tells blurred widgets apart between frames. Their place on screen is enough,
/// since two of them in the same spot would look the same.
fn key(bounds: Rectangle) -> (u32, u32, u32, u32) {
    (
        bounds.x.to_bits(),
        bounds.y.to_bits(),
        bounds.width.to_bits(),
        bounds.height.to_bits(),
    )
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    (texture, view)
}

fn create_uniform_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("blur_sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        lod_min_clamp: 0.0,
        lod_max_clamp: 0.0,
        compare: None,
        anisotropy_clamp: 1,
        border_color: None,
    })
}

/// One uniform buffer, one texture to read and one sampler to read it with.
fn create_bind_group_layout(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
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
        ],
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    source_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(source_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn create_fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    shader_source: &str,
    bind_group_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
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
                blend,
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
    })
}

/// Everything one blurred widget needs. The copied pixels, two half size
/// textures to blur between, and the settings of each pass.
struct Area {
    /// Where the widget sits on screen, in whole pixels.
    rect: [f32; 4],
    size: (u32, u32),
    copy: wgpu::Texture,
    first_view: wgpu::TextureView,
    second_view: wgpu::TextureView,
    blur_h_uniform: wgpu::Buffer,
    blur_h_bind_group: wgpu::BindGroup,
    blur_v_uniform: wgpu::Buffer,
    blur_v_bind_group: wgpu::BindGroup,
    area_uniform: wgpu::Buffer,
    area_bind_group: wgpu::BindGroup,
    /// Whether the widget was on screen since the last cleanup.
    drawn: bool,
}

impl Area {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        blur_layout: &wgpu::BindGroupLayout,
        area_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        size: (u32, u32),
    ) -> Self {
        let (copy, copy_view) = create_texture(
            device,
            "blur_backdrop",
            format,
            size,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );

        let half = (size.0.div_ceil(2), size.1.div_ceil(2));
        let blur_usage =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let (_, first_view) = create_texture(device, "blur_first", format, half, blur_usage);
        let (_, second_view) = create_texture(device, "blur_second", format, half, blur_usage);

        let blur_size = std::mem::size_of::<BlurUniforms>() as u64;
        let blur_h_uniform = create_uniform_buffer(device, "blur_horizontal_uniforms", blur_size);
        let blur_v_uniform = create_uniform_buffer(device, "blur_vertical_uniforms", blur_size);
        let area_uniform = create_uniform_buffer(
            device,
            "blur_area_uniforms",
            std::mem::size_of::<AreaUniforms>() as u64,
        );

        let blur_h_bind_group = create_bind_group(
            device,
            "blur_horizontal_bind_group",
            blur_layout,
            &blur_h_uniform,
            &copy_view,
            sampler,
        );
        let blur_v_bind_group = create_bind_group(
            device,
            "blur_vertical_bind_group",
            blur_layout,
            &blur_v_uniform,
            &first_view,
            sampler,
        );
        let area_bind_group = create_bind_group(
            device,
            "blur_area_bind_group",
            area_layout,
            &area_uniform,
            &second_view,
            sampler,
        );

        Self {
            rect: [0.0; 4],
            size,
            copy,
            first_view,
            second_view,
            blur_h_uniform,
            blur_h_bind_group,
            blur_v_uniform,
            blur_v_bind_group,
            area_uniform,
            area_bind_group,
            drawn: false,
        }
    }
}

/// Blurs the backdrop of every [`blur`] widget on screen.
pub(crate) struct BlurPipeline {
    format: wgpu::TextureFormat,
    sampler: wgpu::Sampler,
    blur_pipeline: wgpu::RenderPipeline,
    blur_layout: wgpu::BindGroupLayout,
    area_pipeline: wgpu::RenderPipeline,
    area_layout: wgpu::BindGroupLayout,
    areas: HashMap<(u32, u32, u32, u32), Area>,
}

impl Pipeline for BlurPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let blur_shader = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/blur_pass.wgsl"
        ));
        let area_shader = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/blur_background.wgsl"
        ));

        let sampler = create_sampler(device);
        let blur_layout = create_bind_group_layout(device, "blur_bind_group_layout");
        let area_layout = create_bind_group_layout(device, "blur_area_bind_group_layout");

        let blur_pipeline = create_fullscreen_pipeline(
            device,
            "blur_pipeline",
            blur_shader,
            &blur_layout,
            format,
            None,
        );

        // The copy lands on the pixels it was taken from, so it may only be
        // blended where its rounded shape covers them.
        let area_pipeline = create_fullscreen_pipeline(
            device,
            "blur_area_pipeline",
            area_shader,
            &area_layout,
            format,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );

        Self {
            format,
            sampler,
            blur_pipeline,
            blur_layout,
            area_pipeline,
            area_layout,
            areas: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        self.areas.retain(|_, area| area.drawn);

        for area in self.areas.values_mut() {
            area.drawn = false;
        }
    }
}

impl BlurPipeline {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        primitive: &BlurPrimitive,
        scale: f32,
    ) {
        let bounds = primitive.bounds;

        let rect = [
            (bounds.x * scale).round(),
            (bounds.y * scale).round(),
            (bounds.width * scale).round().clamp(1.0, MAX_SIZE as f32),
            (bounds.height * scale).round().clamp(1.0, MAX_SIZE as f32),
        ];
        let size = (rect[2] as u32, rect[3] as u32);

        let format = self.format;
        let sampler = &self.sampler;
        let blur_layout = &self.blur_layout;
        let area_layout = &self.area_layout;

        let area = self
            .areas
            .entry(key(bounds))
            .or_insert_with(|| Area::new(device, format, blur_layout, area_layout, sampler, size));

        if area.size != size {
            *area = Area::new(device, format, blur_layout, area_layout, sampler, size);
        }

        area.rect = rect;
        area.drawn = true;

        // The blur runs at half resolution, so its radius is halved with it
        let half = (size.0.div_ceil(2) as f32, size.1.div_ceil(2) as f32);
        let texel_size = [1.0 / half.0, 1.0 / half.1];
        let radius = primitive.strength * scale / 2.0;

        queue.write_buffer(
            &area.blur_h_uniform,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size,
                direction: [1.0, 0.0],
                radius,
                _pad: 0.0,
            }),
        );
        queue.write_buffer(
            &area.blur_v_uniform,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size,
                direction: [0.0, 1.0],
                radius,
                _pad: 0.0,
            }),
        );
        queue.write_buffer(
            &area.area_uniform,
            0,
            bytemuck::bytes_of(&AreaUniforms {
                rect,
                corner_radii: [
                    primitive.radius.top_left * scale,
                    primitive.radius.top_right * scale,
                    primitive.radius.bottom_right * scale,
                    primitive.radius.bottom_left * scale,
                ],
            }),
        );
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        bounds: Rectangle,
    ) {
        let Some(area) = self.areas.get(&key(bounds)) else {
            return;
        };

        // The widget can hang over an edge of the window, so only the part that
        // is really on screen is copied, at the same spot inside its textures.
        let left = (clip_bounds.x as f32).max(area.rect[0]);
        let top = (clip_bounds.y as f32).max(area.rect[1]);
        let right =
            ((clip_bounds.x + clip_bounds.width) as f32).min(area.rect[0] + area.size.0 as f32);
        let bottom =
            ((clip_bounds.y + clip_bounds.height) as f32).min(area.rect[1] + area.size.1 as f32);

        if right <= left || bottom <= top {
            return;
        }

        let width = (right - left) as u32;
        let height = (bottom - top) as u32;

        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: target.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: left as u32,
                    y: top as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &area.copy,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: (left - area.rect[0]) as u32,
                    y: (top - area.rect[1]) as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        // Blur the copy in two half resolution passes. Both keep the pixels
        // from the last frame, so a partly visible widget fades into its own
        // blurred edge instead of into black.
        for (label, view, bind_group) in [
            (
                "blur_horizontal_pass",
                &area.first_view,
                &area.blur_h_bind_group,
            ),
            (
                "blur_vertical_pass",
                &area.second_view,
                &area.blur_v_bind_group,
            ),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        // Put the blurred copy back over the pixels it was taken from
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blur_area_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_scissor_rect(
            clip_bounds.x,
            clip_bounds.y,
            clip_bounds.width,
            clip_bounds.height,
        );
        pass.set_pipeline(&self.area_pipeline);
        pass.set_bind_group(0, &area.area_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
