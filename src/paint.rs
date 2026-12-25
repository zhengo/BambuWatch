use super::*;
pub const W: i32 = 404;
pub const H: i32 = 532;
pub type Color = u32;
pub fn bgr(c: Color) -> u32 {
    (c & 255) << 16 | (c & 0xff00) | c >> 16
}
#[derive(Clone, Copy)]
pub struct Theme {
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
                bg: 0x1d2125,
                fg: 0xf5f7f8,
                sub: 0xaebbc4,
                line: 0x343b41,
                tint: 0x173e36,
                accent: 0x57d7a3,
                warn: 0xffbd54,
                red: 0xff8980,
                dim: 0x292f35,
                blue: 0x7cb4ff,
            }
        } else {
            Self {
                bg: 0xffffff,
                fg: 0x142327,
                sub: 0x5b6c73,
                line: 0xe2e8e8,
                tint: 0xe3f6ed,
                accent: 0x007856,
                warn: 0xb06504,
                red: 0xc23f38,
                dim: 0xf3f6f7,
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
            hits: vec![],
            hover,
            fonts: Default::default(),
        }
    }
    pub fn p(&self, v: i32) -> i32 {
        scaled(v, self.dpi)
    }
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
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
            let px = self.p(size);
            let f = self
                .fonts
                .entry((px, bold, glyph))
                .or_insert_with(|| font(px, bold, glyph));
            let old = SelectObject(self.dc, *f);
            SetTextColor(self.dc, bgr(color));
            let mut rect = self.rect(x, y, w, h);
            DrawTextW(
                self.dc,
                wide(s).as_ptr(),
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
            7,
            if primary {
                if hover { 0x006a4b } else { 0x00855c }
            } else if hover {
                t.tint
            } else {
                t.dim
            },
        );
        self.center(
            x,
            y,
            w,
            h,
            s,
            13,
            true,
            if primary { 0xffffff } else { t.fg },
        );
        self.hit(x, y, w, h, a)
    }
    pub fn line(&self, y: i32) {
        self.fill(20, y, W - 40, 1, 0, self.theme.line)
    }
    pub fn logo(&self, x: i32, y: i32) {
        self.fill(x, y, 32, 32, 8, 0x00855c);
        self.fill(x + 6, y + 6, 20, 20, 3, 0xffffff);
        self.fill(x + 9, y + 9, 14, 14, 1, 0x00855c);
        self.fill(x + 13, y + 8, 6, 6, 1, 0xffffff);
        self.fill(x + 15, y + 13, 2, 3, 1, 0xffffff);
        self.fill(x + 12, y + 19, 8, 4, 1, 0xffffff);
    }
}
