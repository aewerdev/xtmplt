//! `<graph>` — рисование графа на пиксельном холсте и пошаговая визуализация
//! алгоритма Дейкстры (очередь с приоритетом, «ленивое» удаление).
//!
//! Виджет публикует переменные `<id>.step`, `<id>.phase`, `<id>.msg`, `<id>.dist.X` и т.д.

use super::{Rng, WCtx, Widget};
use crate::art::{raster, ArtMode, PixCanvas};
use crate::buffer::{Buffer, CellStyle, Hit, Rect, BOLD};
use crate::color::{theme, Rgb};
use crate::dom::{Doc, NodeId};
use crate::expr::Vars;

#[derive(Clone)]
struct Step {
    phase: &'static str,
    cur: Option<usize>,
    edge: Option<usize>,
    dist: Vec<Option<i64>>,
    prev: Vec<Option<usize>>,
    done: Vec<bool>,
    pq: Vec<(i64, usize)>,
    msg: String,
}

pub struct GraphWidget {
    prefix: String,
    names: Vec<String>,
    pos: Vec<(f64, f64)>,
    edges: Vec<(usize, usize, i64)>,
    orig_w: Vec<i64>,
    directed: bool,
    algo: bool,
    source: usize,
    target: Option<usize>,
    steps: Vec<Step>,
    cur: usize,
    playing: bool,
    timer: f64,
    interval: f64,
    mode: ArtMode,
    height: i32,
    rng: Rng,
    click_sets: String,
}

const C_EDGE: Rgb = Rgb::hex(0x4a5070);
const C_TREE: Rgb = Rgb::hex(0x3fbf6a);
const C_UPDATE: Rgb = Rgb::hex(0xffd866);
const C_KEEP: Rgb = Rgb::hex(0xff6188);
const C_PATH: Rgb = Rgb::hex(0xff79c6);
const V_IDLE: Rgb = Rgb::hex(0x5a6080);
const V_QUEUE: Rgb = Rgb::hex(0xab9df2);
const V_CUR: Rgb = Rgb::hex(0xffd866);
const V_DONE: Rgb = Rgb::hex(0x50fa7b);

fn fmt_d(d: Option<i64>) -> String {
    d.map(|x| x.to_string()).unwrap_or_else(|| "∞".into())
}

