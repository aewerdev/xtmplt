//! Движок страницы: загрузка .tml, переменные, действия, анимации, фокус,
//! прокрутка, рамка приложения (верхняя панель, боковое меню, строка состояния).
//!
//! Один и тот же `Engine` работает и в терминале, и в браузере (режим Web):
//! он принимает абстрактные события и выдаёт буфер ячеек.

use crate::anim::{parse_time, Animation, Effect, PlayState};
use crate::buffer::{Buffer, CellStyle, Hit, Rect, BOLD};
use crate::color::{theme, Rgb};
use crate::dom::{Doc, NodeId};
use crate::expr::{eval, eval_bool, interpolate, Vars};
use crate::layout::{
    collect_focusables, find_rect, is_focusable, layout, paint, Ctx, LBox, Widgets,
};
use crate::style::{Align, Stylesheet, TextStyle, UiState};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Tab,
    BackTab,
    Esc,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Backspace,
    Delete,
    F(u8),
}

impl Key {
    /// Имя клавиши для привязок `<key code="...">`.
    pub fn name(&self) -> String {
        match self {
            Key::Char(' ') => "space".into(),
            Key::Char(c) => c.to_string(),
            Key::Ctrl(c) => format!("ctrl+{}", c),
            Key::Enter => "enter".into(),
            Key::Tab => "tab".into(),
            Key::BackTab => "shift+tab".into(),
            Key::Esc => "esc".into(),
            Key::Up => "up".into(),
            Key::Down => "down".into(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
            Key::Home => "home".into(),
            Key::End => "end".into(),
            Key::Backspace => "backspace".into(),
            Key::Delete => "delete".into(),
            Key::F(n) => format!("f{}", n),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Key(Key),
    Click { x: i32, y: i32 },
    Wheel { x: i32, y: i32, delta: i32 },
    Move { x: i32, y: i32 },
    Resize { w: i32, h: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Terminal,
    Web,
}

/// Запросы движка к «хосту» (терминальному приложению или веб-сессии).
#[derive(Clone, Debug)]
pub enum Request {
    /// Открыть текущую страницу в браузере.
    OpenHtml {
        page: String,
    },
    /// Открыть внешнюю ссылку.
    OpenUrl(String),
    Quit,
    /// Страница сменилась (для веб-клиента — обновить адрес и заголовок).
    Navigated {
        page: String,
        title: String,
    },
}

/// Псевдо-узел кнопки «Open in HTML» в боковом меню.
pub const OPEN_HTML: NodeId = usize::MAX - 1;

struct Timer {
    every: f64,
    acc: f64,
    script: String,
    cond: Option<String>,
}

pub struct Page {
    pub doc: Doc,
    pub rel: String,
    pub title: String,
    sheet: Stylesheet,
    pub vars: Vars,
    anims: Vec<Animation>,
    widgets: Widgets,
    keys: Vec<(String, String)>,
    timers: Vec<Timer>,
    time: f64,
    scroll: i32,
    body: NodeId,
    sidebar: Option<NodeId>,
    layout: Option<LBox>,
    content_h: i32,
    viewport: Rect,
    focusables: Vec<NodeId>,
}

pub struct Engine {
    root: PathBuf,
    pub mode: Mode,
    pub page: Page,
    history: Vec<String>,
    pub requests: Vec<Request>,
    w: i32,
    h: i32,
    focus: Option<NodeId>,
    hover: Option<NodeId>,
    toast: Option<(String, f64)>,
    show_sidebar: bool,
    buf: Buffer,
}

fn error_page(msg: &str, rel: &str) -> Doc {
    let esc = msg
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let src = format!(
        "<tml title=\"Ошибка\"><body><h1>Не удалось открыть страницу</h1>\
         <warn title=\"{}\"><p>{}</p></warn><p>Нажмите <kbd>Backspace</kbd>, чтобы вернуться назад.</p></body></tml>",
        rel.replace('"', "'"),
        esc
    );
    Doc::parse_str(&src, Path::new(rel)).expect("error page")
}

impl Page {
    fn load(root: &Path, rel: &str, mode: Mode) -> Page {
        let path = root.join(rel);
        let doc = match Self::check_path(root, &path).and_then(|_| Doc::load(&path)) {
            Ok(d) => d,
            Err(e) => error_page(&e, rel),
        };
        Self::from_doc(doc, rel, mode)
    }

    fn check_path(root: &Path, p: &Path) -> Result<(), String> {
        let r = root.canonicalize().map_err(|e| e.to_string())?;
        let c = p
            .canonicalize()
            .map_err(|e| format!("{}: {}", p.display(), e))?;
        if !c.starts_with(&r) {
            return Err("путь за пределами сайта".into());
        }
        Ok(())
    }

    fn from_doc(mut doc: Doc, rel: &str, mode: Mode) -> Page {
        let root = doc.root;
        let title = doc
            .attr(root, "title")
            .map(String::from)
            .or_else(|| {
                doc.find_tag(root, "title")
                    .map(|t| doc.text_content(t).trim().to_string())
            })
            .unwrap_or_else(|| rel.to_string());
        let mut sheet = Stylesheet::new();
        let mut vars = Vars::new();
        vars.insert("page".into(), rel.to_string());
        vars.insert(
            "mode".into(),
            if mode == Mode::Web { "web" } else { "terminal" }.into(),
        );
        let mut all = vec![root];
        doc.descendants(root, &mut all);
        let mut anims = vec![];
        let mut keys = vec![];
        let mut timers = vec![];
        let dir = doc.path.parent().map(Path::to_path_buf).unwrap_or_default();
        for &id in &all {
            let tag = doc.node(id).tag.clone();
            match tag.as_str() {
                "style" => {
                    if let Some(src) = doc.attr(id, "src") {
                        if let Ok(css) = std::fs::read_to_string(dir.join(src)) {
                            sheet.add(&css);
                        }
                    }
                    sheet.add(&doc.text_content(id));
                }
                "var" => {
                    if let Some(n) = doc.attr(id, "name") {
                        let v = doc.attr(id, "value").unwrap_or("");
                        let v = interpolate(v, &vars);
                        vars.insert(n.to_string(), v);
                    }
                }
                "animation" => anims.push(Animation::from_node(&doc, id, anims.len())),
                "key" => {
                    if let (Some(c), Some(d)) = (doc.attr(id, "code"), doc.attr(id, "do")) {
                        for code in c.split(',') {
                            keys.push((code.trim().to_lowercase(), d.to_string()));
                        }
                    }
                }
                "timer" => timers.push(Timer {
                    every: parse_time(doc.attr(id, "every").unwrap_or("1s")).max(0.01),
                    acc: 0.0,
                    script: doc.attr(id, "do").unwrap_or("").to_string(),
                    cond: doc.attr(id, "if").map(String::from),
                }),
                "link" | "a" => {
                    if doc
                        .attr(id, "href")
                        .is_some_and(|h| h == rel || Path::new(rel).ends_with(h))
                    {
                        doc.add_class(id, "current");
                    }
                }
                _ => {}
            }
        }
        let mut widgets: Widgets = Default::default();
        for &id in &all {
            if let Some(w) = crate::widgets::create(&doc, id, &mut vars) {
                widgets.insert(id, RefCell::new(w));
            }
        }
        let body = doc.find_tag(root, "body").unwrap_or(root);
        let sidebar = doc.find_tag(root, "sidebar");
        Page {
            doc,
            rel: rel.to_string(),
            title,
            sheet,
            vars,
            anims,
            widgets,
            keys,
            timers,
            time: 0.0,
            scroll: 0,
            body,
            sidebar,
            layout: None,
            content_h: 0,
            viewport: Rect::default(),
            focusables: vec![],
        }
    }
}

/// Разбить скрипт на операторы по `;` (вне кавычек).
fn split_statements(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut q: Option<char> = None;
    for c in s.chars() {
        match q {
            Some(qc) if c == qc => {
                q = None;
                cur.push(c)
            }
            Some(_) => cur.push(c),
            None if c == '\'' || c == '"' => {
                q = Some(c);
                cur.push(c)
            }
            None if c == ';' => out.push(std::mem::take(&mut cur)),
            None => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Разбить оператор на слова (кавычки группируют).
fn words(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut q: Option<char> = None;
    for c in s.chars() {
        match q {
            Some(qc) if c == qc => q = None,
            Some(_) => cur.push(c),
            None if c == '\'' || c == '"' => q = Some(c),
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl Engine {
    pub fn new(root: &Path, page: &str, mode: Mode, w: i32, h: i32) -> Engine {
        let root = root.to_path_buf();
        let p = Page::load(&root, page, mode);
        let mut e = Engine {
            root,
            mode,
            page: p,
            history: vec![],
            requests: vec![],
            w,
            h,
            focus: None,
            hover: None,
            toast: None,
            show_sidebar: true,
            buf: Buffer::new(w, h),
        };
        e.on_loaded();
        e
    }

    pub fn page_rel(&self) -> &str {
        &self.page.rel
    }

    fn on_loaded(&mut self) {
        self.requests.push(Request::Navigated {
            page: self.page.rel.clone(),
            title: self.page.title.clone(),
        });
        let root = self.page.doc.root;
        if let Some(s) = self.page.doc.attr(root, "on-load").map(String::from) {
            self.run(&s);
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 4.0));
    }

    /// Перейти на страницу (путь относительно текущей).
    pub fn goto(&mut self, href: &str, push: bool) {
        let base = Path::new(&self.page.rel)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let target = base.join(href);
        // нормализуем ".." без обращения к ФС
        let mut parts: Vec<String> = vec![];
        for c in target.components() {
            match c {
                std::path::Component::ParentDir => {
                    parts.pop();
                }
                std::path::Component::Normal(s) => parts.push(s.to_string_lossy().into()),
                _ => {}
            }
        }
        let rel = parts.join("/");
        if push {
            self.history.push(self.page.rel.clone());
        }
        self.page = Page::load(&self.root, &rel, self.mode);
        self.focus = None;
        self.hover = None;
        self.on_loaded();
    }

    pub fn back(&mut self) {
        if let Some(p) = self.history.pop() {
            self.goto_abs(&p);
        }
    }

    fn goto_abs(&mut self, rel: &str) {
        self.page = Page::load(&self.root, rel, self.mode);
        self.focus = None;
        self.on_loaded();
    }

    // -----------------------------------------------------------------------
    // Действия

    /// Выполнить скрипт действий (операторы через `;`).
    pub fn run(&mut self, script: &str) {
        for st in split_statements(script) {
            self.run_one(&st, 0);
        }
    }

    fn sel(&self, s: &str) -> Vec<NodeId> {
        self.page.doc.select(s)
    }

    fn run_one(&mut self, st: &str, depth: u32) {
        if depth > 8 {
            return;
        }
        // if <expr> then <оператор> [else <оператор>]
        if let Some(rest) = st.strip_prefix("if ") {
            if let Some((cond, body)) = rest.split_once(" then ") {
                let (yes, no) = match body.split_once(" else ") {
                    Some((a, b)) => (a, Some(b)),
                    None => (body, None),
                };
                if eval_bool(cond, &self.page.vars) {
                    self.run_one(yes.trim(), depth + 1);
                } else if let Some(n) = no {
                    self.run_one(n.trim(), depth + 1);
                }
            }
            return;
        }
        let w = words(st);
        if w.is_empty() {
            return;
        }
        let arg = |i: usize| w.get(i).cloned().unwrap_or_default();
        match w[0].as_str() {
            "set" => {
                // set x = expr  |  set x expr
                let rest = st[3..].trim();
                let (name, expr) = match rest.split_once('=') {
                    Some((n, e)) if !n.trim().contains(' ') => {
                        (n.trim().to_string(), e.trim().to_string())
                    }
                    _ => {
                        let (n, e) = rest.split_once(' ').unwrap_or((rest, ""));
                        (n.to_string(), e.to_string())
                    }
                };
                let v = eval(&expr, &self.page.vars).to_string();
                self.page.vars.insert(name, v);
            }
            "inc" | "dec" => {
                let name = arg(1);
                let by = w
                    .get(2)
                    .map(|e| eval(e, &self.page.vars).num())
                    .unwrap_or(1.0);
                let cur = self
                    .page
                    .vars
                    .get(&name)
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let nv = if w[0] == "inc" { cur + by } else { cur - by };
                self.page.vars.insert(name, crate::expr::fmt_num(nv));
            }
            "toggle" => {
                let t = arg(1);
                if t.starts_with('#') || t.starts_with('.') {
                    for n in self.sel(&t) {
                        let hidden = self.page.doc.attr(n, "hidden") == Some("true");
                        self.page
                            .doc
                            .set_attr(n, "hidden", if hidden { "false" } else { "true" });
                    }
                } else {
                    let v = self
                        .page
                        .vars
                        .get(&t)
                        .map(|v| crate::expr::Value::from_str_auto(v).truthy());
                    self.page
                        .vars
                        .insert(t, if v.unwrap_or(false) { "0" } else { "1" }.into());
                }
            }
            "show" | "hide" => {
                for n in self.sel(&arg(1)) {
                    self.page.doc.set_attr(
                        n,
                        "hidden",
                        if w[0] == "hide" { "true" } else { "false" },
                    );
                }
            }
            "play" | "stop" | "pause" | "restart" | "resume" => {
                let id = arg(1);
                let ids: Vec<String> = if id == "all" || id.is_empty() {
                    self.page.anims.iter().map(|a| a.id.clone()).collect()
                } else {
                    vec![id]
                };
                for a in self.page.anims.iter_mut().filter(|a| ids.contains(&a.id)) {
                    match w[0].as_str() {
                        "play" | "resume" => a.play(),
                        "restart" => a.restart(),
                        "pause" => a.state = PlayState::Paused,
                        _ => {
                            a.state = PlayState::Stopped;
                            a.time = 0.0;
                        }
                    }
                }
            }
            "goto" => {
                let h = interpolate(&arg(1), &self.page.vars);
                self.goto(&h, true);
            }
            "back" => self.back(),
            "send" => {
                let targets = self.sel(&arg(1));
                let cmd = arg(2);
                let args: Vec<String> = w
                    .iter()
                    .skip(3)
                    .map(|a| interpolate(a, &self.page.vars))
                    .collect();
                for t in targets {
                    if let Some(wd) = self.page.widgets.get(&t) {
                        wd.borrow_mut().command(&cmd, &args, &mut self.page.vars);
                    }
                }
            }
            "select" => {
                let v = eval(&arg(2), &self.page.vars).to_string();
                for n in self.sel(&arg(1)) {
                    self.select_tab(n, v.parse().unwrap_or(0));
                }
            }
            "addclass" | "rmclass" | "toggleclass" => {
                let c = arg(2);
                for n in self.sel(&arg(1)) {
                    let has = self.page.doc.node(n).has_class(&c);
                    if w[0] == "addclass" || (w[0] == "toggleclass" && !has) {
                        self.page.doc.add_class(n, &c);
                    } else {
                        self.page.doc.remove_class(n, &c);
                    }
                }
            }
            "attr" => {
                let v = interpolate(
                    &w.iter().skip(3).cloned().collect::<Vec<_>>().join(" "),
                    &self.page.vars,
                );
                for n in self.sel(&arg(1)) {
                    self.page.doc.set_attr(n, &arg(2), &v);
                }
            }
            "focus" => self.focus = self.sel(&arg(1)).first().copied(),
            "scroll" => match arg(1).as_str() {
                "top" => self.page.scroll = 0,
                "bottom" => self.page.scroll = i32::MAX / 2,
                s => {
                    if let Some(n) = self.sel(s).first() {
                        if let Some(r) = self.page.layout.as_ref().and_then(|l| find_rect(l, *n)) {
                            self.page.scroll = r.y;
                        }
                    }
                }
            },
            "toast" => {
                let msg = interpolate(st[5..].trim().trim_matches(['"', '\'']), &self.page.vars);
                self.toast(msg);
            }
            "open-html" => self.requests.push(Request::OpenHtml {
                page: self.page.rel.clone(),
            }),
            "open" => self.requests.push(Request::OpenUrl(arg(1))),
            "quit" => {
                if self.mode == Mode::Terminal {
                    self.requests.push(Request::Quit)
                } else {
                    self.toast("В браузере просто закройте вкладку");
                }
            }
            "sidebar" => self.show_sidebar = !self.show_sidebar,
            other => self.toast(format!("Неизвестное действие: {}", other)),
        }
    }

    fn select_tab(&mut self, tabs: NodeId, idx: i32) {
        let n = self
            .page
            .doc
            .element_children(tabs)
            .filter(|&c| self.page.doc.node(c).tag == "tab")
            .count() as i32;
        if n == 0 {
            return;
        }
        let i = idx.rem_euclid(n);
        self.page.doc.set_attr(tabs, "selected", &i.to_string());
        if let Some(id) = self.page.doc.attr(tabs, "id").map(String::from) {
            self.page
                .vars
                .insert(format!("{}.selected", id), i.to_string());
        }
        if let Some(s) = self.page.doc.attr(tabs, "on-change").map(String::from) {
            self.run(&s);
        }
    }

    // -----------------------------------------------------------------------
    // События

    fn activate(&mut self, hit: Hit) {
        if hit.node == OPEN_HTML {
            self.requests.push(Request::OpenHtml {
                page: self.page.rel.clone(),
            });
            return;
        }
        let id = hit.node;
        if id >= self.page.doc.nodes.len() {
            return;
        }
        if let Some(w) = self.page.widgets.get(&id) {
            w.borrow_mut().click(hit.data, &mut self.page.vars);
        }
        let tag = self.page.doc.node(id).tag.clone();
        if tag == "tabs" {
            self.select_tab(id, hit.data as i32);
            return;
        }
        if let Some(s) = self.page.doc.attr(id, "on-click").map(String::from) {
            self.run(&s);
        }
        if let Some(href) = self.page.doc.attr(id, "href").map(String::from) {
            let href = interpolate(&href, &self.page.vars);
            if href.starts_with("http://") || href.starts_with("https://") {
                self.requests.push(Request::OpenUrl(href));
            } else if let Some(anchor) = href.strip_prefix('#') {
                self.run_one(&format!("scroll #{}", anchor), 0);
            } else {
                self.goto(&href, true);
            }
        }
    }

    fn move_focus(&mut self, dir: i32) {
        let f = &self.page.focusables;
        if f.is_empty() {
            return;
        }
        let n = f.len() as i32;
        let i = match self.focus.and_then(|x| f.iter().position(|&y| y == x)) {
            Some(i) => (i as i32 + dir).rem_euclid(n),
            None => {
                if dir > 0 {
                    0
                } else {
                    n - 1
                }
            }
        };
        self.focus = Some(f[i as usize]);
        self.scroll_to_focus();
    }

    fn scroll_to_focus(&mut self) {
        let Some(f) = self.focus else { return };
        let Some(r) = self.page.layout.as_ref().and_then(|l| find_rect(l, f)) else {
            return;
        };
        let vh = self.page.viewport.h;
        if r.y < self.page.scroll {
            self.page.scroll = (r.y - 1).max(0);
        } else if r.bottom() > self.page.scroll + vh {
            self.page.scroll = r.bottom() - vh + 1;
        }
    }

    pub fn handle(&mut self, ev: Event) {
        match ev {
            Event::Resize { w, h } => {
                self.w = w.max(1);
                self.h = h.max(1);
            }
            Event::Move { x, y } => {
                self.hover = self.buf.hit_at(x, y).map(|h| h.node);
            }
            Event::Wheel { delta, .. } => self.page.scroll += delta * 3,
            Event::Click { x, y } => {
                if let Some(hit) = self.buf.hit_at(x, y) {
                    if hit.node == OPEN_HTML
                        || (hit.node < self.page.doc.nodes.len()
                            && is_focusable(&self.page.doc, hit.node))
                    {
                        self.focus = Some(hit.node);
                    }
                    self.activate(hit);
                }
            }
            Event::Key(k) => self.key(k),
        }
        self.clamp_scroll();
    }

    fn key(&mut self, k: Key) {
        // вкладки в фокусе перехватывают стрелки
        if let Some(f) = self.focus {
            if f < self.page.doc.nodes.len() && self.page.doc.node(f).tag == "tabs" {
                let cur: i32 = self
                    .page
                    .doc
                    .attr(f, "selected")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                match k {
                    Key::Left => return self.select_tab(f, cur - 1),
                    Key::Right | Key::Enter => return self.select_tab(f, cur + 1),
                    _ => {}
                }
            }
        }
        // Enter/Space по элементу в фокусе важнее привязок страницы
        if matches!(k, Key::Enter | Key::Char(' ')) {
            if let Some(f) = self.focus {
                return self.activate(Hit { node: f, data: 0 });
            }
        }
        let name = k.name();
        let bound: Vec<String> = self
            .page
            .keys
            .iter()
            .filter(|(c, _)| *c == name)
            .map(|(_, d)| d.clone())
            .collect();
        if !bound.is_empty() {
            for b in bound {
                self.run(&b);
            }
            return;
        }
        let vh = self.page.viewport.h.max(1);
        match k {
            Key::Tab => self.move_focus(1),
            Key::BackTab => self.move_focus(-1),
            Key::Enter | Key::Char(' ') => {
                if let Some(f) = self.focus {
                    self.activate(Hit { node: f, data: 0 });
                } else if k == Key::Char(' ') {
                    self.page.scroll += vh - 2;
                }
            }
            Key::Up => self.page.scroll -= 1,
            Key::Down => self.page.scroll += 1,
            Key::PageUp => self.page.scroll -= vh - 2,
            Key::PageDown => self.page.scroll += vh - 2,
            Key::Home => self.page.scroll = 0,
            Key::End => self.page.scroll = i32::MAX / 2,
            Key::Backspace => self.back(),
            Key::Esc => self.focus = None,
            Key::F(2) => self.show_sidebar = !self.show_sidebar,
            Key::Char('o') => self.requests.push(Request::OpenHtml {
                page: self.page.rel.clone(),
            }),
            Key::Char('q') | Key::Ctrl('c') => {
                if self.mode == Mode::Terminal {
                    self.requests.push(Request::Quit)
                }
            }
            _ => {}
        }
    }

    fn clamp_scroll(&mut self) {
        let max = (self.page.content_h - self.page.viewport.h).max(0);
        self.page.scroll = self.page.scroll.clamp(0, max);
    }

    // -----------------------------------------------------------------------
    // Время

    pub fn tick(&mut self, dt: f64) {
        self.page.time += dt;
        let mut effects = vec![];
        let mut ended = vec![];
        for a in &mut self.page.anims {
            if a.tick(dt, &mut effects) {
                if let Some(s) = &a.on_end {
                    ended.push(s.clone());
                }
            }
        }
        for e in effects {
            match e {
                Effect::Attr(n, k, v) => self.page.doc.set_attr(n, &k, &v),
                Effect::Var(k, v) => {
                    self.page.vars.insert(k, v);
                }
            }
        }
        for s in ended {
            self.run(&s);
        }
        let mut fire = vec![];
        for t in &mut self.page.timers {
            if t.cond
                .as_ref()
                .is_some_and(|c| !eval_bool(c, &self.page.vars))
            {
                t.acc = 0.0;
                continue;
            }
            t.acc += dt;
            while t.acc >= t.every {
                t.acc -= t.every;
                fire.push(t.script.clone());
            }
        }
        for s in fire {
            self.run(&s);
        }
        for w in self.page.widgets.values() {
            w.borrow_mut().tick(dt, &mut self.page.vars);
        }
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
            if *t <= 0.0 {
                self.toast = None;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Отрисовка

    pub fn render(&mut self) -> &Buffer {
        if self.buf.w != self.w || self.buf.h != self.h {
            self.buf = Buffer::new(self.w, self.h);
        }
        self.buf.clear(theme::BG);
        let (w, h) = (self.w, self.h);
        let ui = UiState {
            focus: self.focus,
            hover: self.hover,
        };
        let base = TextStyle {
            fg: theme::FG,
            bg: None,
            attr: 0,
            align: Align::Left,
        };
        let full = self.buf.full();

        // --- боковое меню
        let side_w = if self.show_sidebar && w >= 60 {
            self.page
                .sidebar
                .and_then(|s| self.page.doc.attr(s, "width"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(26)
        } else {
            0
        };
        let mut side_focus = vec![];
        if side_w > 0 {
            let sr = Rect::new(0, 1, side_w, h - 2);
            self.buf.fill_bg(&full, sr, theme::PANEL);
            for y in sr.y..sr.bottom() {
                self.buf
                    .put(&full, side_w, y, '│', &CellStyle::fg(theme::BORDER));
            }
            let btn_y = h - 3;
            let side_clip = Rect::new(0, 1, side_w, (btn_y - 2).max(0));
            if let Some(s) = self.page.sidebar {
                let ctx = Ctx {
                    doc: &self.page.doc,
                    sheet: &self.page.sheet,
                    vars: &self.page.vars,
                    ui,
                    time: self.page.time,
                    widgets: &self.page.widgets,
                };
                let sts = TextStyle {
                    fg: Rgb::hex(0xc5c8d6),
                    ..base
                };
                // сам <sidebar> скрыт как обычный элемент — раскладываем детей
                let mut y = 2;
                for c in self.page.doc.node(s).children.clone() {
                    if let Some(b) = layout(&ctx, c, 1, y, side_w - 2, sts, false) {
                        y += b.adv;
                        paint(&ctx, &b, &mut self.buf, &side_clip, 0, 0);
                        collect_focusables(&self.page.doc, &b, &mut side_focus);
                    }
                }
            }
            // кнопка Open in HTML
            let focused = self.focus == Some(OPEN_HTML);
            let hovered = self.hover == Some(OPEN_HTML);
            let label = if self.mode == Mode::Web {
                "⇱ Open in HTML ✓"
            } else {
                "⇱ Open in HTML"
            };
            let bg = if focused {
                theme::FOCUS
            } else if hovered {
                Rgb::hex(0xa6ecf4)
            } else {
                theme::ACCENT
            };
            let br = Rect::new(1, btn_y, side_w - 2, 1);
            self.buf.fill_bg(&full, br, bg);
            let lx = 1 + ((side_w - 2) - crate::buffer::str_width(label)) / 2;
            self.buf.put_str(
                &full,
                lx,
                btn_y,
                label,
                &CellStyle {
                    fg: Some(theme::BG),
                    bg: Some(bg),
                    attr: BOLD,
                },
            );
            self.buf.set_hit(
                &full,
                br,
                Hit {
                    node: OPEN_HTML,
                    data: 0,
                },
            );
            self.buf.put_str(
                &full,
                2,
                btn_y + 1,
                if self.mode == Mode::Web {
                    "зеркало в браузере"
                } else {
                    "[o] локальный сервер"
                },
                &CellStyle::fg(theme::MUTED),
            );
        }

        // --- основная область
        let cx = if side_w > 0 { side_w + 3 } else { 2 };
        let cw = (w - cx - 3).max(10);
        let vp = Rect::new(cx, 1, cw, (h - 2).max(1));
        self.page.viewport = vp;
        let lb = {
            let ctx = Ctx {
                doc: &self.page.doc,
                sheet: &self.page.sheet,
                vars: &self.page.vars,
                ui,
                time: self.page.time,
                widgets: &self.page.widgets,
            };
            let lb = layout(&ctx, self.page.body, cx, 0, cw, base, false);
            if let Some(b) = &lb {
                self.page.content_h = b.adv + 1;
                let max = (self.page.content_h - vp.h).max(0);
                self.page.scroll = self.page.scroll.clamp(0, max);
                paint(&ctx, b, &mut self.buf, &vp, 0, vp.y - self.page.scroll);
            }
            lb
        };
        let mut focusables = vec![];
        if let Some(b) = &lb {
            collect_focusables(&self.page.doc, b, &mut focusables);
        }
        focusables.extend(side_focus);
        if side_w > 0 {
            focusables.push(OPEN_HTML);
        }
        self.page.focusables = focusables;
        self.page.layout = lb;

        // --- полоса прокрутки
        if self.page.content_h > vp.h {
            let sx = w - 1;
            let track = vp.h;
            let thumb = ((vp.h as f64 / self.page.content_h as f64) * track as f64)
                .ceil()
                .max(1.0) as i32;
            let maxs = (self.page.content_h - vp.h).max(1);
            let pos =
                ((self.page.scroll as f64 / maxs as f64) * (track - thumb) as f64).round() as i32;
            for i in 0..track {
                let (ch, col) = if i >= pos && i < pos + thumb {
                    ('┃', theme::ACCENT)
                } else {
                    ('│', theme::BORDER)
                };
                self.buf.put(&full, sx, vp.y + i, ch, &CellStyle::fg(col));
            }
        }

        // --- верхняя панель
        let top = Rect::new(0, 0, w, 1);
        self.buf.fill_bg(&full, top, theme::BAR);
        let mut x = self.buf.put_str(
            &full,
            1,
            0,
            " ◆ TML ",
            &CellStyle::fgbg(theme::BG, theme::ACCENT).bold(),
        ) + 2;
        x += self.buf.put_str(
            &full,
            x,
            0,
            &self.page.title,
            &CellStyle::fg(theme::FG).bold(),
        );
        let right = format!("{}  ", self.page.rel);
        let rw = crate::buffer::str_width(&right);
        if w - rw > x + 2 {
            self.buf
                .put_str(&full, w - rw, 0, &right, &CellStyle::fg(theme::MUTED));
        }

        // --- строка состояния
        let sy = h - 1;
        self.buf.fill_bg(&full, Rect::new(0, sy, w, 1), theme::BAR);
        if let Some((t, _)) = &self.toast {
            let t = format!(" {} ", t);
            self.buf
                .fill_bg(&full, Rect::new(0, sy, w, 1), theme::ACCENT2);
            self.buf.put_str(
                &full,
                1,
                sy,
                &t,
                &CellStyle::fgbg(theme::BG, theme::ACCENT2).bold(),
            );
        } else {
            let hints: &[(&str, &str)] = if self.mode == Mode::Web {
                &[
                    ("Tab", "фокус"),
                    ("Enter", "выбрать"),
                    ("↑↓ PgUp PgDn", "прокрутка"),
                    ("Bksp", "назад"),
                    ("F2", "меню"),
                ]
            } else {
                &[
                    ("Tab", "фокус"),
                    ("Enter", "выбрать"),
                    ("↑↓ PgUp PgDn", "прокрутка"),
                    ("Bksp", "назад"),
                    ("F2", "меню"),
                    ("o", "HTML"),
                    ("q", "выход"),
                ]
            };
            let mut x = 1;
            for (k, d) in hints {
                x += self.buf.put_str(
                    &full,
                    x,
                    sy,
                    &format!(" {} ", k),
                    &CellStyle::fgbg(theme::BG, theme::MUTED).bold(),
                );
                x += self.buf.put_str(
                    &full,
                    x,
                    sy,
                    &format!(" {}  ", d),
                    &CellStyle::fg(theme::FG),
                );
                if x > w - 10 {
                    break;
                }
            }
        }
        &self.buf
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }
}
