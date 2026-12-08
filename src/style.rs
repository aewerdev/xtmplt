//! Стили: CSS-подобные правила из `<style>` + атрибуты элементов.
//!
//! Селекторы: `tag`, `.class`, `#id`, `tag.class#id`, псевдоклассы `:focus`, `:hover`,
//! списки через запятую. Атрибуты элемента всегда главнее правил.

use crate::buffer::{BorderKind, CellStyle, BOLD, DIM, ITALIC, STRIKE, UNDERLINE};
use crate::color::Rgb;
use crate::dom::{Doc, NodeId};
use crate::expr::{eval_bool, interpolate, Vars};

#[derive(Clone, Debug, Default)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    pseudo: Vec<String>,
}

#[derive(Clone, Debug)]
struct Rule {
    sel: Selector,
    spec: u32,
    order: u32,
    decls: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Stylesheet {
    rules: Vec<Rule>,
}

pub const DEFAULT_CSS: &str = r#"
h1 { fg: #ffd866; bold: true; margin: 0 0 1 0; }
h2 { fg: #78dce8; bold: true; margin: 1 0 1 0; }
h3 { fg: #a9dc76; bold: true; margin: 0 0 1 0; }
h4 { fg: #fc9867; bold: true; }
p { margin: 0 0 1 0; }
a { fg: #78dce8; underline: true; }
a:hover { fg: #ffd866; }
a:focus { fg: #14161f; bg: #ffd866; underline: false; }
link { fg: #c5c8d6; padding: 0 1; }
link.current { fg: #14161f; bg: #78dce8; bold: true; }
link:hover { bg: #2c3150; }
link:focus { fg: #14161f; bg: #ffd866; }
button { fg: #14161f; bg: #78dce8; bold: true; }
button:hover { bg: #a6ecf4; }
button:focus { bg: #ffd866; }
b, strong { bold: true; }
i, em { italic: true; }
u { underline: true; }
s { strike: true; }
dim, small { dim: true; }
kbd { fg: #14161f; bg: #c5c8d6; bold: true; }
tt, code { fg: #ffb86c; bg: #232636; }
mark { fg: #14161f; bg: #ffd866; }
hr { fg: #3b4058; margin: 0 0 1 0; }
ul, ol { margin: 0 0 1 0; }
blockquote { fg: #a0a4b8; italic: true; padding: 0 0 0 2; margin: 0 0 1 0; }
table { margin: 0 0 1 0; border-fg: #3b4058; }
th { fg: #ffd866; bold: true; }
tabs { margin: 0 0 1 0; }
note { border: round; border-fg: #78dce8; padding: 0 1; margin: 0 0 1 0; }
warn { border: round; border-fg: #ff6188; padding: 0 1; margin: 0 0 1 0; }
center { align: center; }
"#;

fn parse_selector(s: &str) -> Option<Selector> {
    let s = s.trim();
    if s.is_empty() || s.contains(' ') {
        return None; // потомковые селекторы не поддерживаются
    }
    let mut sel = Selector::default();
    let mut cur = String::new();
    let mut kind = 't';
    let flush = |kind: char, cur: &mut String, sel: &mut Selector| {
        if !cur.is_empty() {
            match kind {
                't' => {
                    if cur != "*" {
                        sel.tag = Some(cur.clone())
                    }
                }
                '.' => sel.classes.push(cur.clone()),
                '#' => sel.id = Some(cur.clone()),
                _ => sel.pseudo.push(cur.clone()),
            }
        }
        cur.clear();
    };
    for c in s.chars() {
        if c == '.' || c == '#' || c == ':' {
            flush(kind, &mut cur, &mut sel);
            kind = c;
        } else {
            cur.push(c);
        }
    }
    flush(kind, &mut cur, &mut sel);
    Some(sel)
}

impl Stylesheet {
    pub fn new() -> Self {
        let mut s = Stylesheet::default();
        s.add(DEFAULT_CSS);
        s
    }

    pub fn add(&mut self, css: &str) {
        // Вырезаем комментарии /* */
        let mut text = String::new();
        let mut rest = css;
        while let Some(a) = rest.find("/*") {
            text.push_str(&rest[..a]);
            rest = rest[a..]
                .find("*/")
                .map(|b| &rest[a + b + 2..])
                .unwrap_or("");
        }
        text.push_str(rest);
        for block in text.split('}') {
            let Some((sels, body)) = block.split_once('{') else {
                continue;
            };
            let decls: Vec<(String, String)> = body
                .split(';')
                .filter_map(|d| d.split_once(':'))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .filter(|(k, _)| !k.is_empty())
                .collect();
            for sel in sels.split(',') {
                if let Some(sel) = parse_selector(sel) {
                    let spec = sel.id.is_some() as u32 * 100
                        + (sel.classes.len() + sel.pseudo.len()) as u32 * 10
                        + sel.tag.is_some() as u32;
                    let order = self.rules.len() as u32;
                    self.rules.push(Rule {
                        sel,
                        spec,
                        order,
                        decls: decls.clone(),
                    });
                }
            }
        }
        self.rules.sort_by_key(|r| (r.spec, r.order));
    }
}

/// Состояние для псевдоклассов.
#[derive(Clone, Copy, Default)]
pub struct UiState {
    pub focus: Option<NodeId>,
    pub hover: Option<NodeId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

impl Align {
    pub fn parse(s: &str) -> Align {
        match s.trim() {
            "center" | "middle" => Align::Center,
            "right" | "end" => Align::Right,
            _ => Align::Left,
        }
    }
    pub fn offset(self, avail: i32, used: i32) -> i32 {
        match self {
            Align::Left => 0,
            Align::Center => ((avail - used) / 2).max(0),
            Align::Right => (avail - used).max(0),
        }
    }
}

/// Вычисленный стиль элемента.
#[derive(Clone, Debug, Default)]
pub struct Computed {
    pub props: Vec<(String, String)>,
}

impl Computed {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.props
            .iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }
    pub fn color(&self, k: &str) -> Option<Rgb> {
        self.get(k).and_then(Rgb::parse)
    }
    pub fn flag(&self, k: &str) -> Option<bool> {
        self.get(k)
            .map(|v| matches!(v.trim(), "true" | "1" | "yes" | "on"))
    }
    pub fn int(&self, k: &str) -> Option<i32> {
        self.get(k)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|v| v.round() as i32)
    }
    /// Отступы в форме `1`, `1 2`, `1 2 3 4` → [top, right, bottom, left].
    pub fn sides(&self, k: &str) -> [i32; 4] {
        let Some(v) = self.get(k) else { return [0; 4] };
        let p: Vec<i32> = v
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        match p.len() {
            1 => [p[0]; 4],
            2 => [p[0], p[1], p[0], p[1]],
            3 => [p[0], p[1], p[2], p[1]],
            4 => [p[0], p[1], p[2], p[3]],
            _ => [0; 4],
        }
    }
    pub fn border(&self) -> BorderKind {
        self.get("border")
            .map(BorderKind::parse)
            .unwrap_or(BorderKind::None)
    }
    pub fn align(&self) -> Option<Align> {
        self.get("align").map(Align::parse)
    }
}

/// Наследуемый текстовый стиль.
#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub fg: Rgb,
    pub bg: Option<Rgb>,
    pub attr: u8,
    pub align: Align,
}

impl TextStyle {
    pub fn cell(&self) -> CellStyle {
        CellStyle {
            fg: Some(self.fg),
            bg: self.bg,
            attr: self.attr,
        }
    }

    /// Применить вычисленный стиль поверх унаследованного.
    pub fn apply(&self, c: &Computed) -> TextStyle {
        let mut t = *self;
        if let Some(f) = c.color("fg") {
            t.fg = f;
        }
        if let Some(b) = c.color("bg") {
            t.bg = Some(b);
        }
        let mut set = |k: &str, bit: u8| {
            if let Some(v) = c.flag(k) {
                if v {
                    t.attr |= bit
                } else {
                    t.attr &= !bit
                }
            }
        };
        set("bold", BOLD);
        set("italic", ITALIC);
        set("underline", UNDERLINE);
        set("dim", DIM);
        set("strike", STRIKE);
        if let Some(a) = c.align() {
            t.align = a;
        }
        t
    }
}

/// Ключи, которые считаются стилевыми и могут приходить из атрибутов.
const STYLE_KEYS: &[&str] = &[
    "fg",
    "bg",
    "bold",
    "italic",
    "underline",
    "dim",
    "strike",
    "align",
    "border",
    "border-fg",
    "border-bg",
    "padding",
    "margin",
    "width",
    "height",
    "display",
    "title",
    "title-fg",
    "gap",
    "box-align",
    "max-width",
];

pub fn compute(doc: &Doc, sheet: &Stylesheet, vars: &Vars, ui: UiState, id: NodeId) -> Computed {
    let n = doc.node(id);
    let mut out = Computed::default();
    let mut classes: Vec<String> = n
        .attr("class")
        .map(|c| c.split_whitespace().map(String::from).collect())
        .unwrap_or_default();
    // classif="active: expr; other: expr"
    if let Some(ci) = n.attr("classif") {
        for part in ci.split(';') {
            if let Some((c, e)) = part.split_once(':') {
                if eval_bool(e, vars) {
                    classes.push(c.trim().to_string());
                }
            }
        }
    }
    let nid = n.attr("id");
    for r in &sheet.rules {
        let s = &r.sel;
        if s.tag.as_deref().is_some_and(|t| t != n.tag) {
            continue;
        }
        if s.id.as_deref().is_some_and(|i| Some(i) != nid) {
            continue;
        }
        if !s.classes.iter().all(|c| classes.contains(c)) {
            continue;
        }
        if !s.pseudo.iter().all(|p| match p.as_str() {
            "focus" => ui.focus == Some(id),
            "hover" => ui.hover == Some(id),
            _ => false,
        }) {
            continue;
        }
        out.props.extend(r.decls.iter().cloned());
    }
    for (k, v) in &n.attrs {
        if STYLE_KEYS.contains(&k.as_str()) {
            out.props.push((k.clone(), interpolate(v, vars)));
        }
    }
    out
}
