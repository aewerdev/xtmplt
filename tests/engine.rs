use std::path::Path;
use tml::engine::{Engine, Event, Key, Mode, Request, OPEN_HTML};

const SITE: &str = "examples/dijkstra";

fn engine(page: &str, w: i32, h: i32) -> Engine {
    let mut e = Engine::new(Path::new(SITE), page, Mode::Terminal, w, h);
    e.render();
    e
}

fn var(e: &Engine, k: &str) -> String {
    e.page.vars.get(k).cloned().unwrap_or_default()
}

#[test]
fn all_pages_render_at_many_sizes() {
    for p in [
        "index.tml",
        "idea.tml",
        "demo.tml",
        "code.tml",
        "complexity.tml",
        "markup.tml",
    ] {
        for (w, h) in [(40, 12), (80, 24), (120, 40), (220, 70)] {
            let mut e = engine(p, w, h);
            assert_ne!(e.page.title, "Ошибка", "страница {} не загрузилась", p);
            for _ in 0..40 {
                e.tick(1.0 / 30.0);
                e.render();
            }
            for k in [Key::PageDown, Key::End, Key::Tab, Key::Tab, Key::Home] {
                e.handle(Event::Key(k));
                e.render();
            }
        }
    }
}

#[test]
fn dijkstra_final_distances() {
    let mut e = engine("demo.tml", 160, 60);
    assert_eq!(var(&e, "g.phase"), "init");
    e.handle(Event::Key(Key::Char('e'))); // последний шаг
    assert_eq!(var(&e, "g.phase"), "done");
    let want = [
        ("A", "0"),
        ("B", "3"),
        ("C", "2"),
        ("D", "8"),
        ("E", "10"),
        ("F", "12"),
        ("G", "10"),
    ];
    for (v, d) in want {
        assert_eq!(var(&e, &format!("g.dist.{}", v)), d, "dist {}", v);
    }
    assert_eq!(var(&e, "g.path"), "A → C → B → G → F");
    // назад/вперёд
    e.handle(Event::Key(Key::Char('r')));
    for _ in 0..5 {
        e.handle(Event::Key(Key::Right));
    }
    assert_eq!(var(&e, "g.step"), "6");
    e.handle(Event::Key(Key::Left));
    assert_eq!(var(&e, "g.step"), "5");
}

#[test]
fn click_on_vertex_changes_source() {
    let mut e = engine("demo.tml", 160, 60);
    let g = e.page.doc.by_id("g").unwrap();
    let buf = e.render();
    // ищем ячейку вершины C (индекс 2)
    let mut at = None;
    for y in 0..buf.h {
        for x in 0..buf.w {
            if let Some(h) = buf.hit_at(x, y) {
                if h.node == g && h.data == 2 {
                    at = Some((x, y));
                }
            }
        }
    }
    let (x, y) = at.expect("вершина C не найдена на экране");
    e.handle(Event::Click { x, y });
    assert_eq!(var(&e, "g.source"), "C");
    e.handle(Event::Key(Key::Char('e')));
    assert_eq!(var(&e, "g.dist.C"), "0");
    assert_eq!(var(&e, "g.dist.B"), "1");
}

#[test]
fn open_in_html_button_in_sidebar() {
    let mut e = engine("index.tml", 120, 40);
    // кликаем по кнопке в боковом меню
    let buf = e.render();
    let mut at = None;
    for y in 0..buf.h {
        for x in 0..buf.w {
            if buf.hit_at(x, y).is_some_and(|h| h.node == OPEN_HTML) {
                at = Some((x, y));
            }
        }
    }
    let (x, y) = at.expect("кнопка Open in HTML не найдена");
    e.requests.clear();
    e.handle(Event::Click { x, y });
    assert!(e
        .requests
        .iter()
        .any(|r| matches!(r, Request::OpenHtml { page } if page == "index.tml")));
}

#[test]
fn links_and_history() {
    let mut e = engine("index.tml", 120, 40);
    e.handle(Event::Key(Key::Enter)); // привязка enter → goto idea.tml
    assert_eq!(e.page_rel(), "idea.tml");
    e.handle(Event::Key(Key::Backspace));
    assert_eq!(e.page_rel(), "index.tml");
    // Shift+Tab из начального состояния — последний фокусируемый элемент: Open in HTML
    e.render();
    e.handle(Event::Key(Key::BackTab));
    e.requests.clear();
    e.handle(Event::Key(Key::Enter));
    assert!(e
        .requests
        .iter()
        .any(|r| matches!(r, Request::OpenHtml { .. })));
    // Enter по ссылке в фокусе важнее привязки страницы
    e.handle(Event::Key(Key::Tab)); // первый элемент контента — ссылка «Идея»
    e.handle(Event::Key(Key::Enter));
    assert_eq!(e.page_rel(), "idea.tml");
}

#[test]
fn tabs_switch_by_keys() {
    let mut e = engine("code.tml", 160, 60);
    let tabs = e.page.doc.by_id("lang").unwrap();
    e.handle(Event::Key(Key::Char('2')));
    assert_eq!(e.page.doc.attr(tabs, "selected"), Some("1"));
    e.handle(Event::Key(Key::Char('3')));
    assert_eq!(e.page.doc.attr(tabs, "selected"), Some("2"));
}

#[test]
fn variables_and_actions() {
    let mut e = engine("markup.tml", 160, 60);
    e.run("inc count; inc count; set count = count * 5");
    assert_eq!(var(&e, "count"), "10");
    e.run("if count > 5 then set big = 1 else set big = 0");
    assert_eq!(var(&e, "big"), "1");
    e.run("toggle open");
    assert_eq!(var(&e, "open"), "1");
}

#[test]
fn animations_change_attributes() {
    let mut e = engine("complexity.tml", 160, 60);
    let b1 = e.page.doc.by_id("b1").unwrap();
    for _ in 0..90 {
        e.tick(1.0 / 30.0);
    }
    assert_eq!(e.page.doc.attr(b1, "value"), Some("100"));
}

#[test]
fn web_frame_encoding() {
    let mut e = Engine::new(Path::new(SITE), "demo.tml", Mode::Web, 100, 30);
    let b = e.render();
    let full = tml::web::encode_frame(b.w, b.h, &b.cells, None).unwrap();
    assert!(full.starts_with("{\"t\":\"f\",\"w\":100,\"h\":30,\"full\":true"));
    let cells = b.cells.clone();
    let again = tml::web::encode_frame(b.w, b.h, &cells, Some(&cells));
    assert!(again.is_none(), "без изменений кадр не отправляется");
    assert!(matches!(
        tml::web::parse_input("k 0 0 ArrowRight"),
        Some(Event::Key(Key::Right))
    ));
}
