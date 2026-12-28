use super::*;
pub const W: i32 = 360;
pub const H: i32 = 432;
pub type Color = u32;
pub fn bgr(c: Color) -> u32 {
    (c & 255) << 16 | (c & 0xff00) | c >> 16
}
#[derive(Clone, Copy)]
pub struct Theme {
    pub backdrop: Color,
    pub bg: Color,
    pub fg: Color,
    pub sub: Color,
    pub line: Color,
    pub tint: Color,
    pub accent: Color,
    pub warn: Color,
    pub red: Color,
    pub dim: Color,
    pub blue: Color,
}
impl Theme {
    pub fn get(dark: bool) -> Self {
        if dark {
            Self {
                backdrop: 0x212931,
                bg: 0x303942,
                fg: 0xf5f7f8,
                sub: 0xaebbc4,
                line: 0x414c55,
                tint: 0x234d47,
                accent: 0x57d7a3,
                warn: 0xffbd54,
                red: 0xff8980,
                dim: 0x3c4751,
                blue: 0x7cb4ff,
            }
        } else {
            Self {
                backdrop: 0xf5f8f9,
                bg: 0xffffff,
                fg: 0x19222c,
                sub: 0x5c6874,
                line: 0xe4eaed,
                tint: 0xdef4ee,
                accent: 0x007963,
                warn: 0xb06504,
                red: 0xc23f38,
                dim: 0xeff4f4,
                blue: 0x2966b4,
            }
        }
    }
    pub fn tone(&self, rank: u8) -> Color {
        match rank {
            4 => self.red,
            3 => self.warn,
            2 => self.accent,
            1 => self.blue,
            _ => self.sub,
        }
    }
}
pub fn font(px: i32, bold: bool, glyph: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 650 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            if glyph {
                w!("Segoe Fluent Icons")
            } else {
                w!("Microsoft YaHei UI")
            },
        )
    }
}
pub fn scaled(n: i32, dpi: i32) -> i32 {
    (n * dpi + 48) / 96
}
pub struct Canvas {
    pub dc: HDC,
    pub dpi: i32,
    pub theme: Theme,
    pub pairing_layout: bool,
    pub hits: Vec<(RECT, Action)>,
    pub hover: Option<Action>,
    fonts: std::collections::HashMap<(i32, bool, bool), HFONT>,
}
impl Drop for Canvas {
    fn drop(&mut self) {
        for f in self.fonts.values() {
            unsafe {
                DeleteObject(*f);
            }
        }
    }
}
impl Canvas {
    pub fn new(dc: HDC, dpi: i32, theme: Theme, hover: Option<Action>) -> Self {
        unsafe {
            SetBkMode(dc, TRANSPARENT as i32);
        }
        Self {
            dc,
            dpi,
            theme,
            pairing_layout: false,
            hits: vec![],
            hover,
            fonts: Default::default(),
        }
    }
    pub fn p(&self, v: i32) -> i32 {
        scaled(v, self.dpi)
    }
    // Pairing pages use the same design grid for all transfer directions.
    // Map edges once at display DPI, shared by drawing and pointer hit tests.
    pub fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        if self.pairing_layout {
            let px = |v: i32| ((12 * 404 + v * 336) * self.dpi + 48 * 404) / (96 * 404);
            let py = |v: i32| ((6 * 532 + v * 422) * self.dpi + 48 * 532) / (96 * 532);
            return RECT {
                left: px(x),
                top: py(y),
                right: px(x + w),
                bottom: py(y + h),
            };
        }
        RECT {
            left: self.p(x),
            top: self.p(y),
            right: self.p(x + w),
            bottom: self.p(y + h),
        }
    }
    pub fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, a: Action) {
        self.hits.push((self.rect(x, y, w, h), a))
    }
    pub fn fill(&self, x: i32, y: i32, w: i32, h: i32, r: i32, color: Color) {
        unsafe {
            let b = CreateSolidBrush(bgr(color));
            let t = self.rect(x, y, w, h);
            if r <= 0 {
                FillRect(self.dc, &t, b);
            } else {
                let old = SelectObject(self.dc, b);
                let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
                RoundRect(
                    self.dc,
                    t.left,
                    t.top,
                    t.right + 1,
                    t.bottom + 1,
                    self.p(2 * r),
                    self.p(2 * r),
                );
                SelectObject(self.dc, pen);
                SelectObject(self.dc, old);
            }
            DeleteObject(b);
        }
    }
    fn text0(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        s: &str,
        size: i32,
        bold: bool,
        color: Color,
        flags: u32,
        glyph: bool,
    ) {
        unsafe {
            let px = self.p(if self.pairing_layout {
                ((size * 5 + 3) / 6).max(11)
            } else {
                size
            });
            let f = self
                .fonts
                .entry((px, bold, glyph))
                .or_insert_with(|| font(px, bold, glyph));
            let old = SelectObject(self.dc, *f);
            SetTextColor(self.dc, bgr(color));
            let mut rect = self.rect(x, y, w, h);
            let text = wide(s);
            #[cfg(feature = "pairing")]
            let text = zeroize::Zeroizing::new(text);
            DrawTextW(
                self.dc,
                text.as_ptr(),
                -1,
                &mut rect,
                flags | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(self.dc, old);
        }
    }
    pub fn text(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        s: &str,
        size: i32,
        bold: bool,
        color: Color,
    ) {
        self.text0(
            x,
            y,
            w,
            h,
            s,
            size,
            bold,
            color,
            DT_VCENTER | DT_SINGLELINE,
            false,
        )
    }
    pub fn center(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        s: &str,
        size: i32,
        bold: bool,
        color: Color,
    ) {
        self.text0(
            x,
            y,
            w,
            h,
            s,
            size,
            bold,
            color,
            DT_VCENTER | DT_SINGLELINE | DT_CENTER,
            false,
        )
    }
    pub fn right(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        s: &str,
        size: i32,
        bold: bool,
        color: Color,
    ) {
        self.text0(
            x,
            y,
            w,
            h,
            s,
            size,
            bold,
            color,
            DT_VCENTER | DT_SINGLELINE | DT_RIGHT,
            false,
        )
    }
    pub fn wrap(&mut self, x: i32, y: i32, w: i32, h: i32, s: &str, size: i32, color: Color) {
        self.text0(x, y, w, h, s, size, false, color, DT_WORDBREAK, false)
    }
    pub fn glyph(&mut self, x: i32, y: i32, w: i32, h: i32, code: char, size: i32, color: Color) {
        self.text0(
            x,
            y,
            w,
            h,
            &code.to_string(),
            size,
            false,
            color,
            DT_VCENTER | DT_SINGLELINE | DT_CENTER,
            true,
        )
    }
    pub fn card(&self, x: i32, y: i32, w: i32, h: i32, r: i32) {
        self.fill(x, y, w, h, r, self.theme.line);
        self.fill(x + 1, y + 1, w - 2, h - 2, r - 1, self.theme.bg);
    }
    pub fn progress(&self, x: i32, y: i32, width: i32, alert: Option<Color>) {
        if let Some(tone) = alert {
            self.fill(x, y, width, 4, 2, tone);
            return;
        }
        self.fill(x, y, width, 4, 2, 0x059c82);
        if width <= 5 {
            return;
        }
        let area = self.rect(x + 2, y, width - 4, 4);
        let stops = [
            TRIVERTEX {
                x: area.left,
                y: area.top,
                Red: 0x0500,
                Green: 0x9c00,
                Blue: 0x8200,
                Alpha: 0,
            },
            TRIVERTEX {
                x: area.right,
                y: area.bottom,
                Red: 0x2000,
                Green: 0xc000,
                Blue: 0xa100,
                Alpha: 0,
            },
        ];
        let span = GRADIENT_RECT {
            UpperLeft: 0,
            LowerRight: 1,
        };
        self.fill(x + width - 4, y, 4, 4, 2, 0x20c0a1);
        unsafe {
            GdiGradientFill(
                self.dc,
                stops.as_ptr(),
                2,
                (&raw const span).cast(),
                1,
                GRADIENT_FILL_RECT_H,
            );
        }
    }
    pub fn label_width(&mut self, name: &str, size: i32) -> i32 {
        unsafe {
            let px = self.p(size);
            let f = *self
                .fonts
                .entry((px, true, false))
                .or_insert_with(|| font(px, true, false));
            let old = SelectObject(self.dc, f);
            let mut rect = RECT::default();
            DrawTextW(
                self.dc,
                wide(name).as_ptr(),
                -1,
                &mut rect,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            ((rect.right - rect.left) * 96 + self.dpi - 1) / self.dpi
        }
    }
    pub fn icon(&mut self, x: i32, y: i32, code: char, a: Action) {
        if self.hover == Some(a) {
            self.fill(x, y, 32, 32, 7, self.theme.dim)
        }
        self.glyph(x, y, 32, 32, code, 15, self.theme.fg);
        self.hit(x, y, 32, 32, a)
    }
    pub fn button(&mut self, x: i32, y: i32, w: i32, h: i32, s: &str, primary: bool, a: Action) {
        let hover = self.hover == Some(a);
        let t = self.theme;
        self.fill(
            x,
            y,
            w,
            h,
            9,
            if primary {
                if hover { 0x006a4b } else { 0x00836b }
            } else if hover {
                t.tint
            } else if self.pairing_layout {
                t.dim
            } else {
                t.bg
            },
        );
        self.center(
            x,
            y,
            w,
            h,
            s,
            if self.pairing_layout { 14 } else { 12 },
            true,
            if primary { 0xffffff } else { t.fg },
        );
        self.hit(x, y, w, h, a)
    }
    #[cfg(feature = "pairing")]
    pub fn pair_icons(&mut self) {
        let t = self.theme;
        for (x, page) in [(266, ToPhone), (309, FromPhone)] {
            let a = Go(page);
            let (bg, ink) = if self.hover == Some(a) {
                (t.accent, t.bg)
            } else {
                (t.tint, t.accent)
            };
            self.fill(x, 54, 36, 32, 9, bg);
            self.hit(x, 54, 36, 32, a);
            if page == ToPhone {
                // Three finder patterns and a short data motif, not a scannable code.
                let l = x + 7;
                let y = 59;
                for (dx, dy) in [(0, 0), (12, 0), (0, 12)] {
                    self.fill(l + dx, y + dy, 9, 9, 0, ink);
                    self.fill(l + dx + 2, y + dy + 2, 5, 5, 0, bg);
                    self.fill(l + dx + 3, y + dy + 3, 3, 3, 0, ink);
                }
                for (dx, dy, w, h) in [
                    (12, 12, 3, 3),
                    (18, 12, 3, 6),
                    (15, 15, 3, 3),
                    (12, 18, 3, 3),
                    (18, 19, 3, 2),
                ] {
                    self.fill(l + dx, y + dy, w, h, 0, ink);
                }
            } else {
                if !cfg!(any(
                    feature = "lab",
                    feature = "simulation",
                    feature = "scan"
                )) {
                    // Inbound arrow landing in the desktop tray.
                    let x = x - 2;
                    let y = 51;
                    self.fill(x + 19, y + 8, 2, 14, 0, ink);
                    for d in 0..7 {
                        self.fill(x + 18 - d, y + 20 - d, 2, 2, 0, ink);
                        self.fill(x + 20 + d, y + 20 - d, 2, 2, 0, ink);
                    }
                    self.fill(x + 9, y + 22, 2, 7, 0, ink);
                    self.fill(x + 29, y + 22, 2, 7, 0, ink);
                    self.fill(x + 9, y + 27, 22, 2, 0, ink);
                    continue;
                }
                // Phone keypad with the zero key centered in its own row.
                for row in 0..4 {
                    for col in 0..3 {
                        if row < 3 || col == 1 {
                            self.fill(x + 9 + col * 7, 59 + row * 6, 4, 4, 2, ink);
                        }
                    }
                }
            }
        }
    }
    pub fn line(&self, y: i32) {
        if self.pairing_layout {
            self.fill(20, y, 364, 1, 0, self.theme.line)
        } else {
            self.fill(28, y, W - 56, 1, 0, self.theme.line)
        }
    }
    pub fn logo(&self, x: i32, y: i32) {
        self.brand(x, y, 32)
    }
    pub fn brand(&self, x: i32, y: i32, size: i32) {
        let side = self.p(size);
        unsafe {
            DrawIconEx(
                self.dc,
                self.p(x),
                self.p(y),
                brand_icon(2, side),
                side,
                side,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
}
