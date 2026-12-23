//! Árbol de divisiones independiente de la interfaz. Origen arriba a la izquierda.
use std::sync::atomic::{AtomicU64, Ordering};

pub type PaneId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Paneles lado a lado.
    Horizontal,
    Vertical,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}
impl Direction {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }
    fn axis(self) -> Axis {
        if matches!(self, Self::Left | Self::Right) { Axis::Horizontal } else { Axis::Vertical }
    }
    fn backwards(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

#[derive(Clone, Debug)]
pub enum SplitTree {
    Leaf(PaneId),
    Split { key: u64, axis: Axis, ratio: f64, a: Box<SplitTree>, b: Box<SplitTree> },
}
#[derive(Clone, Copy, Debug)]
pub struct Divider {
    pub key: u64,
    pub axis: Axis,
    pub rect: Rect,
    pub parent: Rect,
}

pub const GAP: f64 = 1.0;
use SplitTree::*;

impl SplitTree {
    pub fn leaves(&self) -> Vec<PaneId> {
        match self {
            Leaf(id) => vec![*id],
            Split { a, b, .. } => [a.leaves(), b.leaves()].concat(),
        }
    }
    pub fn split(&mut self, target: PaneId, new: PaneId, d: Direction) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        match self {
            Leaf(id) if *id == target => {
                let (first, second) = if d.backwards() { (new, target) } else { (target, new) };
                *self = Split {
                    key: NEXT.fetch_add(1, Ordering::Relaxed), axis: d.axis(), ratio: 0.5, a: Box::new(Leaf(first)), b: Box::new(Leaf(second)),
                }
            }
            Leaf(_) => {}
            Split { a, b, .. } => {
                a.split(target, new, d);
                b.split(target, new, d)
            }
        }
    }
    pub fn removing(self, target: PaneId) -> Option<SplitTree> {
        match self {
            Leaf(id) => (id != target).then_some(Leaf(id)),
            Split { key, axis, ratio, a, b } => match (a.removing(target), b.removing(target)) {
                (Some(a), Some(b)) => Some(Split { key, axis, ratio, a: Box::new(a), b: Box::new(b) }),
                (a, b) => a.or(b),
            },
        }
    }
    fn halves(axis: Axis, ratio: f64, r: Rect) -> (Rect, Rect, Rect) {
        if axis == Axis::Horizontal {
            let w = ((r.w - GAP) * ratio).round();
            (Rect { w, ..r }, Rect::new(r.x + w, r.y, GAP, r.h), Rect::new(r.x + w + GAP, r.y, (r.w - w - GAP).max(0.0), r.h))
        } else {
            let h = ((r.h - GAP) * ratio).round();
            (Rect { h, ..r }, Rect::new(r.x, r.y + h, r.w, GAP), Rect::new(r.x, r.y + h + GAP, r.w, (r.h - h - GAP).max(0.0)))
        }
    }
    pub fn layout(&self, r: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        let (mut panes, mut dividers) = (Vec::new(), Vec::new());
        self.walk(r, &mut panes, &mut dividers);
        (panes, dividers)
    }
    fn walk(&self, r: Rect, panes: &mut Vec<(PaneId, Rect)>, dividers: &mut Vec<Divider>) {
        match self {
            Leaf(id) => panes.push((*id, r)),
            Split { key, axis, ratio, a, b } => {
                let (ra, rd, rb) = Self::halves(*axis, *ratio, r);
                dividers.push(Divider { key: *key, axis: *axis, rect: rd, parent: r });
                a.walk(ra, panes, dividers);
                b.walk(rb, panes, dividers)
            }
        }
    }
    pub fn set_ratio(&mut self, target: u64, value: f64) {
        if let Split { key, ratio, a, b, .. } = self {
            if *key == target {
                *ratio = value.clamp(0.05, 0.95)
            }
            a.set_ratio(target, value);
            b.set_ratio(target, value)
        }
    }
    fn span(&self, along: Axis) -> f64 {
        match self {
            Split { axis, a, b, .. } if *axis == along => a.span(along) + b.span(along),
            _ => 1.0,
        }
    }
    /// Mismo tamaño para paneles encadenados en el mismo eje.
    pub fn equalize(&mut self) {
        if let Split { axis, ratio, a, b, .. } = self {
            let (sa, sb) = (a.span(*axis), b.span(*axis));
            *ratio = sa / (sa + sb);
            a.equalize();
            b.equalize()
        }
    }
    pub fn neighbor(&self, id: PaneId, d: Direction, r: Rect) -> Option<PaneId> {
        let (panes, _) = self.layout(r);
        let me = panes.iter().find(|p| p.0 == id)?.1;
        let dist = |f: &Rect| match d {
            Direction::Left => me.x - f.right(),
            Direction::Right => f.x - me.right(),
            Direction::Up => me.y - f.bottom(),
            Direction::Down => f.y - me.bottom(),
        };
        let overlaps = |f: &Rect| match d.axis() {
            Axis::Horizontal => f.y < me.bottom() && f.bottom() > me.y,
            Axis::Vertical => f.x < me.right() && f.right() > me.x,
        };
        // El más cercano; a igualdad, el de más arriba/izquierda.
        panes
            .iter()
            .filter(|(o, f)| *o != id && dist(f) >= 0.0 && overlaps(f))
            .min_by(|a, b| (dist(&a.1), a.1.y, a.1.x).partial_cmp(&(dist(&b.1), b.1.y, b.1.x)).unwrap())
            .map(|p| p.0)
    }
    /// Mueve el divisor más cercano que limita al panel en ese eje.
    pub fn resize(&mut self, id: PaneId, d: Direction, px: f64, r: Rect) {
        let mut best = None;
        let (mut t, mut rect) = (&*self, r);
        while let Split { key, axis, ratio, a, b } = t {
            if *axis == d.axis() {
                best = Some((*key, *ratio, if *axis == Axis::Horizontal { rect.w } else { rect.h }))
            }
            let (ra, _, rb) = Self::halves(*axis, *ratio, rect);
            (t, rect) = if a.leaves().contains(&id) { (a, ra) } else { (b, rb) }
        }
        if let Some((key, ratio, size)) = best.filter(|b| b.2 > 0.0) {
            self.set_ratio(key, ratio + if d.backwards() { -px } else { px } / size)
        }
    }
}
