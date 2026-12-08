//! «Open in HTML»: локальный HTTP-сервер на std::net.
//!
//! Браузер получает клиент (`web/client.html`), который рисует ту же сетку ячеек
//! на `<canvas>`. Для каждой вкладки на сервере живёт собственный `Engine`
//! в режиме Web: кадры уходят по Server-Sent Events (`/events`), ввод
//! приходит POST-запросами на `/input`. Поэтому страница в браузере
//! выглядит и ведёт себя точно так же, как в терминале.

use crate::buffer::{Cell, CONT};
use crate::engine::{Engine, Event, Key, Mode, Request};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CLIENT: &str = include_str!("../web/client.html");

type Sessions = Arc<Mutex<HashMap<String, Sender<Event>>>>;

/// Запустить сервер в фоне. Перебирает порты начиная с `port`. Возвращает занятый порт.
pub fn spawn(root: PathBuf, port: u16) -> io::Result<u16> {
    let (listener, p) = bind(port)?;
    thread::spawn(move || accept_loop(listener, root));
    Ok(p)
}

/// Запустить сервер и блокироваться (команда `tml serve`).
pub fn serve(root: PathBuf, port: u16, page: &str, open: bool) -> io::Result<()> {
    let (listener, p) = bind(port)?;
    let url = format!("http://127.0.0.1:{}/?page={}", p, page);
    println!("TML: сайт {} доступен по адресу {}", root.display(), url);
    println!("Ctrl+C — остановить сервер.");
    if open {
        crate::term::open_browser(&url);
    }
    accept_loop(listener, root);
    Ok(())
}

fn bind(port: u16) -> io::Result<(TcpListener, u16)> {
    let mut last = None;
    for p in port..port.saturating_add(50) {
        match TcpListener::bind(("127.0.0.1", p)) {
            Ok(l) => return Ok((l, p)),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("нет свободного порта")))
}

fn accept_loop(listener: TcpListener, root: PathBuf) {
    let sessions: Sessions = Arc::new(Mutex::new(HashMap::new()));
    for stream in listener.incoming().flatten() {
        let root = root.clone();
        let sessions = sessions.clone();
        thread::spawn(move || {
            let _ = handle(stream, root, sessions);
        });
    }
}

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    body: String,
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_req(stream: &mut TcpStream) -> io::Result<Req> {
    let mut r = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0).min(1 << 16);
            }
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let query = q
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (url_decode(k), url_decode(v)))
        .collect();
    Ok(Req {
        method,
        path: path.to_string(),
        query,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn respond(s: &mut TcpStream, code: &str, ctype: &str, body: &[u8]) -> io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        code,
        ctype,
        body.len()
    )?;
    s.write_all(body)?;
    s.flush()
}

fn handle(mut s: TcpStream, root: PathBuf, sessions: Sessions) -> io::Result<()> {
    let req = read_req(&mut s)?;
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => respond(
            &mut s,
            "200 OK",
            "text/html; charset=utf-8",
            CLIENT.as_bytes(),
        ),
        ("GET", "/events") => events(s, root, sessions, &req),
        ("POST", "/input") => {
            let sid = req.query.get("sid").cloned().unwrap_or_default();
            let tx = sessions.lock().unwrap().get(&sid).cloned();
            if let Some(tx) = tx {
                for l in req.body.lines() {
                    if let Some(ev) = parse_input(l) {
                        let _ = tx.send(ev);
                    }
                }
            }
            respond(&mut s, "204 No Content", "text/plain", b"")
        }
        _ => respond(
            &mut s,
            "404 Not Found",
            "text/plain; charset=utf-8",
            "не найдено".as_bytes(),
        ),
    }
}

/// Строка ввода от клиента:
/// `k <shift> <ctrl> <key>` | `c x y` | `w x y delta` | `m x y` | `r cols rows`
pub fn parse_input(l: &str) -> Option<Event> {
    let mut it = l.splitn(4, ' ');
    let kind = it.next()?;
    let a = it.next().unwrap_or("");
    let b = it.next().unwrap_or("");
    let c = it.next().unwrap_or("");
    let n = |s: &str| s.trim().parse::<i32>().ok();
    match kind {
        "k" => {
            let shift = a == "1";
            let ctrl = b == "1";
            let key = match c {
                "Tab" if shift => Key::BackTab,
                "Tab" => Key::Tab,
                "Enter" => Key::Enter,
                "Escape" => Key::Esc,
                "ArrowUp" => Key::Up,
                "ArrowDown" => Key::Down,
                "ArrowLeft" => Key::Left,
                "ArrowRight" => Key::Right,
                "PageUp" => Key::PageUp,
                "PageDown" => Key::PageDown,
                "Home" => Key::Home,
                "End" => Key::End,
                "Backspace" => Key::Backspace,
                "Delete" => Key::Delete,
                f if f.len() >= 2 && f.starts_with('F') && f[1..].parse::<u8>().is_ok() => {
                    Key::F(f[1..].parse().ok()?)
                }
                s if s.chars().count() == 1 => {
                    let ch = s.chars().next()?;
                    if ctrl {
                        Key::Ctrl(ch.to_ascii_lowercase())
                    } else {
                        Key::Char(ch)
                    }
                }
                _ => return None,
            };
            Some(Event::Key(key))
        }
        "c" => Some(Event::Click { x: n(a)?, y: n(b)? }),
        "m" => Some(Event::Move { x: n(a)?, y: n(b)? }),
        "w" => Some(Event::Wheel {
            x: n(a)?,
            y: n(b)?,
            delta: n(c)?.signum(),
        }),
        "r" => Some(Event::Resize {
            w: n(a)?.clamp(20, 400),
            h: n(b)?.clamp(8, 200),
        }),
        _ => None,
    }
}

pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Закодировать изменения кадра: прогоны одинаково оформленных ячеек.
/// `[x, y, "текст", fg, bg, attr]`, где каждый символ текста — одна ячейка,
/// а `\u0000` — вторая половина широкого символа.
pub fn encode_frame(w: i32, h: i32, cells: &[Cell], prev: Option<&[Cell]>) -> Option<String> {
    let mut runs = String::new();
    let mut count = 0;
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let i = (y * w + x) as usize;
            let changed = |i: usize| prev.is_none_or(|p| p[i] != cells[i]);
            if !changed(i) {
                x += 1;
                continue;
            }
            let c0 = cells[i];
            let mut text = String::new();
            let sx = x;
            while x < w {
                let j = (y * w + x) as usize;
                let c = cells[j];
                if !changed(j) || c.fg != c0.fg || c.bg != c0.bg || c.attr != c0.attr {
                    break;
                }
                text.push(if c.ch == CONT { '\0' } else { c.ch });
                x += 1;
            }
            if count > 0 {
                runs.push(',');
            }
            count += 1;
            runs.push_str(&format!(
                "[{},{},{},{},{},{}]",
                sx,
                y,
                json_str(&text),
                c0.fg.to_u32(),
                c0.bg.to_u32(),
                c0.attr
            ));
        }
    }
    if count == 0 && prev.is_some() {
        return None;
    }
    Some(format!(
        "{{\"t\":\"f\",\"w\":{},\"h\":{},\"full\":{},\"r\":[{}]}}",
        w,
        h,
        prev.is_none(),
        runs
    ))
}

fn events(mut s: TcpStream, root: PathBuf, sessions: Sessions, req: &Req) -> io::Result<()> {
    let sid = req
        .query
        .get("sid")
        .cloned()
        .unwrap_or_else(|| "anon".into());
    let page = req
        .query
        .get("page")
        .cloned()
        .unwrap_or_else(|| "index.tml".into());
    let page = page.trim_start_matches('/').to_string();
    let cols = req
        .query
        .get("cols")
        .and_then(|v| v.parse().ok())
        .unwrap_or(120)
        .clamp(20, 400);
    let rows = req
        .query
        .get("rows")
        .and_then(|v| v.parse().ok())
        .unwrap_or(40)
        .clamp(8, 200);
    write!(
        s,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n"
    )?;
    s.flush()?;
    let (tx, rx) = channel();
    sessions.lock().unwrap().insert(sid.clone(), tx);
    let mut eng = Engine::new(
        &root,
        if page.is_empty() { "index.tml" } else { &page },
        Mode::Web,
        cols,
        rows,
    );
    let mut prev: Option<(i32, i32, Vec<Cell>)> = None;
    let mut last = Instant::now();
    let mut last_send = Instant::now();
    let frame = Duration::from_millis(33);
    let res = (|| -> io::Result<()> {
        loop {
            let deadline = last + frame;
            while let Ok(ev) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                eng.handle(ev);
            }
            let now = Instant::now();
            let dt = (now - last).as_secs_f64().min(0.25);
            last = now;
            eng.tick(dt);
            let reqs: Vec<Request> = eng.requests.drain(..).collect();
            for r in reqs {
                let msg = match r {
                    Request::Navigated { page, title } => {
                        format!(
                            "{{\"t\":\"nav\",\"page\":{},\"title\":{}}}",
                            json_str(&page),
                            json_str(&title)
                        )
                    }
                    Request::OpenHtml { page } => {
                        eng.toast("Вы уже в HTML-версии — открываю копию во вкладке");
                        format!(
                            "{{\"t\":\"open\",\"url\":{}}}",
                            json_str(&format!("/?page={}", page))
                        )
                    }
                    Request::OpenUrl(u) => format!("{{\"t\":\"open\",\"url\":{}}}", json_str(&u)),
                    Request::Quit => continue,
                };
                write!(s, "data: {}\n\n", msg)?;
            }
            let buf = eng.render();
            let same_size = matches!(&prev, Some((w, h, _)) if *w == buf.w && *h == buf.h);
            let p = if same_size {
                prev.as_ref().map(|p| p.2.as_slice())
            } else {
                None
            };
            if let Some(msg) = encode_frame(buf.w, buf.h, &buf.cells, p) {
                write!(s, "data: {}\n\n", msg)?;
                s.flush()?;
                last_send = Instant::now();
                prev = Some((buf.w, buf.h, buf.cells.clone()));
            } else if last_send.elapsed() > Duration::from_secs(5) {
                write!(s, ": ping\n\n")?;
                s.flush()?;
                last_send = Instant::now();
            }
        }
    })();
    drop(rx);
    let mut map = sessions.lock().unwrap();
    // удаляем только свою сессию (клиент мог переподключиться с тем же sid)
    if map
        .get(&sid)
        .is_some_and(|t| t.send(Event::Move { x: -1, y: -1 }).is_err())
    {
        map.remove(&sid);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_parsing() {
        assert!(matches!(
            parse_input("k 1 0 Tab"),
            Some(Event::Key(Key::BackTab))
        ));
        assert!(matches!(
            parse_input("k 0 0  "),
            Some(Event::Key(Key::Char(' ')))
        ));
        assert!(matches!(
            parse_input("c 3 4"),
            Some(Event::Click { x: 3, y: 4 })
        ));
        assert_eq!(url_decode("a%20b+c%D0%90"), "a b cА");
    }
}
