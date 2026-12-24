//! Disposición en píxeles: dónde va cada fila y cada cabecera, el desplazamiento y el paso de un punto a su celda.
use crate::cards::CardState;
use crate::selection::GridPoint;
use crate::terminal::Terminal;

/// Medidas en píxeles físicos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub cell: i32,
    pub header: i32,
    pub gap: i32,
}
impl Default for Metrics {
    fn default() -> Self {
        Metrics { cell: 16, header: 0, gap: 0 }
    }
}
/// Una fila visible, quizá cortada por un borde. Se ven sus columnas [from, to), dibujadas desde la izquierda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSpot {
    pub line: usize,
    pub y: i32,
    pub from: usize,
    pub to: usize,
}
/// Tarjeta que se ve al menos en parte, o cuyas separaciones se ven: ahí se dibuja su marco. `top` y `bottom` pueden quedar
/// fuera de la vista. El texto suelto no lleva marco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub card: u32,
    pub top: i32,
    pub bottom: i32,
    /// `y` de la cabecera, si se ve.
    pub header: Option<i32>,
    pub state: CardState,
    pub status: Option<i32>,
}
/// `y = 0` es el borde superior de la rejilla, que mide `rows() * cell`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub rows: Vec<RowSpot>,
    pub frames: Vec<Frame>,
    /// Columna dibujada e `y`. Solo al final del todo.
    pub cursor: Option<(i32, i32)>,
    /// Píxeles por encima de la vista y alto total. `None` al final del todo.
    pub scroll: Option<(i64, i64)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Cell(GridPoint),
    Header { card: u32, col: usize },
    /// Entre tarjetas o debajo de la última fila: la celda más cercana.
    Gap(GridPoint),
}
/// Posición de lectura: el borde superior de la vista está `dy` píxeles por debajo del de `line`. Atada a una línea, no hay
/// que corregirla cuando llega salida, se descarta historial o cambian las tarjetas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    pub line: usize,
    pub dy: i64,
    /// Píxeles que se ha alejado el usuario del final, sin contar la salida que llegó después. `None` si alguna vez fue una
    /// fila o más, o si fue a un sitio concreto: ya no es un roce.
    pub moved: Option<i64>,
}

