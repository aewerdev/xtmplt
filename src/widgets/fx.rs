//! `<fx kind="fire|plasma|stars|matrix|wave">` — процедурные анимированные эффекты
//! на полублоках / четвертьблоках.

use super::{Rng, WCtx, Widget};
use crate::art::{raster, ArtMode, PixCanvas};
use crate::buffer::{Buffer, CellStyle, Rect};
use crate::color::Rgb;
use crate::dom::{Doc, NodeId};

pub struct Fx {
    kind: String,
    mode: ArtMode,
    height: i32,
    rng: Rng,
    heat: Vec<u8>,
    size: (i32, i32),
    acc: f64,
    t: f64,
    stars: Vec<(f64, f64, f64)>,
    drops: Vec<(f64, f64)>,
    from: Rgb,
    to: Rgb,
    speed: f64,
}

const FIRE: [u32; 12] = [
    0x000000, 0x1f0707, 0x470f07, 0x771f07, 0x9f2f07, 0xc74707, 0xdf5707, 0xdf6f0f, 0xcf8717,
    0xc7a727, 0xcfcf6f, 0xffffff,
];

impl Fx {
    pub fn new(doc: &Doc, node: NodeId) -> Fx {
        let n = doc.node(node);
        Fx {
            kind: n.attr("kind").unwrap_or("plasma").to_string(),
            mode: ArtMode::parse(n.attr("mode").unwrap_or("half")),
            height: n.attr("height").and_then(|h| h.parse().ok()).unwrap_or(6),
            rng: Rng(0x9e3779b97f4a7c15 ^ node as u64),
            heat: vec![],
            size: (0, 0),
            acc: 0.0,
            t: 0.0,
            stars: vec![],
            drops: vec![],
            from: n
                .attr("from")
                .and_then(Rgb::parse)
                .unwrap_or(Rgb::hex(0x6272ff)),
            to: n
                .attr("to")
                .and_then(Rgb::parse)
                .unwrap_or(Rgb::hex(0xff79c6)),
            speed: n.attr("speed").and_then(|s| s.parse().ok()).unwrap_or(1.0),
        }
    }

    fn step_fire(&mut self) {
        let (w, h) = self.size;
        if w == 0 || h == 0 {
            return;
        }
        let top = (FIRE.len() - 1) as u8;
        for x in 0..w {
            let flick = self.rng.range(0, 3) as u8;
            self.heat[((h - 1) * w + x) as usize] = (top - 1).saturating_sub(flick / 2);
        }
        for y in 1..h {
            for x in 0..w {
                let src = (y * w + x) as usize;
                let r = self.rng.range(0, 3) as i32;
                let dst_x = (x - r + 1).clamp(0, w - 1);
                let dst = ((y - 1) * w + dst_x) as usize;
                let decay = (r & 1) as u8 + if self.rng.range(0, 5) == 0 { 1 } else { 0 };
                self.heat[dst] = self.heat[src].saturating_sub(decay);
            }
        }
    }
}

impl Widget for Fx {
    fn height(&self, _ctx: &WCtx, _node: NodeId, _width: i32) -> i32 {
        self.height
    }

    fn tick(&mut self, dt: f64, _vars: &mut crate::expr::Vars) {
        self.t += dt * self.speed;
        self.acc += dt * self.speed;
        while self.acc > 1.0 / 30.0 {
            self.acc -= 1.0 / 30.0;
            match self.kind.as_str() {
                "fire" => self.step_fire(),
                "stars" => {
                    for s in &mut self.stars {
                        s.2 -= 0.02;
                    }
                    let n = self.stars.len();
                    for i in 0..n {
                        if self.stars[i].2 <= 0.05 {
                            self.stars[i] =
                                (self.rng.f() * 2.0 - 1.0, self.rng.f() * 2.0 - 1.0, 1.0);
                        }
                    }
                }
                "matrix" => {
                    for d in &mut self.drops {
                        d.0 += d.1;
                    }
                }
                _ => {}
            }
        }
    }

