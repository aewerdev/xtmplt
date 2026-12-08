//! Вёрстка (layout) и отрисовка (paint) дерева TML в буфер ячеек.
//!
//! Модель похожа на HTML: блочные элементы идут сверху вниз, подряд идущие
//! строчные элементы и текст собираются в абзацы с переносом по словам.
//! `<row>` раскладывает детей по горизонтали (ширины: N, N%, Nfr).

use crate::art::{
    cells_for, font_canvas, parse_palette, pixels_from_text, raster, ArtMode, PixCanvas,
};
use crate::buffer::{
    char_width, draw_border, str_width, BorderKind, Buffer, CellStyle, Hit, Rect, BOLD, DIM,
};
use crate::color::{theme, Rgb};
use crate::dom::{dedent, Doc, NodeId};
use crate::expr::{eval_bool, interpolate, Vars};
use crate::highlight::{highlight, Tk};
use crate::style::{compute, Align, Computed, Stylesheet, TextStyle, UiState};
use crate::widgets::{WCtx, Widget};
use std::cell::RefCell;
use std::collections::HashMap;

pub type Widgets = HashMap<NodeId, RefCell<Box<dyn Widget>>>;

pub struct Ctx<'a> {
    pub doc: &'a Doc,
    pub sheet: &'a Stylesheet,
    pub vars: &'a Vars,
    pub ui: UiState,
    pub time: f64,
    pub widgets: &'a Widgets,
}

impl<'a> Ctx<'a> {
    fn comp(&self, id: NodeId) -> Computed {
        compute(self.doc, self.sheet, self.vars, self.ui, id)
    }
    fn attr(&self, id: NodeId, k: &str) -> Option<String> {
        self.doc.attr(id, k).map(|v| interpolate(v, self.vars))
    }
    fn attr_f(&self, id: NodeId, k: &str) -> Option<f64> {
        self.attr(id, k).and_then(|v| v.trim().parse().ok())
    }
    fn attr_i(&self, id: NodeId, k: &str) -> Option<i32> {
        self.attr_f(id, k).map(|v| v.round() as i32)
    }
    fn wctx(&self) -> WCtx<'_> {
        WCtx {
            doc: self.doc,
            vars: self.vars,
            time: self.time,
        }
    }
}

/// Теги, которые не отображаются.
const INVISIBLE: &[&str] = &[
    "head",
    "style",
    "animation",
    "track",
    "key",
    "keys",
    "var",
    "meta",
    "title",
    "script",
    "sidebar",
    "frame",
    "vertex",
    "edge",
    "palette",
    "tab",
];

/// Строчные теги.
const INLINE: &[&str] = &[
    "b", "strong", "i", "em", "u", "s", "c", "span", "a", "kbd", "tt", "mark", "dim", "small",
    "br", "button", "sub", "sup",
];

/// Листовые блоки со своей отрисовкой.
const LEAF: &[&str] = &[
    "art", "sprite", "bigtext", "canvas", "table", "hr", "progress", "space", "spacer",
];

pub fn is_inline(doc: &Doc, id: NodeId) -> bool {
    let n = doc.node(id);
    if n.is_text() {
        return true;
    }
    if n.tag == "code" {
        return n.attr("lang").is_none() && n.attr("block").is_none();
    }
    INLINE.contains(&n.tag.as_str())
}

pub fn is_focusable(doc: &Doc, id: NodeId) -> bool {
    let n = doc.node(id);
    matches!(n.tag.as_str(), "a" | "button" | "link" | "tabs") || n.attr("on-click").is_some()
}

pub fn visible(ctx: &Ctx, id: NodeId) -> bool {
    let n = ctx.doc.node(id);
    if matches!(n.attr("hidden"), Some("true") | Some("1") | Some("yes")) {
        return false;
    }
    if let Some(e) = n.attr("if") {
        return eval_bool(e, ctx.vars);
    }
    true
}

// ---------------------------------------------------------------------------
// Абзацы

#[derive(Clone, Debug, Default)]
pub struct Para {
    pub chars: Vec<(char, u16)>,
    pub styles: Vec<(CellStyle, Option<NodeId>)>,
    pub lines: Vec<Vec<(char, u16)>>,
    pub align: Align,
    pub reveal: Option<f64>,
}

impl Para {
    fn style_idx(&mut self, st: CellStyle, link: Option<NodeId>) -> u16 {
        if let Some(i) = self.styles.iter().position(|s| s.0 == st && s.1 == link) {
            return i as u16;
        }
        self.styles.push((st, link));
        (self.styles.len() - 1) as u16
    }

    fn push_text(&mut self, s: &str, st: CellStyle, link: Option<NodeId>, pre: bool) {
        let idx = self.style_idx(st, link);
        for c in s.chars() {
            let c = if !pre && (c == '\n' || c == '\t' || c == '\r') {
                ' '
            } else {
                c
            };
            if c == ' ' && !pre {
                match self.chars.last() {
                    None => continue,
                    Some((' ', _)) | Some(('\n', _)) => continue,
                    _ => {}
                }
            }
            self.chars.push((c, idx));
        }
    }

    pub fn wrap(&mut self, width: i32) {
        let width = width.max(1);
        while matches!(self.chars.last(), Some((' ', _))) {
            self.chars.pop();
        }
        let cs = &self.chars;
        let mut lines = vec![];
        let mut cur: Vec<(char, u16)> = vec![];
        let mut curw = 0;
        let mut i = 0;
        while i < cs.len() {
            let (c, _) = cs[i];
            if c == '\n' {
                lines.push(std::mem::take(&mut cur));
                curw = 0;
                i += 1;
                continue;
            }
            if c == ' ' {
                if !cur.is_empty() {
                    cur.push(cs[i]);
                    curw += 1;
                }
                i += 1;
                continue;
            }
            let mut j = i;
            while j < cs.len() && cs[j].0 != ' ' && cs[j].0 != '\n' {
                j += 1;
            }
            let ww: i32 = cs[i..j].iter().map(|c| char_width(c.0)).sum();
            if curw + ww > width && !cur.is_empty() {
                while matches!(cur.last(), Some((' ', _))) {
                    cur.pop();
                }
                lines.push(std::mem::take(&mut cur));
                curw = 0;
            }
            for &ch in &cs[i..j] {
                let w = char_width(ch.0);
                if curw + w > width && !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    curw = 0;
                }
                cur.push(ch);
                curw += w;
            }
            i = j;
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        self.lines = lines;
    }

