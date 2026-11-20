//! Real icons of installed bundles for the App Uninstaller list and detail panel.
//!
//! Reading and decoding happen in the existing application-scan worker, never on a render frame:
//! the worker asks `NSWorkspace` for the bundle icon (which also covers asset-catalog artwork that
//! a raw `Contents/Resources/*.icns` read would miss), renders it into a 64 px bitmap, decodes
//! those PNG bytes and sends plain RGBA back. The GUI thread uploads one texture per bundle path
//! the first time the bundle is drawn and reuses it for the lifetime of the inventory. Nothing is
//! written to disk, no process is spawned and no file is opened while rendering.
//!
//! `NSWorkspace` answers with macOS's own generic application icon when a bundle carries no icon,
//! so a native read rarely fails. That generic artwork is the legitimate native fallback and is
//! drawn as-is; it is a real icon, not the shared catalogue glyph. Only when the native read or
//! the PNG encode itself fails does the bundle keep the shared `Icon::Uninstall` glyph. Icon
//! failures therefore never hide an application, never change a review plan and never block an
//! uninstall.

use crate::icons::{paint_icon, Icon};
use eframe::egui::{
    self, Color32, Pos2, Rect, Response, Sense, TextureHandle, TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet};

/// Longest edge of the cached texture, close to both icon footprints at 2x Retina scale.
pub const ICON_TEXTURE_EDGE: u32 = 64;
/// Square icon footprint spanning the two text lines in an application row.
pub const LIST_ICON_SIZE: f32 = 34.0;
/// Icon footprint of the selected application header.
pub const DETAIL_ICON_SIZE: f32 = 32.0;
/// Source pixels above this are rejected so a single bundle cannot exhaust the worker.
const MAX_SOURCE_PIXELS: u64 = 4096 * 4096;

/// Decoded, already downscaled RGBA pixels of one bundle icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleIconPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl BundleIconPixels {
    /// Build pixels from raw RGBA, rejecting payloads that do not match their dimensions.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(u64::from(width) * u64::from(height) * 4).ok()?;
        (expected > 0 && rgba.len() == expected).then_some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Read and downscale the icon of one local application bundle.
///
/// Returns `None` when the native read or PNG encode fails, or the platform is not macOS, which is
/// the signal for callers to keep the shared glyph. A bundle without artwork of its own returns
/// macOS's generic application icon instead; see the module documentation.
pub fn read_bundle_icon(bundle_path: &str) -> Option<BundleIconPixels> {
    decode_icon_bytes(&native_icon_png(bundle_path)?)
}

/// Decode the native PNG payload into cached pixels, rejecting empty or oversized images.
fn decode_icon_bytes(bytes: &[u8]) -> Option<BundleIconPixels> {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let (width, height) = (u64::from(decoded.width()), u64::from(decoded.height()));
    if width == 0 || height == 0 || width * height > MAX_SOURCE_PIXELS {
        return None;
    }
    let rgba = decoded.to_rgba8();
    BundleIconPixels::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
}

/// Ask AppKit for the bundle icon and render it into an exactly sized bitmap.
///
/// Drawing into our own bitmap is what keeps the payload small: the icon AppKit returns is a
/// multi-representation image whose TIFF representation runs to tens of megabytes of 16-bit float
/// samples. Only the requested square is encoded, as PNG, so alpha and the rounded corners survive.
///
/// The whole conversion runs inside its own autorelease pool, which the worker calls once per
/// bundle. Retained return values alone would not reclaim the temporaries AppKit autoreleases
/// internally while resolving and drawing the image, and the worker thread has no pool of its own.
///
/// `NSWorkspace`, `NSImage` and `NSGraphicsContext` are AppKit reads with no mutation of product
/// state, and the context swap is thread-local. The bindings impose no main-thread requirement,
/// so the application-scan worker performs this off the GUI thread.
#[cfg(target_os = "macos")]
fn native_icon_png(bundle_path: &str) -> Option<Vec<u8>> {
    objc2::rc::autoreleasepool(|_pool| render_bundle_icon_png(bundle_path))
}

/// Restores the thread-local AppKit graphics context when the conversion ends.
///
/// The guard runs on early return and on unwind, so a failed conversion cannot leave this
/// bitmap's context installed for the next bundle on the same worker thread.
#[cfg(target_os = "macos")]
struct CurrentGraphicsContextGuard(Option<objc2::rc::Retained<objc2_app_kit::NSGraphicsContext>>);

#[cfg(target_os = "macos")]
impl Drop for CurrentGraphicsContextGuard {
    fn drop(&mut self) {
        objc2_app_kit::NSGraphicsContext::setCurrentContext(self.0.as_deref());
    }
}

