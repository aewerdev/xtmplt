//! Экранный буфер ячеек — общий результат рендера для терминала и для HTML.

use crate::color::{theme, Rgb};
use unicode_width::UnicodeWidthChar;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const DIM: u8 = 8;
pub const STRIKE: u8 = 16;

/// Символ-продолжение для второй половины широкого символа.
pub const CONT: char = '\0';

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub attr: u8,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            fg: theme::FG,
            bg: theme::BG,
            attr: 0,
        }
    }
}

/// Стиль записи ячейки. `None` в fg/bg — сохранить то, что уже лежит в буфере.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CellStyle {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub attr: u8,
}

impl CellStyle {
    pub fn fg(c: Rgb) -> Self {
        CellStyle {
            fg: Some(c),
            bg: None,
            attr: 0,
        }
    }
    pub fn fgbg(f: Rgb, b: Rgb) -> Self {
        CellStyle {
            fg: Some(f),
            bg: Some(b),
            attr: 0,
        }
    }
    pub fn bold(mut self) -> Self {
        self.attr |= BOLD;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn shift(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// Информация для попадания мышью: какой узел и (опционально) какая его часть.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub node: usize,
    pub data: u32,
}

pub struct Buffer {
    pub w: i32,
    pub h: i32,
    pub cells: Vec<Cell>,
    pub hits: Vec<Option<Hit>>,
}

pub fn char_width(c: char) -> i32 {
    if c == CONT {
        return 0;
    }
    c.width().unwrap_or(0).min(2) as i32
}

pub fn str_width(s: &str) -> i32 {
    s.chars().map(char_width).sum()
}

impl Buffer {
    pub fn new(w: i32, h: i32) -> Self {
        let n = (w.max(0) * h.max(0)) as usize;
        Buffer {
            w,
            h,
            cells: vec![Cell::default(); n],
            hits: vec![None; n],
        }
    }

    pub fn full(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            None
        } else {
            Some((y * self.w + x) as usize)
        }
    }

    pub fn get(&self, x: i32, y: i32) -> Option<&Cell> {
        self.idx(x, y).map(|i| &self.cells[i])
    }

    pub fn clear(&mut self, bg: Rgb) {
        for c in &mut self.cells {
            *c = Cell {
                ch: ' ',
                fg: theme::FG,
                bg,
                attr: 0,
            };
        }
        for h in &mut self.hits {
            *h = None;
        }
    }

    /// Записать символ. Возвращает ширину символа.
    pub fn put(&mut self, clip: &Rect, x: i32, y: i32, ch: char, st: &CellStyle) -> i32 {
        let w = char_width(ch).max(1);
        if !clip.contains(x, y) || (w == 2 && !clip.contains(x + 1, y)) {
            return w;
        }
        let Some(i) = self.idx(x, y) else { return w };
        // Если пишем поверх второй половины широкого символа — стираем первую.
        if self.cells[i].ch == CONT && x > 0 {
            self.cells[i - 1].ch = ' ';
        }
        let c = &mut self.cells[i];
        c.ch = ch;
        if let Some(f) = st.fg {
            c.fg = f;
        }
        if let Some(b) = st.bg {
            c.bg = b;
        }
        c.attr = st.attr;
        if w == 2 {
            if let Some(j) = self.idx(x + 1, y) {
                let bg = self.cells[i].bg;
                let fg = self.cells[i].fg;
                self.cells[j] = Cell {
                    ch: CONT,
                    fg,
                    bg,
                    attr: st.attr,
                };
            }
        }
        w
    }

    /// Изменить только цвета/атрибуты ячейки, не трогая символ.
    pub fn tint(&mut self, clip: &Rect, x: i32, y: i32, st: &CellStyle) {
        if !clip.contains(x, y) {
            return;
        }
        if let Some(i) = self.idx(x, y) {
            let c = &mut self.cells[i];
            if let Some(f) = st.fg {
                c.fg = f;
            }
            if let Some(b) = st.bg {
                c.bg = b;
            }
            c.attr |= st.attr;
        }
    }

    pub fn put_str(&mut self, clip: &Rect, x: i32, y: i32, s: &str, st: &CellStyle) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            let ch = if ch == '\u{a0}' || ch == '\t' {
                ' '
            } else {
                ch
            };
            cx += self.put(clip, cx, y, ch, st);
        }
        cx - x
    }

    pub fn fill(&mut self, clip: &Rect, r: Rect, ch: char, st: &CellStyle) {
        let r = r.intersect(clip);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                self.put(clip, x, y, ch, st);
            }
        }
    }

    pub fn fill_bg(&mut self, clip: &Rect, r: Rect, bg: Rgb) {
        self.fill(
            clip,
            r,
            ' ',
            &CellStyle {
                fg: None,
                bg: Some(bg),
                attr: 0,
            },
        );
    }

    pub fn set_hit(&mut self, clip: &Rect, r: Rect, hit: Hit) {
        let r = r.intersect(clip);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                if let Some(i) = self.idx(x, y) {
                    self.hits[i] = Some(hit);
                }
            }
        }
    }

    pub fn hit_at(&self, x: i32, y: i32) -> Option<Hit> {
        self.idx(x, y).and_then(|i| self.hits[i])
    }
}

/// Стили рамок.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BorderKind {
    None,
    Single,
    Double,
    Round,
    Heavy,
    Ascii,
    Block,
}

impl BorderKind {
    pub fn parse(s: &str) -> BorderKind {
        match s.trim() {
            "single" | "solid" | "true" | "1" => BorderKind::Single,
            "double" => BorderKind::Double,
            "round" | "rounded" => BorderKind::Round,
            "heavy" | "thick" => BorderKind::Heavy,
            "ascii" => BorderKind::Ascii,
            "block" => BorderKind::Block,
            _ => BorderKind::None,
        }
    }
    /// [tl, tr, bl, br, h, v]
    pub fn chars(self) -> [char; 6] {
        match self {
            BorderKind::None => [' '; 6],
            BorderKind::Single => ['┌', '┐', '└', '┘', '─', '│'],
            BorderKind::Double => ['╔', '╗', '╚', '╝', '═', '║'],
            BorderKind::Round => ['╭', '╮', '╰', '╯', '─', '│'],
            BorderKind::Heavy => ['┏', '┓', '┗', '┛', '━', '┃'],
            BorderKind::Ascii => ['+', '+', '+', '+', '-', '|'],
            BorderKind::Block => ['▛', '▜', '▙', '▟', '▀', '▌'],
        }
    }
}

pub fn draw_border(buf: &mut Buffer, clip: &Rect, r: Rect, kind: BorderKind, st: &CellStyle) {
    if kind == BorderKind::None || r.w < 2 || r.h < 2 {
        return;
    }
    let [tl, tr, bl, br, h, v] = kind.chars();
    let (hb, vr) = if kind == BorderKind::Block {
        ('▄', '▐')
    } else {
        (h, v)
    };
    for x in r.x + 1..r.right() - 1 {
        buf.put(clip, x, r.y, h, st);
        buf.put(clip, x, r.bottom() - 1, hb, st);
    }
    for y in r.y + 1..r.bottom() - 1 {
        buf.put(clip, r.x, y, v, st);
        buf.put(clip, r.right() - 1, y, vr, st);
    }
    buf.put(clip, r.x, r.y, tl, st);
    buf.put(clip, r.right() - 1, r.y, tr, st);
    buf.put(clip, r.x, r.bottom() - 1, bl, st);
    buf.put(clip, r.right() - 1, r.bottom() - 1, br, st);
}
