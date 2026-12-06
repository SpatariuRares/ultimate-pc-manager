//! Windows: a process's icon is the first icon its program file holds,
//! read by the Shell at the size asked for and copied into pixels with GDI.
//! A program without an icon of its own gets none, never the Shell's
//! generic application icon.

use std::ptr::null_mut;

use egui::ColorImage;
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows_sys::Win32::UI::Shell::SHDefExtractIconW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use crate::win_ffi::wide;

/// The largest side read, in pixels: the largest a Windows icon has.
const MAX_SIDE: i32 = 256;

/// The icon of `key` (a program file) read at `size` pixels square.
pub fn icon(key: &str, size: u32) -> Option<ColorImage> {
    if key.is_empty() || size == 0 || size > MAX_SIDE as u32 {
        return None;
    }
    let icon = extract(key, size)?;
    let mut info = ICONINFO::default();
    // SAFETY: `icon.0` is a live icon owned by `icon`, and `info` is a
    // writable ICONINFO.
    if unsafe { GetIconInfo(icon.0, &mut info) } == 0 {
        return None;
    }
    // GetIconInfo hands over both bitmaps: they are deleted when dropped.
    let color = Bitmap(info.hbmColor);
    let mask = Bitmap(info.hbmMask);
    // A monochrome icon has no colour bitmap; programs no longer ship them.
    if color.0.is_null() {
        return None;
    }
    let (width, height) = side_of(&color)?;
    let dc = ScreenDc::get()?;
    let bgra = rows_of(&dc, &color, width, height)?;
    let mask = if mask.0.is_null() { None } else { rows_of(&dc, &mask, width, height) };
    let rgba = rgba_of(bgra, mask.as_deref());
    Some(ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba))
}

/// The first icon of program file `path` at `size` pixels, or None for a
/// file without one (the Shell answers S_FALSE) or one it cannot read.
fn extract(path: &str, size: u32) -> Option<Icon> {
    let path = wide(path);
    let mut large: HICON = null_mut();
    // The low word is the large icon's size, the high word the small one's
    // (not asked for).
    let sizes = size | (size << 16);
    // SAFETY: `path` is NUL-terminated and outlives the call; `large` is
    // writable and the small icon is not asked for (null).
    let hr = unsafe { SHDefExtractIconW(path.as_ptr(), 0, 0, &mut large, null_mut(), sizes) };
    // S_OK only: S_FALSE means the file holds no icon.
    if hr != 0 || large.is_null() {
        if !large.is_null() {
            // SAFETY: an icon the call returned, destroyed once.
            unsafe { DestroyIcon(large) };
        }
        return None;
    }
    Some(Icon(large))
}

/// The width and height of `bitmap`, when they make sense for an icon.
fn side_of(bitmap: &Bitmap) -> Option<(i32, i32)> {
    let mut bm = BITMAP::default();
    // SAFETY: `bitmap.0` is a live bitmap and `bm` a writable BITMAP of the
    // size given.
    let written = unsafe { GetObjectW(bitmap.0, std::mem::size_of::<BITMAP>() as i32, (&mut bm as *mut BITMAP).cast()) };
    let ok = written as usize == std::mem::size_of::<BITMAP>() && (1..=MAX_SIDE).contains(&bm.bmWidth) && (1..=MAX_SIDE).contains(&bm.bmHeight);
    ok.then_some((bm.bmWidth, bm.bmHeight))
}

/// The pixels of `bitmap` as `width`×`height` top-down BGRA rows, or None
/// when GDI cannot copy every row.
fn rows_of(dc: &ScreenDc, bitmap: &Bitmap, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the rows come top-down.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: `dc` and `bitmap` are live and the bitmap is selected into no
    // DC; `bgra` holds `height` rows of `width` 32-bit pixels, exactly what
    // the header asks for, and `info` is a writable BITMAPINFO.
    let rows = unsafe { GetDIBits(dc.0, bitmap.0, 0, height as u32, bgra.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) };
    (rows == height).then_some(bgra)
}

/// Straight RGBA from an icon's colour pixels (`bgra`, BGRA rows). An icon
/// without alpha (every alpha byte 0) takes it from `mask`, the BGRA rows of
/// its mask: a set (white) mask pixel is transparent, any other opaque. With
/// no mask either, the icon is opaque.
fn rgba_of(mut bgra: Vec<u8>, mask: Option<&[u8]>) -> Vec<u8> {
    if !has_alpha(&bgra) {
        alpha_from_mask(&mut bgra, mask);
    }
    bgra_to_rgba(&mut bgra);
    bgra
}

/// Whether any pixel of `bgra` has a non-zero alpha byte.
fn has_alpha(bgra: &[u8]) -> bool {
    bgra.chunks_exact(4).any(|p| p[3] != 0)
}

/// Sets the alpha of each pixel of `bgra` from the matching pixel of `mask`
/// (see [`rgba_of`]); every pixel opaque without a mask of the same size.
fn alpha_from_mask(bgra: &mut [u8], mask: Option<&[u8]>) {
    match mask.filter(|m| m.len() == bgra.len()) {
        Some(mask) => {
            for (p, m) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                p[3] = if m[0] != 0 || m[1] != 0 || m[2] != 0 { 0 } else { 255 };
            }
        }
        None => bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255),
    }
}

/// Swaps blue and red in each pixel, BGRA to RGBA.
fn bgra_to_rgba(pixels: &mut [u8]) {
    pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
}

/// An icon from the Shell, destroyed once when dropped.
struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: a live icon owned by this value alone.
        unsafe { DestroyIcon(self.0) };
    }
}

/// A bitmap of an icon (null when the icon has none), deleted once when
/// dropped.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a live bitmap from GetIconInfo, owned by this value
            // alone and selected into no DC.
            unsafe { DeleteObject(self.0) };
        }
    }
}

/// The screen's device context, released once when dropped.
struct ScreenDc(HDC);

impl ScreenDc {
    fn get() -> Option<Self> {
        // SAFETY: a null window asks for the whole screen's DC.
        let dc = unsafe { GetDC(null_mut()) };
        (!dc.is_null()).then_some(ScreenDc(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: the screen's DC from GetDC(null), released once.
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blue_and_red_swap_and_green_and_alpha_stay() {
        let mut pixels = vec![1, 2, 3, 4, 10, 20, 30, 40];
        bgra_to_rgba(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 4, 30, 20, 10, 40]);
    }

    #[test]
    fn an_icon_with_alpha_keeps_it_and_ignores_the_mask() {
        let bgra = vec![10, 20, 30, 128, 1, 2, 3, 0];
        let mask = [0, 0, 0, 0, 255, 255, 255, 0];
        assert_eq!(rgba_of(bgra, Some(&mask)), [30, 20, 10, 128, 3, 2, 1, 0]);
    }

    #[test]
    fn an_icon_without_alpha_takes_it_from_the_mask_a_set_pixel_is_transparent() {
        let bgra = vec![10, 20, 30, 0, 0, 0, 0, 0];
        let mask = [0, 0, 0, 0, 255, 255, 255, 0];
        assert_eq!(rgba_of(bgra, Some(&mask)), [30, 20, 10, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn an_icon_without_alpha_or_a_usable_mask_is_opaque() {
        assert_eq!(rgba_of(vec![10, 20, 30, 0], None), [30, 20, 10, 255]);
        assert_eq!(rgba_of(vec![10, 20, 30, 0], Some(&[255, 255, 255, 0, 0, 0, 0, 0])), [30, 20, 10, 255], "a mask of another size is not used");
    }
}