    pub fn single_line(&self) -> String {
        self.chars
            .iter()
            .map(|c| if c.0 == '\n' { ' ' } else { c.0 })
            .collect()
    }
}

/// Собрать строчное содержимое узла в абзац.
pub fn collect_inline(
    ctx: &Ctx,
    id: NodeId,
    ts: TextStyle,
    link: Option<NodeId>,
    pre: bool,
    out: &mut Para,
) {
    let n = ctx.doc.node(id);
    if n.is_text() {
        let t = interpolate(&n.text, ctx.vars);
        out.push_text(&t, ts.cell(), link, pre);
        return;
    }
    if !visible(ctx, id) {
        return;
    }
    if n.tag == "br" {
        let idx = out.style_idx(ts.cell(), link);
        out.chars.push(('\n', idx));
        return;
    }
    let comp = ctx.comp(id);
    if comp.get("display") == Some("none") {
        return;
    }
    let ts2 = ts.apply(&comp);
    let link2 = if is_focusable(ctx.doc, id) {
        Some(id)
    } else {
        link
    };
    if matches!(n.tag.as_str(), "button" | "kbd") {
        // «кнопочный» текст: без переносов внутри, с полями
        let mut tmp = Para::default();
        for &c in &n.children {
            collect_inline(ctx, c, ts2, link2, pre, &mut tmp);
        }
        let label = tmp.single_line();
        let label = label.trim();
        let padded = format!("\u{a0}{}\u{a0}", label.replace(' ', "\u{a0}"));
        out.push_text(&padded, ts2.cell(), link2, true);
        return;
    }
    for &c in &n.children {
        collect_inline(ctx, c, ts2, link2, pre, out);
    }
}

// ---------------------------------------------------------------------------
// Дерево раскладки

#[derive(Debug)]
pub enum Kind {
    Block,
    Para(Para),
    Leaf,
    Widget,
    Tabs {
        titles: Vec<String>,
        selected: usize,
    },
}

#[derive(Debug)]
pub struct LBox {
    pub node: NodeId,
    /// Прямоугольник рамки (без внешних отступов).
    pub rect: Rect,
    pub content: Rect,
    /// Сколько места по вертикали занял элемент вместе с margin.
    pub adv: i32,
    pub ts: TextStyle,
    pub kind: Kind,
    pub children: Vec<LBox>,
    pub marker: Option<(String, Rgb)>,
    pub anon: bool,
    /// Нижний внешний отступ (схлопывается у последнего ребёнка).
    pub mb: i32,
}

enum Len {
    Cells(i32),
    Pct(f64),
    Fr(f64),
}

fn parse_len(s: &str) -> Option<Len> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        return p.parse().ok().map(Len::Pct);
    }
    if let Some(f) = s.strip_suffix("fr") {
        return f.parse().ok().map(Len::Fr);
    }
    s.parse::<f64>().ok().map(|v| Len::Cells(v as i32))
}

/// Разложить блочный элемент.
pub fn layout(
    ctx: &Ctx,
    id: NodeId,
    x: i32,
    y: i32,
    w: i32,
    inh: TextStyle,
    in_row: bool,
) -> Option<LBox> {
    layout_ex(ctx, id, x, y, w, inh, in_row, None)
}

#[allow(clippy::too_many_arguments)]
fn layout_ex(
    ctx: &Ctx,
    id: NodeId,
    x: i32,
    y: i32,
    w: i32,
    inh: TextStyle,
    in_row: bool,
    marker: Option<String>,
) -> Option<LBox> {
    let n = ctx.doc.node(id);
    if n.is_text() || !visible(ctx, id) || INVISIBLE.contains(&n.tag.as_str()) {
        return None;
    }
    let comp = ctx.comp(id);
    if comp.get("display") == Some("none") {
        return None;
    }
    let ts = inh.apply(&comp);
    let m = comp.sides("margin");
    let p = comp.sides("padding");
    let border = comp.border();
    let b = (border != BorderKind::None) as i32;
    let avail = (w - m[1] - m[3]).max(1);
    let mut bw = avail;
    if !in_row {
        if let Some(l) = comp.get("width").and_then(parse_len) {
            bw = match l {
                Len::Cells(c) => c,
                Len::Pct(p) => (avail as f64 * p / 100.0) as i32,
                Len::Fr(_) => avail,
            }
            .clamp(1, avail);
        }
    }
    if let Some(mw) = comp.int("max-width") {
        bw = bw.min(mw.max(1));
    }
    let bx = x
        + m[3]
        + comp
            .get("box-align")
            .map(Align::parse)
            .unwrap_or_default()
            .offset(avail, bw);
    let by = y + m[0];
    let marker_w = marker.as_ref().map(|s| str_width(s)).unwrap_or(0);
    let cx = bx + b + p[3] + marker_w;
    let cy = by + b + p[0];
    let cw = (bw - 2 * b - p[1] - p[3] - marker_w).max(1);

    let mut children = vec![];
    let mut kind = Kind::Block;
    let tag = n.tag.as_str();
    let ch: i32 = if ctx.widgets.contains_key(&id) {
        kind = Kind::Widget;
        ctx.widgets[&id].borrow().height(&ctx.wctx(), id, cw)
    } else if tag == "code" || LEAF.contains(&tag) {
        kind = Kind::Leaf;
        leaf_height(ctx, id, cw, &ts)
    } else if tag == "row" {
        layout_row(ctx, id, cx, cy, cw, ts, &comp, &mut children)
    } else if tag == "tabs" {
        let tabs: Vec<NodeId> = ctx
            .doc
            .element_children(id)
            .filter(|&c| ctx.doc.node(c).tag == "tab" && visible(ctx, c))
            .collect();
        let sel = ctx
            .attr_i(id, "selected")
            .unwrap_or(0)
            .clamp(0, tabs.len().max(1) as i32 - 1) as usize;
        let titles = tabs
            .iter()
            .map(|&t| ctx.attr(t, "title").unwrap_or_else(|| format!("Tab {}", t)))
            .collect();
        let h = if let Some(&t) = tabs.get(sel) {
            let tcomp = ctx.comp(t);
            let tts = ts.apply(&tcomp);
            layout_children(ctx, t, cx, cy + 2, cw, tts, &mut children)
        } else {
            0
        };
        kind = Kind::Tabs {
            titles,
            selected: sel,
        };
        h + 2
    } else if matches!(tag, "ul" | "ol") {
        let mut yy = cy;
        let mut k = 0;
        let start = ctx.attr_i(id, "start").unwrap_or(1);
        for c in ctx.doc.element_children(id).collect::<Vec<_>>() {
            if ctx.doc.node(c).tag != "li" {
                if let Some(bx) = layout(ctx, c, cx, yy, cw, ts, false) {
                    yy += bx.adv;
                    children.push(bx);
                }
                continue;
            }
            let mk = if tag == "ol" {
                format!("{}. ", start + k)
            } else {
                format!("{} ", ctx.attr(id, "bullet").unwrap_or_else(|| "•".into()))
            };
            if let Some(bx) = layout_ex(ctx, c, cx, yy, cw, ts, false, Some(mk)) {
                yy += bx.adv;
                children.push(bx);
                k += 1;
            }
        }
        yy - cy
    } else {
        layout_children(ctx, id, cx, cy, cw, ts, &mut children)
    };

    let mut h = ch + 2 * b + p[0] + p[2];
    if let Some(fh) = comp.int("height") {
        h = fh.max(0);
    }
    let rect = Rect::new(bx, by, bw, h);
    let content = Rect::new(cx, cy, cw, (h - 2 * b - p[0] - p[2]).max(0));
    let mcol = ts.fg;
    Some(LBox {
        node: id,
        rect,
        content,
        adv: h + m[0] + m[2],
        ts,
        kind,
        children,
        marker: marker.map(|s| (s, mcol)),
        anon: false,
        mb: m[2],
    })
}

