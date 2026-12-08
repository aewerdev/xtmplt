//! DOM: разбор .tml (XML) в дерево узлов, `<include>`, HTML-сущности.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub type NodeId = usize;

#[derive(Clone, Debug)]
pub struct Node {
    /// Имя тега; для текстовых узлов — `#text`.
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<NodeId>,
    pub parent: Option<NodeId>,
}

impl Node {
    pub fn is_text(&self) -> bool {
        self.tag == "#text"
    }
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }
    pub fn has_class(&self, c: &str) -> bool {
        self.attr("class")
            .map(|s| s.split_whitespace().any(|x| x == c))
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub struct Doc {
    pub nodes: Vec<Node>,
    pub root: NodeId,
    pub ids: HashMap<String, NodeId>,
    pub path: PathBuf,
}

/// Именованные HTML-сущности, которых нет в XML. Заменяются до разбора.
const ENTITIES: &[(&str, &str)] = &[
    ("&nbsp;", "&#160;"),
    ("&mdash;", "—"),
    ("&ndash;", "–"),
    ("&laquo;", "«"),
    ("&raquo;", "»"),
    ("&rarr;", "→"),
    ("&larr;", "←"),
    ("&uarr;", "↑"),
    ("&darr;", "↓"),
    ("&times;", "×"),
    ("&infin;", "∞"),
    ("&le;", "≤"),
    ("&ge;", "≥"),
    ("&ne;", "≠"),
    ("&hellip;", "…"),
    ("&bull;", "•"),
    ("&copy;", "©"),
    ("&deg;", "°"),
    ("&middot;", "·"),
];

fn preprocess(src: &str) -> String {
    let mut s = src.to_string();
    for (k, v) in ENTITIES {
        if s.contains(k) {
            s = s.replace(k, v);
        }
    }
    s
}

impl Doc {
    pub fn load(path: &Path) -> Result<Doc, String> {
        let mut doc = Doc {
            nodes: vec![],
            root: 0,
            ids: HashMap::new(),
            path: path.to_path_buf(),
        };
        let root = doc.load_file(path, None, 0)?;
        doc.root = root.into_iter().next().ok_or("пустой документ")?;
        doc.reindex();
        Ok(doc)
    }

    pub fn parse_str(src: &str, base: &Path) -> Result<Doc, String> {
        let mut doc = Doc {
            nodes: vec![],
            root: 0,
            ids: HashMap::new(),
            path: base.to_path_buf(),
        };
        let roots = doc.parse_into(src, base, None, 0, false)?;
        doc.root = roots[0];
        doc.reindex();
        Ok(doc)
    }

    fn load_file(
        &mut self,
        path: &Path,
        parent: Option<NodeId>,
        depth: u32,
    ) -> Result<Vec<NodeId>, String> {
        let src =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        self.parse_into(&src, path, parent, depth, depth > 0)
            .map_err(|e| format!("{}: {}", path.display(), e))
    }

    /// Разобрать исходник. Для include (`splice = true`) возвращаются дети корня,
    /// чтобы фрагмент мог содержать несколько элементов верхнего уровня.
    fn parse_into(
        &mut self,
        src: &str,
        path: &Path,
        parent: Option<NodeId>,
        depth: u32,
        splice: bool,
    ) -> Result<Vec<NodeId>, String> {
        let src = preprocess(src);
        let opts = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let x = roxmltree::Document::parse_with_options(&src, opts).map_err(|e| e.to_string())?;
        let root = x.root_element();
        if splice && matches!(root.tag_name().name(), "fragment" | "tml") {
            let mut out = vec![];
            for c in root.children() {
                out.extend(self.convert(c, path, parent, depth)?);
            }
            Ok(out)
        } else {
            self.convert(root, path, parent, depth)
        }
    }

    fn convert(
        &mut self,
        x: roxmltree::Node,
        path: &Path,
        parent: Option<NodeId>,
        depth: u32,
    ) -> Result<Vec<NodeId>, String> {
        if x.is_text() {
            let t = x.text().unwrap_or("");
            let id = self.push(Node {
                tag: "#text".into(),
                attrs: vec![],
                text: t.to_string(),
                children: vec![],
                parent,
            });
            return Ok(vec![id]);
        }
        if !x.is_element() {
            return Ok(vec![]);
        }
        let tag = x.tag_name().name().to_string();
        if tag == "include" {
            let src = x.attribute("src").ok_or("<include> без атрибута src")?;
            if depth > 16 {
                return Err("слишком глубокая вложенность include".into());
            }
            let p = path.parent().unwrap_or(Path::new(".")).join(src);
            return self.load_file(&p, parent, depth + 1);
        }
        let attrs = x
            .attributes()
            .map(|a| (a.name().to_string(), a.value().to_string()))
            .collect();
        let id = self.push(Node {
            tag,
            attrs,
            text: String::new(),
            children: vec![],
            parent,
        });
        let mut kids = vec![];
        for c in x.children() {
            kids.extend(self.convert(c, path, Some(id), depth)?);
        }
        self.nodes[id].children = kids;
        Ok(vec![id])
    }

    fn push(&mut self, n: Node) -> NodeId {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    pub fn reindex(&mut self) {
        self.ids.clear();
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(id) = n.attr("id") {
                self.ids.insert(id.to_string(), i);
            }
        }
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn attr(&self, id: NodeId, k: &str) -> Option<&str> {
        self.nodes[id].attr(k)
    }

    pub fn set_attr(&mut self, id: NodeId, k: &str, v: &str) {
        let n = &mut self.nodes[id];
        if let Some(a) = n.attrs.iter_mut().find(|(a, _)| a == k) {
            if a.1 != v {
                a.1 = v.to_string();
            }
        } else {
            n.attrs.push((k.to_string(), v.to_string()));
        }
    }

    pub fn remove_attr(&mut self, id: NodeId, k: &str) {
        self.nodes[id].attrs.retain(|(a, _)| a != k);
    }

    pub fn by_id(&self, id: &str) -> Option<NodeId> {
        self.ids.get(id.trim_start_matches('#')).copied()
    }

    /// Простой селектор: `#id`, `.class` или имя тега.
    pub fn select(&self, sel: &str) -> Vec<NodeId> {
        let sel = sel.trim();
        if let Some(id) = sel.strip_prefix('#') {
            return self.by_id(id).into_iter().collect();
        }
        if let Some(c) = sel.strip_prefix('.') {
            return (0..self.nodes.len())
                .filter(|&i| self.nodes[i].has_class(c))
                .collect();
        }
        (0..self.nodes.len())
            .filter(|&i| self.nodes[i].tag == sel)
            .collect()
    }

    pub fn find_tag(&self, from: NodeId, tag: &str) -> Option<NodeId> {
        if self.nodes[from].tag == tag {
            return Some(from);
        }
        for &c in &self.nodes[from].children {
            if let Some(r) = self.find_tag(c, tag) {
                return Some(r);
            }
        }
        None
    }

    pub fn descendants(&self, from: NodeId, out: &mut Vec<NodeId>) {
        for &c in &self.nodes[from].children {
            out.push(c);
            self.descendants(c, out);
        }
    }

    /// Весь текст внутри узла (без разметки).
    pub fn text_content(&self, id: NodeId) -> String {
        let mut s = String::new();
        self.collect_text(id, &mut s);
        s
    }

    fn collect_text(&self, id: NodeId, s: &mut String) {
        let n = &self.nodes[id];
        if n.is_text() {
            s.push_str(&n.text);
        }
        for &c in &n.children {
            self.collect_text(c, s);
        }
    }

    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(move |&c| !self.nodes[c].is_text())
    }

    pub fn add_class(&mut self, id: NodeId, c: &str) {
        if !self.nodes[id].has_class(c) {
            let cur = self.attr(id, "class").unwrap_or("").to_string();
            let v = if cur.is_empty() {
                c.to_string()
            } else {
                format!("{} {}", cur, c)
            };
            self.set_attr(id, "class", &v);
        }
    }

    pub fn remove_class(&mut self, id: NodeId, c: &str) {
        if let Some(cur) = self.attr(id, "class") {
            let v: Vec<&str> = cur.split_whitespace().filter(|x| *x != c).collect();
            let v = v.join(" ");
            self.set_attr(id, "class", &v);
        }
    }
}

/// Убрать общий отступ у многострочного текста и пустые строки по краям.
pub fn dedent(s: &str) -> Vec<String> {
    let owned: Vec<String> = s.lines().map(|l| l.replace('\t', "    ")).collect();
    let lines: Vec<&str> = owned.iter().map(|l| l.as_str()).collect();
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map(|e| e + 1)
        .unwrap_or(start);
    let body = &lines[start..end.max(start)];
    let indent = body
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ').count())
        .min()
        .unwrap_or(0);
    body.iter()
        .map(|l| {
            l.chars()
                .skip(indent)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}
