//! Drawing. Everything is painted by the CPU into one bitmap; glyphs come from DirectWrite and are kept.
//! Nothing touches the GPU, and nothing is painted unless something changed.

use crate::theme::{BOLD, Color, ITALIC, over};
use std::{collections::HashMap, rc::Rc};
use windows::{
    Win32::{
        Foundation::{GENERIC_READ, RECT},
        Graphics::{
            DirectWrite::*,
            Gdi::*,
            Imaging::*,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{HSTRING, Interface, PCWSTR, implement, w},
};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn and(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect { x, y, w: (self.right().min(o.right()) - x).max(0), h: (self.bottom().min(o.bottom()) - y).max(0) }
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect { x: self.x + d, y: self.y + d, w: self.w - 2 * d, h: self.h - 2 * d }
    }
    /// Takes a strip off the top and returns it.
    pub fn cut_top(&mut self, h: i32) -> Rect {
        let h = h.min(self.h).max(0);
        let r = Rect { h, ..*self };
        self.y += h;
        self.h -= h;
        r
    }
    pub fn cut_bottom(&mut self, h: i32) -> Rect {
        let h = h.min(self.h).max(0);
        self.h -= h;
        Rect { y: self.y + self.h, h, ..*self }
    }
    pub fn cut_left(&mut self, w: i32) -> Rect {
        let w = w.min(self.w).max(0);
        let r = Rect { w, ..*self };
        self.x += w;
        self.w -= w;
        r
    }
    pub fn cut_right(&mut self, w: i32) -> Rect {
        let w = w.min(self.w).max(0);
        self.w -= w;
        Rect { x: self.x + self.w, w, ..*self }
    }
}

/// Which font family to draw with.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Family {
    Ui,
    Mono,
    /// VS Code's own icons.
    Icons,
    /// The font of the file icon theme.
    Files,
}

struct Glyph {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    /// Red, green and blue coverage of each pixel.
    data: Box<[u8]>,
}

#[derive(Clone, Copy)]
struct Mapped {
    face: u16,
    glyph: u16,
    /// Width in ems.
    advance: f32,
}

pub struct Picture {
    pub w: i32,
    pub h: i32,
    /// Premultiplied 0xAARRGGBB.
    pub px: Vec<u32>,
}

pub struct Gfx {
    factory: IDWriteFactory5,
    memory_fonts: IDWriteInMemoryFontFileLoader,
    fallback: IDWriteFontFallback,
    faces: Vec<IDWriteFontFace>,
    /// Family and font style to face index.
    named: HashMap<(Family, u8), u16>,
    pub ui_name: String,
    pub mono_name: String,
    chars: HashMap<(Family, u8, char), Mapped>,
    glyphs: HashMap<(u16, u16, u16, u8), Option<Glyph>>,
    dc: HDC,
    bitmap: HBITMAP,
    px: *mut u32,
    pub w: i32,
    pub h: i32,
    clip: Rect,
    pictures: HashMap<(String, i32), Option<Rc<Picture>>>,
    /// Makes light text on dark as strong as DirectWrite does.
    lut: [[u8; 256]; 2],
}

#[implement(IDWriteTextAnalysisSource)]
struct OneChar {
    text: Vec<u16>,
}

impl IDWriteTextAnalysisSource_Impl for OneChar_Impl {
    fn GetTextAtPosition(&self, pos: u32, text: *mut *mut u16, len: *mut u32) -> windows::core::Result<()> {
        let rest = self.text.get(pos as usize..).unwrap_or(&[]);
        unsafe {
            *text = if rest.is_empty() { std::ptr::null_mut() } else { rest.as_ptr() as *mut u16 };
            *len = rest.len() as u32;
        }
        Ok(())
    }
    fn GetTextBeforePosition(&self, _: u32, text: *mut *mut u16, len: *mut u32) -> windows::core::Result<()> {
        unsafe {
            *text = std::ptr::null_mut();
            *len = 0;
        }
        Ok(())
    }
    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }
    fn GetLocaleName(&self, _: u32, len: *mut u32, name: *mut *mut u16) -> windows::core::Result<()> {
        unsafe {
            *len = self.text.len() as u32;
            *name = w!("en-us").0 as *mut u16;
        }
        Ok(())
    }
    fn GetNumberSubstitution(&self, _: u32, len: *mut u32, sub: windows::core::OutRef<'_, IDWriteNumberSubstitution>) -> windows::core::Result<()> {
        unsafe { *len = self.text.len() as u32 };
        sub.write(None)
    }
}

