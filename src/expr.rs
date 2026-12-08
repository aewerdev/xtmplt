//! Мини-язык выражений: переменные, числа, строки, сравнения, логика,
//! арифметика, тернарный оператор и интерполяция `{{ ... }}`.

use std::collections::HashMap;

pub type Vars = HashMap<String, String>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Str(String),
}

impl Value {
    pub fn from_str_auto(s: &str) -> Value {
        match s.trim().parse::<f64>() {
            Ok(n) if !s.trim().is_empty() => Value::Num(n),
            _ => Value::Str(s.to_string()),
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Value::Num(n) => *n != 0.0,
            Value::Str(s) => !(s.is_empty() || s == "false" || s == "0"),
        }
    }
    pub fn num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(s) => s.trim().parse().unwrap_or(0.0),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Num(n) => f.write_str(&fmt_num(*n)),
            Value::Str(s) => f.write_str(s),
        }
    }
}

pub fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{:.3}", n);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
}

const OPS: &[&str] = &[
    "==", "!=", "<=", ">=", "&&", "||", "<", ">", "!", "+", "-", "*", "/", "%", "(", ")", "?", ":",
];

fn lex(s: &str) -> Vec<Tok> {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            let t: String = cs[st..i].iter().collect();
            out.push(Tok::Num(t.parse().unwrap_or(0.0)));
            continue;
        }
        if c == '\'' || c == '"' {
            let q = c;
            i += 1;
            let st = i;
            while i < cs.len() && cs[i] != q {
                i += 1;
            }
            out.push(Tok::Str(cs[st..i.min(cs.len())].iter().collect()));
            i += 1;
            continue;
        }
        if c.is_alphanumeric() || c == '_' || c == '$' {
            let st = i;
            while i < cs.len()
                && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '.' || cs[i] == '$')
            {
                i += 1;
            }
            let t: String = cs[st..i].iter().collect();
            out.push(Tok::Ident(t.trim_start_matches('$').to_string()));
            continue;
        }
        let rest: String = cs[i..(i + 2).min(cs.len())].iter().collect();
        if let Some(op) = OPS.iter().find(|op| rest.starts_with(**op)) {
            out.push(Tok::Op(op));
            i += op.chars().count();
            continue;
        }
        i += 1; // неизвестный символ пропускаем
    }
    out
}

struct P<'a> {
    t: Vec<Tok>,
    i: usize,
    vars: &'a Vars,
}

impl<'a> P<'a> {
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.t.get(self.i), Some(Tok::Op(o)) if *o == op)
    }
    fn eat(&mut self, op: &str) -> bool {
        if self.peek_op(op) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn ternary(&mut self) -> Value {
        let c = self.or();
        if self.eat("?") {
            let a = self.ternary();
            self.eat(":");
            let b = self.ternary();
            return if c.truthy() { a } else { b };
        }
        c
    }
    fn or(&mut self) -> Value {
        let mut l = self.and();
        while self.eat("||") {
            let r = self.and();
            l = if l.truthy() { l } else { r };
        }
        l
    }
    fn and(&mut self) -> Value {
        let mut l = self.cmp();
        while self.eat("&&") {
            let r = self.cmp();
            l = if l.truthy() { r } else { l };
        }
        l
    }
    fn cmp(&mut self) -> Value {
        let l = self.add();
        for op in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.eat(op) {
                let r = self.add();
                let res = match (&l, &r) {
                    (Value::Num(a), Value::Num(b)) => match op {
                        "==" => a == b,
                        "!=" => a != b,
                        "<=" => a <= b,
                        ">=" => a >= b,
                        "<" => a < b,
                        _ => a > b,
                    },
                    _ => {
                        let (a, b) = (l.to_string(), r.to_string());
                        match op {
                            "==" => a == b,
                            "!=" => a != b,
                            "<=" => a <= b,
                            ">=" => a >= b,
                            "<" => a < b,
                            _ => a > b,
                        }
                    }
                };
                return Value::Num(res as i32 as f64);
            }
        }
        l
    }
    fn add(&mut self) -> Value {
        let mut l = self.mul();
        loop {
            if self.eat("+") {
                let r = self.mul();
                l = match (&l, &r) {
                    (Value::Num(a), Value::Num(b)) => Value::Num(a + b),
                    _ => Value::Str(l.to_string() + &r.to_string()),
                };
            } else if self.eat("-") {
                let r = self.mul();
                l = Value::Num(l.num() - r.num());
            } else {
                return l;
            }
        }
    }
    fn mul(&mut self) -> Value {
        let mut l = self.unary();
        loop {
            if self.eat("*") {
                l = Value::Num(l.num() * self.unary().num());
            } else if self.eat("/") {
                let r = self.unary().num();
                l = Value::Num(if r == 0.0 { 0.0 } else { l.num() / r });
            } else if self.eat("%") {
                let r = self.unary().num();
                l = Value::Num(if r == 0.0 { 0.0 } else { l.num().rem_euclid(r) });
            } else {
                return l;
            }
        }
    }
    fn unary(&mut self) -> Value {
        if self.eat("!") {
            return Value::Num(!self.unary().truthy() as i32 as f64);
        }
        if self.eat("-") {
            return Value::Num(-self.unary().num());
        }
        self.atom()
    }
    fn atom(&mut self) -> Value {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        match t {
            Some(Tok::Num(n)) => Value::Num(n),
            Some(Tok::Str(s)) => Value::Str(s),
            Some(Tok::Ident(id)) => match id.as_str() {
                "true" => Value::Num(1.0),
                "false" => Value::Num(0.0),
                _ => match self.vars.get(&id) {
                    Some(v) => Value::from_str_auto(v),
                    None => Value::Str(String::new()),
                },
            },
            Some(Tok::Op("(")) => {
                let v = self.ternary();
                self.eat(")");
                v
            }
            _ => Value::Str(String::new()),
        }
    }
}

pub fn eval(src: &str, vars: &Vars) -> Value {
    let mut p = P {
        t: lex(src),
        i: 0,
        vars,
    };
    p.ternary()
}

pub fn eval_bool(src: &str, vars: &Vars) -> bool {
    eval(src, vars).truthy()
}

/// Подставить `{{ выражение }}` в строку.
pub fn interpolate(s: &str, vars: &Vars) -> String {
    if !s.contains("{{") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find("{{") {
        out.push_str(&rest[..a]);
        let after = &rest[a + 2..];
        match after.find("}}") {
            Some(b) => {
                out.push_str(&eval(&after[..b], vars).to_string());
                rest = &after[b + 2..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basics() {
        let mut v = Vars::new();
        v.insert("g.step".into(), "3".into());
        v.insert("name".into(), "A".into());
        assert_eq!(eval("g.step + 2", &v), Value::Num(5.0));
        assert!(eval_bool("g.step >= 3 && name == 'A'", &v));
        assert_eq!(
            interpolate("шаг {{g.step}} / {{ name == 'A' ? 'да' : 'нет' }}", &v),
            "шаг 3 / да"
        );
        assert!(!eval_bool("!g.step", &v));
        assert_eq!(eval("(1 + 2) * 3 % 4", &v), Value::Num(1.0));
    }
}
