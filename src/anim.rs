//! Движок анимаций: таймлайны с дорожками ключевых кадров, функции плавности,
//! повторы, реверс, задержка, события окончания.
//!
//! Дорожка анимирует *атрибут* целевых элементов (`fg`, `bg`, `dx`, `dy`, `reveal`,
//! `frame`, `text`, любые числовые атрибуты холста...) или переменную страницы.

use crate::color::Rgb;
use crate::dom::{Doc, NodeId};
use crate::expr::fmt_num;

/// Функции плавности. `t` в 0..1.
pub fn ease(name: &str, t: f64) -> f64 {
    use std::f64::consts::PI;
    let t = t.clamp(0.0, 1.0);
    let out_bounce = |t: f64| {
        let (n1, d1) = (7.5625, 2.75);
        if t < 1.0 / d1 {
            n1 * t * t
        } else if t < 2.0 / d1 {
            let t = t - 1.5 / d1;
            n1 * t * t + 0.75
        } else if t < 2.5 / d1 {
            let t = t - 2.25 / d1;
            n1 * t * t + 0.9375
        } else {
            let t = t - 2.625 / d1;
            n1 * t * t + 0.984375
        }
    };
    if let Some(n) = name
        .strip_prefix("steps(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let n: f64 = n.trim().parse().unwrap_or(1.0);
        return (t * n).floor().min(n) / n;
    }
    match name {
        "in-quad" => t * t,
        "out-quad" => 1.0 - (1.0 - t) * (1.0 - t),
        "in-out-quad" | "ease" => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
        "in-cubic" => t * t * t,
        "out-cubic" => 1.0 - (1.0 - t).powi(3),
        "in-out-cubic" => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            }
        }
        "in-sine" => 1.0 - (t * PI / 2.0).cos(),
        "out-sine" => (t * PI / 2.0).sin(),
        "in-out-sine" => -((PI * t).cos() - 1.0) / 2.0,
        "in-expo" => {
            if t == 0.0 {
                0.0
            } else {
                2f64.powf(10.0 * t - 10.0)
            }
        }
        "out-expo" => {
            if t == 1.0 {
                1.0
            } else {
                1.0 - 2f64.powf(-10.0 * t)
            }
        }
        "out-back" => {
            let c1 = 1.70158;
            let c3 = c1 + 1.0;
            1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
        }
        "in-back" => {
            let c1 = 1.70158;
            (c1 + 1.0) * t * t * t - c1 * t * t
        }
        "out-elastic" => {
            if t == 0.0 || t == 1.0 {
                t
            } else {
                2f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * (2.0 * PI / 3.0)).sin() + 1.0
            }
        }
        "out-bounce" => out_bounce(t),
        "in-bounce" => 1.0 - out_bounce(1.0 - t),
        "pulse" => (t * PI).sin(),
        "step" | "hold" => {
            if t < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        _ => t, // linear
    }
}

/// Разбор длительности: `1.5s`, `300ms`, `300` (мс).
pub fn parse_time(s: &str) -> f64 {
    let s = s.trim();
    if let Some(v) = s.strip_suffix("ms") {
        v.trim().parse::<f64>().unwrap_or(0.0) / 1000.0
    } else if let Some(v) = s.strip_suffix('s') {
        v.trim().parse::<f64>().unwrap_or(0.0)
    } else {
        s.parse::<f64>().unwrap_or(0.0) / 1000.0
    }
}

#[derive(Clone, Debug)]
pub enum AVal {
    Num(f64, bool),
    Color(Rgb),
    Str(String),
}

fn is_color_prop(p: &str) -> bool {
    matches!(p, "fg" | "bg" | "color" | "from" | "to" | "fill" | "stroke")
        || p.ends_with("-fg")
        || p.ends_with("-bg")
        || p.ends_with("color")
}

