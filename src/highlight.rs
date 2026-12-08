//! Подсветка синтаксиса: C/C++, Rust, Python, TML/XML, а также «plain».

use crate::color::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tk {
    Plain,
    Keyword,
    Type,
    Str,
    Num,
    Comment,
    Func,
    Macro,
    Preproc,
    Attr,
    Punct,
    Const,
    Tag,
    AttrName,
    Lifetime,
}

impl Tk {
    pub fn color(self) -> Rgb {
        Rgb::hex(match self {
            Tk::Plain => 0xd4d7e0,
            Tk::Keyword => 0xc678dd,
            Tk::Type => 0xe5c07b,
            Tk::Str => 0x98c379,
            Tk::Num => 0xd19a66,
            Tk::Comment => 0x6b7385,
            Tk::Func => 0x61afef,
            Tk::Macro => 0x56b6c2,
            Tk::Preproc => 0xc678dd,
            Tk::Attr => 0xe06c75,
            Tk::Punct => 0x9aa1b5,
            Tk::Const => 0xd19a66,
            Tk::Tag => 0xe06c75,
            Tk::AttrName => 0xd19a66,
            Tk::Lifetime => 0x56b6c2,
        })
    }
    pub fn italic(self) -> bool {
        self == Tk::Comment
    }
}

struct Lang {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    consts: &'static [&'static str],
    line_comment: &'static str,
    block_comment: Option<(&'static str, &'static str)>,
    hash_preproc: bool,
    rust: bool,
    python: bool,
}

const CPP: Lang = Lang {
    keywords: &[
        "auto",
        "break",
        "case",
        "const",
        "continue",
        "default",
        "do",
        "else",
        "for",
        "if",
        "return",
        "struct",
        "class",
        "public",
        "private",
        "protected",
        "template",
        "typename",
        "using",
        "namespace",
        "new",
        "delete",
        "while",
        "switch",
        "static",
        "inline",
        "constexpr",
        "operator",
        "sizeof",
        "typedef",
        "enum",
        "virtual",
        "override",
        "static_cast",
        "const_cast",
        "noexcept",
        "this",
        "throw",
        "try",
        "catch",
    ],
    types: &[
        "int",
        "long",
        "short",
        "unsigned",
        "signed",
        "char",
        "bool",
        "double",
        "float",
        "void",
        "size_t",
        "vector",
        "priority_queue",
        "pair",
        "greater",
        "string",
        "std",
        "map",
        "array",
        "uint64_t",
        "int64_t",
        "uint32_t",
        "int32_t",
        "numeric_limits",
        "tuple",
        "Edge",
        "Graph",
        "optional",
        "deque",
        "unordered_map",
        "set",
    ],
    consts: &["true", "false", "nullptr", "NULL", "INF"],
    line_comment: "//",
    block_comment: Some(("/*", "*/")),
    hash_preproc: true,
    rust: false,
    python: false,
};

const RUST: Lang = Lang {
    keywords: &[
        "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "for", "in",
        "while", "loop", "if", "else", "match", "return", "as", "const", "static", "ref", "move",
        "where", "self", "crate", "super", "break", "continue", "type", "dyn", "unsafe", "async",
        "await", "derive",
    ],
    types: &[
        "i8",
        "i16",
        "i32",
        "i64",
        "i128",
        "u8",
        "u16",
        "u32",
        "u64",
        "u128",
        "usize",
        "isize",
        "f32",
        "f64",
        "bool",
        "char",
        "str",
        "String",
        "Vec",
        "Option",
        "Result",
        "BinaryHeap",
        "Reverse",
        "HashMap",
        "Box",
        "Self",
        "Edge",
        "Graph",
        "Ordering",
        "VecDeque",
    ],
    consts: &["true", "false", "Some", "None", "Ok", "Err", "MAX", "INF"],
    line_comment: "//",
    block_comment: Some(("/*", "*/")),
    hash_preproc: false,
    rust: true,
    python: false,
};

const PYTHON: Lang = Lang {
    keywords: &[
        "def", "return", "if", "elif", "else", "for", "in", "while", "import", "from", "as",
        "class", "with", "not", "and", "or", "is", "pass", "break", "continue", "lambda", "yield",
        "try", "except", "finally", "raise", "global", "nonlocal", "del", "assert",
    ],
    types: &[
        "int",
        "float",
        "str",
        "list",
        "dict",
        "set",
        "tuple",
        "bool",
        "heapq",
        "math",
        "len",
        "range",
        "print",
        "min",
        "max",
        "enumerate",
        "sorted",
        "reversed",
        "defaultdict",
    ],
    consts: &["None", "True", "False", "INF"],
    line_comment: "#",
    block_comment: None,
    hash_preproc: false,
    rust: false,
    python: true,
};

