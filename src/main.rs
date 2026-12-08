//! CLI: `tml run|serve|render|check`.

use std::path::{Path, PathBuf};

const HELP: &str = "\
TML — Terminal Markup Language

Использование:
  tml run    <сайт|файл.tml> [--port N]      открыть сайт в терминале
  tml serve  <сайт|файл.tml> [--port N] [--open]
                                             только HTTP-зеркало для браузера
  tml render <сайт|файл.tml> [--size WxH] [--time SEC] [--keys K1,K2] [--plain]
                                             вывести один кадр в stdout
                                             (клавиши: ArrowRight, Tab, Enter, PageDown, a, ...)
  tml check  <сайт|файл.tml>                 проверить разметку всех .tml

Если указан каталог, открывается его index.tml. Порт по умолчанию: 8080.
";

/// Разобрать путь: каталог сайта + относительный путь к странице.
fn site(arg: &str) -> (PathBuf, String) {
    let p = Path::new(arg);
    if p.is_dir() {
        (p.to_path_buf(), "index.tml".into())
    } else {
        let root = p
            .parent()
            .map(Path::to_path_buf)
            .filter(|r| !r.as_os_str().is_empty())
            .unwrap_or(".".into());
        (
            root,
            p.file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_else(|| "index.tml".into()),
        )
    }
}

fn opt(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    let target = args.get(1).cloned().unwrap_or_else(|| ".".into());
    let port: u16 = opt(&args, "--port")
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let (root, page) = site(&target);
    let res = match cmd {
        "run" => tml::term::run(&root, &page, port),
        "serve" => tml::web::serve(root, port, &page, args.iter().any(|a| a == "--open")),
        "render" => {
            let (w, h) = opt(&args, "--size")
                .and_then(|s| {
                    s.split_once('x')
                        .map(|(a, b)| (a.parse().unwrap_or(120), b.parse().unwrap_or(40)))
                })
                .unwrap_or((120, 40));
            let t: f64 = opt(&args, "--time")
                .and_then(|t| t.parse().ok())
                .unwrap_or(1.0);
            let keys: Vec<String> = opt(&args, "--keys")
                .map(|k| k.split(',').map(String::from).collect())
                .unwrap_or_default();
            print!(
                "{}",
                tml::term::snapshot(
                    &root,
                    &page,
                    w,
                    h,
                    t,
                    !args.iter().any(|a| a == "--plain"),
                    &keys
                )
            );
            Ok(())
        }
        "check" => {
            let mut ok = true;
            let mut files = vec![];
            if Path::new(&target).is_dir() {
                for e in std::fs::read_dir(&target).into_iter().flatten().flatten() {
                    if e.path().extension().is_some_and(|x| x == "tml") {
                        files.push(e.path());
                    }
                }
            } else {
                files.push(PathBuf::from(&target));
            }
            files.sort();
            for f in files {
                match tml::dom::Doc::load(&f) {
                    Ok(d) => println!("ok    {}  ({} узлов)", f.display(), d.nodes.len()),
                    Err(e) => {
                        ok = false;
                        println!("ОШИБКА {}", e);
                    }
                }
            }
            if !ok {
                std::process::exit(1);
            }
            Ok(())
        }
        _ => {
            print!("{}", HELP);
            Ok(())
        }
    };
    if let Err(e) = res {
        eprintln!("tml: {}", e);
        std::process::exit(1);
    }
}
