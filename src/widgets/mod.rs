//! Виджеты — элементы со своим состоянием и логикой на Rust.
//!
//! Чтобы добавить свой виджет: реализуйте [`Widget`] и зарегистрируйте тег в [`create`].

pub mod fx;
pub mod graph;

use crate::buffer::{Buffer, Rect};
use crate::dom::{Doc, NodeId};
use crate::expr::Vars;

pub struct WCtx<'a> {
    pub doc: &'a Doc,
    pub vars: &'a Vars,
    /// Время с момента загрузки страницы, сек.
    pub time: f64,
}

pub trait Widget {
    /// Высота виджета (в строках) при заданной ширине.
    fn height(&self, ctx: &WCtx, node: NodeId, width: i32) -> i32;
    /// Нарисовать себя в прямоугольнике `rect`.
    fn paint(&mut self, ctx: &WCtx, node: NodeId, rect: Rect, buf: &mut Buffer, clip: &Rect);
    /// Шаг времени (вызывается каждый кадр).
    fn tick(&mut self, _dt: f64, _vars: &mut Vars) {}
    /// Команда из действия `send #id команда аргументы...`.
    fn command(&mut self, _cmd: &str, _args: &[String], _vars: &mut Vars) {}
    /// Клик по зоне с данными `data` (см. `Buffer::set_hit`).
    fn click(&mut self, _data: u32, _vars: &mut Vars) {}
}

/// Реестр виджетов: тег → конструктор.
pub fn create(doc: &Doc, node: NodeId, vars: &mut Vars) -> Option<Box<dyn Widget>> {
    match doc.node(node).tag.as_str() {
        "graph" => Some(Box::new(graph::GraphWidget::new(doc, node, vars))),
        "fx" => Some(Box::new(fx::Fx::new(doc, node))),
        _ => None,
    }
}

/// Простой детерминированный генератор псевдослучайных чисел.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % ((hi - lo + 1).max(1) as u64)) as i64
    }
    pub fn f(&mut self) -> f64 {
        (self.next_u64() % 1_000_000) as f64 / 1_000_000.0
    }
}