/// Разложить детей блока: строчные — в абзацы, блочные — по очереди.
fn layout_children(
    ctx: &Ctx,
    id: NodeId,
    cx: i32,
    cy: i32,
    cw: i32,
    ts: TextStyle,
    out: &mut Vec<LBox>,
) -> i32 {
    let kids = ctx.doc.node(id).children.clone();
    let mut y = cy;
    let mut run: Vec<NodeId> = vec![];
    let pre = ctx.doc.attr(id, "pre").is_some() || ctx.doc.node(id).tag == "pre";
    let mut abs = vec![];
    let flush = |run: &mut Vec<NodeId>, y: &mut i32, out: &mut Vec<LBox>| {
        if run.is_empty() {
            return;
        }
        let mut para = Para {
            align: ts.align,
            ..Default::default()
        };
        for &r in run.iter() {
            collect_inline(ctx, r, ts, None, pre, &mut para);
        }
        run.clear();
        if para.chars.iter().all(|c| c.0 == ' ') {
            return;
        }
        if let Some(rv) = ctx.attr_f(id, "reveal") {
            para.reveal = Some(rv);
        }
        para.wrap(cw);
        let h = para.lines.len() as i32;
        out.push(LBox {
            node: id,
            rect: Rect::new(cx, *y, cw, h),
            content: Rect::new(cx, *y, cw, h),
            adv: h,
            ts,
            kind: Kind::Para(para),
            children: vec![],
            marker: None,
            anon: true,
            mb: 0,
        });
        *y += h;
    };
    for c in kids {
        if is_inline(ctx.doc, c) {
            run.push(c);
            continue;
        }
        flush(&mut run, &mut y, out);
        if ctx.doc.attr(c, "pos") == Some("abs") {
            abs.push(c);
            continue;
        }
        if ctx.doc.node(c).tag == "br" {
            y += 1;
            continue;
        }
        if let Some(b) = layout(ctx, c, cx, y, cw, ts, false) {
            y += b.adv;
            out.push(b);
        }
    }
    flush(&mut run, &mut y, out);
    // нижний margin последнего блока не раздувает родителя
    if let Some(last) = out.last() {
        if !last.anon && ctx.doc.node(id).tag != "body" {
            y -= last.mb;
        }
    }
    // абсолютно позиционированные — поверх, не влияют на поток
    for c in abs {
        let ax = ctx.attr_i(c, "x").unwrap_or(0);
        let ay = ctx.attr_i(c, "y").unwrap_or(0);
        if let Some(b) = layout(ctx, c, cx + ax, cy + ay, cw - ax, ts, false) {
            out.push(b);
        }
    }
    y - cy
}