fn px(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

impl Terminal {
    pub fn set_metrics(&mut self, m: Metrics) {
        let m = Metrics { cell: m.cell.max(1), header: m.header.max(0), gap: m.gap.max(0) };
        if m == self.metrics {
            return;
        }
        // A menos de una fila del final se sigue en él: lo que hay debajo no crece en la misma proporción que lo que se lee.
        if self.near_bottom() {
            self.scroll_to_bottom()
        }
        let old = std::mem::replace(&mut self.metrics, m);
        let scale = |v: i64, old: i32, new: i32| v * new as i64 / old.max(1) as i64;
        if let Some(a) = &mut self.view {
            let cell = old.cell as i64;
            a.dy = if a.dy < 0 {
                scale(a.dy, old.header, m.header)
            } else if a.dy < cell {
                scale(a.dy, old.cell, m.cell)
            } else {
                m.cell as i64 + scale(a.dy - cell, old.gap, m.gap)
            };
            a.moved = a.moved.map(|v| scale(v, old.cell, m.cell))
        }
        self.settle_view()
    }
    fn cell_height(&self) -> i64 {
        self.metrics.cell as i64
    }
    fn view_height(&self) -> i64 {
        self.rows as i64 * self.cell_height()
    }

    // --- Alturas absolutas: no cambian al llegar salida ni al descartar historial

    /// Borde superior de una fila de la tarjeta `i`; el de la siguiente visible si está oculta.
    fn top_in(&self, i: usize, line: usize) -> i64 {
        let (c, m) = (&self.cards.list[i], &self.metrics);
        let headers = c.above.headers + c.headed() as usize;
        let gaps = c.above.gaps + self.cards.gap_above(i);
        let shown = line - c.above.hidden - c.hidden_before(line, self.cols);
        shown as i64 * m.cell as i64 + headers as i64 * m.header as i64 + gaps as i64 * m.gap as i64
    }
    fn row_top(&self, line: usize) -> i64 {
        if self.cards_active() { self.top_in(self.cards.index(line), line) } else { line as i64 * self.cell_height() }
    }
    /// Borde superior de la tarjeta `i`, con su cabecera.
    fn card_top(&self, i: usize) -> i64 {
        let c = &self.cards.list[i];
        self.top_in(i, c.first_shown(self.cols)) - if c.headed() { self.metrics.header as i64 } else { 0 }
    }
    /// Línea que sigue a la última de la tarjeta `i`.
    fn card_end(&self, i: usize) -> usize {
        self.cards.list.get(i + 1).map_or(self.first_abs() + self.total_lines(), |c| c.start)
    }
    /// Fila visible en esa altura; en una cabecera, la primera de su tarjeta, y en una separación, la de encima.
    fn line_at(&self, h: i64) -> usize {
        let cell = self.cell_height();
        if !self.cards_active() {
            let first = self.first_abs();
            return ((h / cell).max(0) as usize).clamp(first, first + self.total_lines() - 1);
        }
        let (mut i, mut end) = (0, self.cards.list.len());
        while i + 1 < end {
            let mid = (i + end) / 2;
            if self.card_top(mid) <= h { i = mid } else { end = mid }
        }
        let c = &self.cards.list[i];
        let first = c.first_shown(self.cols);
        let rows = (self.card_end(i) - first).saturating_sub(c.hidden.len()).max(1);
        let line = first + ((h - self.top_in(i, first)) / cell).clamp(0, rows as i64 - 1) as usize;
        if !c.hidden.is_empty() && line >= c.hidden.start { line + c.hidden.len() } else { line }
    }
    /// La primera fila visible desde `line`.
    fn shown_from(&self, mut line: usize) -> Option<usize> {
        while self.cards_active() {
            let c = self.card_at(line)?;
            let next = if c.hidden.contains(&line) { c.hidden.end } else { line.max(c.first_shown(self.cols)) };
            if next == line {
                break;
            }
            line = next
        }
        (line < self.first_abs() + self.total_lines()).then_some(line)
    }
    /// Final de la última fila visible de la pantalla con texto o cursor, y si es la última de la rejilla.
    fn content_end(&self) -> (i64, bool) {
        let top = self.first_abs() + self.scrollback_count();
        let used = |y: &usize| self.lines[*y].content_count() > 0 && self.visible_columns(top + y).is_some();
        // Si la del cursor está oculta, cuenta la siguiente.
        let cursor = || self.shown_from(top + self.cur.y).map_or(self.cur.y, |n| n - top);
        let y = (self.cur.y + 1..self.rows).rev().find(used).unwrap_or_else(cursor);
        (self.row_top(top + y) + self.cell_height(), y + 1 == self.rows)
    }
    /// Lo más arriba que puede estar la vista.
    fn highest(&self) -> i64 {
        if self.cards_active() { self.card_top(0) } else { self.row_top(self.first_abs()) }
    }
    /// Lo más abajo: el final del todo.
    fn lowest(&self) -> i64 {
        let line = self.first_abs() + self.scrollback_count();
        if !self.cards_active() {
            return self.row_top(line);
        }
        let line = self.shown_from(line).unwrap_or(line);
        let i = self.cards.index(line);
        let screen = if self.cards.list[i].first_shown(self.cols) == line { self.card_top(i) } else { self.top_in(i, line) };
        let ((end, full), height) = (self.content_end(), self.view_height());
        let top = if full || end - screen > height { end - height } else { screen };
        top.max(self.highest())
    }
    /// Borde superior de la vista, y si está al final del todo.
    fn position(&self) -> (i64, bool) {
        let lowest = self.lowest();
        let Some(a) = self.view else { return (lowest, true) };
        let highest = self.highest();
        let top = if a.line < self.first_abs() { highest } else { (self.row_top(a.line) + a.dy).max(highest) };
        (top.min(lowest), top >= lowest)
    }
    /// Si tras un cambio se ve el final, por ejemplo al borrar la pantalla, la vista vuelve a seguirlo.
    pub(crate) fn settle_view(&mut self) {
        if self.view.is_some() && self.at_bottom() {
            self.view = None
        }
    }
    fn set_position(&mut self, top: i64, moved: Option<i64>) {
        let top = top.max(self.highest());
        self.view = (top < self.lowest()).then(|| {
            let line = self.line_at(top);
            Anchor { line, dy: top - self.row_top(line), moved }
        })
    }

    // --- Lo que se ve

    pub fn layout(&self) -> Layout {
        let ((top, bottom), height, cell) = (self.position(), self.view_height(), self.cell_height());
        let first = self.line_at(top);
        let mut rows = Vec::with_capacity(self.rows + 1);
        let mut line = Some(first);
        while let Some(n) = line {
            let y = self.row_top(n) - top;
            if y >= height {
                break;
            }
            if let Some((from, to)) = self.visible_columns(n).filter(|_| y + cell > 0) {
                rows.push(RowSpot { line: n, y: px(y), from, to })
            }
            line = self.shown_from(n + 1)
        }
        let (mut frames, gap) = (Vec::new(), self.metrics.gap as i64);
        let cards = if self.cards_active() { self.cards.index(first)..self.cards.list.len() } else { 0..0 };
        for i in cards {
            let (c, y) = (&self.cards.list[i], self.card_top(i) - top);
            if y >= height + gap {
                break;
            }
            // La última acaba con su texto, no con la rejilla.
            let last = i + 1 == self.cards.list.len();
            let end = if last { self.content_end().0.max(self.top_in(i, c.first_shown(self.cols)) + cell) } else { self.top_in(i, self.card_end(i)) };
            if c.framed() && end + gap > top {
                let header = Some(y).filter(|y| c.headed() && *y < height && y + self.metrics.header as i64 > 0).map(px);
                frames.push(Frame { card: c.id, top: px(y), bottom: px(end - top), header, state: c.state, status: c.status })
            }
        }
        let cursor = rows.iter().find(|r| bottom && r.line == self.first_abs() + self.scrollback_count() + self.cur.y);
        Layout {
            cursor: cursor.and_then(|r| Some((self.cur.x.checked_sub(r.from)? as i32, r.y))),
            scroll: (!bottom).then(|| (top - self.highest(), self.lowest() + height - self.highest())),
            rows,
            frames,
        }
    }
    /// Columna dibujada e `y` que tendrá el cursor al volver al final: ahí se sitúa la ventana del método de entrada si no se ve.
    pub fn cursor_at_end(&self) -> (i32, i32) {
        let line = self.first_abs() + self.scrollback_count() + self.cur.y;
        let line = self.shown_from(line).unwrap_or(line);
        let from = self.visible_columns(line).map_or(0, |c| c.0);
        let y = (self.row_top(line) - self.lowest()).clamp(0, self.view_height() - self.cell_height());
        (self.cur.x.saturating_sub(from) as i32, px(y))
    }
    fn height_at(&self, y: i32) -> i64 {
        self.position().0 + (y as i64).clamp(0, self.view_height() - 1)
    }
    /// Lo que hay en un punto. `col` es la columna dibujada; fuera de la rejilla cuenta el borde más cercano.
    pub fn hit(&self, col: usize, y: i32) -> Hit {
        let h = self.height_at(y);
        let (mut line, cell) = (self.line_at(h), self.cell_height());
        let below = h - self.row_top(line);
        if let Some(c) = self.card_at(line).filter(|_| below < 0) {
            return Hit::Header { card: c.id, col: col.min(self.cols - 1) };
        }
        if below >= cell {
            line = self.shown_from(line + 1).filter(|n| self.row_top(*n) - h <= below - cell).unwrap_or(line)
        }
        // La celda que sigue al comando está en blanco; más allá puede haber texto oculto.
        let (from, to) = self.visible_columns(line).unwrap_or((0, self.cols));
        let p = GridPoint::new(line, col.saturating_add(from).min(to).min(self.cols - 1));
        if below < cell { Hit::Cell(p) } else { Hit::Gap(p) }
    }
    /// Columna y fila de la pantalla más cercanas a un punto, para el ratón de los programas.
    pub fn screen_cell(&self, col: usize, y: i32) -> (usize, usize) {
        let p = match self.hit(col, y) {
            Hit::Cell(p) | Hit::Gap(p) => p,
            Hit::Header { col, .. } => {
                let line = self.line_at(self.height_at(y));
                let from = self.visible_columns(line).map_or(0, |c| c.0);
                GridPoint::new(line, (col + from).min(self.cols - 1))
            }
        };
        (p.col, p.line.saturating_sub(self.first_abs() + self.scrollback_count()).min(self.rows - 1))
    }

    // --- Desplazamiento

    /// Mueve la vista; `delta > 0`, hacia lo antiguo.
    pub fn scroll_px(&mut self, delta: i64) {
        let from = self.position().0;
        let top = from.saturating_sub(delta).max(self.highest());
        let moved = self.view.map_or(Some(0), |a| a.moved).map(|v| v + from - top).filter(|v| v.abs() < self.cell_height());
        self.set_position(top, moved)
    }
    pub fn at_bottom(&self) -> bool {
        self.position().1
    }
    /// Píxeles que se ha alejado el usuario del final, si solo ha sido un roce; `> 0`, hacia lo antiguo.
    pub fn touch_distance(&self) -> Option<i64> {
        self.view.map_or(Some(0), |a| a.moved)
    }
    /// Al terminar de mover la vista: hay que volver al final si solo fue un roce, por mucha salida que haya llegado, o si queda
    /// a menos de una fila. No se pregunta al llegar salida: no se podría subir despacio.
    pub fn should_follow(&self) -> bool {
        self.touch_distance().is_some() || self.near_bottom()
    }
    fn near_bottom(&self) -> bool {
        self.lowest() - self.position().0 < self.cell_height()
    }
    /// Líneas entre la primera fila visible y la de la pantalla; 0 solo al final del todo.
    pub fn view_offset(&self) -> usize {
        let top = self.first_abs() + self.scrollback_count();
        if self.at_bottom() { 0 } else { top.saturating_sub(self.view_top()).max(1) }
    }
    /// Línea absoluta de la primera fila visible.
    pub fn view_top(&self) -> usize {
        let top = self.position().0;
        let line = self.line_at(top);
        if self.row_top(line) + self.cell_height() > top { line } else { self.shown_from(line + 1).unwrap_or(line) }
    }
    pub fn scroll_view(&mut self, delta: isize) {
        self.scroll_px((delta as i64).saturating_mul(self.cell_height()));
        if delta != 0 {
            self.keep_view()
        }
        // Cada paso es un movimiento completo. Desde una posición a medias puede acabar a unos píxeles del final.
        if delta < 0 && self.near_bottom() {
            self.scroll_to_bottom()
        }
    }
    pub fn scroll_to_bottom(&mut self) {
        self.view = None
    }
    /// Lo que se ve se eligió a propósito, aunque no hiciera falta moverse: ya no es un roce.
    pub fn keep_view(&mut self) {
        if let Some(a) = &mut self.view {
            a.moved = None
        }
    }
    /// Centra una línea si no se ve entera.
    pub fn reveal(&mut self, abs: usize) {
        let abs = abs.clamp(self.first_abs(), self.first_abs() + self.total_lines() - 1);
        let (y, top, cell) = (self.row_top(abs), self.position().0, self.cell_height());
        if y < top || y + cell > top + self.view_height() {
            self.set_position(y - (self.rows / 2) as i64 * cell, None)
        } else {
            self.keep_view()
        }
    }
    /// Lleva una tarjeta a la vista: si no cabe entera, su principio.
    pub fn reveal_card(&mut self, id: u32) {
        let Some(i) = self.cards.list.iter().rposition(|c| c.id == id).filter(|_| self.cards_active()) else { return };
        let (from, top) = (self.card_top(i), self.position().0);
        if from < top || self.top_in(i, self.card_end(i)) > top + self.view_height() {
            self.set_position(from, None)
        } else {
            self.keep_view()
        }
    }
    /// Tarjeta a `delta` puestos de `from`, contando solo las que llevan cabecera. `None` está detrás de la última: se
    /// vuelve ahí al pasar de ella. Antes de la primera no hay nada.
    pub fn step_card(&self, from: Option<u32>, delta: isize) -> Option<u32> {
        if !self.cards_active() {
            return None;
        }
        // Los números crecen, así que `from` puede ser de una tarjeta que ya no está.
        let from = from.unwrap_or(u32::MAX);
        let ids = || self.cards.list.iter().filter(|c| c.headed()).map(|c| c.id);
        let n = delta.unsigned_abs();
        match delta {
            0 => ids().find(|id| *id == from),
            1.. => ids().filter(|id| *id > from).nth(n - 1),
            _ => ids().rev().filter(|id| *id < from).nth(n - 1).or_else(|| ids().next()),
        }
    }
}
