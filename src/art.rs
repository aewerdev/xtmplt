//! Пиксельный арт в ячейках терминала: полублоки (1×2), четвертьблоки (2×2),
//! шрифт Брайля (2×4) и полные блоки (1×1). Плюс встроенный пиксельный шрифт 5×5.

use crate::buffer::{Buffer, CellStyle, Rect};
use crate::color::Rgb;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtMode {
    Full,
    Half,
    Quarter,
    Braille,
}

impl ArtMode {
    pub fn parse(s: &str) -> ArtMode {
        match s.trim() {
            "full" | "block" => ArtMode::Full,
            "quarter" | "quad" => ArtMode::Quarter,
            "braille" => ArtMode::Braille,
            _ => ArtMode::Half,
        }
    }
    /// Сколько пикселей помещается в одну ячейку (по x, по y).
    pub fn cell_px(self) -> (i32, i32) {
        match self {
            ArtMode::Full => (1, 1),
            ArtMode::Half => (1, 2),
            ArtMode::Quarter => (2, 2),
            ArtMode::Braille => (2, 4),
        }
    }
    /// Отношение ширины пикселя к высоте (ячейка ~1:2).
    pub fn px_aspect(self) -> f64 {
        let (cx, cy) = self.cell_px();
        (1.0 / cx as f64) / (2.0 / cy as f64)
    }
}

/// Пиксельный холст. `None` — прозрачный пиксель.
#[derive(Clone)]
pub struct PixCanvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<Option<Rgb>>,
}

impl PixCanvas {
    pub fn new(w: i32, h: i32) -> Self {
        let w = w.max(0);
        let h = h.max(0);
        PixCanvas {
            w,
            h,
            px: vec![None; (w * h) as usize],
        }
    }
    pub fn get(&self, x: i32, y: i32) -> Option<Rgb> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            None
        } else {
            self.px[(y * self.w + x) as usize]
        }
    }
    pub fn set(&mut self, x: i32, y: i32, c: Option<Rgb>) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c;
        }
    }
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgb) {
        let (mut x, mut y) = (x0, y0);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x, y, Some(c));
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb, fill: bool) {
        for yy in y..y + h {
            for xx in x..x + w {
                if fill || yy == y || yy == y + h - 1 || xx == x || xx == x + w - 1 {
                    self.set(xx, yy, Some(c));
                }
            }
        }
    }
    pub fn ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, c: Rgb, fill: bool) {
        let x0 = (cx - rx - 1.0).floor() as i32;
        let x1 = (cx + rx + 1.0).ceil() as i32;
        let y0 = (cy - ry - 1.0).floor() as i32;
        let y1 = (cy + ry + 1.0).ceil() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = (x as f64 + 0.5 - cx) / rx.max(0.01);
                let dy = (y as f64 + 0.5 - cy) / ry.max(0.01);
                let d = dx * dx + dy * dy;
                let inside = d <= 1.0;
                let edge = d <= 1.0 && d >= (1.0 - 1.6 / rx.min(ry).max(1.0)).powi(2);
                if (fill && inside) || (!fill && edge) {
                    self.set(x, y, Some(c));
                }
            }
        }
    }
    /// Наложить другой холст (прозрачность учитывается).
    pub fn blit(&mut self, o: &PixCanvas, ox: i32, oy: i32) {
        for y in 0..o.h {
            for x in 0..o.w {
                if let Some(c) = o.get(x, y) {
                    self.set(ox + x, oy + y, Some(c));
                }
            }
        }
    }
    pub fn scaled(&self, k: i32) -> PixCanvas {
        if k <= 1 {
            return self.clone();
        }
        let mut o = PixCanvas::new(self.w * k, self.h * k);
        for y in 0..o.h {
            for x in 0..o.w {
                o.set(x, y, self.get(x / k, y / k));
            }
        }
        o
    }
}

/// Сколько ячеек займёт холст в данном режиме.
pub fn cells_for(c: &PixCanvas, mode: ArtMode) -> (i32, i32) {
    let (cx, cy) = mode.cell_px();
    ((c.w + cx - 1) / cx, (c.h + cy - 1) / cy)
}

