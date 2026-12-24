//! Tarjetas de comandos: tramos contiguos de la pantalla principal y su historial, marcados por el shell con OSC 133.
use crate::cell::{Line, SPACER, SPACER_HEAD, WIDE_HEAD};
use crate::parser::percent_decode;
use crate::selection::GridPoint;
use crate::terminal::Terminal;
use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    /// Texto sin tarjeta.
    Loose,
    Writing,
    Running,
    Done,
}
use CardState::*;

/// Sus filas ocultas son exactamente `start..first_shown` y `hidden`; el resto se ve.
#[derive(Clone, Debug)]
pub struct Card {
    pub id: u32,
    pub state: CardState,
    /// Primera línea absoluta; acaba donde empieza la siguiente.
    pub start: usize,
    /// Fila de la marca A; `start..prompt` está oculto.
    pub prompt: usize,
    /// Donde empieza lo escrito (B). `None` si se perdió o un programa lo pisó.
    pub input: Option<GridPoint>,
    /// Fila del cursor al llegar C.
    pub output: Option<usize>,
    pub command: Option<String>,
    /// Carpeta en la que se mostró el prompt o, si cambió después, en la que se ejecutó el comando.
    pub directory: String,
    pub branch: Option<String>,
    pub started: Option<Instant>,
    pub duration: Option<Duration>,
    pub status: Option<i32>,
    /// Final de la primera línea del comando, siempre por encima de `output`; `None` si no coincide con lo escrito.
    pub(crate) command_end: Option<GridPoint>,
    /// Filas ocultas en medio: lo que sigue a `command_end` en su línea lógica (parte derecha del prompt).
    /// Quedan entre `first_shown` y `output`. Cambia solo al llegar C, en `claim`, al recortar y al cambiar el ancho.
    pub(crate) hidden: Range<usize>,
    /// El comando borró la pantalla entera.
    cleared: bool,
}
impl Card {
    /// Primera fila visible: al ejecutar se oculta el prompt hasta la fila de B.
    pub(crate) fn first_shown(&self, cols: usize) -> usize {
        match self.input {
            Some(p) if self.state != Writing => input_row(p, cols),
            _ => self.prompt,
        }
    }
    /// Fija el final del comando y las filas ocultas que lo siguen, hasta `tail`.
    fn set_command_end(&mut self, end: Option<GridPoint>, tail: usize, cols: usize) {
        let (first, output) = (self.first_shown(cols), self.output.unwrap_or(0));
        // Al cambiar el ancho puede caer al principio de la fila siguiente.
        let end = end.map(|p| if p.col == 0 && p.line > first { GridPoint::new(p.line - 1, cols) } else { p });
        self.command_end = end.filter(|p| p.line >= first && p.line < output);
        self.hidden = self.command_end.map_or(0..0, |p| p.line + 1..tail.min(output).max(p.line + 1))
    }
    fn finish(&mut self, status: Option<i32>) {
        self.state = Done;
        self.status = status;
        self.duration = self.started.map(|s| s.elapsed())
    }
}
/// Un prompt que llena su fila deja lo escrito en la siguiente.
fn input_row(p: GridPoint, cols: usize) -> usize {
    p.line + (p.col >= cols) as usize
}
pub(crate) fn is_empty(l: &Line) -> bool {
    l.cells.iter().all(|c| c.cp == 0 || c.cp == 32)
}

