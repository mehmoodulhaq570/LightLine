//! The same rows drawn with GDI, as LightLine draws them today: ExtTextOutW
//! per color run into a 32-bit DIB, x positions from one
//! GetTextExtentExPointW per row, a ClearType Consolas font.

use super::{
    BACKGROUND, FIRST_LINE, GUTTER_COLOR, HEIGHT, LINE_PX, Report, WIDTH, busiest_row, color_runs,
    typed,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

pub fn thread_cycles() -> Option<u64> {
    let mut cycles = 0u64;
    (unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } != 0).then_some(cycles)
}

fn colorref(rgb: u32) -> u32 {
    ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

struct Gdi {
    dc: HDC,
    background: HBRUSH,
}

pub fn run(lines: &[String], rows: usize, report: &mut Report) {
    let gdi = unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = WIDTH as i32;
        info.bmiHeader.biHeight = -(HEIGHT as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        SelectObject(dc, bitmap);
        let face = wide("Consolas\0");
        let font = CreateFontW(
            -14,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (FIXED_PITCH | FF_MODERN) as u32,
            face.as_ptr(),
        );
        SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        Gdi {
            dc,
            background: CreateSolidBrush(colorref(BACKGROUND)),
        }
    };

    let name = "GDI (today)";
    report.time(name, "full repaint", 40, |_| {
        for row in 0..rows {
            gdi.paint_row(FIRST_LINE + row, &lines[FIRST_LINE + row], row);
        }
        unsafe { GdiFlush() };
    });
    let row = busiest_row(lines, rows);
    let line_index = FIRST_LINE + row;
    report.time(name, "keystroke (1 row)", 400, |round| {
        let text = typed(&lines[line_index], round);
        gdi.paint_row(line_index, &text, row);
        unsafe { GdiFlush() };
    });
    let mut top = FIRST_LINE;
    report.time(name, "scroll (3 new rows)", 200, |_| {
        top += 3;
        if top + rows + 3 >= lines.len() {
            top = FIRST_LINE;
        }
        for row in rows - 3..rows {
            gdi.paint_row(top + row, &lines[top + row], row);
        }
        unsafe { GdiFlush() };
    });
}

impl Gdi {
    fn paint_row(&self, line: usize, text: &str, row: usize) {
        let y = (row as f32 * LINE_PX) as i32;
        unsafe {
            let rect = RECT {
                left: 0,
                top: y,
                right: WIDTH as i32,
                bottom: y + LINE_PX as i32,
            };
            FillRect(self.dc, &rect, self.background);
            let number = wide(&format!("{:>5}", line + 1));
            SetTextColor(self.dc, colorref(GUTTER_COLOR));
            ExtTextOutW(
                self.dc,
                8,
                y + 2,
                0,
                null(),
                number.as_ptr(),
                number.len() as u32,
                null(),
            );

            // One measuring call per row: the width at every UTF-16 unit.
            let units = wide(text);
            let mut widths = vec![0i32; units.len().max(1)];
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentExPointW(
                self.dc,
                units.as_ptr(),
                units.len() as i32,
                i32::MAX,
                null_mut(),
                widths.as_mut_ptr(),
                &mut size,
            );
            let left = 64;
            for (start, end, color) in color_runs(text) {
                let from = text[..start].encode_utf16().count();
                let to = from + text[start..end].encode_utf16().count();
                let x = if from == 0 { 0 } else { widths[from - 1] };
                SetTextColor(self.dc, colorref(color));
                ExtTextOutW(
                    self.dc,
                    left + x,
                    y + 2,
                    0,
                    null(),
                    units[from..to].as_ptr(),
                    (to - from) as u32,
                    null(),
                );
            }
        }
    }
}
