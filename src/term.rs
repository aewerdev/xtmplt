//! Терминальный бэкенд на crossterm: сырой режим, мышь, truecolor,
//! вывод только изменившихся ячеек.

use crate::buffer::{Buffer, Cell, BOLD, CONT, DIM, ITALIC, STRIKE, UNDERLINE};
use crate::engine::{Engine, Event, Key, Mode, Request};
use crossterm::event::{
    self, Event as CEvent, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::style::{
    Attribute, Color, Print, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use crossterm::{cursor, execute, queue, terminal};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

fn map_key(code: KeyCode, m: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char(c) if m.contains(KeyModifiers::CONTROL) => Key::Ctrl(c.to_ascii_lowercase()),
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::F(n) => Key::F(n),
        _ => return None,
    })
}

pub fn map_event(ev: CEvent) -> Option<Event> {
    match ev {
        CEvent::Key(k) if k.kind != KeyEventKind::Release => {
            map_key(k.code, k.modifiers).map(Event::Key)
        }
        CEvent::Mouse(m) => {
            let (x, y) = (m.column as i32, m.row as i32);
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) => Some(Event::Click { x, y }),
                MouseEventKind::ScrollUp => Some(Event::Wheel { x, y, delta: -1 }),
                MouseEventKind::ScrollDown => Some(Event::Wheel { x, y, delta: 1 }),
                MouseEventKind::Moved => Some(Event::Move { x, y }),
                _ => None,
            }
        }
        CEvent::Resize(w, h) => Some(Event::Resize {
            w: w as i32,
            h: h as i32,
        }),
        _ => None,
    }
}

/// Открыть URL в браузере по умолчанию.
pub fn open_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn color(c: crate::color::Rgb) -> Color {
    Color::Rgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

/// Вывод буфера в терминал с диффом по предыдущему кадру.
pub struct Painter {
    last: Option<(i32, i32, Vec<Cell>)>,
}

impl Painter {
    pub fn new() -> Self {
        Painter { last: None }
    }

    pub fn draw(&mut self, out: &mut impl Write, buf: &Buffer) -> io::Result<()> {
        let full = !matches!(&self.last, Some((w, h, _)) if *w == buf.w && *h == buf.h);
        queue!(out, terminal::BeginSynchronizedUpdate)?;
        let mut cur: Option<(crate::color::Rgb, crate::color::Rgb, u8)> = None;
        let mut pos: Option<(i32, i32)> = None;
        for y in 0..buf.h {
            for x in 0..buf.w {
                let i = (y * buf.w + x) as usize;
                let c = buf.cells[i];
                if c.ch == CONT {
                    continue;
                }
                if !full {
                    let old = &self.last.as_ref().unwrap().2;
                    if old[i] == c {
                        continue;
                    }
                }
                if pos != Some((x, y)) {
                    queue!(out, cursor::MoveTo(x as u16, y as u16))?;
                }
                let st = (c.fg, c.bg, c.attr);
                if cur != Some(st) {
                    let prev_attr = cur.map(|c| c.2);
                    if prev_attr != Some(c.attr) {
                        queue!(out, SetAttribute(Attribute::Reset))?;
                        if c.attr & BOLD != 0 {
                            queue!(out, SetAttribute(Attribute::Bold))?;
                        }
                        if c.attr & ITALIC != 0 {
                            queue!(out, SetAttribute(Attribute::Italic))?;
                        }
                        if c.attr & UNDERLINE != 0 {
                            queue!(out, SetAttribute(Attribute::Underlined))?;
                        }
                        if c.attr & DIM != 0 {
                            queue!(out, SetAttribute(Attribute::Dim))?;
                        }
                        if c.attr & STRIKE != 0 {
                            queue!(out, SetAttribute(Attribute::CrossedOut))?;
                        }
                        queue!(
                            out,
                            SetForegroundColor(color(c.fg)),
                            SetBackgroundColor(color(c.bg))
                        )?;
                    } else {
                        queue!(
                            out,
                            SetForegroundColor(color(c.fg)),
                            SetBackgroundColor(color(c.bg))
                        )?;
                    }
                    cur = Some(st);
                }
                queue!(out, Print(c.ch))?;
                let w = crate::buffer::char_width(c.ch).max(1);
                pos = Some((x + w, y));
            }
        }
        queue!(
            out,
            SetAttribute(Attribute::Reset),
            terminal::EndSynchronizedUpdate
        )?;
        out.flush()?;
        self.last = Some((buf.w, buf.h, buf.cells.clone()));
        Ok(())
    }
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

fn restore() {
    let mut out = io::stdout();
    let _ = execute!(
        out,
        event::DisableMouseCapture,
        terminal::LeaveAlternateScreen,
        cursor::Show
    );
    let _ = terminal::disable_raw_mode();
}

/// Запустить страницу в терминале. `port` — порт для кнопки «Open in HTML».
pub fn run(root: &Path, page: &str, port: u16) -> io::Result<()> {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        prev_hook(info);
    }));
    terminal::enable_raw_mode()?;
    let mut raw = io::stdout();
    execute!(
        raw,
        terminal::EnterAlternateScreen,
        event::EnableMouseCapture,
        cursor::Hide
    )?;
    let res = main_loop(root, page, port);
    restore();
    res
}