#[derive(Default)]
pub(crate) struct Cards {
    key: Option<String>,
    visible: bool,
    /// Llegó algún prompt marcado.
    seen: bool,
    /// Llegó C sin B: el tema quita las marcas del prompt.
    broken: bool,
    /// Llegó D: el siguiente prompt empieza en una fila nueva.
    fresh_line: bool,
    /// Hay una B desde el último D.
    has_input: bool,
    next_id: u32,
    /// Última carpeta recibida por OSC 7.
    pub directory: String,
    /// Tarjetas cuya rama debe buscar la sesión.
    lookups: Vec<u32>,
    /// Vacía hasta `enable_cards`; después cubre todas las líneas de la pantalla principal.
    list: VecDeque<Card>,
    /// Escribir por encima de esta línea obliga a revisar la tarjeta actual.
    pub guard: usize,
}
impl Cards {
    fn push(&mut self, state: CardState, start: usize, prompt: usize) {
        self.next_id += 1;
        self.list.push_back(Card {
            id: self.next_id, state, start, prompt, input: None, output: None, command: None, directory: String::new(), branch: None,
            started: None, duration: None, status: None, command_end: None, hidden: 0..0, cleared: false,
        })
    }
    fn update_guard(&mut self) {
        self.guard = self.list.back().map_or(0, |c| c.output.unwrap_or(c.prompt))
    }
}

