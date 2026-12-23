//! Showing the canvas in the window on Windows: its rows go straight into the
//! window's surface. There is no second buffer and no kept copy of the last
//! picture; what changed is found from a hash of each row.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};

#[derive(Default)]
pub(crate) struct Rows {
    width: usize,
    hashes: Vec<u64>,
}

fn hash(row: &[u32]) -> u64 {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut lanes = [1u64, 2, 3, 4];
    let mut chunks = row.chunks_exact(8);
    for c in &mut chunks {
        for (i, l) in lanes.iter_mut().enumerate() {
            let v = c[2 * i] as u64 | (c[2 * i + 1] as u64) << 32;
            *l = (*l ^ v).wrapping_mul(K).rotate_left(29);
        }
    }
    let tail = chunks.remainder().iter().fold(5u64, |h, p| (h ^ *p as u64).wrapping_mul(K).rotate_left(29));
    lanes.iter().fold(tail, |h, l| (h ^ l).wrapping_mul(K).rotate_left(31))
}

impl Rows {
    /// What the window shows is unknown: the next picture is sent whole.
    pub fn forget(&mut self) {
        self.hashes.clear();
    }

    /// Is what the window shows unknown?
    pub fn lost(&self) -> bool {
        self.hashes.is_empty()
    }

    /// The rows (first, end) that differ from the picture before.
    fn changed(&mut self, data: &[u32], w: usize, h: usize) -> (usize, usize) {
        let known = self.width == w && self.hashes.len() == h;
        if !known {
            self.width = w;
            self.hashes = vec![0; h];
        }
        let mut span = (h, 0);
        for (y, (row, old)) in data.chunks_exact(w).zip(&mut self.hashes).enumerate() {
            let new = hash(row);
            if std::mem::replace(old, new) != new {
                span = (span.0.min(y), y + 1);
            }
        }
        if known { span } else { (0, h) }
    }

    /// The rows to send; `moving` as for [`Rows::present`].
    pub fn span(&mut self, data: &[u32], w: usize, h: usize, moving: bool) -> (usize, usize) {
        if moving {
            self.forget();
            return (0, h);
        }
        self.changed(data, w, h)
    }

    /// Show the canvas; `moving` means most of it changed, so do not look for
    /// what did. Returns the rows sent, or None when the window refused.
    pub fn present(&mut self, hwnd: isize, data: &[u32], w: usize, h: usize, moving: bool) -> Option<usize> {
        if w == 0 || h == 0 || data.len() != w * h {
            return None;
        }
        let (y0, y1) = self.span(data, w, h, moving);
        if y0 >= y1 {
            return Some(0);
        }
        let n = y1 - y0;
        // SAFETY: BITMAPINFO is plain data.
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            // Negative: the first row is the top one.
            biHeight: -(n as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..info.bmiHeader
        };
        let hwnd = hwnd as HWND;
        // SAFETY: the window belongs to this thread and the rows `y0..y1` of
        // `w` pixels are inside `data`.
        let sent = unsafe {
            let dc = GetDC(hwnd);
            if dc.is_null() {
                0
            } else {
                let sent = SetDIBitsToDevice(dc, 0, y0 as i32, w as u32, n as u32, 0, 0, 0, n as u32, data[y0 * w..].as_ptr().cast(), &info, DIB_RGB_COLORS);
                ReleaseDC(hwnd, dc);
                sent
            }
        };
        if sent == 0 {
            self.forget();
            return None;
        }
        Some(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_rows_that_changed() {
        let (w, h) = (13, 9);
        let mut data = vec![7u32; w * h];
        let mut rows = Rows::default();
        assert_eq!(rows.changed(&data, w, h), (0, h));
        assert_eq!(rows.changed(&data, w, h), (h, 0));
        data[3 * w + 12] = 8;
        data[5 * w] = 9;
        assert_eq!(rows.changed(&data, w, h), (3, 6));
        assert_eq!(rows.changed(&data, w, h), (h, 0));
        rows.forget();
        assert_eq!(rows.changed(&data, w, h), (0, h));
        // Two pixels trading places is a change.
        data.swap(4 * w, 5 * w);
        data.swap(5 * w, 5 * w + 1);
        assert_eq!(rows.changed(&data, w, h), (4, 6));
    }
}