#[cfg(target_os = "macos")]
fn render_bundle_icon_png(bundle_path: &str) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace,
        NSGraphicsContext, NSWorkspace,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let path = NSString::from_str(bundle_path);
    // `iconForFile` answers with macOS's generic application icon when the bundle has none. That
    // generic image is the documented native fallback, so it is drawn like any other icon and the
    // shared catalogue glyph is reserved for a conversion that fails outright.
    let image = NSWorkspace::sharedWorkspace().iconForFile(&path);
    let edge = isize::try_from(ICON_TEXTURE_EDGE).ok()?;
    let size = NSSize::new(f64::from(ICON_TEXTURE_EDGE), f64::from(ICON_TEXTURE_EDGE));
    // SAFETY: the plane pointer is null so AppKit allocates the buffer, the 8-bit RGBA request
    // agrees with 4 samples per pixel / 32 bits per pixel / 4 bytes per row, and the color-space
    // name is AppKit's own device RGB constant.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            edge,
            edge,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            edge * 4,
            32,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    // The context is installed before its state is saved, so the saved state and the restore
    // below belong to the same context. The guard puts the previous context back whatever
    // happens to the drawing call.
    let _context_guard = CurrentGraphicsContextGuard(NSGraphicsContext::currentContext());
    NSGraphicsContext::setCurrentContext(Some(&context));
    context.saveGraphicsState();
    // `drawInRect:fromRect:` scales the whole image into the bitmap on its own. Unlike `setSize`
    // it leaves the `NSWorkspace`-owned image untouched, so nothing here mutates or shares a
    // sized image with another caller, and no copy of the image object is needed.
    image.drawInRect_fromRect_operation_fraction(
        NSRect::new(NSPoint::ZERO, size),
        NSRect::ZERO,
        NSCompositingOperation::Copy,
        1.0,
    );
    context.flushGraphics();
    context.restoreGraphicsState();
    // SAFETY: an empty property dictionary is a valid argument pair for PNG encoding.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

#[cfg(not(target_os = "macos"))]
fn native_icon_png(_bundle_path: &str) -> Option<Vec<u8>> {
    None
}

/// One bundle icon slot: waiting for the worker, holding its pixels, uploaded, or unreadable.
enum IconEntry {
    AwaitingPixels,
    Pixels(BundleIconPixels),
    Ready(TextureHandle),
    Unreadable,
}

/// Path-keyed presentation cache for the App Uninstaller icon column.
///
/// Keying on the full bundle path (not the bundle identifier or the file name) keeps two bundles
/// with the same name in different folders apart.
#[derive(Default)]
pub struct AppIconCache {
    entries: HashMap<String, IconEntry>,
}

impl AppIconCache {
    /// Align the cache with the current inventory: icons of bundles that disappeared are dropped,
    /// which frees their textures, and bundles seen for the first time wait for the worker read.
    pub fn sync_inventory<'a>(&mut self, bundle_paths: impl IntoIterator<Item = &'a str>) {
        let mut wanted: HashSet<&str> = HashSet::new();
        for bundle_path in bundle_paths {
            wanted.insert(bundle_path);
        }
        self.entries
            .retain(|bundle_path, _| wanted.contains(bundle_path.as_str()));
        for bundle_path in wanted {
            self.entries
                .entry(bundle_path.to_owned())
                .or_insert(IconEntry::AwaitingPixels);
        }
    }

    /// Record the worker's read for one bundle. `None` marks the icon as unreadable.
    pub fn store(&mut self, bundle_path: &str, pixels: Option<BundleIconPixels>) {
        let entry = match pixels {
            Some(pixels) => IconEntry::Pixels(pixels),
            None => IconEntry::Unreadable,
        };
        self.entries.insert(bundle_path.to_owned(), entry);
    }

    /// Whether the bundle has an icon slot at all, including one still waiting for pixels.
    pub fn contains(&self, bundle_path: &str) -> bool {
        self.entries.contains_key(bundle_path)
    }

    /// Whether an uploaded texture is available for the bundle.
    pub fn is_ready(&self, bundle_path: &str) -> bool {
        matches!(self.entries.get(bundle_path), Some(IconEntry::Ready(_)))
    }

    /// Cached texture id for a bundle, uploading the worker's pixels on the calling thread once.
    pub fn texture_id(
        &mut self,
        ctx: &egui::Context,
        bundle_path: &str,
    ) -> Option<egui::TextureId> {
        self.texture(ctx, bundle_path).map(|handle| handle.id())
    }

    /// Cached texture for a bundle, uploading the worker's pixels once on the calling thread.
    fn texture(&mut self, ctx: &egui::Context, bundle_path: &str) -> Option<&TextureHandle> {
        let entry = self.entries.get_mut(bundle_path)?;
        if let IconEntry::Pixels(pixels) = entry {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [pixels.width as usize, pixels.height as usize],
                &pixels.rgba,
            );
            let handle = ctx.load_texture(
                format!("app_icon::{bundle_path}"),
                image,
                TextureOptions::LINEAR,
            );
            *entry = IconEntry::Ready(handle);
        }
        match entry {
            IconEntry::Ready(handle) => Some(handle),
            _ => None,
        }
    }
}

/// Draw one application icon inside a square footprint, falling back to the shared
/// `Icon::Uninstall` glyph when the bundle icon is missing or unreadable.
pub fn app_icon(
    ui: &mut egui::Ui,
    cache: &mut AppIconCache,
    bundle_path: &str,
    size: f32,
    fallback_color: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    match cache.texture(ui.ctx(), bundle_path) {
        Some(handle) => {
            let texture_size = handle.size_vec2();
            let scale = (rect.width() / texture_size.x).min(rect.height() / texture_size.y);
            let display = Rect::from_center_size(rect.center(), texture_size * scale);
            ui.painter().image(
                handle.id(),
                display,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => paint_icon(ui.painter(), rect, Icon::Uninstall, fallback_color),
    }
    response
}