impl Terminal {
    /// Activa las marcas OSC 133 que lleven esta clave; sin llamarla se ignoran.
    pub fn enable_cards(&mut self, key: String) {
        self.cards.key = Some(key);
        (self.cards.broken, self.cards.has_input) = (false, false);
        if self.cards.list.is_empty() {
            let first = self.history.dropped;
            self.cards.push(Loose, first, first);
            self.cards.update_guard()
        }
    }
    pub fn set_cards_visible(&mut self, on: bool) {
        self.cards.visible = on
    }
    pub fn cards_active(&self) -> bool {
        self.cards.visible && self.cards.seen && !self.cards.broken && !self.is_alt
    }
    pub fn cards(&self) -> impl DoubleEndedIterator<Item = &Card> {
        self.cards.list.iter()
    }
    pub fn card(&self, id: u32) -> Option<&Card> {
        self.cards.list.iter().rfind(|c| c.id == id)
    }
    pub(crate) fn card_mut(&mut self, id: u32) -> Option<&mut Card> {
        self.cards.list.iter_mut().rfind(|c| c.id == id)
    }
    /// Tarjetas cuya rama hay que buscar, con su carpeta. Se vacía al llamarla.
    pub(crate) fn take_lookups(&mut self) -> Vec<(u32, String)> {
        let mut ids = std::mem::take(&mut self.cards.lookups);
        ids.dedup();
        ids.into_iter().filter_map(|id| self.card(id).filter(|c| c.state != Loose).map(|c| (id, c.directory.clone()))).collect()
    }
    /// Guarda la rama encontrada en `directory`, si la tarjeta sigue en ella. `true` si cambia una cabecera visible.
    pub(crate) fn set_branch(&mut self, id: u32, directory: &str, branch: Option<String>) -> bool {
        let Some(c) = self.card_mut(id).filter(|c| c.directory == directory && c.branch != branch) else { return false };
        c.branch = branch;
        matches!(c.state, Running | Done)
    }
    /// La tarjeta actual está en la última carpeta recibida: hay que buscar su rama.
    fn request_branch(&mut self) {
        let Some(c) = self.cards.list.back_mut() else { return };
        c.directory.clone_from(&self.cards.directory);
        c.branch = None;
        if !c.directory.is_empty() {
            self.cards.lookups.push(c.id)
        }
    }
    /// Tarjeta de una línea de la pantalla principal.
    pub fn card_at(&self, line: usize) -> Option<&Card> {
        if self.is_alt || line >= self.first_abs() + self.total_lines() {
            return None;
        }
        self.cards.list.get(self.cards.list.partition_point(|c| c.start <= line).checked_sub(1)?)
    }
    /// Columnas visibles [a, b) de una línea; `None` si está oculta o no existe.
    pub fn visible_columns(&self, line: usize) -> Option<(usize, usize)> {
        self.line(line)?;
        let all = Some((0, self.cols));
        let Some(c) = self.card_at(line).filter(|_| self.cards_active()) else { return all };
        let first = c.first_shown(self.cols);
        if line < first || c.hidden.contains(&line) {
            return None;
        }
        let from = c.input.filter(|p| c.state != Writing && p.line == line).map_or(0, |p| p.col);
        Some((from, c.command_end.filter(|p| p.line == line).map_or(self.cols, |p| p.col)))
    }
    fn wraps(&self, line: usize) -> bool {
        self.line(line).is_some_and(|l| l.wrapped)
    }
    /// Busca el final de la primera línea del comando si lo escrito coincide con ella.
    fn find_command_end(&self, c: &Card) -> Option<GridPoint> {
        let input = c.input?;
        let first = input_row(input, self.cols);
        let mut p = GridPoint::new(first, if first == input.line { input.col } else { 0 });
        let mut rest = c.command.as_deref()?.split('\n').next()?;
        let mut text = String::new();
        loop {
            let l = self.line(p.line)?;
            for (x, cell) in l.cells.iter().enumerate().skip(p.col).filter(|(_, c)| !c.has(SPACER | SPACER_HEAD)) {
                text.clear();
                cell.push_text(&mut text);
                if rest.is_empty() {
                    return (text == " ").then_some(GridPoint::new(p.line, x));
                }
                rest = rest.strip_prefix(text.as_str())?
            }
            if !l.wrapped || rest.is_empty() {
                // El historial no guarda los espacios finales de una línea.
                return rest.trim_start_matches(' ').is_empty().then(|| GridPoint::new(p.line, (l.cells.len().max(p.col) + rest.len()).min(self.cols)));
            }
            p = GridPoint::new(p.line + 1, 0)
        }
    }
    /// Posición del cursor; tras llenar la fila, la columna es `cols`.
    pub(crate) fn cursor_point(&self) -> GridPoint {
        GridPoint::new(self.screen_top() + self.cur.y, self.cur.x + self.cur.pending_wrap as usize)
    }
    /// Lee el comando de la pantalla si ocupa una sola línea lógica, justo encima del cursor.
    /// En la duda, `None`: «Repetir» escribiría otra cosa.
    fn read_command(&self, c: &Card) -> Option<String> {
        let input = c.input?;
        let first = input_row(input, self.cols);
        let mut p = GridPoint::new(first, if first == input.line { input.col } else { 0 });
        let mut text = String::new();
        // Hueco sin escribir tras el comando, texto después de él y última columna escrita de la línea.
        let (mut gap, mut after, mut end) = (false, false, 0);
        // Un tabulador acaba siempre en una de estas columnas, y se ve como espacios o como celdas sin escribir.
        let stop = |x: usize| x % 8 == 0 || self.tabs.get(x) == Some(&true) || x + 1 == self.cols;
        let (mut blank, mut crossed, mut tab) = (false, false, false);
        loop {
            let l = self.line(p.line)?;
            for (x, cell) in l.cells.iter().enumerate().skip(p.col).filter(|(_, c)| !c.has(SPACER | SPACER_HEAD)) {
                let written = cell.cp != 0 && cell.cp != 32;
                if !gap {
                    crossed |= blank && stop(x);
                    tab |= written && crossed;
                    (blank, crossed) = (!written, crossed && !written)
                } else if blank && cell.cp != 0 {
                    // Fin del hueco.
                    tab |= stop(x);
                    blank = false
                }
                gap |= cell.cp == 0;
                if written {
                    after |= gap;
                    end = x + 1 + cell.has(WIDE_HEAD) as usize
                }
                if !gap {
                    cell.push_text(&mut text)
                }
            }
            if !l.wrapped {
                break;
            }
            p = GridPoint::new(p.line + 1, 0)
        }
        text.truncate(text.trim_end_matches(' ').len());
        // La parte derecha del prompt acaba en el borde o a una columna de él.
        let at_edge = end + 1 >= self.cols;
        let unsure = tab || if after { !at_edge } else { at_edge && text.contains("  ") };
        (p.line + 1 == self.screen_top() + self.cur.y && !unsure && !text.trim().is_empty() && shown_as_typed(&text)).then_some(text)
    }
    /// El shell terminó: para el tiempo de la tarjeta en marcha.
    pub fn finish_cards(&mut self) {
        if let Some(c) = self.cards.list.back_mut().filter(|c| c.state == Running) {
            c.finish(None)
        }
    }