impl GraphWidget {
    pub fn new(doc: &Doc, node: NodeId, vars: &mut Vars) -> GraphWidget {
        let n = doc.node(node);
        let mut g = GraphWidget {
            prefix: n.attr("id").unwrap_or("graph").to_string(),
            names: vec![],
            pos: vec![],
            edges: vec![],
            orig_w: vec![],
            directed: matches!(n.attr("directed"), Some("true")),
            algo: n.attr("algo").map(|a| a == "dijkstra").unwrap_or(false),
            source: 0,
            target: None,
            steps: vec![],
            cur: 0,
            playing: matches!(n.attr("autoplay"), Some("true")),
            timer: 0.0,
            interval: 1.0
                / n.attr("speed")
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(1.0)
                    .max(0.05),
            mode: ArtMode::parse(n.attr("mode").unwrap_or("quarter")),
            height: n.attr("height").and_then(|h| h.parse().ok()).unwrap_or(16),
            rng: Rng(0x2545F4914F6CDD1D),
            click_sets: n.attr("on-vertex").unwrap_or("source").to_string(),
        };
        for c in doc.element_children(node) {
            let cn = doc.node(c);
            match cn.tag.as_str() {
                "vertex" | "v" => {
                    g.names.push(cn.attr("name").unwrap_or("?").to_string());
                    let x = cn.attr("x").and_then(|v| v.parse().ok()).unwrap_or(50.0);
                    let y = cn.attr("y").and_then(|v| v.parse().ok()).unwrap_or(50.0);
                    g.pos.push((x, y));
                }
                _ => {}
            }
        }
        for c in doc.element_children(node) {
            let cn = doc.node(c);
            if cn.tag == "edge" || cn.tag == "e" {
                let a = g.index(cn.attr("from").unwrap_or(""));
                let b = g.index(cn.attr("to").unwrap_or(""));
                let w = cn
                    .attr("w")
                    .or(cn.attr("weight"))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                if let (Some(a), Some(b)) = (a, b) {
                    g.edges.push((a, b, w));
                }
            }
        }
        g.orig_w = g.edges.iter().map(|e| e.2).collect();
        g.source = n.attr("source").and_then(|s| g.index(s)).unwrap_or(0);
        g.target = n.attr("target").and_then(|s| g.index(s));
        g.recompute();
        g.publish(vars);
        g
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    fn edge_name(&self, i: usize) -> String {
        let (a, b, _) = self.edges[i];
        let sep = if self.directed { "→" } else { "–" };
        format!("{}{}{}", self.names[a], sep, self.names[b])
    }

    fn pq_str(pq: &[(i64, usize)], names: &[String]) -> String {
        let mut v = pq.to_vec();
        v.sort();
        if v.is_empty() {
            return "∅".into();
        }
        v.iter()
            .map(|(d, u)| format!("({},{})", d, names[*u]))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn recompute(&mut self) {
        self.steps.clear();
        self.cur = 0;
        let n = self.names.len();
        if n == 0 || !self.algo {
            self.steps.push(Step {
                phase: "init",
                cur: None,
                edge: None,
                dist: vec![None; n],
                prev: vec![None; n],
                done: vec![false; n],
                pq: vec![],
                msg: String::new(),
            });
            return;
        }
        let mut adj: Vec<Vec<(usize, i64, usize)>> = vec![vec![]; n];
        for (i, &(a, b, w)) in self.edges.iter().enumerate() {
            adj[a].push((b, w, i));
            if !self.directed {
                adj[b].push((a, w, i));
            }
        }
        for a in &mut adj {
            a.sort_by_key(|x| x.0);
        }
        let s = self.source;
        let mut dist = vec![None; n];
        let mut prev = vec![None; n];
        let mut done = vec![false; n];
        let mut pq: Vec<(i64, usize)> = vec![(0, s)];
        dist[s] = Some(0);
        let nm = self.names.clone();
        let push = |steps: &mut Vec<Step>,
                    phase: &'static str,
                    cur: Option<usize>,
                    edge: Option<usize>,
                    dist: &Vec<Option<i64>>,
                    prev: &Vec<Option<usize>>,
                    done: &Vec<bool>,
                    pq: &Vec<(i64, usize)>,
                    msg: String| {
            steps.push(Step {
                phase,
                cur,
                edge,
                dist: dist.clone(),
                prev: prev.clone(),
                done: done.clone(),
                pq: pq.clone(),
                msg,
            })
        };
        let mut steps = vec![];
        push(
            &mut steps,
            "init",
            None,
            None,
            &dist,
            &prev,
            &done,
            &pq,
            format!(
                "Инициализация: dist[{s}] = 0, у остальных вершин dist = ∞. Кладём пару (0, {s}) в очередь с приоритетом.",
                s = nm[s]
            ),
        );
        while !pq.is_empty() {
            // извлекаем минимум (при равенстве — меньший индекс)
            let (k, _) = pq
                .iter()
                .enumerate()
                .min_by_key(|(_, &(d, u))| (d, u))
                .unwrap();
            let (d, u) = pq.remove(k);
            if dist[u].is_some_and(|du| d > du) {
                push(
                    &mut steps,
                    "skip",
                    Some(u),
                    None,
                    &dist,
                    &prev,
                    &done,
                    &pq,
                    format!(
                        "Извлекли ({d}, {u}), но dist[{u}] = {du} < {d}: это устаревшая запись в очереди — пропускаем её.",
                        u = nm[u],
                        du = fmt_d(dist[u])
                    ),
                );
                continue;
            }
            done[u] = true;
            push(
                &mut steps,
                "pick",
                Some(u),
                None,
                &dist,
                &prev,
                &done,
                &pq,
                format!(
                    "Извлекаем из очереди вершину {u} с наименьшим расстоянием {d}. Теперь dist[{u}] = {d} — окончательно: короче путь уже не найти.",
                    u = nm[u]
                ),
            );
            for &(v, w, ei) in &adj[u] {
                let nd = d + w;
                let old = dist[v];
                if old.is_none_or(|dv| nd < dv) {
                    dist[v] = Some(nd);
                    prev[v] = Some(u);
                    pq.push((nd, v));
                    push(
                        &mut steps,
                        "update",
                        Some(u),
                        Some(ei),
                        &dist,
                        &prev,
                        &done,
                        &pq,
                        format!(
                            "Релаксация ребра {u}→{v} (вес {w}): {d} + {w} = {nd} < {o} — улучшение! dist[{v}] = {nd}, prev[{v}] = {u}, кладём ({nd}, {v}) в очередь.",
                            u = nm[u],
                            v = nm[v],
                            o = fmt_d(old)
                        ),
                    );
                } else {
                    push(
                        &mut steps,
                        "keep",
                        Some(u),
                        Some(ei),
                        &dist,
                        &prev,
                        &done,
                        &pq,
                        format!(
                            "Релаксация ребра {u}→{v} (вес {w}): {d} + {w} = {nd} ≥ {o} — путь через {u} не лучше, ничего не меняем.",
                            u = nm[u],
                            v = nm[v],
                            o = fmt_d(old)
                        ),
                    );
                }
            }
        }
        let tail = match self.target {
            Some(t) => match dist[t] {
                Some(dt) => format!(
                    " Кратчайший путь {} → {}: {} (длина {}).",
                    nm[s],
                    nm[t],
                    self.path_to(&prev, t)
                        .iter()
                        .map(|&i| nm[i].clone())
                        .collect::<Vec<_>>()
                        .join(" → "),
                    dt
                ),
                None => format!(" Вершина {} недостижима.", nm[t]),
            },
            None => String::new(),
        };
        push(
            &mut steps,
            "done",
            None,
            None,
            &dist,
            &prev,
            &done,
            &pq,
            format!(
                "Очередь пуста — алгоритм завершён, все расстояния окончательны.{}",
                tail
            ),
        );
        self.steps = steps;
    }

    fn path_to(&self, prev: &[Option<usize>], t: usize) -> Vec<usize> {
        let mut p = vec![t];
        let mut c = t;
        while let Some(q) = prev[c] {
            p.push(q);
            c = q;
            if p.len() > prev.len() {
                break;
            }
        }
        p.reverse();
        p
    }

    fn publish(&self, vars: &mut Vars) {
        let p = &self.prefix;
        let st = &self.steps[self.cur];
        let mut set = |k: String, v: String| {
            vars.insert(k, v);
        };
        set(format!("{p}.step"), (self.cur + 1).to_string());
        set(format!("{p}.steps"), self.steps.len().to_string());
        set(format!("{p}.phase"), st.phase.to_string());
        set(format!("{p}.msg"), st.msg.clone());
        set(
            format!("{p}.cur"),
            st.cur.map(|c| self.names[c].clone()).unwrap_or_default(),
        );
        set(
            format!("{p}.edge"),
            st.edge.map(|e| self.edge_name(e)).unwrap_or_default(),
        );
        set(
            format!("{p}.source"),
            self.names.get(self.source).cloned().unwrap_or_default(),
        );
        set(
            format!("{p}.target"),
            self.target
                .map(|t| self.names[t].clone())
                .unwrap_or_default(),
        );
        set(format!("{p}.playing"), (self.playing as i32).to_string());
        set(
            format!("{p}.speed"),
            crate::expr::fmt_num((10.0 / self.interval).round() / 10.0),
        );
        set(format!("{p}.pq"), Self::pq_str(&st.pq, &self.names));
        set(format!("{p}.pqsize"), st.pq.len().to_string());
        let fin = st.done.iter().filter(|d| **d).count();
        set(format!("{p}.finalized"), fin.to_string());
        set(format!("{p}.vertices"), self.names.len().to_string());
        set(format!("{p}.edges"), self.edges.len().to_string());
        for (i, nm) in self.names.iter().enumerate() {
            set(format!("{p}.dist.{nm}"), fmt_d(st.dist[i]));
            set(
                format!("{p}.prev.{nm}"),
                st.prev[i]
                    .map(|q| self.names[q].clone())
                    .unwrap_or_else(|| "—".into()),
            );
            set(format!("{p}.done.{nm}"), (st.done[i] as i32).to_string());
            let state = if st.cur == Some(i) {
                "cur"
            } else if st.done[i] {
                "done"
            } else if st.dist[i].is_some() {
                "queue"
            } else {
                "idle"
            };
            set(format!("{p}.state.{nm}"), state.into());
        }
        let path = match self.target {
            Some(t) if st.dist[t].is_some() => self
                .path_to(&st.prev, t)
                .iter()
                .map(|&i| self.names[i].clone())
                .collect::<Vec<_>>()
                .join(" → "),
            _ => "—".into(),
        };
        set(format!("{p}.path"), path);
        set(
            format!("{p}.pathlen"),
            self.target.map(|t| fmt_d(st.dist[t])).unwrap_or_default(),
        );
    }

    fn vertex_cell(&self, rect: Rect, i: usize) -> (i32, i32) {
        let (mx, my) = (4, 2);
        let (x, y) = self.pos[i];
        let cx = rect.x + mx + ((rect.w - 2 * mx - 1) as f64 * x / 100.0).round() as i32;
        let cy = rect.y + my + ((rect.h - 2 * my - 1) as f64 * y / 100.0).round() as i32;
        (cx, cy)
    }
}

impl Widget for GraphWidget {
    fn height(&self, _ctx: &WCtx, _node: NodeId, _width: i32) -> i32 {
        self.height
    }

    fn tick(&mut self, dt: f64, vars: &mut Vars) {
        if !self.playing {
            return;
        }
        self.timer += dt;
        if self.timer >= self.interval {
            self.timer = 0.0;
            if self.cur + 1 < self.steps.len() {
                self.cur += 1;
            } else {
                self.playing = false;
            }
            self.publish(vars);
        }
    }

    fn command(&mut self, cmd: &str, args: &[String], vars: &mut Vars) {
        let last = self.steps.len() - 1;
        match cmd {
            "next" => self.cur = (self.cur + 1).min(last),
            "prev" => self.cur = self.cur.saturating_sub(1),
            "first" | "rewind" => {
                self.cur = 0;
                self.playing = false;
            }
            "last" => self.cur = last,
            "step" => {
                if let Some(n) = args.first().and_then(|a| a.parse::<usize>().ok()) {
                    self.cur = n.saturating_sub(1).min(last);
                }
            }
            "play" => {
                if self.cur == last {
                    self.cur = 0;
                }
                self.playing = true;
                self.timer = 0.0;
            }
            "pause" | "stop" => self.playing = false,
            "toggle" => {
                if self.playing {
                    self.playing = false
                } else {
                    if self.cur == last {
                        self.cur = 0;
                    }
                    self.playing = true;
                }
            }
            "faster" => self.interval = (self.interval / 1.5).max(0.08),
            "slower" => self.interval = (self.interval * 1.5).min(5.0),
            "speed" => {
                if let Some(s) = args.first().and_then(|a| a.parse::<f64>().ok()) {
                    self.interval = 1.0 / s.max(0.05);
                }
            }
            "source" => {
                if let Some(i) = args.first().and_then(|a| self.index(a)) {
                    self.source = i;
                    self.recompute();
                }
            }
            "target" => {
                self.target = args.first().and_then(|a| self.index(a));
                let c = self.cur;
                self.recompute();
                self.cur = c.min(self.steps.len() - 1);
            }
            "random" => {
                for e in &mut self.edges {
                    e.2 = self.rng.range(1, 9);
                }
                self.recompute();
            }
            "reset" => {
                for (e, w) in self.edges.iter_mut().zip(&self.orig_w) {
                    e.2 = *w;
                }
                self.recompute();
            }
            _ => {}
        }
        self.publish(vars);
    }

    fn click(&mut self, data: u32, vars: &mut Vars) {
        let i = data as usize;
        if i >= self.names.len() {
            return;
        }
        match self.click_sets.as_str() {
            "target" => {
                self.target = Some(i);
                self.recompute();
            }
            "none" => {}
            _ => {
                self.source = i;
                self.playing = false;
                self.recompute();
            }
        }
        self.publish(vars);
    }

    fn paint(&mut self, _ctx: &WCtx, node: NodeId, rect: Rect, buf: &mut Buffer, clip: &Rect) {
        if rect.w < 10 || rect.h < 5 {
            return;
        }
        let st = &self.steps[self.cur];
        let (cpx, cpy) = self.mode.cell_px();
        let mut c = PixCanvas::new(rect.w * cpx, rect.h * cpy);
        let center = |i: usize| -> (i32, i32) {
            let (x, y) = self.vertex_cell(rect, i);
            ((x - rect.x) * cpx + cpx / 2, (y - rect.y) * cpy + cpy / 2)
        };
        // кратчайший путь (на финальном шаге)
        let mut path_edges = vec![];
        if st.phase == "done" {
            if let Some(t) = self.target {
                if st.dist[t].is_some() {
                    let p = self.path_to(&st.prev, t);
                    for w in p.windows(2) {
                        path_edges.push((w[0], w[1]));
                    }
                }
            }
        }
        // рёбра
        for (i, &(a, b, _)) in self.edges.iter().enumerate() {
            let tree = st.prev[b] == Some(a) || (!self.directed && st.prev[a] == Some(b));
            let on_path = path_edges
                .iter()
                .any(|&(x, y)| (x, y) == (a, b) || (!self.directed && (y, x) == (a, b)));
            let (col, thick) = if !self.algo {
                (Rgb::hex(0x7f8499), false)
            } else if st.edge == Some(i) {
                (
                    if st.phase == "update" {
                        C_UPDATE
                    } else {
                        C_KEEP
                    },
                    true,
                )
            } else if on_path {
                (C_PATH, true)
            } else if tree {
                (C_TREE, false)
            } else {
                (C_EDGE, false)
            };
            let (x0, y0) = center(a);
            let (x1, y1) = center(b);
            c.line(x0, y0, x1, y1, col);
            if thick {
                if (x1 - x0).abs() > (y1 - y0).abs() {
                    c.line(x0, y0 + 1, x1, y1 + 1, col);
                } else {
                    c.line(x0 + 1, y0, x1 + 1, y1, col);
                }
            }
            if self.directed {
                // наконечник на границе эллипса вершины b
                let (dx, dy) = ((x1 - x0) as f64, (y1 - y0) as f64);
                let len = (dx * dx + dy * dy).sqrt().max(1.0);
                let (ux, uy) = (dx / len, dy / len);
                let (erx, ery) = (2.4 * cpx as f64 + 1.0, 1.25 * cpy as f64 + 1.0);
                let t = 1.0 / ((ux / erx).powi(2) + (uy / ery).powi(2)).sqrt();
                let (tx, ty) = (x1 as f64 - ux * t, y1 as f64 - uy * t);
                let (bx, by) = (tx - ux * 4.0, ty - uy * 4.0);
                for sgn in [-1.0, 1.0] {
                    let wx = bx - uy * 2.5 * sgn;
                    let wy = by + ux * 2.5 * sgn;
                    c.line(
                        tx.round() as i32,
                        ty.round() as i32,
                        wx.round() as i32,
                        wy.round() as i32,
                        col,
                    );
                }
            }
        }
        // вершины
        let rx = 2.4 * cpx as f64;
        let ry = 1.25 * cpy as f64;
        for i in 0..self.names.len() {
            let (x, y) = center(i);
            let col = if !self.algo {
                theme::ACCENT
            } else if st.cur == Some(i) {
                V_CUR
            } else if st.done[i] {
                V_DONE
            } else if st.dist[i].is_some() {
                V_QUEUE
            } else {
                V_IDLE
            };
            if self.target == Some(i) {
                c.ellipse(
                    x as f64 + 0.5,
                    y as f64 + 0.5,
                    rx + cpx as f64,
                    ry + cpy as f64 * 0.6,
                    C_PATH,
                    false,
                );
            }
            c.ellipse(x as f64 + 0.5, y as f64 + 0.5, rx, ry, col, true);
        }
        raster(&c, self.mode, buf, clip, rect.x, rect.y);
        // подписи весов
        for &(a, b, w) in &self.edges {
            let (ax, ay) = self.vertex_cell(rect, a);
            let (bx, by) = self.vertex_cell(rect, b);
            let (mx, my) = ((ax + bx) / 2, (ay + by) / 2);
            let s = format!("{}", w);
            let st = CellStyle {
                fg: Some(Rgb::hex(0xc5c8d6)),
                bg: Some(theme::BG),
                attr: BOLD,
            };
            buf.put_str(clip, mx - (s.len() as i32) / 2, my, &s, &st);
        }
        // подписи вершин и расстояний
        for i in 0..self.names.len() {
            let (x, y) = self.vertex_cell(rect, i);
            let col = if st.cur == Some(i) {
                V_CUR
            } else if st.done[i] {
                V_DONE
            } else if st.dist[i].is_some() {
                V_QUEUE
            } else {
                V_IDLE
            };
            let name = &self.names[i];
            let lst = CellStyle {
                fg: Some(Rgb::hex(0x14161f)),
                bg: None,
                attr: BOLD,
            };
            buf.put_str(
                clip,
                x - (name.chars().count() as i32 - 1) / 2,
                y,
                name,
                &lst,
            );
            if self.algo {
                let d = fmt_d(st.dist[i]);
                let label = if i == self.source {
                    format!("▸{}", d)
                } else {
                    d
                };
                let ly = if y - 2 >= rect.y { y - 2 } else { y + 2 };
                let dcol = if st.done[i] {
                    V_DONE
                } else if st.dist[i].is_some() {
                    V_QUEUE
                } else {
                    theme::MUTED
                };
                let dst = CellStyle {
                    fg: Some(dcol),
                    bg: Some(theme::BG),
                    attr: BOLD,
                };
                buf.put_str(
                    clip,
                    x - (label.chars().count() as i32) / 2,
                    ly,
                    &label,
                    &dst,
                );
            }
            let _ = col;
            buf.set_hit(
                clip,
                Rect::new(x - 2, y - 1, 5, 3),
                Hit {
                    node,
                    data: i as u32,
                },
            );
        }
    }
}
