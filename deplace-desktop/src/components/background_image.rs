//! The optional background image in assets/bg.png, shown by the background
//! shader when the settings ask for it. It is decoded the first time it is
//! needed, so another background never pays for the decode.

use std::sync::OnceLock;

use iced::wgpu;

const BG_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/bg.png"));

/// RGBA8 pixels of the background image together with its size.
fn pixels() -> &'static (Vec<u8>, u32, u32) {
    static PIXELS: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();

    PIXELS.get_or_init(|| {
        let decoded = image::load_from_memory(BG_PNG)
            .expect("the bundled background image should decode")
            .into_rgba8();
        let (width, height) = decoded.dimensions();

        (decoded.into_raw(), width, height)
    })
}

/// The colour space the window draws in, which the image has to match.
/// An sRGB image in a window that is not sRGB comes out too dark.
fn window_format(format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    if format.is_srgb() {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    }
}

fn create_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("background_image"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// The background image as a shader input. It starts out as a single texel,
/// which is all the pattern and grey backgrounds ever sample.
pub(crate) struct BackgroundImage {
    pub(crate) view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    loaded: bool,
}

impl BackgroundImage {
    /// The window's format decides the texture's format, see [`window_format`].
    pub(crate) fn placeholder(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let format = window_format(format);
        let texture = create_texture(device, 1, 1, format);

        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            format,
            loaded: false,
        }
    }

    /// Decodes and uploads the image once. Returns true when it just did, so
    /// the caller can rebuild the bind group around the new texture.
    pub(crate) fn ensure_loaded(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if self.loaded {
            return false;
        }

        let (pixels, width, height) = pixels();
        let texture = create_texture(device, *width, *height, self.format);

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(*height),
            },
            wgpu::Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            },
        );

        self.view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.loaded = true;

        true
    }
}