#[allow(clippy::too_many_arguments)]
fn layout_row(
    ctx: &Ctx,
    id: NodeId,
    cx: i32,
    cy: i32,
    cw: i32,
    ts: TextStyle,
    comp: &Computed,
    out: &mut Vec<LBox>,
) -> i32 {
    let gap = comp.int("gap").unwrap_or(1);
    let kids: Vec<NodeId> = ctx
        .doc
        .element_children(id)
        .filter(|&c| visible(ctx, c) && !INVISIBLE.contains(&ctx.doc.node(c).tag.as_str()))
        .collect();
    if kids.is_empty() {
        return 0;
    }
    let avail = cw - gap * (kids.len() as i32 - 1);
    let lens: Vec<Len> = kids
        .iter()
        .map(|&k| {
            ctx.comp(k)
                .get("width")
                .and_then(parse_len)
                .unwrap_or(Len::Fr(1.0))
        })
        .collect();
    let mut fixed = 0;
    let mut frs = 0.0;
    for l in &lens {
        match l {
            Len::Cells(c) => fixed += c,
            Len::Pct(p) => fixed += (avail as f64 * p / 100.0) as i32,
            Len::Fr(f) => frs += f,
        }
    }
    let rest = (avail - fixed).max(0);
    let mut widths: Vec<i32> = lens
        .iter()
        .map(|l| match l {
            Len::Cells(c) => *c,
            Len::Pct(p) => (avail as f64 * p / 100.0) as i32,
            Len::Fr(f) => (rest as f64 * f / frs.max(0.0001)) as i32,
        })
        .collect();
    // остаток от округления — последнему fr
    let used: i32 = widths.iter().sum();
    if let Some(i) = lens.iter().rposition(|l| matches!(l, Len::Fr(_))) {
        widths[i] += (avail - used).max(0);
    }
    // если не влезает — складываем в колонку
    let min_w = ctx.attr_i(id, "wrap-below").unwrap_or(12);
    if widths.iter().any(|&w| w < min_w) {
        let mut y = cy;
        for &k in &kids {
            if let Some(b) = layout(ctx, k, cx, y, cw, ts, false) {
                y += b.adv;
                out.push(b);
            }
        }
        return y - cy;
    }
    let mut x = cx;
    let mut maxh = 0;
    let start = out.len();
    for (k, w) in kids.iter().zip(&widths) {
        if let Some(b) = layout(ctx, *k, x, cy, *w, ts, true) {
            maxh = maxh.max(b.adv);
            out.push(b);
        }
        x += w + gap;
    }
    if !matches!(ctx.attr(id, "stretch").as_deref(), Some("false")) {
        for b in &mut out[start..] {
            let extra = maxh - b.adv;
            if extra > 0 {
                b.rect.h += extra;
                b.content.h += extra;
                b.adv = maxh;
            }
        }
    }
    maxh
}

// ---------------------------------------------------------------------------
// Листовые элементы

fn art_canvas(ctx: &Ctx, id: NodeId, text_node: NodeId) -> (PixCanvas, ArtMode) {
    let mode = ArtMode::parse(&ctx.attr(id, "mode").unwrap_or_default());
    let pal = parse_palette(ctx.attr(id, "palette").as_deref());
    let lines = dedent(&ctx.doc.text_content(text_node));
    let c = pixels_from_text(&lines, &pal);
    let scale = ctx.attr_i(id, "scale").unwrap_or(1).max(1);
    (c.scaled(scale), mode)
}

fn sprite_frame(ctx: &Ctx, id: NodeId) -> Option<NodeId> {
    let frames: Vec<NodeId> = ctx
        .doc
        .element_children(id)
        .filter(|&c| ctx.doc.node(c).tag == "frame")
        .collect();
    if frames.is_empty() {
        return None;
    }
    let idx = if let Some(f) = ctx.attr_i(id, "frame") {
        f.rem_euclid(frames.len() as i32) as usize
    } else if matches!(ctx.attr(id, "playing").as_deref(), Some("false")) {
        0
    } else {
        let fps = ctx.attr_f(id, "fps").unwrap_or(4.0);
        ((ctx.time * fps) as usize) % frames.len()
    };
    Some(frames[idx])
}

fn bigtext_lines(ctx: &Ctx, id: NodeId, cw: i32) -> (Vec<String>, i32, ArtMode) {
    let mode = ArtMode::parse(&ctx.attr(id, "mode").unwrap_or_else(|| "half".into()));
    let mut scale = ctx.attr_i(id, "scale").unwrap_or(1).max(1);
    let text = interpolate(ctx.doc.text_content(id).trim(), ctx.vars);
    let (cpx, _) = mode.cell_px();
    let width_of = |s: &str, sc: i32| -> i32 {
        let px: i32 = s.chars().map(|c| if c == ' ' { 3 } else { 6 }).sum::<i32>() - 1;
        (px * sc + cpx - 1) / cpx
    };
    while scale > 1 && width_of(&text, scale) > cw {
        scale -= 1;
    }
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if width_of(&format!("{} {}", l, word), scale) <= cw => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    (lines, scale, mode)
}

fn bigtext_height(scale: i32, mode: ArtMode) -> i32 {
    let (_, cpy) = mode.cell_px();
    (5 * scale + 1 + cpy - 1) / cpy
}

struct TCell {
    para: Para,
    header: bool,
    comp: Computed,
}

fn table_model(ctx: &Ctx, id: NodeId, ts: &TextStyle) -> Vec<Vec<TCell>> {
    let mut rows = vec![];
    let mut trs = vec![];
    for c in ctx.doc.element_children(id) {
        match ctx.doc.node(c).tag.as_str() {
            "tr" => trs.push(c),
            "thead" | "tbody" => trs.extend(
                ctx.doc
                    .element_children(c)
                    .filter(|&r| ctx.doc.node(r).tag == "tr"),
            ),
            _ => {}
        }
    }
    for tr in trs {
        if !visible(ctx, tr) {
            continue;
        }
        let rcomp = ctx.comp(tr);
        let rts = ts.apply(&rcomp);
        let mut row = vec![];
        for td in ctx.doc.element_children(tr) {
            let tag = ctx.doc.node(td).tag.clone();
            if tag != "td" && tag != "th" {
                continue;
            }
            let mut comp = ctx.comp(td);
            if comp.get("bg").is_none() {
                if let Some(bg) = rcomp.get("bg") {
                    comp.props.push(("bg".into(), bg.to_string()));
                }
            }
            let cts = rts.apply(&comp);
            let mut para = Para::default();
            for &c in &ctx.doc.node(td).children {
                collect_inline(ctx, c, cts, None, false, &mut para);
            }
            row.push(TCell {
                para,
                header: tag == "th",
                comp,
            });
        }
        rows.push(row);
    }
    rows
}