    // --- Marcas

    /// `A|B|C|D ; k=clave [; cmd=texto] [; url=texto] [; e=código]`. `dropped`: a la marca le faltan controles.
    pub(crate) fn shell_mark(&mut self, arg: &str, dropped: bool) {
        let (kind, mut rest) = arg.split_once(';').unwrap_or((arg, ""));
        let (mut key, mut command, mut status) = (None, None, None);
        while !rest.is_empty() {
            // El texto del comando va siempre al final y puede contener `;`.
            if let Some(v) = rest.strip_prefix("cmd=") {
                command = Some(unquote(v));
                break;
            }
            if let Some(v) = rest.strip_prefix("url=") {
                command = Some(percent_decode(v));
                break;
            }
            let (field, next) = rest.split_once(';').unwrap_or((rest, ""));
            match field.split_once('=') {
                Some(("k", v)) => key = Some(v),
                Some(("e", v)) => status = v.parse().ok(),
                _ => {}
            }
            rest = next
        }
        if self.is_alt || key.is_none() || key != self.cards.key.as_deref() {
            return;
        }
        match kind {
            "A" => {
                if std::mem::take(&mut self.cards.fresh_line) && (self.cur.x > 0 || self.cur.pending_wrap) {
                    // La salida no acabó en salto de línea: su última fila no es del prompt.
                    (self.cur.x, self.cur.pending_wrap) = (0, false);
                    self.index()
                }
                self.prompt_mark()
            }
            "B" => self.input_mark(),
            "C" => {
                // Un byte que no es UTF-8 llega aquí como U+FFFD: ese comando no se puede repetir igual.
                let exact = |s: &String| !dropped && !s.contains('\u{FFFD}');
                self.run_mark(command.map(|s| Some(s).filter(exact)))
            }
            "D" => self.done_mark(status),
            _ => {}
        }
        self.cards.update_guard()
    }
    fn prompt_mark(&mut self) {
        self.cards.seen = true;
        let (y, cols) = (self.screen_top() + self.cur.y, self.cols);
        let Some(mut c) = self.cards.list.pop_back() else { return };
        let mut start = y;
        match c.state {
            Writing if y <= c.prompt => {
                // El shell redibujó el mismo prompt.
                self.cards.list.push_back(c);
                self.claim(y);
                return;
            }
            Writing => {
                c.state = Loose;
                if let Some(p) = c.input {
                    let first = input_row(p, cols);
                    let mut end = first;
                    while end + 1 < y && self.wraps(end) {
                        end += 1
                    }
                    // Con filas de más, el texto pegado al prompt puede ser de un proceso en segundo plano.
                    let col = if first == p.line { p.col } else { 0 };
                    let glued = self.line(first).and_then(|l| l.cells.get(col)).is_some_and(|c| c.cp != 0 && c.cp != 32);
                    if y <= end + 1 || !glued {
                        c.input = None;
                        c.prompt = end + 1
                    }
                }
            }
            Running => c.finish(None),
            _ => {}
        }
        if c.state == Loose && c.first_shown(cols) < y {
            // Las filas vacías de los bordes se ocultan con el prompt.
            let mut used = (c.first_shown(cols)..y).filter(|n| self.line(*n).is_some_and(|l| !is_empty(l)));
            match (used.next(), used.next_back()) {
                (Some(a), b) => {
                    if c.input.is_none() {
                        c.prompt = a
                    }
                    start = b.unwrap_or(a) + 1;
                    self.cards.list.push_back(c)
                }
                _ => start = c.start,
            }
        } else {
            self.cards.list.push_back(c)
        }
        let start = self.cut_cards(start);
        self.unwrap_above(y);
        self.cards.push(Writing, start, y);
        // Con el prompt y no al ejecutar: el propio comando puede cambiar la rama.
        self.request_branch()
    }
    fn input_mark(&mut self) {
        let p = self.cursor_point();
        if self.cards.list.back().is_some_and(|c| c.state != Writing || p.line < c.prompt) {
            self.prompt_mark() // falta A
        }
        (self.cards.has_input, self.cards.fresh_line) = (true, false);
        if let Some(c) = self.cards.list.back_mut() {
            c.input = Some(p)
        }
    }
    /// `command`: `None` si la marca no lo trae; `Some(None)` si lo trae pero no se puede reproducir.
    fn run_mark(&mut self, command: Option<Option<String>>) {
        if !self.cards.has_input {
            self.cards.broken = true;
            return;
        }
        let (y, cols) = (self.screen_top() + self.cur.y, self.cols);
        let Some(mut c) = self.cards.list.pop_back() else { return };
        if c.state != Writing {
            return self.cards.list.push_back(c);
        }
        c.state = Running;
        c.output = Some(y.max(c.first_shown(cols)));
        c.command = command.unwrap_or_else(|| self.read_command(&c));
        c.started = Some(Instant::now());
        let end = self.find_command_end(&c);
        let mut tail = end.map_or(0, |p| p.line);
        while self.wraps(tail) {
            tail += 1
        }
        c.set_command_end(end, tail + 1, cols);
        let moved = c.directory != self.cards.directory;
        self.cards.list.push_back(c);
        if moved {
            self.request_branch()
        }
    }
    fn done_mark(&mut self, status: Option<i32>) {
        (self.cards.has_input, self.cards.fresh_line) = (false, true);
        let Some(c) = self.cards.list.back_mut().filter(|c| c.state == Running) else { return };
        c.finish(status);
        if !c.cleared {
            return;
        }
        let (start, prompt) = (c.start, c.prompt);
        let mut rows = c.first_shown(self.cols)..self.screen_top() + self.rows;
        if rows.all(|y| self.line(y).is_none_or(is_empty)) {
            // Sus filas quedan sueltas hasta que las tome el siguiente prompt.
            self.cards.list.pop_back();
            self.cards.push(Loose, start, prompt)
        }
    }