fn parse_val(prop: &str, v: &str) -> AVal {
    if is_color_prop(prop) {
        if let Some(c) = Rgb::parse(v) {
            return AVal::Color(c);
        }
    }
    match v.trim().parse::<f64>() {
        Ok(n) if prop != "text" => AVal::Num(n, !v.contains('.')),
        _ => AVal::Str(v.to_string()),
    }
}

fn lerp_val(a: &AVal, b: &AVal, t: f64) -> AVal {
    match (a, b) {
        (AVal::Num(x, ia), AVal::Num(y, ib)) => AVal::Num(x + (y - x) * t, *ia && *ib),
        (AVal::Color(x), AVal::Color(y)) => AVal::Color(Rgb::lerp(*x, *y, t)),
        _ => {
            if t >= 1.0 {
                b.clone()
            } else {
                a.clone()
            }
        }
    }
}

impl AVal {
    pub fn render(&self) -> String {
        match self {
            AVal::Num(n, true) => format!("{}", n.round() as i64),
            AVal::Num(n, false) => fmt_num((n * 1000.0).round() / 1000.0),
            AVal::Color(c) => c.to_hex(),
            AVal::Str(s) => s.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Key {
    pub t: f64,
    pub v: AVal,
    pub easing: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Target {
    Nodes(Vec<NodeId>),
    Var(String),
}

#[derive(Clone, Debug)]
pub struct Track {
    pub target: Target,
    pub prop: String,
    pub keys: Vec<Key>,
    pub easing: String,
}

impl Track {
    pub fn sample(&self, t: f64) -> Option<AVal> {
        let k = &self.keys;
        if k.is_empty() {
            return None;
        }
        if t <= k[0].t {
            return Some(k[0].v.clone());
        }
        for w in k.windows(2) {
            if t >= w[0].t && t <= w[1].t {
                let span = (w[1].t - w[0].t).max(1e-9);
                let u = (t - w[0].t) / span;
                let e = w[0].easing.as_deref().unwrap_or(&self.easing);
                return Some(lerp_val(&w[0].v, &w[1].v, ease(e, u)));
            }
        }
        Some(k[k.len() - 1].v.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
    Finished,
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub id: String,
    pub duration: f64,
    pub delay: f64,
    /// `None` — бесконечно.
    pub iterations: Option<f64>,
    pub alternate: bool,
    pub speed: f64,
    pub tracks: Vec<Track>,
    pub on_end: Option<String>,
    pub state: PlayState,
    pub time: f64,
}

/// Эффект применения анимации: что и куда записать.
pub enum Effect {
    Attr(NodeId, String, String),
    Var(String, String),
}

impl Animation {
    pub fn from_node(doc: &Doc, id: NodeId, index: usize) -> Animation {
        let n = doc.node(id);
        let duration = n.attr("duration").map(parse_time).unwrap_or(1.0).max(0.001);
        let iterations = match n.attr("loop").or(n.attr("repeat")).map(str::trim) {
            Some("true") | Some("infinite") | Some("yes") => None,
            Some(x) => Some(x.parse::<f64>().unwrap_or(1.0).max(0.0)),
            None => Some(1.0),
        };
        let easing = n.attr("easing").unwrap_or("linear").to_string();
        let mut tracks = vec![];
        for t in doc.element_children(id) {
            let tn = doc.node(t);
            if tn.tag != "track" {
                continue;
            }
            let prop = tn.attr("prop").unwrap_or("fg").to_string();
            let target = if let Some(v) = tn.attr("var") {
                Target::Var(v.to_string())
            } else {
                Target::Nodes(doc.select(tn.attr("target").unwrap_or("")))
            };
            let mut keys = vec![];
            if let Some(f) = tn.attr("from") {
                keys.push(Key {
                    t: 0.0,
                    v: parse_val(&prop, f),
                    easing: None,
                });
            }
            for k in doc.element_children(t) {
                let kn = doc.node(k);
                if kn.tag != "key" {
                    continue;
                }
                let at = kn.attr("at").unwrap_or("0");
                let tt = if let Some(p) = at.strip_suffix('%') {
                    p.trim().parse::<f64>().unwrap_or(0.0) / 100.0
                } else if at.ends_with('s') {
                    parse_time(at) / duration
                } else {
                    at.parse::<f64>().unwrap_or(0.0)
                };
                let v = kn.attr("value").unwrap_or("");
                keys.push(Key {
                    t: tt,
                    v: parse_val(&prop, v),
                    easing: kn.attr("easing").map(String::from),
                });
            }
            if let Some(to) = tn.attr("to") {
                keys.push(Key {
                    t: 1.0,
                    v: parse_val(&prop, to),
                    easing: None,
                });
            }
            keys.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap());
            tracks.push(Track {
                target,
                prop,
                keys,
                easing: tn.attr("easing").unwrap_or(&easing).to_string(),
            });
        }
        let autoplay = matches!(n.attr("autoplay"), Some("true") | Some("yes") | Some("1"));
        Animation {
            id: n
                .attr("id")
                .map(String::from)
                .unwrap_or_else(|| format!("anim{}", index)),
            duration,
            delay: n.attr("delay").map(parse_time).unwrap_or(0.0),
            iterations,
            alternate: matches!(n.attr("direction"), Some("alternate")),
            speed: n.attr("speed").and_then(|s| s.parse().ok()).unwrap_or(1.0),
            tracks,
            on_end: n.attr("on-end").map(String::from),
            state: if autoplay {
                PlayState::Playing
            } else {
                PlayState::Stopped
            },
            time: 0.0,
        }
    }

    pub fn play(&mut self) {
        if self.state == PlayState::Finished {
            self.time = 0.0;
        }
        self.state = PlayState::Playing;
    }

    pub fn restart(&mut self) {
        self.time = 0.0;
        self.state = PlayState::Playing;
    }

    /// Нормализованное время цикла 0..1 и признак завершения.
    fn progress(&self) -> Option<(f64, bool)> {
        let local = self.time - self.delay;
        if local < 0.0 {
            return None;
        }
        let total = self.iterations.map(|n| n * self.duration);
        let (local, done) = match total {
            Some(t) if local >= t => (t, true),
            _ => (local, false),
        };
        let mut cycle = (local / self.duration).floor();
        let mut frac = local / self.duration - cycle;
        if done && frac < 1e-9 && local > 0.0 {
            cycle -= 1.0;
            frac = 1.0;
        }
        if self.alternate && (cycle as i64) % 2 == 1 {
            frac = 1.0 - frac;
        }
        Some((frac, done))
    }

    /// Продвинуть время; вернуть эффекты и признак «только что закончилась».
    pub fn tick(&mut self, dt: f64, out: &mut Vec<Effect>) -> bool {
        if self.state != PlayState::Playing {
            return false;
        }
        self.time += dt * self.speed;
        let Some((t, done)) = self.progress() else {
            return false;
        };
        self.apply(t, out);
        if done {
            self.state = PlayState::Finished;
            return true;
        }
        false
    }

    pub fn apply(&self, t: f64, out: &mut Vec<Effect>) {
        for tr in &self.tracks {
            let Some(v) = tr.sample(t) else { continue };
            let s = v.render();
            match &tr.target {
                Target::Nodes(ns) => {
                    for &n in ns {
                        out.push(Effect::Attr(n, tr.prop.clone(), s.clone()));
                    }
                }
                Target::Var(name) => out.push(Effect::Var(name.clone(), s.clone())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn easing_bounds() {
        for e in [
            "linear",
            "in-quad",
            "out-bounce",
            "out-elastic",
            "in-out-cubic",
            "out-back",
        ] {
            assert!((ease(e, 0.0)).abs() < 1e-6, "{}", e);
            assert!((ease(e, 1.0) - 1.0).abs() < 1e-6, "{}", e);
        }
        assert_eq!(parse_time("1.5s"), 1.5);
        assert_eq!(parse_time("250ms"), 0.25);
    }
}