const PLAIN: Lang = Lang {
    keywords: &[],
    types: &[],
    consts: &[],
    line_comment: "\u{0}",
    block_comment: None,
    hash_preproc: false,
    rust: false,
    python: false,
};

pub type Line = Vec<(String, Tk)>;

fn push(out: &mut Vec<Line>, s: &str, k: Tk) {
    let mut first = true;
    for part in s.split('\n') {
        if !first {
            out.push(vec![]);
        }
        first = false;
        if !part.is_empty() {
            let l = out.last_mut().unwrap();
            match l.last_mut() {
                Some((t, kk)) if *kk == k => t.push_str(part),
                _ => l.push((part.to_string(), k)),
            }
        }
    }
}

pub fn highlight(lang: &str, code: &str) -> Vec<Line> {
    match lang {
        "xml" | "tml" | "html" => return highlight_xml(code),
        _ => {}
    }
    let l = match lang {
        "cpp" | "c++" | "c" | "cc" | "hpp" => &CPP,
        "rust" | "rs" => &RUST,
        "python" | "py" => &PYTHON,
        _ => &PLAIN,
    };
    let cs: Vec<char> = code.chars().collect();
    let mut out: Vec<Line> = vec![vec![]];
    let mut i = 0;
    let n = cs.len();
    let starts = |i: usize, s: &str| -> bool {
        let sc: Vec<char> = s.chars().collect();
        i + sc.len() <= n && cs[i..i + sc.len()] == sc[..]
    };
    let mut line_start = true;
    while i < n {
        let c = cs[i];
        if c == '\n' {
            push(&mut out, "\n", Tk::Plain);
            i += 1;
            line_start = true;
            continue;
        }
        if c == ' ' || c == '\t' {
            push(&mut out, if c == '\t' { "    " } else { " " }, Tk::Plain);
            i += 1;
            continue;
        }
        let was_line_start = line_start;
        line_start = false;
        if std::ptr::eq(l, &PLAIN) {
            let st = i;
            while i < n && cs[i] != '\n' {
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Plain);
            continue;
        }
        // комментарии
        if starts(i, l.line_comment) {
            let st = i;
            while i < n && cs[i] != '\n' {
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Comment);
            continue;
        }
        if let Some((a, b)) = l.block_comment {
            if starts(i, a) {
                let st = i;
                i += a.len();
                while i < n && !starts(i, b) {
                    i += 1;
                }
                i = (i + b.len()).min(n);
                push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Comment);
                continue;
            }
        }
        // препроцессор C++
        if l.hash_preproc && c == '#' && was_line_start {
            let st = i;
            while i < n && cs[i] != '\n' {
                i += 1;
            }
            let s: String = cs[st..i].iter().collect();
            if let Some(p) = s.find(['<', '"']) {
                push(&mut out, &s[..p], Tk::Preproc);
                push(&mut out, &s[p..], Tk::Str);
            } else {
                push(&mut out, &s, Tk::Preproc);
            }
            continue;
        }
        // атрибуты Rust #[...]
        if l.rust && c == '#' && i + 1 < n && (cs[i + 1] == '[' || cs[i + 1] == '!') {
            let st = i;
            let mut depth = 0;
            while i < n {
                if cs[i] == '[' {
                    depth += 1;
                }
                if cs[i] == ']' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Attr);
            continue;
        }
        // декораторы Python
        if l.python && c == '@' {
            let st = i;
            i += 1;
            while i < n && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '.') {
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Attr);
            continue;
        }
        // строки
        if c == '"' || c == '\'' {
            // лайфтайм Rust: 'a без закрывающей кавычки
            if l.rust && c == '\'' && i + 2 < n && cs[i + 1].is_alphabetic() && cs[i + 2] != '\'' {
                let st = i;
                i += 1;
                while i < n && (cs[i].is_alphanumeric() || cs[i] == '_') {
                    i += 1;
                }
                push(
                    &mut out,
                    &cs[st..i].iter().collect::<String>(),
                    Tk::Lifetime,
                );
                continue;
            }
            let st = i;
            let triple = l.python && starts(i, &c.to_string().repeat(3));
            if triple {
                let q: String = c.to_string().repeat(3);
                i += 3;
                while i < n && !starts(i, &q) {
                    i += 1;
                }
                i = (i + 3).min(n);
            } else {
                i += 1;
                while i < n && cs[i] != c && cs[i] != '\n' {
                    if cs[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(n);
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Str);
            continue;
        }
        if c.is_ascii_digit() {
            let st = i;
            while i < n && (cs[i].is_ascii_alphanumeric() || cs[i] == '.' || cs[i] == '_') {
                if cs[i] == '.' && i + 1 < n && cs[i + 1] == '.' {
                    break;
                }
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Num);
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < n && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let w: String = cs[st..i].iter().collect();
            // следующий значимый символ
            let mut j = i;
            while j < n && cs[j] == ' ' {
                j += 1;
            }
            let next = cs.get(j).copied().unwrap_or(' ');
            let kind = if l.rust && i < n && cs[i] == '!' {
                i += 1;
                push(&mut out, &(w.clone() + "!"), Tk::Macro);
                continue;
            } else if l.keywords.contains(&w.as_str()) {
                Tk::Keyword
            } else if l.consts.contains(&w.as_str()) {
                Tk::Const
            } else if l.types.contains(&w.as_str()) {
                if next == '(' && l.python {
                    Tk::Func
                } else {
                    Tk::Type
                }
            } else if next == '(' {
                Tk::Func
            } else if w.chars().next().is_some_and(|c| c.is_uppercase())
                && w.chars()
                    .all(|c| c.is_uppercase() || c == '_' || c.is_ascii_digit())
                && w.len() > 1
            {
                Tk::Const
            } else if w.chars().next().is_some_and(|c| c.is_uppercase()) && !l.python {
                Tk::Type
            } else {
                Tk::Plain
            };
            push(&mut out, &w, kind);
            continue;
        }
        push(&mut out, &c.to_string(), Tk::Punct);
        i += 1;
    }
    out
}

