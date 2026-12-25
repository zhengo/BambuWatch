use crate::{Canvas, paint::bgr};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
pub fn paint(c: &Canvas, code: &qrcodegen::QrCode) {
    // Use integer physical pixels, including a four-module quiet zone.
    let n = code.size();
    let k = (c.p(304) / (n + 8)).max(1);
    let left = c.p(202) - k * n / 2;
    let top = c.p(263) - k * n / 2;
    unsafe {
        let white = CreateSolidBrush(bgr(0xffffff));
        FillRect(
            c.dc,
            &RECT {
                left: left - 4 * k,
                top: top - 4 * k,
                right: left + (n + 4) * k,
                bottom: top + (n + 4) * k,
            },
            white,
        );
        DeleteObject(white);
        let black = CreateSolidBrush(0);
        for y in 0..n {
            let mut x = 0;
            while x < n {
                if !code.get_module(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < n && code.get_module(x, y) {
                    x += 1
                }
                FillRect(
                    c.dc,
                    &RECT {
                        left: left + start * k,
                        top: top + y * k,
                        right: left + x * k,
                        bottom: top + (y + 1) * k,
                    },
                    black,
                );
            }
        }
        DeleteObject(black);
    }
}