fn leaf_height(ctx: &Ctx, id: NodeId, cw: i32, _ts: &TextStyle) -> i32 {
    let tag = ctx.doc.node(id).tag.as_str();
    match tag {
        "hr" | "progress" => 1,
        "space" | "spacer" => ctx
            .attr_i(id, "h")
            .or(ctx.attr_i(id, "height"))
            .unwrap_or(1),
        "art" => {
            let (c, m) = art_canvas(ctx, id, id);
            cells_for(&c, m).1
        }
        "sprite" => ctx
            .doc
            .element_children(id)
            .filter(|&c| ctx.doc.node(c).tag == "frame")
            .map(|f| {
                let (c, m) = art_canvas(ctx, id, f);
                cells_for(&c, m).1
            })
            .max()
            .unwrap_or(0),
        "bigtext" => {
            let (lines, scale, mode) = bigtext_lines(ctx, id, cw);
            let lh = bigtext_height(scale, mode);
            lh * lines.len() as i32
        }
        "canvas" => ctx.attr_i(id, "rows").or(ctx.attr_i(id, "h")).unwrap_or(10),
        "code" => {
            let lines = dedent(&ctx.doc.text_content(id));
            lines.len() as i32 + 2
        }
        "table" => {
            let rows = table_model(ctx, id, _ts);
            let has_header = rows.first().is_some_and(|r| r.iter().any(|c| c.header));
            let all = ctx.attr(id, "lines").as_deref() == Some("all");
            let n = rows.len() as i32;
            let seps = if all {
                (n - 1).max(0)
            } else {
                has_header as i32
            };
            n + 2 + seps
        }
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Отрисовка

pub fn paint(ctx: &Ctx, b: &LBox, buf: &mut Buffer, clip: &Rect, ox: i32, oy: i32) {
    let n = ctx.doc.node(b.node);
    let (mut ox, mut oy) = (ox, oy);
    if !b.anon {
        ox += ctx.attr_i(b.node, "dx").unwrap_or(0);
        oy += ctx.attr_i(b.node, "dy").unwrap_or(0);
    }
    let r = b.rect.shift(ox, oy);
    let c = b.content.shift(ox, oy);
    if r.intersect(clip).is_empty() && !matches!(b.kind, Kind::Block) {
        return;
    }
    if !b.anon {
        let comp = ctx.comp(b.node);
        if let Some(bg) = comp.color("bg") {
            buf.fill_bg(clip, r, bg);
        }
        let border = comp.border();
        if border != BorderKind::None {
            let bfg = comp.color("border-fg").unwrap_or(theme::BORDER);
            let st = CellStyle {
                fg: Some(bfg),
                bg: comp.color("border-bg"),
                attr: 0,
            };
            draw_border(buf, clip, r, border, &st);
            if let Some(t) = comp.get("title") {
                let tfg = comp.color("title-fg").unwrap_or(b.ts.fg);
                let t = format!(" {} ", t);
                let tw = str_width(&t).min(r.w - 4);
                let tx = r.x
                    + Align::parse(comp.get("title-align").unwrap_or("left")).offset(r.w - 4, tw)
                    + 2;
                let clip2 = clip.intersect(&Rect::new(r.x + 1, r.y, r.w - 2, 1));
                buf.put_str(
                    &clip2,
                    tx,
                    r.y,
                    &t,
                    &CellStyle {
                        fg: Some(tfg),
                        bg: None,
                        attr: BOLD,
                    },
                );
            }
        }
        if let Some((m, col)) = &b.marker {
            buf.put_str(clip, c.x - str_width(m), c.y, m, &CellStyle::fg(*col));
        }
        if is_focusable(ctx.doc, b.node) && !matches!(b.kind, Kind::Tabs { .. }) {
            buf.set_hit(
                clip,
                r,
                Hit {
                    node: b.node,
                    data: 0,
                },
            );
        }
    }
    match &b.kind {
        Kind::Para(p) => paint_para(p, buf, clip, c),
        Kind::Block => {
            for ch in &b.children {
                paint(ctx, ch, buf, clip, ox, oy);
            }
        }
        Kind::Tabs { titles, selected } => {
            let mut x = c.x;
            let focused = ctx.ui.focus == Some(b.node);
            for (i, t) in titles.iter().enumerate() {
                let label = format!(" {} ", t);
                let w = str_width(&label);
                let st = if i == *selected {
                    CellStyle {
                        fg: Some(theme::BG),
                        bg: Some(if focused { theme::FOCUS } else { theme::ACCENT }),
                        attr: BOLD,
                    }
                } else {
                    CellStyle {
                        fg: Some(theme::FG),
                        bg: Some(theme::BAR),
                        attr: 0,
                    }
                };
                buf.put_str(clip, x, c.y, &label, &st);
                buf.set_hit(
                    clip,
                    Rect::new(x, c.y, w, 1),
                    Hit {
                        node: b.node,
                        data: i as u32,
                    },
                );
                x += w + 1;
            }
            let lst = CellStyle::fg(if focused { theme::FOCUS } else { theme::BORDER });
            for xx in c.x..c.right() {
                buf.put(clip, xx, c.y + 1, '─', &lst);
            }
            for ch in &b.children {
                paint(ctx, ch, buf, clip, ox, oy);
            }
        }
        Kind::Widget => {
            if let Some(w) = ctx.widgets.get(&b.node) {
                let clip2 = clip.intersect(&c);
                w.borrow_mut().paint(&ctx.wctx(), b.node, c, buf, &clip2);
            }
        }
        Kind::Leaf => paint_leaf(ctx, b.node, c, &b.ts, buf, clip),
    }
    let _ = n;
}

fn paint_para(p: &Para, buf: &mut Buffer, clip: &Rect, c: Rect) {
    let total: usize = p.lines.iter().map(|l| l.len()).sum();
    let limit = match p.reveal {
        Some(r) if r <= 1.0 => (total as f64 * r).round() as usize,
        Some(r) => r as usize,
        None => usize::MAX,
    };
    let mut count = 0;
    for (i, line) in p.lines.iter().enumerate() {
        let lw: i32 = line.iter().map(|c| char_width(c.0)).sum();
        let mut x = c.x + p.align.offset(c.w, lw);
        let y = c.y + i as i32;
        for &(ch, si) in line {
            if count >= limit {
                return;
            }
            count += 1;
            let (st, link) = p.styles[si as usize];
            let w = buf.put(clip, x, y, ch, &st);
            if let Some(l) = link {
                buf.set_hit(clip, Rect::new(x, y, w, 1), Hit { node: l, data: 0 });
            }
            x += w;
        }
    }
}

fn paint_leaf(ctx: &Ctx, id: NodeId, c: Rect, ts: &TextStyle, buf: &mut Buffer, clip: &Rect) {
    let tag = ctx.doc.node(id).tag.as_str();
    match tag {
        "hr" => {
            let ch = ctx
                .attr(id, "char")
                .and_then(|s| s.chars().next())
                .unwrap_or('─');
            let st = CellStyle::fg(ts.fg);
            for x in c.x..c.right() {
                buf.put(clip, x, c.y, ch, &st);
            }
        }
        "art" => {
            let (canvas, mode) = art_canvas(ctx, id, id);
            let (w, _) = cells_for(&canvas, mode);
            raster(&canvas, mode, buf, clip, c.x + ts.align.offset(c.w, w), c.y);
        }
        "sprite" => {
            if let Some(f) = sprite_frame(ctx, id) {
                let (canvas, mode) = art_canvas(ctx, id, f);
                let (w, _) = cells_for(&canvas, mode);
                raster(&canvas, mode, buf, clip, c.x + ts.align.offset(c.w, w), c.y);
            }
        }
        "bigtext" => {
            let (lines, scale, mode) = bigtext_lines(ctx, id, c.w);
            let from = ctx
                .attr(id, "from")
                .and_then(|s| Rgb::parse(&s))
                .unwrap_or(ts.fg);
            let to = ctx
                .attr(id, "to")
                .and_then(|s| Rgb::parse(&s))
                .unwrap_or(from);
            let shimmer = ctx.attr(id, "shimmer").as_deref() == Some("true");
            let shadow = ctx.attr(id, "shadow").and_then(|s| Rgb::parse(&s));
            let t = ctx.time;
            let lh = bigtext_height(scale, mode);
            for (i, line) in lines.iter().enumerate() {
                let color = |x: i32, _y: i32, w: i32| {
                    if shimmer {
                        Rgb::hsv(x as f64 * 4.0 - t * 120.0, 0.55, 1.0)
                    } else {
                        Rgb::lerp(from, to, x as f64 / w.max(1) as f64)
                    }
                };
                let glyphs = font_canvas(line, &color).scaled(scale);
                let mut canvas = PixCanvas::new(glyphs.w + 1, glyphs.h + 1);
                if let Some(sc) = shadow {
                    let sh = font_canvas(line, &|_, _, _| sc).scaled(scale);
                    canvas.blit(&sh, 1, 1);
                }
                canvas.blit(&glyphs, 0, 0);
                let (w, _) = cells_for(&canvas, mode);
                raster(
                    &canvas,
                    mode,
                    buf,
                    clip,
                    c.x + ts.align.offset(c.w, w),
                    c.y + i as i32 * lh,
                );
            }
        }
        "progress" => {
            let v = ctx.attr_f(id, "value").unwrap_or(0.0);
            let max = ctx.attr_f(id, "max").unwrap_or(100.0).max(1e-9);
            let label = ctx.attr(id, "label").unwrap_or_default();
            let lw = if label.is_empty() {
                0
            } else {
                str_width(&label) + 1
            };
            let bw = (c.w - lw).max(1);
            let frac = (v / max).clamp(0.0, 1.0);
            let eighths = (frac * bw as f64 * 8.0).round() as i32;
            let col = ctx
                .attr(id, "color")
                .and_then(|s| Rgb::parse(&s))
                .unwrap_or(theme::ACCENT);
            let track = ctx
                .attr(id, "track")
                .and_then(|s| Rgb::parse(&s))
                .unwrap_or(theme::BAR);
            const PART: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
            for i in 0..bw {
                let e = (eighths - i * 8).clamp(0, 8);
                let ch = if e == 8 { '█' } else { PART[e as usize] };
                buf.put(clip, c.x + i, c.y, ch, &CellStyle::fgbg(col, track));
            }
            if lw > 0 {
                buf.put_str(clip, c.x + bw + 1, c.y, &label, &ts.cell());
            }
        }
        "canvas" => paint_canvas(ctx, id, c, ts, buf, clip),
        "code" => paint_code(ctx, id, c, ts, buf, clip),
        "table" => paint_table(ctx, id, c, ts, buf, clip),
        _ => {}
    }
}

fn paint_canvas(ctx: &Ctx, id: NodeId, c: Rect, ts: &TextStyle, buf: &mut Buffer, clip: &Rect) {
    let mode = ArtMode::parse(&ctx.attr(id, "mode").unwrap_or_else(|| "braille".into()));
    let (cpx, cpy) = mode.cell_px();
    let (pw, ph) = (c.w * cpx, c.h * cpy);
    let mut cv = PixCanvas::new(pw, ph);
    // viewbox="0 0 W H" — логические координаты
    let (sx, sy) = match ctx.attr(id, "viewbox") {
        Some(vb) => {
            let v: Vec<f64> = vb
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            if v.len() == 4 {
                (pw as f64 / v[2].max(1e-9), ph as f64 / v[3].max(1e-9))
            } else {
                (1.0, 1.0)
            }
        }
        None => (1.0, 1.0),
    };
    let mut texts = vec![];
    for s in ctx.doc.element_children(id).collect::<Vec<_>>() {
        if !visible(ctx, s) {
            continue;
        }
        let f = |k: &str| ctx.attr_f(s, k).unwrap_or(0.0);
        let col = ctx
            .attr(s, "color")
            .and_then(|v| Rgb::parse(&v))
            .unwrap_or(ts.fg);
        let fill = ctx.attr(s, "fill").as_deref() == Some("true");
        match ctx.doc.node(s).tag.as_str() {
            "line" => cv.line(
                (f("x1") * sx) as i32,
                (f("y1") * sy) as i32,
                (f("x2") * sx) as i32,
                (f("y2") * sy) as i32,
                col,
            ),
            "rect" => cv.rect(
                (f("x") * sx) as i32,
                (f("y") * sy) as i32,
                (f("w") * sx) as i32,
                (f("h") * sy) as i32,
                col,
                fill,
            ),
            "circle" => {
                let rx = f("r") * sx;
                cv.ellipse(
                    f("cx") * sx,
                    f("cy") * sy,
                    rx,
                    rx * mode.px_aspect(),
                    col,
                    fill,
                )
            }
            "ellipse" => cv.ellipse(
                f("cx") * sx,
                f("cy") * sy,
                f("rx") * sx,
                f("ry") * sy,
                col,
                fill,
            ),
            "pixel" | "dot" => cv.set((f("x") * sx) as i32, (f("y") * sy) as i32, Some(col)),
            "plot" => {
                // график y = 0.5 - amp * sin(freq * x + phase), x пробегает 0..2π по ширине
                let amp = ctx.attr_f(s, "amp").unwrap_or(0.4);
                let freq = ctx.attr_f(s, "freq").unwrap_or(2.0);
                let phase = ctx.attr_f(s, "phase").unwrap_or(0.0);
                let mut prev: Option<(i32, i32)> = None;
                for x in 0..pw {
                    let fx = x as f64 / pw.max(1) as f64 * std::f64::consts::TAU;
                    let y =
                        ((0.5 - amp * (freq * fx + phase).sin()) * (ph - 1) as f64).round() as i32;
                    match prev {
                        Some((px, py)) => cv.line(px, py, x, y, col),
                        None => cv.set(x, y, Some(col)),
                    }
                    prev = Some((x, y));
                }
            }
            "text" => texts.push(s),
            _ => {}
        }
    }
    raster(&cv, mode, buf, clip, c.x, c.y);
    for s in texts {
        let x = ctx.attr_f(s, "x").unwrap_or(0.0) * sx / cpx as f64;
        let y = ctx.attr_f(s, "y").unwrap_or(0.0) * sy / cpy as f64;
        let col = ctx
            .attr(s, "color")
            .and_then(|v| Rgb::parse(&v))
            .unwrap_or(ts.fg);
        let t = interpolate(ctx.doc.text_content(s).trim(), ctx.vars);
        buf.put_str(
            clip,
            c.x + x as i32,
            c.y + y as i32,
            &t,
            &CellStyle::fg(col),
        );
    }
}

fn mark_ranges(spec: &str, marked: &mut [bool]) {
    for part in spec.split(',') {
        let part = part.trim();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (
                a.trim().parse::<usize>().ok(),
                b.trim().parse::<usize>().ok(),
            ),
            None => (part.parse().ok(), part.parse().ok()),
        };
        if let (Some(a), Some(b)) = (a, b) {
            for i in a..=b {
                if i >= 1 && i <= marked.len() {
                    marked[i - 1] = true;
                }
            }
        }
    }
}

/// Строки кода, которые должны быть подсвечены сейчас (1-based).
pub fn code_marks(ctx: &Ctx, id: NodeId, n: usize) -> Vec<bool> {
    let mut marked = vec![false; n];
    if let Some(h) = ctx.attr(id, "highlight") {
        mark_ranges(&h, &mut marked);
    }
    if let (Some(bind), Some(marks)) = (ctx.doc.attr(id, "bind"), ctx.doc.attr(id, "marks")) {
        let val = crate::expr::eval(bind, ctx.vars).to_string();
        for part in marks.split(';') {
            if let Some((k, r)) = part.split_once(':') {
                if k.trim() == val {
                    mark_ranges(r, &mut marked);
                }
            }
        }
    }
    marked
}

fn paint_code(ctx: &Ctx, id: NodeId, c: Rect, _ts: &TextStyle, buf: &mut Buffer, clip: &Rect) {
    let lang = ctx.attr(id, "lang").unwrap_or_default();
    let lines = dedent(&ctx.doc.text_content(id));
    let hl = highlight(&lang, &lines.join("\n"));
    let marked = code_marks(ctx, id, lines.len());
    let frame = CellStyle::fg(theme::BORDER);
    draw_border(buf, clip, c, BorderKind::Round, &frame);
    let title = ctx.attr(id, "title").unwrap_or_else(|| lang.clone());
    if !title.is_empty() {
        let clip2 = clip.intersect(&Rect::new(c.x + 1, c.y, c.w - 2, 1));
        buf.put_str(
            &clip2,
            c.x + 2,
            c.y,
            &format!(" {} ", title),
            &CellStyle::fg(theme::ACCENT).bold(),
        );
    }
    let numbers = ctx.attr(id, "numbers").as_deref() != Some("false");
    let nd = if numbers {
        lines.len().to_string().len() as i32
    } else {
        0
    };
    let inner = clip.intersect(&Rect::new(c.x + 1, c.y + 1, c.w - 2, c.h - 2));
    let code_x = c.x + 1 + if numbers { nd + 3 } else { 2 };
    for (i, toks) in hl.iter().enumerate() {
        let y = c.y + 1 + i as i32;
        let m = marked.get(i).copied().unwrap_or(false);
        if m {
            buf.fill_bg(
                &inner,
                Rect::new(c.x + 1, y, c.w - 2, 1),
                Rgb::hex(0x34395a),
            );
            buf.put(&inner, code_x - 2, y, '▶', &CellStyle::fg(theme::ACCENT2));
        }
        if numbers {
            let s = format!("{:>w$}", i + 1, w = nd as usize);
            let col = if m { theme::ACCENT2 } else { theme::MUTED };
            buf.put_str(&inner, c.x + 2, y, &s, &CellStyle::fg(col));
        }
        let mut x = code_x;
        let maxx = c.right() - 2;
        'outer: for (t, k) in toks {
            let st = CellStyle {
                fg: Some(k.color()),
                bg: None,
                attr: if k.italic() { crate::buffer::ITALIC } else { 0 }
                    | if *k == Tk::Keyword { BOLD } else { 0 },
            };
            for ch in t.chars() {
                if x >= maxx {
                    buf.put(&inner, maxx, y, '…', &CellStyle::fg(theme::MUTED));
                    break 'outer;
                }
                x += buf.put(&inner, x, y, ch, &st);
            }
        }
    }
}

