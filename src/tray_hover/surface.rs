use super::*;

#[derive(Default)]
pub(super) struct Popup {
    hwnd: HWND,
}

impl Drop for Popup {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

impl Popup {
    pub(super) fn hide(&self) {
        if !self.hwnd.is_null() {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub(super) fn paint(&mut self, layout: &Layout, rows: &[Row], theme: Theme) -> bool {
        let Some(frame) = Frame::draw(layout, rows, theme) else {
            return false;
        };
        unsafe {
            if self.hwnd.is_null() {
                // A layered, transparent tool window passes input through even
                // to a different process. No owner activation or keyboard focus.
                self.hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                    w!("STATIC"),
                    null(),
                    WS_POPUP,
                    layout.pos.x,
                    layout.pos.y,
                    layout.size.cx,
                    layout.size.cy,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                if self.hwnd.is_null() {
                    return false;
                }
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &layout.pos,
                &layout.size,
                frame.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }

    pub(super) fn reveal(&self) -> bool {
        unsafe {
            IsWindowVisible(self.hwnd) != 0
                || SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                ) != 0
        }
    }

    #[cfg(test)]
    pub(super) fn handle(&self) -> HWND {
        self.hwnd
    }
}

pub(super) struct Frame {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u32,
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Frame {
    pub(super) fn draw(layout: &Layout, rows: &[Row], t: Theme) -> Option<Self> {
        let SIZE { cx, cy } = layout.size;
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: cx,
                    biHeight: -cy,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut ptr = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            let frame = Self {
                dc,
                bitmap,
                old,
                pixels: ptr.cast(),
            };
            if old.is_null() {
                return None;
            }
            {
                let mut c = Canvas::new(dc, layout.dpi, t, None);
                paint_rows(&mut c, layout, rows);
            }
            GdiFlush();
            // GDI leaves alpha undefined. Keep text opaque and premultiply
            // the antialiased outer edge and soft, noninteractive shadow.
            let pixels = std::slice::from_raw_parts_mut(frame.pixels, cx as usize * cy as usize);
            mask(pixels, layout);
            Some(frame)
        }
    }

    #[cfg(test)]
    pub(super) fn save_sample(&self, layout: &Layout, file: &std::path::Path) {
        let SIZE { cx, cy } = layout.size;
        let mut bmp = b"BM".to_vec();
        for v in [
            cx * cy * 4 + 54,
            0,
            54,
            40,
            cx,
            -cy,
            0x200001,
            0,
            0,
            0,
            0,
            0,
            0,
        ] {
            bmp.extend(v.to_le_bytes());
        }
        let pixels = unsafe { std::slice::from_raw_parts(self.pixels, (cx * cy) as usize) };
        for pixel in pixels {
            let [b, g, r, a] = pixel.to_le_bytes();
            let bg = |n: u8| n.saturating_add(((255 - a) as u16 * 226 / 255) as u8);
            bmp.extend([bg(b), bg(g), bg(r), 255]);
        }
        std::fs::write(file, bmp).unwrap();
    }
}

fn mask(pixels: &mut [u32], layout: &Layout) {
    let SIZE { cx, cy } = layout.size;
    let margin = scaled(PAD, layout.dpi);
    let radius = scaled(14, layout.dpi);
    let edge = margin + radius;
    for (y, line) in pixels.chunks_exact_mut(cx as usize).enumerate() {
        let dy = (edge - (y as i32).min(cy - 1 - y as i32)).max(0);
        for (x, pixel) in line.iter_mut().enumerate() {
            let dx = (edge - (x as i32).min(cx - 1 - x as i32)).max(0);
            if dx + dy < radius {
                *pixel |= 0xff000000;
                continue;
            }
            let d = ((dx * dx + dy * dy) as f32).sqrt() - radius as f32;
            if d <= 0.0 {
                *pixel |= 0xff000000;
            } else {
                let shadow = (1.0 - d / margin as f32).max(0.0);
                let a = (44.0 * shadow * shadow) as u32;
                let cov = ((1.0 - d).max(0.0) * 255.0) as u32;
                let channel = |shift: u32| ((*pixel >> shift & 255) * cov / 255) << shift;
                *pixel =
                    ((cov + (255 - cov) * a / 255) << 24) | channel(16) | channel(8) | channel(0);
            }
        }
    }
}

fn paint_rows(c: &mut Canvas, layout: &Layout, rows: &[Row]) {
    let t = c.theme;
    let left = PAD + 16;
    let right = PAD + WIDTH - 16;
    let n = rows.len();
    let online = rows.iter().filter(|r| r.online).count();
    c.fill(0, 0, WIDTH + PAD * 2, layout.height + PAD * 2, 0, t.bg);
    c.fill(PAD, PAD, WIDTH, HEADER, 0, t.backdrop);
    c.brand(left, PAD + 12, 22);
    c.text(left + 30, PAD, 100, HEADER, "竹哨", 16, true, t.fg);
    let summary = format!("{online} / {n} 在线");
    let badge = (c.label_width(&summary, 12) + 22).clamp(84, 146);
    let (fill, ink) = if online == 0 {
        (t.line, t.sub)
    } else {
        (t.tint, t.accent)
    };
    c.fill(right - badge, PAD + 11, badge, 24, 12, fill);
    c.center(right - badge, PAD + 11, badge, 24, &summary, 12, true, ink);
    let mut y = PAD + HEADER;
    c.fill(PAD, y, WIDTH, 1, 0, t.line);
    if n == 0 {
        c.center(
            left,
            y,
            right - left,
            48,
            "点击托盘图标添加打印机",
            13,
            false,
            t.sub,
        );
    }
    for (i, row) in rows.iter().take(layout.count).enumerate() {
        if i > 0 {
            c.fill(left, y, right - left, 1, 0, t.line);
        }
        let tone = t.tone(row.rank);
        let center = y + if row.active { 17 } else { 19 };
        let status_w = (c.label_width(&row.label, 12) + 2).clamp(38, 110);
        c.text(
            left,
            center - 12,
            right - left - status_w - 28,
            24,
            &row.name,
            14,
            true,
            if row.online { t.fg } else { t.sub },
        );
        c.fill(right - status_w - 11, center - 3, 6, 6, 3, tone);
        c.right(
            right - status_w,
            center - 11,
            status_w,
            22,
            &row.label,
            12,
            true,
            tone,
        );
        if row.active {
            if let Some(p) = row.percent {
                let width = 114;
                c.fill(left, y + 36, width, 4, 2, t.line);
                if p > 0 {
                    c.progress(
                        left,
                        y + 36,
                        (width * p as i32 / 100).max(3),
                        (row.rank >= 3).then_some(tone),
                    );
                }
                c.right(
                    left + width + 6,
                    y + 27,
                    39,
                    22,
                    &format!("{p}%"),
                    12,
                    true,
                    tone,
                );
            } else {
                c.text(left, y + 27, 150, 22, "进度待更新", 12, false, t.sub);
            }
            let eta = match &row.end {
                Some(end) => format!("预计{end} 完成"),
                None if row.label == "已暂停" => "等待恢复打印".to_owned(),
                None => "完成时间待更新".to_owned(),
            };
            c.right(right - 136, y + 27, 136, 22, &eta, 12, false, t.sub);
        }
        y += row.height();
    }
    if n > layout.count {
        c.fill(left, y, right - left, 1, 0, t.line);
        c.center(
            left,
            y,
            right - left,
            FOOTER,
            &format!("另有 {} 台，点击图标查看全部", n - layout.count),
            12,
            false,
            t.sub,
        );
    }
}
