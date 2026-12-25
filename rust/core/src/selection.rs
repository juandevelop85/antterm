use crate::cell::{widths, Line, EOL_MARK, SPACER, SPACER_HEAD};
use crate::terminal::Terminal;

/// Línea absoluta (estable aunque el historial avance) y columna.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GridPoint {
    pub line: usize,
    pub col: usize,
}
impl GridPoint {
    pub fn new(line: usize, col: usize) -> Self {
        GridPoint { line, col }
    }
}

/// Selección inclusiva entre dos celdas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: GridPoint,
    pub head: GridPoint,
    pub rectangular: bool,
}
impl Selection {
    pub fn new(anchor: GridPoint, head: GridPoint) -> Self {
        Selection { anchor, head, rectangular: false }
    }
    pub fn start(&self) -> GridPoint {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> GridPoint {
        self.anchor.max(self.head)
    }
    /// Columnas seleccionadas en una línea, ambas incluidas.
    pub fn columns(&self, line: usize, cols: usize) -> Option<(usize, usize)> {
        let (s, e) = (self.start(), self.end());
        if line < s.line || line > e.line {
            return None;
        }
        if self.rectangular {
            return Some((self.anchor.col.min(self.head.col), self.anchor.col.max(self.head.col)));
        }
        let a = if line == s.line { s.col } else { 0 };
        let b = if line == e.line { e.col } else { cols - 1 };
        (a <= b).then_some((a, b))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub start: GridPoint,
    pub end: GridPoint,
}

fn is_separator(c: char) -> bool {
    " \t\"'`()[]{}<>|│,;".contains(c)
}
fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Terminal {
    /// Carácter y posición de cada celda de una línea lógica (uniendo saltos automáticos).
    fn logical_line(&self, n: usize) -> Option<(Vec<(char, GridPoint)>, usize, usize)> {
        self.line(n)?;
        let (mut a, mut b) = (n, n);
        let wraps = |l: Option<&Line>| l.is_some_and(|l| l.wrapped);
        while a > 0 && n - a < 1000 && wraps(self.line(a - 1)) {
            a -= 1
        }
        while b - n < 1000 && wraps(self.line(b)) && self.line(b + 1).is_some() {
            b += 1
        }
        let mut out = Vec::new();
        for y in a..=b {
            for (x, c) in self.line(y)?.cells.iter().enumerate() {
                if !c.has(SPACER | SPACER_HEAD) {
                    out.push((c.first_char(), GridPoint::new(y, x)))
                }
            }
        }
        Some((out, a, b))
    }

    pub fn word_selection(&self, p: GridPoint) -> Selection {
        let point = Selection::new(p, p);
        let Some((chars, ..)) = self.logical_line(p.line) else { return point };
        let Some(i) = chars.iter().rposition(|c| c.1 <= p).filter(|i| chars[*i].1.line == p.line) else { return point };
        let sep = is_separator(chars[i].0);
        let same = |c: char| is_separator(c) == sep && (!sep || c == chars[i].0);
        let (mut a, mut b) = (i, i);
        while a > 0 && same(chars[a - 1].0) {
            a -= 1
        }
        while b + 1 < chars.len() && same(chars[b + 1].0) {
            b += 1
        }
        Selection::new(chars[a].1, chars[b].1)
    }
    pub fn line_selection(&self, p: GridPoint) -> Selection {
        match self.logical_line(p.line) {
            Some((_, a, b)) => Selection::new(GridPoint::new(a, 0), GridPoint::new(b, self.cols - 1)),
            None => Selection::new(p, p),
        }
    }
    pub fn select_all(&mut self) {
        let f = self.first_abs();
        self.selection = Some(Selection::new(GridPoint::new(f, 0), GridPoint::new(f + self.total_lines() - 1, self.cols - 1)))
    }

    /// Columnas seleccionadas de una línea, ambas incluidas. Un rectángulo lo es en lo que se ve: la fila del comando se dibuja
    /// sin su prompt, así que ahí son otras columnas.
    pub fn selected_columns(&self, sel: &Selection, line: usize) -> Option<(usize, usize)> {
        let all = sel.columns(line, self.cols)?;
        if !sel.rectangular || !self.cards_active() {
            return Some(all);
        }
        let from = |line| self.visible_columns(line).map_or(0, |c| c.0);
        let drawn = |p: GridPoint| p.col.saturating_sub(from(p.line)) + from(line);
        let (a, b) = (drawn(sel.anchor), drawn(sel.head));
        Some((a.min(b), a.max(b)))
    }
    pub fn text_in(&self, sel: &Selection) -> String {
        self.text_without(sel, 0)
    }
    /// Texto de la salida de un comando, sin lo que le añadió zsh.
    pub(crate) fn output_in(&self, sel: &Selection) -> String {
        self.text_without(sel, EOL_MARK)
    }
    fn text_without(&self, sel: &Selection, skip: u16) -> String {
        let mut out = String::new();
        let (first, mut last) = (sel.start().line.max(self.first_abs()), sel.end().line);
        let cards = self.cards_active();
        while cards && last > first && self.visible_columns(last).is_none() {
            last -= 1
        }
        for y in first..=last {
            let (Some(l), Some((mut a, mut b))) = (self.line(y), self.selected_columns(sel, y)) else { continue };
            let mut wrapped = l.wrapped;
            if cards {
                let Some((from, to)) = self.visible_columns(y) else { continue };
                (a, b) = (a.max(from), (b + 1).min(to));
                // Si lo que sigue está oculto, la línea acaba aquí.
                wrapped &= self.visible_columns(y + 1).is_some()
            } else {
                b += 1
            }
            let from = out.len();
            for c in l.cells.iter().take(b).skip(a) {
                if !c.has(SPACER | SPACER_HEAD | skip) {
                    c.push_text(&mut out)
                }
            }
            if !wrapped || sel.rectangular {
                out.truncate(from + out[from..].trim_end_matches(' ').len());
                if y < last {
                    out.push('\n')
                }
            }
        }
        out
    }
    pub fn selected_text(&self) -> Option<String> {
        self.selection.map(|s| self.text_in(&s)).filter(|t| !t.is_empty())
    }

    /// URL bajo un punto: OSC 8 o texto con esquema http/https/file/mailto.
    pub fn url_at(&self, p: GridPoint) -> Option<String> {
        if let Some(u) = self.line(p.line).and_then(|l| l.cells.get(p.col)).and_then(|c| self.link(c.link)) {
            return Some(u.into());
        }
        let (chars, ..) = self.logical_line(p.line)?;
        let i = chars.iter().position(|c| c.1 == p)?;
        let mut a = 0;
        while a <= i {
            let starts = |s: &str| s.chars().enumerate().all(|(k, c)| chars.get(a + k).is_some_and(|x| x.0 == c));
            let Some(scheme) = ["https://", "http://", "file://", "mailto:"].into_iter().find(|s| starts(s)) else {
                a += 1;
                continue;
            };
            let len = chars[a..].iter().take_while(|c| !c.0.is_whitespace() && !"\"'<>`│".contains(c.0)).count();
            let next = a + len;
            let mut url: Vec<char> = chars[a..next].iter().map(|c| c.0).collect();
            // Puntuación final que normalmente pertenece a la frase.
            while let Some(&c) = url.last() {
                let trim = ".,;:!?".contains(c) || (c == ')' && !url.contains(&'(')) || (c == ']' && !url.contains(&'['));
                if !trim {
                    break;
                }
                url.pop();
            }
            if i < a + url.len() && len > scheme.len() {
                return Some(url.into_iter().collect());
            }
            a = next
        }
        None
    }

    /// Búsqueda sin distinguir mayúsculas en todo el historial, de arriba abajo.
    pub fn search(&self, query: &str) -> Vec<SearchMatch> {
        // Cada celda se compara por su primer escalar: las marcas combinantes no cuentan.
        let q: Vec<char> = query.chars().filter(|c| widths()[*c as usize] > 0).map(lower).collect();
        let mut out = Vec::new();
        if q.is_empty() {
            return out;
        }
        let mut n = self.first_abs();
        let end = n + self.total_lines();
        while n < end {
            let Some((mut chars, _, last)) = self.logical_line(n) else { break };
            if self.cards_active() {
                let mut row = (usize::MAX, None);
                chars.retain(|(_, p)| {
                    if row.0 != p.line {
                        row = (p.line, self.visible_columns(p.line))
                    }
                    row.1.is_some_and(|(a, b)| (a..b).contains(&p.col))
                })
            }
            let hay: Vec<char> = chars.iter().map(|c| lower(c.0)).collect();
            let mut i = 0;
            while i + q.len() <= hay.len() {
                if hay[i..i + q.len()] == q[..] {
                    out.push(SearchMatch { start: chars[i].1, end: chars[i + q.len() - 1].1 });
                    i += q.len()
                } else {
                    i += 1
                }
            }
            n = last + 1
        }
        out
    }
}