fn main_loop(root: &Path, page: &str, port: u16) -> io::Result<()> {
    let (w, h) = terminal::size()?;
    let mut eng = Engine::new(root, page, Mode::Terminal, w as i32, h as i32);
    let mut out = BufWriter::with_capacity(1 << 16, io::stdout());
    let mut painter = Painter::new();
    let mut server_port: Option<u16> = None;
    let frame = Duration::from_millis(33);
    let mut last = Instant::now();
    loop {
        let deadline = last + frame;
        loop {
            let now = Instant::now();
            let timeout = deadline.saturating_duration_since(now);
            if !event::poll(timeout)? {
                break;
            }
            if let Some(ev) = map_event(event::read()?) {
                if let Event::Resize { .. } = ev {
                    painter = Painter::new();
                }
                eng.handle(ev);
            }
        }
        let now = Instant::now();
        let dt = (now - last).as_secs_f64().min(0.25);
        last = now;
        eng.tick(dt);
        let reqs: Vec<Request> = eng.requests.drain(..).collect();
        for r in reqs {
            match r {
                Request::Quit => return Ok(()),
                Request::OpenHtml { page } => {
                    if server_port.is_none() {
                        match crate::web::spawn(root.to_path_buf(), port) {
                            Ok(p) => server_port = Some(p),
                            Err(e) => {
                                eng.toast(format!("Не удалось запустить HTTP-сервер: {}", e));
                                continue;
                            }
                        }
                    }
                    let url = format!("http://127.0.0.1:{}/?page={}", server_port.unwrap(), page);
                    let ok = open_browser(&url);
                    eng.toast(if ok {
                        format!("Открыто в браузере: {}", url)
                    } else {
                        format!("Откройте: {}", url)
                    });
                }
                Request::OpenUrl(u) => {
                    open_browser(&u);
                    eng.toast(format!("Открыто: {}", u));
                }
                Request::Navigated { .. } => {}
            }
        }
        let buf = eng.render();
        painter.draw(&mut out, buf)?;
    }
}

/// Отрисовать страницу один раз в виде текста с ANSI-цветами (для `tml render`).
pub fn snapshot(
    root: &Path,
    page: &str,
    w: i32,
    h: i32,
    secs: f64,
    ansi: bool,
    keys: &[String],
) -> String {
    let mut eng = Engine::new(root, page, Mode::Terminal, w, h);
    eng.render();
    for k in keys {
        if let Some(ev) = crate::web::parse_input(&format!("k 0 0 {}", k)) {
            eng.handle(ev);
            eng.render();
        }
    }
    let steps = (secs * 30.0) as usize;
    for _ in 0..steps.max(1) {
        eng.tick(1.0 / 30.0);
    }
    let buf = eng.render();
    let mut s = String::new();
    for y in 0..buf.h {
        let mut cur = None;
        for x in 0..buf.w {
            let c = buf.cells[(y * buf.w + x) as usize];
            if c.ch == CONT {
                continue;
            }
            if ansi && cur != Some((c.fg, c.bg)) {
                s.push_str(&format!(
                    "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                    c.fg.r, c.fg.g, c.fg.b, c.bg.r, c.bg.g, c.bg.b
                ));
                cur = Some((c.fg, c.bg));
            }
            s.push(c.ch);
        }
        if ansi {
            s.push_str("\x1b[0m");
        }
        s.push('\n');
    }
    s
}