impl Gfx {
    pub fn new() -> windows::core::Result<Gfx> {
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let memory_fonts = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&memory_fonts)?;
            let fallback = factory.GetSystemFontFallback()?;
            let curve = |g: f32| std::array::from_fn(|i| ((i as f32 / 255.0).powf(g) * 255.0).round() as u8);
            Ok(Gfx {
                factory,
                memory_fonts,
                fallback,
                faces: vec![],
                named: HashMap::new(),
                ui_name: "Segoe UI".into(),
                mono_name: "Consolas".into(),
                chars: HashMap::new(),
                glyphs: HashMap::new(),
                dc: CreateCompatibleDC(None),
                bitmap: HBITMAP::default(),
                px: std::ptr::null_mut(),
                w: 0,
                h: 0,
                clip: Rect::default(),
                pictures: HashMap::new(),
                lut: [curve(0.8), curve(0.92)],
            })
        }
    }

    /// Sets the text fonts. The names may be lists as in CSS; the first installed one is used.
    pub fn set_fonts(&mut self, ui: &str, mono: &str) {
        let pick = |list: &str, last: &str| {
            let found = list.split(',').map(|n| n.trim().trim_matches(['\'', '"'])).find(|n| self.installed(n));
            found.unwrap_or(last).to_string()
        };
        (self.ui_name, self.mono_name) = (pick(ui, "Segoe UI"), pick(mono, "Consolas"));
        self.named.retain(|k, _| matches!(k.0, Family::Icons | Family::Files));
        self.chars.clear();
        self.glyphs.clear();
    }

    fn installed(&self, name: &str) -> bool {
        unsafe {
            let mut fonts = None;
            let (mut i, mut yes) = (0, Default::default());
            self.factory.GetSystemFontCollection(false, &mut fonts, false).is_ok()
                && fonts.is_some_and(|f| f.cast::<IDWriteFontCollection>().is_ok_and(|f| f.FindFamilyName(&HSTRING::from(name), &mut i, &mut yes).is_ok()))
                && yes.as_bool()
        }
    }

    /// Uses font data (TTF or WOFF) for an icon family.
    pub fn load_font(&mut self, family: Family, data: &[u8]) -> Option<()> {
        let unpacked;
        let data = if data.starts_with(b"wOFF") {
            unpacked = unwoff(data)?;
            &unpacked[..]
        } else {
            data
        };
        let face = unsafe {
            let file = self.memory_fonts.CreateInMemoryFontFileReference(&self.factory, data.as_ptr() as _, data.len() as u32, None).ok()?;
            let (mut ok, mut kind, mut face, mut n) = (Default::default(), Default::default(), Default::default(), 0);
            file.Analyze(&mut ok, &mut kind, Some(&mut face), &mut n).ok()?;
            self.factory.CreateFontFace(face, &[Some(file)], 0, DWRITE_FONT_SIMULATIONS_NONE).ok()?
        };
        self.faces.push(face);
        self.named.insert((family, 0), self.faces.len() as u16 - 1);
        self.chars.retain(|k, _| k.0 != family);
        Some(())
    }

    fn face(&mut self, family: Family, style: u8) -> u16 {
        let style = if matches!(family, Family::Icons | Family::Files) { 0 } else { style & (BOLD | ITALIC) };
        if let Some(i) = self.named.get(&(family, style)) {
            return *i;
        }
        let name = if family == Family::Mono { &self.mono_name } else { &self.ui_name };
        let face = unsafe { self.system_face(name, style) };
        let i = match face {
            Some(f) => {
                self.faces.push(f);
                self.faces.len() as u16 - 1
            }
            None => 0,
        };
        self.named.insert((family, style), i);
        i
    }

    unsafe fn system_face(&self, name: &str, style: u8) -> Option<IDWriteFontFace> {
        unsafe {
            let mut fonts = None;
            self.factory.GetSystemFontCollection(false, &mut fonts, false).ok()?;
            let fonts: IDWriteFontCollection = fonts?.cast().ok()?;
            let (mut i, mut yes) = (0, Default::default());
            fonts.FindFamilyName(&HSTRING::from(name), &mut i, &mut yes).ok()?;
            let family = fonts.GetFontFamily(if yes.as_bool() { i } else { 0 }).ok()?;
            let weight = if style & BOLD != 0 { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let slant = if style & ITALIC != 0 { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
            family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, slant).ok()?.CreateFontFace().ok()
        }
    }

    fn lookup(&self, face: u16, c: char) -> Option<Mapped> {
        let f = self.faces.get(face as usize)?;
        let (mut glyph, mut m) = (0u16, DWRITE_FONT_METRICS::default());
        let mut g = DWRITE_GLYPH_METRICS::default();
        unsafe {
            f.GetGlyphIndices(&(c as u32), 1, &mut glyph).ok()?;
            f.GetMetrics(&mut m);
            f.GetDesignGlyphMetrics(&glyph, 1, &mut g, false).ok()?;
        }
        (glyph != 0).then_some(Mapped { face, glyph, advance: g.advanceWidth as f32 / m.designUnitsPerEm as f32 })
    }

    fn map(&mut self, family: Family, style: u8, c: char) -> Mapped {
        let style = style & (BOLD | ITALIC);
        if let Some(m) = self.chars.get(&(family, style, c)) {
            return *m;
        }
        let face = self.face(family, style);
        let found = self.lookup(face, c).or_else(|| {
            if matches!(family, Family::Icons | Family::Files) {
                return None;
            }
            let mut buf = [0; 2];
            let source: IDWriteTextAnalysisSource = OneChar { text: c.encode_utf16(&mut buf).to_vec() }.into();
            let (mut len, mut font, mut scale) = (0, None, 1.0);
            let name = HSTRING::from(if family == Family::Mono { &self.mono_name } else { &self.ui_name });
            unsafe {
                self.fallback.MapCharacters(&source, 0, c.len_utf16() as u32, None, PCWSTR(name.as_ptr()), DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, &mut len, &mut font, &mut scale).ok()?;
                let f = font?.CreateFontFace().ok()?;
                let same = self.faces.iter().position(|x| x == &f);
                let i = same.unwrap_or_else(|| {
                    self.faces.push(f);
                    self.faces.len() - 1
                });
                self.lookup(i as u16, c)
            }
        });
        let m = found.unwrap_or(Mapped { face, glyph: 0, advance: 0.5 });
        self.chars.insert((family, style, c), m);
        m
    }

    /// Distance from the top of a line to its base line, and the natural height of a line.
    pub fn metrics(&mut self, family: Family, size: f32) -> (f32, f32) {
        let i = self.face(family, 0);
        let mut m = DWRITE_FONT_METRICS::default();
        if let Some(f) = self.faces.get(i as usize) {
            unsafe { f.GetMetrics(&mut m) };
        }
        let em = size / m.designUnitsPerEm.max(1) as f32;
        (m.ascent as f32 * em, (m.ascent + m.descent) as f32 * em)
    }

    pub fn advance(&mut self, family: Family, size: f32, c: char) -> f32 {
        self.map(family, 0, c).advance * size
    }

    pub fn measure(&mut self, family: Family, style: u8, size: f32, text: &str) -> i32 {
        text.chars().map(|c| self.map(family, style, c).advance * size).sum::<f32>().ceil() as i32
    }

    // --- the bitmap ---

    pub fn resize(&mut self, w: i32, h: i32) {
        if (w, h) == (self.w, self.h) || w <= 0 || h <= 0 {
            return;
        }
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let Ok(b) = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
            SelectObject(self.dc, b.into());
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            (self.bitmap, self.px, self.w, self.h) = (b, bits as *mut u32, w, h);
        }
        self.clip = rect(0, 0, w, h);
    }

    pub fn present(&self, to: HDC, r: RECT) {
        unsafe {
            let _ = GdiFlush();
            let _ = BitBlt(to, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(self.dc), r.left, r.top, SRCCOPY);
        }
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    /// Limits drawing to `r` and returns the old limit. Never grows beyond the old one.
    pub fn push_clip(&mut self, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = old.and(&r);
        old
    }

    pub fn set_clip(&mut self, r: Rect) {
        self.clip = r.and(&rect(0, 0, self.w, self.h));
    }

    fn row(&mut self, y: i32, x: i32, w: i32) -> &mut [u32] {
        debug_assert!(x >= 0 && y >= 0 && x + w <= self.w && y < self.h);
        // SAFETY: callers pass places inside the clip, which is always inside the bitmap.
        unsafe { std::slice::from_raw_parts_mut(self.px.add((y * self.w + x) as usize), w as usize) }
    }

    pub fn fill(&mut self, r: Rect, c: Color) {
        let r = r.and(&self.clip);
        if c >> 24 == 0 || r.w <= 0 {
            return;
        }
        for y in r.y..r.bottom() {
            let row = self.row(y, r.x, r.w);
            if c >> 24 == 255 {
                row.fill(c);
            } else {
                // Neighbours are mostly equal, so the last result can be used again.
                let (mut from, mut to) = (0, over(c, 0xff000000));
                for p in row {
                    if *p & 0xffffff != from {
                        from = *p & 0xffffff;
                        to = over(c, *p);
                    }
                    *p = to;
                }
            }
        }
    }

    pub fn frame(&mut self, r: Rect, c: Color) {
        self.fill(rect(r.x, r.y, r.w, 1), c);
        self.fill(rect(r.x, r.bottom() - 1, r.w, 1), c);
        self.fill(rect(r.x, r.y + 1, 1, r.h - 2), c);
        self.fill(rect(r.right() - 1, r.y + 1, 1, r.h - 2), c);
    }

    /// A filled box with round corners.
    pub fn round(&mut self, r: Rect, radius: i32, c: Color) {
        let rad = radius.min(r.w / 2).min(r.h / 2);
        if rad <= 0 {
            return self.fill(r, c);
        }
        self.fill(rect(r.x, r.y + rad, r.w, r.h - 2 * rad), c);
        for i in 0..rad {
            let dy = rad as f32 - i as f32 - 0.5;
            let dx = rad as f32 - ((rad * rad) as f32 - dy * dy).max(0.0).sqrt();
            let whole = dx.ceil() as i32;
            let edge = ((c >> 24) as f32 * (whole as f32 - dx)) as u32;
            for y in [r.y + i, r.bottom() - 1 - i] {
                self.fill(rect(r.x + whole, y, r.w - 2 * whole, 1), c);
                self.fill(rect(r.x + whole - 1, y, 1, 1), c & 0xffffff | edge << 24);
                self.fill(rect(r.right() - whole, y, 1, 1), c & 0xffffff | edge << 24);
            }
        }
    }

    pub fn round_frame(&mut self, r: Rect, radius: i32, border: Color, inside: Color) {
        if border >> 24 == 0 {
            return self.round(r, radius, inside);
        }
        self.round(r, radius, border);
        self.round(r.inset(1), radius - 1, inside);
    }

    /// A soft dark edge around things that float.
    pub fn shadow(&mut self, r: Rect, c: Color) {
        let a = c >> 24;
        for i in 1..=6 {
            let c = c & 0xffffff | (a * (7 - i) as u32 / 14) << 24;
            let o = r.inset(-i);
            self.fill(rect(o.x, o.y + i, 1, o.h - i), c);
            self.fill(rect(o.right() - 1, o.y + i, 1, o.h - i), c);
            self.fill(rect(o.x + 1, o.bottom() - 1, o.w - 2, 1), c);
        }
    }

    /// The wavy line under a problem.
    pub fn squiggle(&mut self, x: i32, y: i32, w: i32, c: Color, scale: i32) {
        let s = scale.max(1);
        for i in 0..w / s {
            let up = [0, 1, 2, 1][(i % 4) as usize];
            self.fill(rect(x + i * s, y + (2 - up) * s, s, s), c);
        }
    }

    pub fn is_visible(&self, r: Rect) -> bool {
        let r = r.and(&self.clip);
        r.w > 0 && r.h > 0
    }

    pub fn char(&mut self, family: Family, style: u8, size: f32, x: f32, base: i32, c: char, color: Color) -> f32 {
        let m = self.map(family, style, c);
        let adv = m.advance * size;
        if c == ' ' || c == '\t' || c == '\r' {
            return adv;
        }
        let whole = x.floor();
        if whole as i32 > self.clip.right() || whole as i32 + size as i32 * 2 < self.clip.x {
            return adv;
        }
        let sub = ((x - whole) * 4.0) as u8;
        let key = (m.face, m.glyph, (size * 4.0) as u16, sub);
        if !self.glyphs.contains_key(&key) {
            if self.glyphs.len() > 6000 {
                self.glyphs.clear();
            }
            let g = unsafe { self.rasterize(m, size, sub as f32 / 4.0) };
            self.glyphs.insert(key, g);
        }
        let Some(Some(g)) = self.glyphs.get(&key) else { return adv };
        let to = rect(whole as i32 + g.x, base + g.y, g.w, g.h);
        let vis = to.and(&self.clip);
        if vis.w <= 0 || vis.h <= 0 {
            return adv;
        }
        let light = (color >> 16 & 255) * 3 + (color >> 8 & 255) * 6 + (color & 255) > 1280;
        let lut = &self.lut[!light as usize];
        let (cr, cg, cb, ca) = ((color >> 16 & 255) as i32, (color >> 8 & 255) as i32, (color & 255) as i32, (color >> 24) as i32);
        for y in vis.y..vis.bottom() {
            let from = (((y - to.y) * g.w + vis.x - to.x) * 3) as usize;
            let src = &g.data[from..from + vis.w as usize * 3];
            // SAFETY: `vis` is inside the clip, so inside the bitmap; `g` borrows another field.
            let dst = unsafe { std::slice::from_raw_parts_mut(self.px.add((y * self.w + vis.x) as usize), vis.w as usize) };
            for (p, a) in dst.iter_mut().zip(src.chunks_exact(3)) {
                if a == [0, 0, 0] {
                    continue;
                }
                let mix = |s: i32, to: i32, a: u8| {
                    let from = (*p >> s & 255) as i32;
                    let a = lut[a as usize] as i32 * ca / 255;
                    ((from + ((to - from) * a + 127 * (to - from).signum()) / 255) as u32) << s
                };
                *p = 0xff000000 | mix(16, cr, a[0]) | mix(8, cg, a[1]) | mix(0, cb, a[2]);
            }
        }
        adv
    }

    unsafe fn rasterize(&self, m: Mapped, size: f32, sub: f32) -> Option<Glyph> {
        unsafe {
            let face = self.faces.get(m.face as usize)?;
            let (glyph, advance, offset) = (m.glyph, 0f32, DWRITE_GLYPH_OFFSET { advanceOffset: sub, ascenderOffset: 0.0 });
            let run = DWRITE_GLYPH_RUN { fontFace: std::mem::ManuallyDrop::new(Some(face.clone())), fontEmSize: size, glyphCount: 1, glyphIndices: &glyph, glyphAdvances: &advance, glyphOffsets: &offset, isSideways: false.into(), bidiLevel: 0 };
            let analysis = self.factory.cast::<IDWriteFactory>().ok()?.CreateGlyphRunAnalysis(&run, 1.0, None, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL, 0.0, 0.0);
            drop(std::mem::ManuallyDrop::into_inner(run.fontFace));
            let analysis = analysis.ok()?;
            let b = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1).ok()?;
            let (w, h) = (b.right - b.left, b.bottom - b.top);
            if w <= 0 || h <= 0 {
                return None;
            }
            let mut data = vec![0u8; (w * h * 3) as usize];
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &b, &mut data).ok()?;
            Some(Glyph { x: b.left, y: b.top, w, h, data: data.into() })
        }
    }

    /// Draws text with its base line at `base` and returns where it ended.
    pub fn text_at(&mut self, family: Family, style: u8, size: f32, x: i32, base: i32, text: &str, color: Color) -> i32 {
        let mut at = x as f32;
        for c in text.chars() {
            at += self.char(family, style, size, at, base, c, color);
            if at as i32 > self.clip.right() {
                break;
            }
        }
        at.ceil() as i32
    }

    /// Draws one line of text centred in the height of `r`, cut with "…" where it does not fit.
    pub fn text_in(&mut self, family: Family, style: u8, size: f32, r: Rect, text: &str, color: Color) -> i32 {
        let (asc, height) = self.metrics(family, size);
        let base = (r.y as f32 + (r.h as f32 - height) / 2.0 + asc).round() as i32;
        if r.y >= self.clip.bottom() || r.bottom() <= self.clip.y {
            return r.x;
        }
        if self.measure(family, style, size, text) <= r.w {
            return self.text_at(family, style, size, r.x, base, text, color);
        }
        let room = r.w as f32 - self.advance(family, size, '…');
        let mut at = 0.0;
        for c in text.chars() {
            let next = at + self.map(family, style, c).advance * size;
            if next > room {
                break;
            }
            self.char(family, style, size, r.x as f32 + at, base, c, color);
            at = next;
        }
        at += self.char(family, style, size, r.x as f32 + at, base, '…', color);
        r.x + at.ceil() as i32
    }

    /// One icon centred in `r`.
    pub fn icon(&mut self, family: Family, size: f32, r: Rect, code: u32, color: Color) {
        let Some(c) = char::from_u32(code) else { return };
        let w = self.advance(family, size, c);
        let (asc, height) = self.metrics(family, size);
        let base = (r.y as f32 + (r.h as f32 - height) / 2.0 + asc).round() as i32;
        self.char(family, 0, size, (r.x as f32 + (r.w as f32 - w) / 2.0).round(), base, c, color);
    }

    // --- pictures ---

    /// An icon file (SVG or bitmap) at `size` pixels, kept for next time.
    pub fn picture(&mut self, path: &str, size: i32) -> Option<Rc<Picture>> {
        let key = (path.to_string(), size);
        if let Some(p) = self.pictures.get(&key) {
            return p.clone();
        }
        let data = crate::ext::read(path);
        let p = data.and_then(|d| if path.ends_with(".svg") { svg(&d, size) } else { bitmap(&d, size, size) }).map(Rc::new);
        if self.pictures.len() > 500 {
            self.pictures.clear();
        }
        self.pictures.insert(key, p.clone());
        p
    }

    pub fn draw(&mut self, p: &Picture, x: i32, y: i32) {
        let vis = rect(x, y, p.w, p.h).and(&self.clip);
        if vis.w <= 0 {
            return;
        }
        for row in vis.y..vis.bottom() {
            let from = ((row - y) * p.w + vis.x - x) as usize;
            let src = &p.px[from..from + vis.w as usize];
            for (d, s) in self.row(row, vis.x, vis.w).iter_mut().zip(src) {
                let keep = 255 - (s >> 24);
                if keep == 0 {
                    *d = *s;
                } else if keep < 255 {
                    let m = |sh: u32| ((s >> sh & 255) + ((*d >> sh & 255) * keep + 127) / 255).min(255) << sh;
                    *d = 0xff000000 | m(16) | m(8) | m(0);
                }
            }
        }
    }

    /// Writes the bitmap as a PPM picture, for tests.
    pub fn save_ppm(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        // SAFETY: the bitmap has w * h pixels.
        let px = unsafe { std::slice::from_raw_parts(self.px, (self.w * self.h) as usize) };
        out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(path, out)
    }
}