    // --- Seguimiento de las filas

    /// Línea absoluta de la primera fila de la pantalla principal.
    pub(crate) fn screen_top(&self) -> usize {
        self.history.dropped + self.history.len()
    }
    /// Se va a escribir en la fila `y`.
    #[inline]
    pub(crate) fn touch(&mut self, y: usize) {
        if self.screen_top() + y < self.cards.guard && !self.is_alt {
            self.claim(self.screen_top() + y)
        }
    }
    /// Las filas desde `y` van a cambiar de sitio.
    pub(crate) fn displace(&mut self, y: usize) {
        if self.is_alt {
            return;
        }
        self.touch(y);
        let line = self.screen_top() + y;
        if let Some(c) = self.cards.list.back_mut().filter(|c| c.input.is_some_and(|p| p.line >= line)) {
            c.input = None
        }
    }
    /// La tarjeta actual pasa a ocupar desde `line` y ya no se sabe dónde está su comando.
    #[cold]
    fn claim(&mut self, line: usize) {
        let Some(mut c) = self.cards.list.pop_back() else { return };
        if line < c.start {
            c.start = self.cut_cards(line)
        }
        c.prompt = c.prompt.min(line);
        c.input = None;
        c.command_end = None;
        c.hidden = 0..0;
        c.output = c.output.map(|o| o.min(line));
        self.cards.list.push_back(c);
        self.cards.update_guard()
    }
    /// Quita las filas desde `line` a las tarjetas guardadas. Devuelve dónde empieza la siguiente, que
    /// también se queda las filas ocultas de las que ya no enseñan nada.
    fn cut_cards(&mut self, line: usize) -> usize {
        let mut start = line;
        while let Some(c) = self.cards.list.pop_back() {
            if c.first_shown(self.cols) < line {
                let mut c = Card { output: c.output.map(|o| o.min(line)), ..c };
                c.set_command_end(c.command_end, c.hidden.end, self.cols);
                self.cards.list.push_back(c);
                break;
            }
            start = start.min(c.start)
        }
        self.unwrap_above(line);
        start
    }
    /// El texto de una tarjeta no continúa en la siguiente al cambiar el ancho.
    fn unwrap_above(&mut self, line: usize) {
        let Some(i) = line.checked_sub(self.history.dropped + 1) else { return };
        let above = match i.checked_sub(self.history.len()) {
            Some(y) => &mut self.lines[y],
            None => self.history.get_mut(i),
        };
        above.wrapped = false
    }
    /// Una región con historial metió `n` filas en `line`: las de debajo cambian de número.
    pub(crate) fn rows_inserted(&mut self, line: usize, n: usize) {
        if line < self.cards.guard {
            self.claim(line)
        }
        let moved = |l: usize| if l >= line { l + n } else { l };
        if let Some(c) = self.cards.list.back_mut() {
            c.prompt = moved(c.prompt);
            c.input = c.input.map(|p| GridPoint::new(moved(p.line), p.col));
            c.output = c.output.map(moved)
        }
        self.cards.update_guard()
    }
    /// El historial descartó líneas.
    #[inline]
    pub(crate) fn trim_cards(&mut self) {
        let first = self.history.dropped;
        while self.cards.list.get(1).is_some_and(|c| c.start <= first) {
            self.cards.list.pop_front();
        }
        if let Some(c) = self.cards.list.front_mut().filter(|c| c.start < first) {
            c.start = first;
            c.prompt = c.prompt.max(first);
            c.input = c.input.filter(|p| p.line >= first);
            c.output = c.output.map(|o| o.max(first));
            if c.command_end.is_some_and(|p| p.line < first) {
                // Las filas ocultas que queden pasan al principio de la tarjeta.
                c.prompt = first.max(c.hidden.end);
                c.command_end = None;
                c.hidden = 0..0;
                // Si no le queda nada visible, esas filas pasan a la siguiente.
                let shown = c.prompt;
                if let Some(next) = self.cards.list.get_mut(1).filter(|n| n.start <= shown) {
                    next.start = first;
                    self.cards.list.pop_front();
                }
            }
        }
    }
    /// Un programa borró la pantalla entera.
    pub(crate) fn screen_cleared(&mut self) {
        if let Some(c) = self.cards.list.back_mut().filter(|c| c.state == Running && !self.is_alt) {
            c.cleared = true
        }
    }
    /// Pantalla e historial borrados: queda la tarjeta actual, si la hay. `up` son las filas
    /// que subió el texto conservado; `None` si no se conservó nada.
    pub(crate) fn keep_current_card(&mut self, up: Option<usize>) {
        let top = self.screen_top();
        let Some(mut c) = self.cards.list.pop_back() else { return };
        self.cards.list.clear();
        if matches!(c.state, Writing | Running) {
            let kept = |l: usize| up.and_then(|n| l.checked_sub(n)).filter(|l| *l >= top);
            c.start = top;
            c.prompt = kept(c.prompt).unwrap_or(top);
            c.input = c.input.and_then(|p| Some(GridPoint::new(kept(p.line)?, p.col)));
            c.output = c.output.map(|o| kept(o).unwrap_or(top));
            let end = c.command_end.filter(|_| c.input.is_some()).and_then(|p| Some(GridPoint::new(kept(p.line)?, p.col)));
            c.set_command_end(end, kept(c.hidden.end).unwrap_or(top), self.cols);
            self.cards.list.push_back(c)
        } else {
            self.cards.push(Loose, top, top)
        }
        self.cards.update_guard()
    }

