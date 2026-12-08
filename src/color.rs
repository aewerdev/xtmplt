//! Цвета: truecolor RGB, разбор из строк, интерполяция.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }

    pub const fn hex(v: u32) -> Self {
        Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    pub fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Линейная интерполяция между двумя цветами, `t` в диапазоне 0..1.
    pub fn lerp(a: Rgb, b: Rgb, t: f64) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let f = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
        Rgb::new(f(a.r, b.r), f(a.g, b.g), f(a.b, b.b))
    }

    pub fn dist2(a: Rgb, b: Rgb) -> i32 {
        let dr = a.r as i32 - b.r as i32;
        let dg = a.g as i32 - b.g as i32;
        let db = a.b as i32 - b.b as i32;
        dr * dr * 3 + dg * dg * 4 + db * db * 2
    }

    pub fn scale(self, k: f64) -> Rgb {
        let f = |x: u8| (x as f64 * k).round().clamp(0.0, 255.0) as u8;
        Rgb::new(f(self.r), f(self.g), f(self.b))
    }

    /// Цвет из HSV (h в градусах, s и v 0..1).
    pub fn hsv(h: f64, s: f64, v: f64) -> Rgb {
        let h = h.rem_euclid(360.0) / 60.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as i32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let f = |q: f64| ((q + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Rgb::new(f(r), f(g), f(b))
    }

    /// Разбор цвета: `#rgb`, `#rrggbb`, `rgb(r,g,b)`, именованные цвета.
    pub fn parse(s: &str) -> Option<Rgb> {
        let s = s.trim();
        if let Some(h) = s.strip_prefix('#') {
            let v = u32::from_str_radix(h, 16).ok()?;
            return match h.len() {
                3 => Some(Rgb::new(
                    ((v >> 8) & 0xf) as u8 * 17,
                    ((v >> 4) & 0xf) as u8 * 17,
                    (v & 0xf) as u8 * 17,
                )),
                6 => Some(Rgb::hex(v)),
                _ => None,
            };
        }
        if let Some(inner) = s.strip_prefix("rgb(").and_then(|x| x.strip_suffix(')')) {
            let p: Vec<u8> = inner
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            if p.len() == 3 {
                return Some(Rgb::new(p[0], p[1], p[2]));
            }
            return None;
        }
        named(s)
    }
}

pub fn named(s: &str) -> Option<Rgb> {
    let v = match s.to_ascii_lowercase().as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff5555,
        "green" => 0x50fa7b,
        "blue" => 0x6272ff,
        "yellow" => 0xf1fa8c,
        "cyan" => 0x8be9fd,
        "magenta" => 0xff79c6,
        "gray" | "grey" => 0x8a8f98,
        "darkgray" | "darkgrey" => 0x44475a,
        "silver" => 0xc0c0c0,
        "orange" => 0xffb86c,
        "purple" | "violet" => 0xbd93f9,
        "pink" => 0xff9ecf,
        "teal" => 0x2ec4b6,
        "lime" => 0xa6e22e,
        "brown" => 0x8b5a2b,
        "navy" => 0x1b2a6b,
        "gold" => 0xffd700,
        _ => return None,
    };
    Some(Rgb::hex(v))
}

/// Палитра темы по умолчанию.
pub mod theme {
    use super::Rgb;
    pub const BG: Rgb = Rgb::hex(0x14161f);
    pub const FG: Rgb = Rgb::hex(0xd4d7e0);
    pub const MUTED: Rgb = Rgb::hex(0x6c7086);
    pub const PANEL: Rgb = Rgb::hex(0x1b1e2b);
    pub const BAR: Rgb = Rgb::hex(0x262a3d);
    pub const ACCENT: Rgb = Rgb::hex(0x78dce8);
    pub const ACCENT2: Rgb = Rgb::hex(0xffd866);
    pub const BORDER: Rgb = Rgb::hex(0x3b4058);
    pub const FOCUS: Rgb = Rgb::hex(0xffd866);
}