pub fn svg(data: &[u8], size: i32) -> Option<Picture> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let s = size as f32 / tree.size().width().max(tree.size().height());
    let (dx, dy) = ((size as f32 - tree.size().width() * s) / 2.0, (size as f32 - tree.size().height() * s) / 2.0);
    let mut map = tiny_skia::Pixmap::new(size as u32, size as u32)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s).post_translate(dx, dy), &mut map.as_mut());
    let px = map.data().chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
    Some(Picture { w: size, h: size, px })
}

/// Decodes any format Windows knows, no bigger than `max_w` × `max_h`.
pub fn bitmap(data: &[u8], max_w: i32, max_h: i32) -> Option<Picture> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(data).ok()?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        scale(&wic, &frame, max_w, max_h)
    }
}

/// The same from a file, together with the picture's own size.
pub fn bitmap_file(path: &std::path::Path, max_w: i32, max_h: i32) -> Option<(Picture, (u32, u32))> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let mut size = (0, 0);
        frame.GetSize(&mut size.0, &mut size.1).ok()?;
        Some((scale(&wic, &frame, max_w, max_h)?, size))
    }
}

unsafe fn scale(wic: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, max_w: i32, max_h: i32) -> Option<Picture> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let s = (max_w as f32 / w.max(1) as f32).min(max_h as f32 / h.max(1) as f32).min(1.0);
        let (tw, th) = (((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1));
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u32; (tw * th) as usize];
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        conv.CopyPixels(std::ptr::null(), tw * 4, bytes).ok()?;
        Some(Picture { w: tw as i32, h: th as i32, px })
    }
}