fn highlight_xml(code: &str) -> Vec<Line> {
    let cs: Vec<char> = code.chars().collect();
    let n = cs.len();
    let mut out: Vec<Line> = vec![vec![]];
    let mut i = 0;
    while i < n {
        if code_starts(&cs, i, "<!--") {
            let st = i;
            while i < n && !code_starts(&cs, i, "-->") {
                i += 1;
            }
            i = (i + 3).min(n);
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Comment);
            continue;
        }
        if cs[i] == '<' {
            // тег
            let st = i;
            i += 1;
            while i < n && (cs[i] == '/' || cs[i] == '?' || cs[i] == '!') {
                i += 1;
            }
            while i < n && (cs[i].is_alphanumeric() || cs[i] == '-' || cs[i] == '_' || cs[i] == ':')
            {
                i += 1;
            }
            push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Tag);
            // атрибуты
            while i < n && cs[i] != '>' {
                let c = cs[i];
                if c == '"' || c == '\'' {
                    let st = i;
                    i += 1;
                    while i < n && cs[i] != c {
                        i += 1;
                    }
                    i = (i + 1).min(n);
                    push(&mut out, &cs[st..i].iter().collect::<String>(), Tk::Str);
                } else if c.is_alphabetic() {
                    let st = i;
                    while i < n
                        && (cs[i].is_alphanumeric() || cs[i] == '-' || cs[i] == '_' || cs[i] == ':')
                    {
                        i += 1;
                    }
                    push(
                        &mut out,
                        &cs[st..i].iter().collect::<String>(),
                        Tk::AttrName,
                    );
                } else if c == '/' || c == '?' || c == '=' {
                    push(&mut out, &c.to_string(), Tk::Punct);
                    i += 1;
                } else {
                    push(&mut out, &c.to_string(), Tk::Plain);
                    i += 1;
                }
            }
            if i < n {
                push(&mut out, ">", Tk::Tag);
                i += 1;
            }
            continue;
        }
        let st = i;
        while i < n && cs[i] != '<' {
            i += 1;
        }
        let text: String = cs[st..i].iter().collect();
        // подсветим {{ }} внутри текста
        let mut rest = text.as_str();
        while let Some(a) = rest.find("{{") {
            push(&mut out, &rest[..a], Tk::Plain);
            let b = rest[a..]
                .find("}}")
                .map(|b| a + b + 2)
                .unwrap_or(rest.len());
            push(&mut out, &rest[a..b], Tk::Macro);
            rest = &rest[b..];
        }
        push(&mut out, rest, Tk::Plain);
    }
    out
}

fn code_starts(cs: &[char], i: usize, s: &str) -> bool {
    let sc: Vec<char> = s.chars().collect();
    i + sc.len() <= cs.len() && cs[i..i + sc.len()] == sc[..]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_tokens() {
        let l = highlight("rust", "let mut d = vec![0u64; n]; // dist\nfn f<'a>() {}");
        assert_eq!(l.len(), 2);
        assert!(l[0].iter().any(|(t, k)| t == "vec!" && *k == Tk::Macro));
        assert!(l[0].iter().any(|(_, k)| *k == Tk::Comment));
        assert!(l[1].iter().any(|(t, k)| t == "'a" && *k == Tk::Lifetime));
    }
    #[test]
    fn py_cpp() {
        let l = highlight("python", "def f(x):\n    return '''a'''  # c");
        assert!(l[0].iter().any(|(t, k)| t == "def" && *k == Tk::Keyword));
        let c = highlight("cpp", "#include <queue>\nint main() {}");
        assert_eq!(c[0][0].1, Tk::Preproc);
        assert!(c[1].iter().any(|(t, k)| t == "main" && *k == Tk::Func));
    }
}