const QUAD: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// Растеризовать холст в буфер ячеек начиная с (x, y).
pub fn raster(c: &PixCanvas, mode: ArtMode, buf: &mut Buffer, clip: &Rect, x: i32, y: i32) {
    let (cw, ch) = cells_for(c, mode);
    for cy in 0..ch {
        for cx in 0..cw {
            let sx = x + cx;
            let sy = y + cy;
            if !clip.contains(sx, sy) {
                continue;
            }
            match mode {
                ArtMode::Full => {
                    if let Some(p) = c.get(cx, cy) {
                        buf.put(clip, sx, sy, '█', &CellStyle::fgbg(p, p));
                    }
                }
                ArtMode::Half => {
                    let t = c.get(cx, cy * 2);
                    let b = c.get(cx, cy * 2 + 1);
                    match (t, b) {
                        (None, None) => {}
                        (Some(t), None) => {
                            buf.put(clip, sx, sy, '▀', &CellStyle::fg(t));
                        }
                        (None, Some(b)) => {
                            buf.put(clip, sx, sy, '▄', &CellStyle::fg(b));
                        }
                        (Some(t), Some(b)) => {
                            if t == b {
                                buf.put(clip, sx, sy, '█', &CellStyle::fgbg(t, t));
                            } else {
                                buf.put(clip, sx, sy, '▀', &CellStyle::fgbg(t, b));
                            }
                        }
                    }
                }
                ArtMode::Quarter => {
                    let p = [
                        c.get(cx * 2, cy * 2),
                        c.get(cx * 2 + 1, cy * 2),
                        c.get(cx * 2, cy * 2 + 1),
                        c.get(cx * 2 + 1, cy * 2 + 1),
                    ];
                    quad_cell(buf, clip, sx, sy, p);
                }
                ArtMode::Braille => {
                    const BITS: [[u32; 2]; 4] =
                        [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
                    let mut bits = 0u32;
                    let mut counts: Vec<(Rgb, i32)> = vec![];
                    for dy in 0..4 {
                        for dx in 0..2 {
                            if let Some(p) = c.get(cx * 2 + dx, cy * 4 + dy) {
                                bits |= BITS[dy as usize][dx as usize];
                                match counts.iter_mut().find(|(c, _)| *c == p) {
                                    Some(e) => e.1 += 1,
                                    None => counts.push((p, 1)),
                                }
                            }
                        }
                    }
                    if bits != 0 {
                        let col = counts.iter().max_by_key(|e| e.1).map(|e| e.0).unwrap();
                        let chr = char::from_u32(0x2800 + bits).unwrap_or(' ');
                        buf.put(clip, sx, sy, chr, &CellStyle::fg(col));
                    }
                }
            }
        }
    }
}

/// Ячейка 2×2: максимум два цвета, остальные приводятся к ближайшему.
fn quad_cell(buf: &mut Buffer, clip: &Rect, x: i32, y: i32, p: [Option<Rgb>; 4]) {
    let mut counts: Vec<(Option<Rgb>, i32)> = vec![];
    for q in p {
        match counts.iter_mut().find(|(c, _)| *c == q) {
            Some(e) => e.1 += 1,
            None => counts.push((q, 1)),
        }
    }
    if counts.len() == 1 {
        if let Some(c) = counts[0].0 {
            buf.put(clip, x, y, '█', &CellStyle::fgbg(c, c));
        }
        return;
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then((a.0.is_none()).cmp(&b.0.is_none())));
    let a = counts[0].0;
    // вторым берём самый «далёкий» от первого цвет
    let b = counts[1..]
        .iter()
        .max_by_key(|(c, n)| match (a, c) {
            (Some(a), Some(c)) => Rgb::dist2(a, *c) / 64 + n * 1000,
            _ => 1_000_000 + n,
        })
        .unwrap()
        .0;
    // fg — непрозрачный цвет
    let (fgc, bgc) = if a.is_none() { (b, a) } else { (a, b) };
    let fgc = fgc.unwrap();
    let mut mask = 0usize;
    for (i, q) in p.iter().enumerate() {
        let to_fg = match (q, bgc) {
            (q, _) if *q == Some(fgc) => true,
            (q, b) if *q == b => false,
            (None, _) => false,
            (Some(q), None) => {
                let _ = q;
                true
            }
            (Some(q), Some(b)) => Rgb::dist2(*q, fgc) <= Rgb::dist2(*q, b),
        };
        if to_fg {
            mask |= 1 << i;
        }
    }
    let st = CellStyle {
        fg: Some(fgc),
        bg: bgc,
        attr: 0,
    };
    buf.put(clip, x, y, QUAD[mask], &st);
}

/// Палитра по умолчанию для `<art>` / `<sprite>`.
pub fn default_palette() -> HashMap<char, Rgb> {
    let mut m = HashMap::new();
    let defs: &[(char, u32)] = &[
        ('k', 0x000000),
        ('w', 0xffffff),
        ('r', 0xff5555),
        ('R', 0xa02828),
        ('g', 0x50fa7b),
        ('G', 0x1f8a3f),
        ('b', 0x6272ff),
        ('B', 0x2a3590),
        ('y', 0xf1fa8c),
        ('Y', 0xffd866),
        ('c', 0x8be9fd),
        ('C', 0x2ea0b8),
        ('m', 0xff79c6),
        ('o', 0xffb86c),
        ('O', 0xd9731f),
        ('p', 0xff9ecf),
        ('n', 0x8b5a2b),
        ('s', 0xa0a4b8),
        ('d', 0x44475a),
        ('D', 0x26283a),
        ('l', 0xa6e22e),
        ('v', 0xbd93f9),
        ('V', 0x6a4bc4),
        ('t', 0x2ec4b6),
    ];
    for (k, v) in defs {
        m.insert(*k, Rgb::hex(*v));
    }
    m
}

/// `palette="a=#ff0000 b=red"` поверх палитры по умолчанию.
pub fn parse_palette(s: Option<&str>) -> HashMap<char, Rgb> {
    let mut m = default_palette();
    if let Some(s) = s {
        for part in s.split_whitespace() {
            if let Some((k, v)) = part.split_once('=').or_else(|| part.split_once(':')) {
                if let (Some(k), Some(c)) = (k.chars().next(), Rgb::parse(v)) {
                    m.insert(k, c);
                }
            }
        }
    }
    m
}

/// Строки пикселей → холст. `.` и пробел — прозрачные.
pub fn pixels_from_text(lines: &[String], pal: &HashMap<char, Rgb>) -> PixCanvas {
    let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32;
    let mut c = PixCanvas::new(w, lines.len() as i32);
    for (y, l) in lines.iter().enumerate() {
        for (x, ch) in l.chars().enumerate() {
            if let Some(col) = pal.get(&ch) {
                c.set(x as i32, y as i32, Some(*col));
            }
        }
    }
    c
}

// ---------------------------------------------------------------------------
// Пиксельный шрифт 5×5 (латиница, кириллица, цифры, знаки).

const FONT: &[(char, &str)] = &[
    ('A', ".XXX. X...X XXXXX X...X X...X"),
    ('B', "XXXX. X...X XXXX. X...X XXXX."),
    ('C', ".XXXX X.... X.... X.... .XXXX"),
    ('D', "XXXX. X...X X...X X...X XXXX."),
    ('E', "XXXXX X.... XXXX. X.... XXXXX"),
    ('F', "XXXXX X.... XXXX. X.... X...."),
    ('G', ".XXXX X.... X..XX X...X .XXXX"),
    ('H', "X...X X...X XXXXX X...X X...X"),
    ('I', "XXXXX ..X.. ..X.. ..X.. XXXXX"),
    ('J', "..XXX ...X. ...X. X..X. .XX.."),
    ('K', "X...X X..X. XXX.. X..X. X...X"),
    ('L', "X.... X.... X.... X.... XXXXX"),
    ('M', "X...X XX.XX X.X.X X...X X...X"),
    ('N', "X...X XX..X X.X.X X..XX X...X"),
    ('O', ".XXX. X...X X...X X...X .XXX."),
    ('P', "XXXX. X...X XXXX. X.... X...."),
    ('Q', ".XXX. X...X X.X.X X..X. .XX.X"),
    ('R', "XXXX. X...X XXXX. X..X. X...X"),
    ('S', ".XXXX X.... .XXX. ....X XXXX."),
    ('T', "XXXXX ..X.. ..X.. ..X.. ..X.."),
    ('U', "X...X X...X X...X X...X .XXX."),
    ('V', "X...X X...X X...X .X.X. ..X.."),
    ('W', "X...X X...X X.X.X XX.XX X...X"),
    ('X', "X...X .X.X. ..X.. .X.X. X...X"),
    ('Y', "X...X .X.X. ..X.. ..X.. ..X.."),
    ('Z', "XXXXX ...X. ..X.. .X... XXXXX"),
    ('0', ".XXX. X..XX X.X.X XX..X .XXX."),
    ('1', "..X.. .XX.. ..X.. ..X.. .XXX."),
    ('2', "XXXX. ....X .XXX. X.... XXXXX"),
    ('3', "XXXX. ....X .XXX. ....X XXXX."),
    ('4', "X...X X...X XXXXX ....X ....X"),
    ('5', "XXXXX X.... XXXX. ....X XXXX."),
    ('6', ".XXX. X.... XXXX. X...X .XXX."),
    ('7', "XXXXX ....X ...X. ..X.. ..X.."),
    ('8', ".XXX. X...X .XXX. X...X .XXX."),
    ('9', ".XXX. X...X .XXXX ....X .XXX."),
    ('-', "..... ..... .XXX. ..... ....."),
    ('.', "..... ..... ..... ..... ..X.."),
    (',', "..... ..... ..... ..X.. .X..."),
    ('!', "..X.. ..X.. ..X.. ..... ..X.."),
    ('?', ".XXX. ....X ..XX. ..... ..X.."),
    (':', "..... ..X.. ..... ..X.. ....."),
    ('>', ".X... ..X.. ...X. ..X.. .X..."),
    ('<', "...X. ..X.. .X... ..X.. ...X."),
    ('+', "..... ..X.. .XXX. ..X.. ....."),
    ('=', "..... XXXXX ..... XXXXX ....."),
    ('/', "....X ...X. ..X.. .X... X...."),
    ('(', "...X. ..X.. ..X.. ..X.. ...X."),
    (')', ".X... ..X.. ..X.. ..X.. .X..."),
    ('*', "..... X.X.X .XXX. X.X.X ....."),
    ('#', ".X.X. XXXXX .X.X. XXXXX .X.X."),
    ('Б', "XXXXX X.... XXXX. X...X XXXX."),
    ('Г', "XXXXX X.... X.... X.... X...."),
    ('Д', ".XXX. .X.X. .X.X. XXXXX X...X"),
    ('Ж', "X.X.X X.X.X .XXX. X.X.X X.X.X"),
    ('З', "XXXX. ....X .XXX. ....X XXXX."),
    ('И', "X...X X..XX X.X.X XX..X X...X"),
    ('Й', "X.X.X X..XX X.X.X XX..X X...X"),
    ('Л', "..XXX .X..X .X..X .X..X X...X"),
    ('П', "XXXXX X...X X...X X...X X...X"),
    ('У', "X...X X...X .XXXX ....X XXXX."),
    ('Ф', ".XXX. X.X.X .XXX. ..X.. ..X.."),
    ('Ц', "X..X. X..X. X..X. XXXXX ....X"),
    ('Ч', "X...X X...X .XXXX ....X ....X"),
    ('Ш', "X.X.X X.X.X X.X.X X.X.X XXXXX"),
    ('Щ', "X.X.X X.X.X X.X.X XXXXX ....X"),
    ('Ъ', "XX... .X... .XXX. .X..X .XXX."),
    ('Ы', "X...X X...X XXX.X X.X.X XXX.X"),
    ('Ь', "X.... X.... XXXX. X...X XXXX."),
    ('Э', "XXXX. ....X .XXXX ....X XXXX."),
    ('Ю', "X.XX. X.X.X XXX.X X.X.X X.XX."),
    ('Я', ".XXXX X...X .XXXX ..X.X .X..X"),
];

fn glyph(c: char) -> Option<&'static str> {
    let up = c.to_uppercase().next().unwrap_or(c);
    let up = match up {
        'А' => 'A',
        'В' => 'B',
        'Е' | 'Ё' => 'E',
        'К' => 'K',
        'М' => 'M',
        'Н' => 'H',
        'О' => 'O',
        'Р' => 'P',
        'С' => 'C',
        'Т' => 'T',
        'Х' => 'X',
        x => x,
    };
    FONT.iter().find(|(k, _)| *k == up).map(|(_, g)| *g)
}

/// Отрисовать строку пиксельным шрифтом. Цвет пикселя — функция от (x, y, ширина).
pub fn font_canvas(text: &str, color: &dyn Fn(i32, i32, i32) -> Rgb) -> PixCanvas {
    let mut width = 0;
    for ch in text.chars() {
        width += if ch == ' ' { 3 } else { 6 };
    }
    let width = (width - 1).max(0);
    let mut c = PixCanvas::new(width, 5);
    let mut x = 0;
    for ch in text.chars() {
        if ch == ' ' {
            x += 3;
            continue;
        }
        if let Some(g) = glyph(ch) {
            for (row, bits) in g.split(' ').enumerate() {
                for (col, b) in bits.chars().enumerate() {
                    if b == 'X' {
                        let px = x + col as i32;
                        c.set(px, row as i32, Some(color(px, row as i32, width)));
                    }
                }
            }
        } else {
            c.rect(x, 0, 5, 5, color(x, 0, width), false);
        }
        x += 6;
    }
    c
}