    fn paint(&mut self, _ctx: &WCtx, _node: NodeId, rect: Rect, buf: &mut Buffer, clip: &Rect) {
        let (cx, cy) = self.mode.cell_px();
        let (w, h) = (rect.w * cx, rect.h * cy);
        if self.size != (w, h) {
            self.size = (w, h);
            self.heat = vec![0; (w * h).max(0) as usize];
            self.stars = (0..(w * h / 40).max(10))
                .map(|_| {
                    (
                        self.rng.f() * 2.0 - 1.0,
                        self.rng.f() * 2.0 - 1.0,
                        self.rng.f(),
                    )
                })
                .collect();
            self.drops = (0..rect.w)
                .map(|_| (-(self.rng.f() * 30.0), 0.15 + self.rng.f() * 0.5))
                .collect();
        }
        let mut c = PixCanvas::new(w, h);
        let t = self.t;
        match self.kind.as_str() {
            "fire" => {
                for y in 0..h {
                    for x in 0..w {
                        let v = self.heat[(y * w + x) as usize] as usize;
                        if v > 0 {
                            c.set(x, y, Some(Rgb::hex(FIRE[v.min(FIRE.len() - 1)])));
                        }
                    }
                }
            }
            "stars" => {
                for s in &self.stars {
                    let px = (s.0 / s.2) * w as f64 / 2.0 + w as f64 / 2.0;
                    let py = (s.1 / s.2) * h as f64 / 2.0 + h as f64 / 2.0;
                    let b = ((1.0 - s.2) * 320.0 + 70.0).clamp(70.0, 255.0) as u8;
                    let col = Some(Rgb::new(b, b, (b as u16 + 20).min(255) as u8));
                    c.set(px as i32, py as i32, col);
                    if s.2 < 0.35 {
                        c.set(px as i32 + 1, py as i32, col);
                    }
                }
            }
            "wave" => {
                for x in 0..w {
                    let fx = x as f64 / w.max(1) as f64;
                    let yv = (fx * 12.0 + t * 3.0).sin() * 0.35 + (fx * 5.0 - t * 1.7).sin() * 0.15;
                    let py = ((0.5 + yv) * (h - 1) as f64).round() as i32;
                    let col = Rgb::lerp(self.from, self.to, fx);
                    for y in py..h {
                        let k = 1.0 - (y - py) as f64 / h as f64 * 0.8;
                        c.set(x, y, Some(col.scale(k)));
                    }
                }
            }
            "matrix" => {
                // текстовый эффект — рисуем символами, не пикселями
                let glyphs: Vec<char> = "01ABCDEF<>=+*#$%&λΣΔ".chars().collect();
                for (i, d) in self.drops.iter_mut().enumerate() {
                    let x = rect.x + i as i32;
                    if d.0 > rect.h as f64 + 12.0 {
                        d.0 = -(self.rng.f() * 20.0);
                    }
                    let head = d.0 as i32;
                    for k in 0..12 {
                        let y = head - k;
                        if y < 0 || y >= rect.h {
                            continue;
                        }
                        let g = glyphs[((i as i32 * 7 + y * 13 + (t * 8.0) as i32 * (k % 3))
                            as usize)
                            % glyphs.len()];
                        let col = if k == 0 {
                            Rgb::hex(0xe8ffe8)
                        } else {
                            Rgb::lerp(Rgb::hex(0x50fa7b), Rgb::hex(0x0b2a14), k as f64 / 12.0)
                        };
                        buf.put(clip, x, rect.y + y, g, &CellStyle::fg(col));
                    }
                }
                return;
            }
            _ => {
                // plasma
                for y in 0..h {
                    for x in 0..w {
                        let fx = x as f64 / 8.0;
                        let fy = y as f64 / 4.0;
                        let v = (fx + t).sin()
                            + ((fy + t * 0.7).sin() + (fx + fy + t * 1.3).sin())
                            + ((fx * fx + fy * fy).sqrt() * 0.6 - t * 2.0).sin();
                        let k = (v / 4.0 + 0.5).clamp(0.0, 1.0);
                        c.set(x, y, Some(Rgb::lerp(self.from, self.to, k)));
                    }
                }
            }
        }
        raster(&c, self.mode, buf, clip, rect.x, rect.y);
    }
}