fn paint_table(ctx: &Ctx, id: NodeId, c: Rect, ts: &TextStyle, buf: &mut Buffer, clip: &Rect) {
    let rows = table_model(ctx, id, ts);
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if ncols == 0 {
        return;
    }
    let mut colw = vec![3; ncols];
    for r in &rows {
        for (j, cell) in r.iter().enumerate() {
            colw[j] = colw[j].max(str_width(&cell.para.single_line()) + 2);
        }
    }
    if let Some(min) = ctx.attr_i(id, "min-col") {
        for w in &mut colw {
            *w = (*w).max(min);
        }
    }
    let mut total: i32 = colw.iter().sum::<i32>() + ncols as i32 + 1;
    let stretch = ctx.attr(id, "stretch").as_deref() == Some("true");
    if stretch && total < c.w {
        let extra = c.w - total;
        let n = ncols as i32;
        for (j, w) in colw.iter_mut().enumerate() {
            *w += extra / n + if (j as i32) < extra % n { 1 } else { 0 };
        }
        total = c.w;
    }
    while total > c.w {
        let (j, w) = colw
            .iter()
            .enumerate()
            .max_by_key(|(_, w)| **w)
            .map(|(j, w)| (j, *w))
            .unwrap();
        if w <= 3 {
            break;
        }
        colw[j] -= 1;
        total -= 1;
    }
    let comp = ctx.comp(id);
    let gcol = comp.color("border-fg").unwrap_or(theme::BORDER);
    let gst = CellStyle::fg(gcol);
    let g = ctx.attr(id, "grid").unwrap_or_else(|| "round".into());
    // [tl, tm, tr, ml, mm, mr, bl, bm, br, h, v]
    let gc: [char; 11] = match g.as_str() {
        "double" => ['╔', '╦', '╗', '╠', '╬', '╣', '╚', '╩', '╝', '═', '║'],
        "heavy" => ['┏', '┳', '┓', '┣', '╋', '┫', '┗', '┻', '┛', '━', '┃'],
        "ascii" => ['+', '+', '+', '+', '+', '+', '+', '+', '+', '-', '|'],
        "single" => ['┌', '┬', '┐', '├', '┼', '┤', '└', '┴', '┘', '─', '│'],
        _ => ['╭', '┬', '╮', '├', '┼', '┤', '╰', '┴', '╯', '─', '│'],
    };
    let hline = |buf: &mut Buffer, y: i32, l: char, m: char, r: char| {
        let mut x = c.x;
        buf.put(clip, x, y, l, &gst);
        for (j, w) in colw.iter().enumerate() {
            for k in 0..*w {
                buf.put(clip, x + 1 + k, y, gc[9], &gst);
            }
            x += w + 1;
            buf.put(clip, x, y, if j + 1 == ncols { r } else { m }, &gst);
        }
    };
    let mut y = c.y;
    hline(buf, y, gc[0], gc[1], gc[2]);
    y += 1;
    let has_header = rows.first().is_some_and(|r| r.iter().any(|c| c.header));
    let all = ctx.attr(id, "lines").as_deref() == Some("all");
    for (ri, r) in rows.iter().enumerate() {
        let mut x = c.x;
        buf.put(clip, x, y, gc[10], &gst);
        for (j, w) in colw.iter().enumerate() {
            if let Some(cell) = r.get(j) {
                if let Some(bg) = cell.comp.color("bg") {
                    buf.fill_bg(clip, Rect::new(x + 1, y, *w, 1), bg);
                }
                let text: Vec<(char, u16)> = cell
                    .para
                    .chars
                    .iter()
                    .copied()
                    .filter(|c| c.0 != '\n')
                    .collect();
                let tw: i32 = text.iter().map(|c| char_width(c.0)).sum();
                let avail = w - 2;
                let al =
                    cell.comp
                        .align()
                        .unwrap_or(if cell.header { Align::Left } else { ts.align });
                let mut cx = x + 2 + if tw <= avail { al.offset(avail, tw) } else { 0 };
                let cclip = clip.intersect(&Rect::new(x + 1, y, *w, 1));
                for (k, &(ch, si)) in text.iter().enumerate() {
                    if cx - (x + 2) >= avail - 1 && tw > avail && k + 1 < text.len() {
                        buf.put(&cclip, cx, y, '…', &CellStyle::fg(theme::MUTED));
                        break;
                    }
                    let (st, _) = cell.para.styles[si as usize];
                    cx += buf.put(&cclip, cx, y, ch, &st);
                }
            }
            x += w + 1;
            buf.put(clip, x, y, gc[10], &gst);
        }
        y += 1;
        if ri + 1 < rows.len() && ((ri == 0 && has_header) || all) {
            hline(buf, y, gc[3], gc[4], gc[5]);
            y += 1;
        }
    }
    hline(buf, y, gc[6], gc[7], gc[8]);
    let _ = DIM;
}

