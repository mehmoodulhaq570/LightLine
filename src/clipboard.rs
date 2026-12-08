#![cfg(windows)]

use std::io;
use std::mem::size_of;
use std::ptr;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};

struct OpenClipboardGuard;

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn open(hwnd: HWND) -> io::Result<OpenClipboardGuard> {
    if unsafe { OpenClipboard(hwnd) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(OpenClipboardGuard)
    }
}

pub fn copy(hwnd: HWND, text: &str) -> io::Result<()> {
    let utf16: Vec<u16> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let bytes = utf16.len() * size_of::<u16>();
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
    if memory.is_null() {
        return Err(io::Error::last_os_error());
    }
    let pointer = unsafe { GlobalLock(memory) as *mut u16 };
    if pointer.is_null() {
        unsafe { GlobalFree(memory) };
        return Err(io::Error::last_os_error());
    }
    unsafe {
        ptr::copy_nonoverlapping(utf16.as_ptr(), pointer, utf16.len());
        GlobalUnlock(memory);
    }
    let result = (|| -> io::Result<()> {
        let _guard = open(hwnd)?;
        if unsafe { EmptyClipboard() } == 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { SetClipboardData(CF_UNICODETEXT as u32, memory) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    if result.is_err() {
        unsafe { GlobalFree(memory) };
    }
    result
}

/// The picture on the clipboard (a screenshot, a copied image) as PNG bytes,
/// if there is one. Prefers the clipboard's own "PNG" format, else converts
/// the bitmap.
pub fn paste_image(hwnd: HWND) -> io::Result<Option<Vec<u8>>> {
    let _guard = open(hwnd)?;
    let png_format = unsafe { RegisterClipboardFormatW(wide("PNG").as_ptr()) };
    if png_format != 0
        && unsafe { IsClipboardFormatAvailable(png_format) } != 0
        && let Some(bytes) = clipboard_bytes(png_format)
        && let Some(png) = png_up_to_end(&bytes)
    {
        return Ok(Some(png));
    }
    if unsafe { IsClipboardFormatAvailable(CF_DIB as u32) } != 0
        && let Some(bytes) = clipboard_bytes(CF_DIB as u32)
    {
        return Ok(dib_to_png(&bytes));
    }
    Ok(None)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

// A copy of the clipboard's bytes in `format`; the clipboard is open.
fn clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    let memory = unsafe { GetClipboardData(format) };
    if memory.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(memory) };
    let pointer = unsafe { GlobalLock(memory) as *const u8 };
    if pointer.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
    unsafe { GlobalUnlock(memory) };
    Some(bytes)
}

// A PNG's bytes up to the end of its IEND chunk (global memory comes padded).
fn png_up_to_end(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let end = bytes.windows(4).rposition(|window| window == b"IEND")? + 8;
    bytes.get(..end).map(<[u8]>::to_vec)
}

/// A device-independent bitmap (24 or 32 bits a pixel, uncompressed) as PNG.
/// Its alpha is ignored: the clipboard's 32-bit bitmaps rarely set it.
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = word(0)? as usize;
    let width = word(4)? as i32;
    let height = word(8)? as i32;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) as usize;
    let compression = word(16)?;
    if header < 40 || width <= 0 || height == 0 || !matches!(bits, 24 | 32) {
        return None;
    }
    // Uncompressed, or bitfields (the usual masks are assumed).
    if !matches!(compression, 0 | 3) {
        return None;
    }
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let start = header + masks;
    let (width, rows) = (width as usize, height.unsigned_abs() as usize);
    let stride = (width * bits).div_ceil(32) * 4;
    let pixels = dib.get(start..start.checked_add(stride.checked_mul(rows)?)?)?;
    let mut pixmap = tiny_skia::Pixmap::new(width as u32, rows as u32)?;
    let bottom_up = height > 0;
    let step = bits / 8;
    for (y, out) in pixmap.data_mut().chunks_exact_mut(width * 4).enumerate() {
        let source = if bottom_up { rows - 1 - y } else { y };
        let row = &pixels[source * stride..];
        for (x, pixel) in out.chunks_exact_mut(4).enumerate() {
            let at = x * step;
            pixel.copy_from_slice(&[row[at + 2], row[at + 1], row[at], 255]);
        }
    }
    pixmap.encode_png().ok()
}

pub fn paste(hwnd: HWND) -> io::Result<Option<String>> {
    let _guard = open(hwnd)?;
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) } == 0 {
        return Ok(None);
    }
    let memory = unsafe { GetClipboardData(CF_UNICODETEXT as u32) };
    if memory.is_null() {
        return Err(io::Error::last_os_error());
    }
    let units = unsafe { GlobalSize(memory) } / size_of::<u16>();
    if units == 0 {
        return Err(io::Error::last_os_error());
    }
    let pointer = unsafe { GlobalLock(memory) as *const u16 };
    if pointer.is_null() {
        return Err(io::Error::last_os_error());
    }
    let text = unsafe {
        let buffer = std::slice::from_raw_parts(pointer, units);
        let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(units);
        String::from_utf16_lossy(&buffer[..length])
    };
    unsafe { GlobalUnlock(memory) };
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    // A 2x2 24-bit bottom-up bitmap: rows are padded to 8 bytes.
    fn dib() -> Vec<u8> {
        let mut dib = Vec::new();
        for value in [40u32, 2, 2] {
            dib.extend(value.to_le_bytes());
        }
        dib.extend(1u16.to_le_bytes());
        dib.extend(24u16.to_le_bytes());
        dib.extend([0u8; 24]);
        // Bottom row first: blue, white; then red, green (BGR order).
        dib.extend([255, 0, 0, 255, 255, 255, 0, 0]);
        dib.extend([0, 0, 255, 0, 255, 0, 0, 0]);
        dib
    }

    #[test]
    fn a_bitmap_becomes_a_png_with_the_right_pixels() {
        let png = dib_to_png(&dib()).unwrap();
        let pixmap = tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert_eq!((pixmap.width(), pixmap.height()), (2, 2));
        let at = |x, y| {
            let pixel = pixmap.pixel(x, y).unwrap();
            (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha())
        };
        assert_eq!(at(0, 0), (255, 0, 0, 255));
        assert_eq!(at(1, 0), (0, 255, 0, 255));
        assert_eq!(at(0, 1), (0, 0, 255, 255));
        assert_eq!(at(1, 1), (255, 255, 255, 255));
    }

    #[test]
    fn a_cut_short_or_unsupported_bitmap_is_refused() {
        let whole = dib();
        assert!(dib_to_png(&whole[..whole.len() - 4]).is_none());
        let mut paletted = whole.clone();
        paletted[14] = 8;
        assert!(dib_to_png(&paletted).is_none());
    }

    #[test]
    fn padding_after_a_png_is_cut_off() {
        let mut bytes = dib_to_png(&dib()).unwrap();
        let length = bytes.len();
        bytes.extend([0, 0, 0, 0, 0]);
        assert_eq!(png_up_to_end(&bytes).unwrap().len(), length);
        assert!(png_up_to_end(b"not a png").is_none());
    }
}
