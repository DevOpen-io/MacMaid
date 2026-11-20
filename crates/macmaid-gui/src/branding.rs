//! Original MacMaid artwork, decoded once and cached for the desktop UI.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::{imageops::FilterType, ImageFormat, RgbaImage};

/// The original Markdown/README artwork, embedded so the running app never reads the
/// filesystem or decodes the PNG per frame.
pub const LOGO_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/MacMaid-Logo.png"
));

const ALPHA_THRESHOLD: u8 = 8;
const SIDEBAR_LOGO_SIZE: u32 = 128;
const WINDOW_ICON_SIZE: u32 = 256;

/// Decoded RGBA pixels for the original artwork with its transparent margin removed.
#[derive(Clone)]
pub struct LogoPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

static DECODED_LOGO: std::sync::OnceLock<Option<LogoPixels>> = std::sync::OnceLock::new();

/// Decode the embedded original artwork and crop the transparent padding.
/// The PNG is decoded once per process; callers receive the cached pixels.
pub fn logo_pixels() -> Option<LogoPixels> {
    DECODED_LOGO.get_or_init(decode_logo).clone()
}

fn decode_logo() -> Option<LogoPixels> {
    let decoded = image::load_from_memory_with_format(LOGO_PNG, ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (x, y, width, height) = opaque_bounds(&decoded)?;
    let cropped = image::imageops::crop_imm(&decoded, x, y, width, height).to_image();
    Some(LogoPixels {
        width: cropped.width(),
        height: cropped.height(),
        rgba: cropped.into_raw(),
    })
}

/// Bounding box `(x, y, width, height)` of pixels that are not fully transparent.
fn opaque_bounds(image: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = image.width();
    let mut min_y = image.height();
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel.0[3] <= ALPHA_THRESHOLD {
            continue;
        }
        found = true;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    found.then(|| (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

/// Small, cached-resolution logo image for the sidebar.
pub fn sidebar_logo_color_image() -> Option<ColorImage> {
    let logo = logo_pixels()?;
    let source = RgbaImage::from_raw(logo.width, logo.height, logo.rgba)?;
    let resized = image::imageops::resize(
        &source,
        SIDEBAR_LOGO_SIZE,
        SIDEBAR_LOGO_SIZE,
        FilterType::Lanczos3,
    );
    Some(ColorImage::from_rgba_unmultiplied(
        [SIDEBAR_LOGO_SIZE as usize; 2],
        resized.as_raw(),
    ))
}

/// Original artwork as the native window/viewport icon.
pub fn viewport_icon() -> Option<egui::IconData> {
    let logo = logo_pixels()?;
    let source = RgbaImage::from_raw(logo.width, logo.height, logo.rgba)?;
    let resized = image::imageops::resize(
        &source,
        WINDOW_ICON_SIZE,
        WINDOW_ICON_SIZE,
        FilterType::Lanczos3,
    );
    Some(egui::IconData {
        rgba: resized.into_raw(),
        width: WINDOW_ICON_SIZE,
        height: WINDOW_ICON_SIZE,
    })
}

/// Sidebar branding texture, decoded at most once for the lifetime of the app.
#[derive(Default)]
pub struct BrandedLogo {
    texture: Option<TextureHandle>,
    attempted: bool,
}

impl BrandedLogo {
    /// Decode and upload the logo on the first frame only.
    pub fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if self.attempted {
            return;
        }
        self.attempted = true;
        self.texture = sidebar_logo_color_image()
            .map(|image| ctx.load_texture("macmaid_brand_logo", image, TextureOptions::LINEAR));
    }

    pub fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }
}