    // --- Cambio de ancho

    /// Puntos que deben seguir a su texto, en orden: inicio, prompt, B, final del comando y de su línea, y salida de cada tarjeta.
    pub(crate) fn card_points(&self) -> Vec<GridPoint> {
        let mut v = Vec::with_capacity(4 * self.cards.list.len());
        for c in &self.cards.list {
            v.extend([GridPoint::new(c.start, 0), GridPoint::new(c.prompt, 0)]);
            v.extend(c.input);
            v.extend(c.command_end.into_iter().flat_map(|p| [p, GridPoint::new(c.hidden.end, 0)]));
            let same_row = |o| c.input.filter(|p| p.line == o).map_or(0, |p| p.col);
            v.extend(c.output.map(|o| GridPoint::new(o, same_row(o))))
        }
        v
    }
    /// Recoloca las tarjetas con lo que `reflow` devolvió para `card_points`.
    pub(crate) fn set_card_points(&mut self, points: Vec<GridPoint>) {
        let last = self.screen_top() + self.rows - 1;
        let mut p = points.into_iter().map(|p| if p.line > last { GridPoint::new(last, 0) } else { p });
        let mut next = || p.next().unwrap_or_default();
        for c in &mut self.cards.list {
            c.start = next().line;
            c.prompt = next().line;
            c.input = c.input.map(|_| next());
            let end = c.command_end.map(|_| (next(), next().line));
            c.output = c.output.map(|_| next().line);
            if let Some((end, tail)) = end {
                c.set_command_end(Some(end), tail, self.cols)
            }
        }
        // Al perder filas por abajo pueden coincidir varias: queda la última.
        let mut end = usize::MAX;
        for i in (0..self.cards.list.len()).rev() {
            if self.cards.list[i].first_shown(self.cols) >= end {
                let c = self.cards.list.remove(i);
                end = c.map_or(end, |c| c.start.min(end));
                self.cards.list[i].start = end
            } else {
                end = self.cards.list[i].start
            }
        }
        self.trim_cards();
        self.cards.update_guard()
    }
}

