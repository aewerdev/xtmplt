//! TML — Terminal Markup Language.
//!
//! HTML-подобный движок разметки для терминальных интерфейсов: XML-совместимые
//! страницы `.tml`, стили, анимации, пиксельный арт на полублоках и
//! четвертьблоках, виджеты и зеркало страницы в браузере через локальный HTTP-сервер.

pub mod anim;
pub mod art;
pub mod buffer;
pub mod color;
pub mod dom;
pub mod engine;
pub mod expr;
pub mod highlight;
pub mod layout;
pub mod style;
pub mod term;
pub mod web;
pub mod widgets;
