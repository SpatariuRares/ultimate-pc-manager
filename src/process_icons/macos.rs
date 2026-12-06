//! macOS: a process's icon is the icon of the app bundle its program lives
//! in, the outermost `.app` of its path, so every helper of an app (its
//! renderers, its XPC services) shows the app's own icon. NSWorkspace
//! gives the icon, drawn here into a bitmap of the size asked. A program
//! outside any bundle (a daemon, a command line tool) has no icon: the
//! system would only give it the generic one of an executable.

use egui::ColorImage;
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapFormat, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// The icon of `key` (a program file) read at `size` pixels square.
pub fn icon(key: &str, size: u32) -> Option<ColorImage> {
    let bundle = bundle_of(key)?;
    if size == 0 || !std::path::Path::new(bundle).is_dir() {
        return None;
    }
    autoreleasepool(|_| {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(bundle));
        draw(&image, size)
    })
}

/// The app bundle `program` lives in: its path up to the outermost folder
/// named `….app`. None for a program outside any bundle.
fn bundle_of(program: &str) -> Option<&str> {
    if !program.starts_with('/') {
        return None;
    }
    let mut end = 0;
    for part in program.split('/') {
        end += part.len();
        if part.len() > ".app".len() && part.ends_with(".app") {
            return Some(&program[..end]);
        }
        end += 1;
    }
    None
}

/// `image` drawn into a `size` pixels square bitmap of its own, read back
/// as RGBA. The bitmap's context is current on this thread only, so the
/// drawing is safe off the main thread.
fn draw(image: &NSImage, size: u32) -> Option<ColorImage> {
    let side = isize::try_from(size).ok()?;
    let rep = bitmap(side)?;
    let data = rep.bitmapData();
    let row = usize::try_from(rep.bytesPerRow()).ok()?;
    let width = size as usize * 4;
    let format = rep.bitmapFormat();
    let odd = format.intersects(NSBitmapFormat::AlphaFirst | NSBitmapFormat::FloatingPointSamples);
    if data.is_null() || row < width || rep.bitsPerPixel() != 32 || rep.isPlanar() || odd {
        return None;
    }
    // SAFETY: the bitmap owns `row` × `size` bytes at `data`. They start
    // out undefined, so they are cleared before anything is drawn.
    unsafe { std::ptr::write_bytes(data, 0, row * size as usize) };

    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    let side = f64::from(size);
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side)));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();

    // SAFETY: the same bytes, now drawn; rows run top to bottom.
    let bytes = unsafe { std::slice::from_raw_parts(data, row * size as usize) };
    let pixels: Vec<u8> = bytes.chunks_exact(row).flat_map(|r| &r[..width]).copied().collect();
    let square = [size as usize; 2];
    Some(if format.contains(NSBitmapFormat::AlphaNonpremultiplied) {
        ColorImage::from_rgba_unmultiplied(square, &pixels)
    } else {
        ColorImage::from_rgba_premultiplied(square, &pixels)
    })
}

/// A `side` pixels square bitmap of 8-bit RGBA samples, alpha last and
/// premultiplied (the default format), in the device RGB colour space.
fn bitmap(side: isize) -> Option<Retained<NSBitmapImageRep>> {
    let planes: *mut *mut u8 = std::ptr::null_mut();
    // SAFETY: null planes make the bitmap allocate and own its pixels.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            planes,
            side,
            side,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            side * 4,
            32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_an_app_has_the_apps_bundle() {
        assert_eq!(bundle_of("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"), Some("/Applications/Google Chrome.app"));
        assert_eq!(bundle_of("/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder"), Some("/System/Library/CoreServices/Finder.app"));
    }

    #[test]
    fn a_helper_inside_an_app_has_the_outermost_bundle() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/A/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
        assert_eq!(bundle_of(helper), Some("/Applications/Google Chrome.app"));
    }

    #[test]
    fn a_program_outside_any_app_has_none() {
        assert_eq!(bundle_of("/usr/sbin/cfprefsd"), None);
        assert_eq!(bundle_of("/opt/homebrew/bin/rg"), None);
        assert_eq!(bundle_of("/Users/u/.app/tool"), None, "a folder named only .app is no bundle");
        assert_eq!(bundle_of("/Users/u/notes.apple/tool"), None);
        assert_eq!(bundle_of("Chrome.app/Contents/MacOS/Chrome"), None, "not a full path");
        assert_eq!(bundle_of(""), None);
    }
}