/// `false` si la pantalla puede enseñar algo distinto de lo escrito: controles como `^[`, bytes como `<00e9>`
/// o un espacio final recortado que iba tras una barra invertida.
fn shown_as_typed(s: &str) -> bool {
    let caret = s.as_bytes().windows(2).any(|w| w[0] == b'^' && matches!(w[1], b'@'..=b'_' | b'?'));
    let hex = |h: &str| h.len() >= 2 && h.bytes().all(|b| b.is_ascii_hexdigit());
    let code = s.split('<').skip(1).any(|r| r.split_once('>').is_some_and(|(h, _)| hex(h)));
    !caret && !code && !s.contains('\u{FFFD}') && !s.ends_with('\\')
}

/// Deshace el entrecomillado de shell de zsh `(q)` y bash `%q`: barra invertida, `'…'` y `$'…'`.
pub(crate) fn unquote(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut it = s.bytes().peekable();
    while let Some(b) = it.next() {
        match b {
            b'\\' => out.extend(it.next()),
            b'\'' => out.extend(it.by_ref().take_while(|b| *b != b'\'')),
            b'$' if it.next_if_eq(&b'\'').is_some() => {
                while let Some(b) = it.next().filter(|b| *b != b'\'') {
                    if b != b'\\' {
                        out.push(b);
                        continue;
                    }
                    let Some(e) = it.next() else { break };
                    out.push(match e {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        b'a' => 7,
                        b'b' => 8,
                        b'v' => 11,
                        b'f' => 12,
                        b'e' | b'E' => 27,
                        b'0'..=b'7' => {
                            let mut n = (e - b'0') as u32;
                            for _ in 0..2 {
                                let Some(d) = it.next_if(|b| (b'0'..=b'7').contains(b)) else { break };
                                n = n * 8 + (d - b'0') as u32
                            }
                            n as u8
                        }
                        _ => e,
                    })
                }
            }
            _ => out.push(b),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