/// Собрать фокусируемые элементы в порядке отображения.
pub fn collect_focusables(doc: &Doc, b: &LBox, out: &mut Vec<NodeId>) {
    if !b.anon && is_focusable(doc, b.node) && !out.contains(&b.node) {
        out.push(b.node);
    }
    if let Kind::Para(p) = &b.kind {
        for line in &p.lines {
            for &(_, si) in line {
                if let Some(l) = p.styles[si as usize].1 {
                    if !out.contains(&l) {
                        out.push(l);
                    }
                }
            }
        }
    }
    for c in &b.children {
        collect_focusables(doc, c, out);
    }
}

/// Найти прямоугольник узла в дереве раскладки (для прокрутки к фокусу).
pub fn find_rect(b: &LBox, id: NodeId) -> Option<Rect> {
    if !b.anon && b.node == id {
        return Some(b.rect);
    }
    if let Kind::Para(p) = &b.kind {
        for (i, line) in p.lines.iter().enumerate() {
            if line
                .iter()
                .any(|&(_, si)| p.styles[si as usize].1 == Some(id))
            {
                return Some(Rect::new(
                    b.content.x,
                    b.content.y + i as i32,
                    b.content.w,
                    1,
                ));
            }
        }
    }
    b.children.iter().find_map(|c| find_rect(c, id))
}