/// Turns a WOFF 1 font into a plain TrueType one.
fn unwoff(d: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |i: usize| Some(u16::from_be_bytes(d.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    let n = u16_at(12)? as usize;
    let mut out = d.get(4..8)?.to_vec();
    out.extend((n as u16).to_be_bytes());
    let log = (n as u16).checked_ilog2()?;
    for v in [16 << log, log as u16, (n as u16) * 16 - (16 << log)] {
        out.extend((v as u16).to_be_bytes());
    }
    let mut body = vec![];
    for i in 0..n {
        let e = 44 + i * 20;
        let (at, packed, len) = (u32_at(e + 4)?, u32_at(e + 8)?, u32_at(e + 12)?);
        let raw = d.get(at..at + packed)?;
        out.extend(d.get(e..e + 4)?);
        out.extend(d.get(e + 16..e + 20)?);
        out.extend(((12 + n * 16 + body.len()) as u32).to_be_bytes());
        out.extend((len as u32).to_be_bytes());
        if packed < len { body.extend(miniz_oxide::inflate::decompress_to_vec_zlib(raw).ok()?) } else { body.extend(raw) }
        body.resize(body.len().next_multiple_of(4), 0);
    }
    out.extend(body);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_outside_is_harmless() {
        let mut g = Gfx::new().unwrap();
        g.resize(100, 60);
        let p = Picture { w: 21, h: 21, px: vec![0xff112233; 441] };
        for clip in [rect(0, 0, 100, 60), rect(40, 20, 10, 10), rect(90, 50, 0, 0), rect(-50, -50, 20, 20)] {
            g.set_clip(clip);
            for x in (-60..160).step_by(7) {
                for y in (-60..120).step_by(7) {
                    g.draw(&p, x, y);
                    g.fill(rect(x, y, 30, 30), 0x80ff0000);
                    g.round(rect(x, y, 30, 30), 5, 0xff00ff00);
                    g.shadow(rect(x, y, 30, 30), 0xff000000);
                    g.squiggle(x, y, 30, 0xffff0000, 1);
                    g.char(Family::Ui, 0, 18.0, x as f32 + 0.3, y, 'W', 0xffffffff);
                }
            }
        }
    }
}
