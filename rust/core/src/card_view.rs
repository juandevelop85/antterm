//! Lo que se enseña de cada tarjeta: cabecera en celdas, textos para copiar y acciones.
use crate::cards::{is_empty, Card, CardState};
use crate::cell::{indexed, intern, widths, Cell, Line, EOL_MARK, FAINT, SPACER, WIDE_HEAD};
use crate::selection::{GridPoint, Selection};
use crate::session::home;
use crate::terminal::Terminal;
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    CopyCommand,
    CopyOutput,
    Repeat,
    CopyAll,
}
/// Columnas [from, to) de un botón dentro de la cabecera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub action: CardAction,
    pub from: usize,
    pub to: usize,
    /// Los que no se pueden usar conservan su sitio.
    pub enabled: bool,
}
/// Una fila de `cols()` celdas.
#[derive(Clone, Debug)]
pub struct Header {
    pub cells: Vec<Cell>,
    pub buttons: Vec<Button>,
}

const SEPARATOR: &str = " · ";
/// Columnas libres entre la parte izquierda y la derecha.
const GAP: usize = 2;
/// Con menos columnas, de una rama recortada no queda nada que leer.
const READABLE: usize = 6;
/// Botones que caben en `cols` columnas. No depende de nada más: si algo cambia bajo el ratón, no se mueven ni desaparecen.
/// Siempre queda sitio para el resultado más largo, «Interrumpido», y sobra para una carpeta si las etiquetas son largas.
fn slots(cols: usize) -> &'static [(CardAction, &'static str)] {
    use CardAction::*;
    const SHORT: [(CardAction, &str); 3] = [(CopyCommand, "Comando"), (CopyOutput, "Salida"), (Repeat, "Repetir")];
    match cols {
        69.. => &[(CopyCommand, "Copiar comando"), (CopyOutput, "Copiar salida"), (Repeat, "Repetir")],
        41.. => &SHORT,
        31.. => &SHORT[1..],
        22.. => &SHORT[2..],
        _ => &[],
    }
}

/// Textos de la cabecera; vacíos si no hay nada que enseñar.
struct Parts {
    directory: String,
    branch: String,
    result: String,
    time: String,
    failed: bool,
}
impl Card {
    /// Terminó mal: ni interrumpida ni suspendida.
    pub fn failed(&self) -> bool {
        self.status.is_some_and(|n| ![0, 130, 128 + libc::SIGTSTP].contains(&n))
    }
}
impl Parts {
    /// `None` si la tarjeta no lleva cabecera.
    fn new(c: &Card, now: Instant) -> Option<Parts> {
        let time = match c.state {
            CardState::Running => c.started.map(|s| now.saturating_duration_since(s)).filter(|d| d.as_secs() > 0).map(running_text),
            CardState::Done => c.duration.filter(|d| d.as_millis() >= 100).map(duration_text),
            _ => return None,
        };
        let failed = c.failed();
        let result = match c.status {
            None | Some(0) => String::new(),
            Some(n) if failed => format!("Error {n}"),
            Some(130) => "Interrumpido".into(),
            Some(_) => "Suspendido".into(),
        };
        let branch = c.branch.as_deref().map(clean).unwrap_or_default();
        Some(Parts { directory: clean(&short_directory(&c.directory)), branch, result, time: time.unwrap_or_default(), failed })
    }
    /// Todo seguido, para los lectores de pantalla.
    fn joined(self) -> String {
        let parts: Vec<String> = [self.directory, self.branch, self.result, self.time].into_iter().filter(|s| !s.is_empty()).collect();
        parts.join(SEPARATOR)
    }
}
/// La primera línea con texto, hasta 200 letras.
fn brief(s: &str) -> String {
    const MAX: usize = 200;
    let s = s.trim();
    let line = s.lines().next().unwrap_or_default();
    let end = line.char_indices().nth(MAX).map_or(line.len(), |c| c.0);
    if end < s.len() { format!("{}…", &line[..end]) } else { s.into() }
}
/// La carpeta y la rama las eligen otros programas: sin controles ni cambios de dirección del texto.
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}') { '\u{FFFD}' } else { c }).collect()
}
fn short_directory(dir: &str) -> String {
    let home = home();
    let home = home.trim_end_matches('/');
    let trimmed = dir.trim_end_matches('/');
    match trimmed.strip_prefix(home).filter(|r| !home.is_empty() && (r.is_empty() || r.starts_with('/'))) {
        Some(rest) => format!("~{rest}"),
        None if trimmed.is_empty() => dir.chars().take(1).collect(),
        None => trimmed.into(),
    }
}

/// `0,3 s`, `2 min 5 s`, `1 h 3 min`.
pub fn duration_text(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s},{} s", d.subsec_millis() / 100),
        _ => running_text(d),
    }
}
/// Mientras está en marcha, sin decimales.
fn running_text(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, s / 60 % 60),
    }
}

/// Añade un texto ya limpio como lo haría la pantalla: ancho doble y marcas combinantes.
fn push(cells: &mut Vec<Cell>, text: &str, style: Cell) {
    for ch in text.chars() {
        match widths()[ch as usize] {
            0 => {
                let Some(i) = cells.iter().rposition(|c| !c.has(SPACER)) else { continue };
                let mut t = cells[i].text();
                if t.chars().count() < 32 {
                    t.push(ch);
                    cells[i].cp = intern(&t).unwrap_or(cells[i].cp)
                }
            }
            2 => {
                cells.push(Cell { cp: ch as u32, flags: style.flags | WIDE_HEAD, ..style });
                cells.push(Cell { flags: style.flags | SPACER, ..style })
            }
            _ => cells.push(Cell { cp: ch as u32, ..style }),
        }
    }
}
fn cells(text: &str, style: Cell) -> Vec<Cell> {
    let mut v = Vec::new();
    push(&mut v, text, style);
    v
}
fn faint() -> Cell {
    Cell { flags: FAINT, ..Cell::default() }
}
fn ellipsis() -> Cell {
    Cell { cp: '…' as u32, ..faint() }
}
/// Dónde empieza el nombre de una carpeta.
fn name_start(v: &[Cell]) -> usize {
    v.iter().rposition(|c| c.cp == '/' as u32).map_or(0, |i| i + 1)
}
/// Recorta una carpeta por la izquierda; si puede, por una entera. Si no cabe su nombre, la quita.
fn cut_start(v: &mut Vec<Cell>, room: usize) {
    if v.len() <= room {
        return;
    }
    let (first, name) = (v.len() + 1 - room, name_start(v));
    if first > name {
        return v.clear();
    }
    let from = (first..name).find(|i| v[*i].cp == '/' as u32).unwrap_or(name);
    v.splice(..from, [ellipsis()]);
}
fn cut_end(v: &mut Vec<Cell>, room: usize) {
    if v.len() <= room {
        return;
    }
    if room < 2 {
        return v.clear();
    }
    v.truncate(room - v[room - 1].has(SPACER) as usize - 1);
    v.push(ellipsis())
}
/// Lo que ocupa una carpeta recortada hasta su nombre: `…/tienda`.
fn short_len(v: &[Cell]) -> usize {
    v.len().min(v.len() + 2 - name_start(v).max(1))
}

impl Terminal {
    /// Cabecera de una tarjeta en marcha o terminada. Con `buttons`, también las acciones, pegadas a la derecha: tienen
    /// preferencia sobre la carpeta, la rama y el tiempo, pero no sobre el resultado.
    pub fn card_header(&self, id: u32, buttons: bool, now: Instant) -> Option<Header> {
        let c = self.card(id)?;
        let p = Parts::new(c, now)?;
        let mut directory = cells(&p.directory, faint());
        let mut branch = cells(&p.branch, faint());
        let separator = SEPARATOR.chars().count();

        let (mut actions, mut found) = (Vec::new(), Vec::new());
        for (action, label) in if buttons { slots(self.cols) } else { &[] } {
            if !actions.is_empty() {
                push(&mut actions, SEPARATOR, faint())
            }
            let from = actions.len();
            push(&mut actions, label, faint());
            found.push(Button { action: *action, from, to: actions.len(), enabled: self.is_available(c, *action) })
        }
        let buttons = !found.is_empty();
        let start = self.cols - actions.len();
        for b in &mut found {
            (b.from, b.to) = (b.from + start, b.to + start)
        }

        // Lo que se le guarda a la izquierda, a costa del tiempo: el nombre de la carpeta.
        let name = if buttons { short_len(&directory).min(20) } else { 0 };
        let style = if p.failed { Cell { fg: indexed(1), ..Cell::default() } } else { faint() };
        let mut right = cells(&p.result, style);
        if !right.is_empty() && !p.time.is_empty() {
            push(&mut right, SEPARATOR, faint())
        }
        push(&mut right, &p.time, faint());
        let free = if buttons { start - separator } else { self.cols };
        if right.len() + if name > 0 { name + GAP } else { 0 } > free {
            right = cells(if p.result.is_empty() && !buttons { &p.time } else { &p.result }, style);
            cut_end(&mut right, free)
        }
        if buttons && !right.is_empty() {
            push(&mut right, SEPARATOR, faint())
        }
        right.append(&mut actions);

        let room = if right.is_empty() { self.cols } else { self.cols.saturating_sub(right.len() + GAP) };
        let need = short_len(&directory);
        let mut joint = if directory.is_empty() || branch.is_empty() { 0 } else { separator };
        if buttons && joint > 0 && room < need + joint + branch.len().min(READABLE) {
            // Solo cabe una de las dos: la carpeta, si se puede leer.
            if room + 1 < need { directory.clear() } else { branch.clear() }
            joint = 0
        }
        let kept = if buttons { need.min(room) } else { 0 };
        cut_start(&mut directory, room.saturating_sub(joint + branch.len()).max(kept));
        if !directory.is_empty() && joint > 0 {
            push(&mut directory, SEPARATOR, faint())
        }
        let left = room - directory.len();
        if buttons && left < branch.len().min(READABLE) { branch.clear() } else { cut_end(&mut branch, left) }
        let mut cells = directory;
        cells.append(&mut branch);
        cells.resize(self.cols - right.len(), Cell::default());
        cells.append(&mut right);
        Some(Header { cells, buttons: found })
    }
    fn is_available(&self, c: &Card, action: CardAction) -> bool {
        match action {
            CardAction::CopyCommand => known_command(c).is_some(),
            CardAction::CopyOutput => self.output_rows(c).is_some_and(|mut r| r.any(|y| self.line(y).is_some_and(has_output))),
            CardAction::Repeat => self.can_repeat(c.id),
            CardAction::CopyAll => self.card_text(c.id, action).is_some(),
        }
    }
    /// Filas de la salida, si está entera. En la pantalla alternativa no se puede leer la principal.
    fn output_rows(&self, c: &Card) -> Option<Range<usize>> {
        let from = c.output.filter(|_| !self.is_alt && !c.incomplete)?;
        let next = self.cards().rev().take_while(|n| n.id != c.id).last();
        Some(from..next.map_or(self.first_abs() + self.total_lines(), |n| n.start))
    }
    /// Texto que copia o escribe una acción; `None` si no hay nada.
    pub fn card_text(&self, id: u32, action: CardAction) -> Option<String> {
        let c = self.card(id).filter(|_| !self.is_alt)?;
        let command = || known_command(c).map(String::from);
        let output = || {
            let rows = self.output_rows(c).filter(|r| !r.is_empty())?;
            let mut s = self.output_in(&Selection::new(GridPoint::new(rows.start, 0), GridPoint::new(rows.end - 1, self.cols - 1)));
            s.truncate(s.trim_end_matches(['\n', ' ']).len());
            Some(s).filter(|s| !s.is_empty())
        };
        match action {
            CardAction::CopyCommand | CardAction::Repeat => command(),
            CardAction::CopyOutput => output(),
            // Solo con el comando parecería que no escribió nada.
            CardAction::CopyAll if c.incomplete => None,
            CardAction::CopyAll => match (command(), output()) {
                (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
                (a, b) => a.or(b),
            },
        }
    }
    /// El prompt está vacío y pegar el comando escribe exactamente el que se ejecutó, sin ejecutarlo.
    pub fn can_repeat(&self, id: u32) -> bool {
        let Some(command) = self.card(id).and_then(known_command) else { return false };
        // `encode_paste` quita los demás controles.
        // El modo no basta: pudo dejarlo puesto un programa en un shell que no lo usa.
        let paste = self.modes.bracketed_paste && self.cards.brackets;
        if !command.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\t') && paste) {
            return false;
        }
        let writing = self.cards().next_back().filter(|c| c.state == CardState::Writing && self.cards_active());
        let Some(input) = writing.and_then(|c| c.input).filter(|p| self.after_prompt(*p)) else { return false };
        // Tras una fila llena, el cursor puede seguir en ella o estar ya en la siguiente.
        let place = |p: GridPoint| if p.col >= self.cols { GridPoint::new(p.line + 1, 0) } else { p };
        let input = place(input);
        if place(self.cursor_point()) != input {
            return false;
        }
        // Un espacio puede ser el principio de algo escrito; una celda sin escribir, no.
        let rest = self.line(input.line).and_then(|l| l.cells.get(input.col..)).unwrap_or_default();
        let empty = rest.iter().find(|c| c.cp != 32).is_none_or(|c| c.cp == 0);
        // Lo escrito puede ocupar más filas y empezar por una vacía.
        let end = self.first_abs() + self.total_lines();
        empty && (input.line + 1..end).all(|y| self.line(y).is_none_or(is_empty))
    }
    /// Cuánto falta para que cambie el tiempo de la tarjeta en marcha.
    pub fn next_tick(&self, now: Instant) -> Option<Duration> {
        let c = self.cards().next_back().filter(|c| c.state == CardState::Running && self.cards_active())?;
        let d = now.saturating_duration_since(c.started?);
        let step = if d.as_secs() < 3600 { 1 } else { 60 };
        Some(Duration::from_secs((d.as_secs() / step + 1) * step) - d)
    }
    /// Para lectores de pantalla: la cabecera de una tarjeta y el principio de su comando.
    pub fn card_summary(&self, id: u32) -> Option<String> {
        let c = self.card(id).filter(|_| self.cards_active())?;
        let p = Parts::new(c, Instant::now())?;
        let head = Parts { directory: brief(&p.directory), branch: brief(&p.branch), ..p }.joined();
        Some([head, brief(known_command(c).unwrap_or_default())].join("\n").trim().into())
    }
    /// Para lectores de pantalla: el texto de la pantalla con la cabecera de cada tarjeta delante del suyo.
    pub fn accessible_text(&self) -> String {
        if !self.cards_active() {
            return self.screen_text();
        }
        let (now, top) = (Instant::now(), self.screen_top());
        let (mut out, mut current) = (Vec::new(), None);
        for y in (top..top + self.rows).filter(|y| self.visible_columns(*y).is_some()) {
            if let Some(c) = self.card_at(y).filter(|c| current != Some(c.id)) {
                current = Some(c.id);
                if let Some(p) = Parts::new(c, now) {
                    out.push(p.joined())
                }
            }
            out.push(self.text_in(&Selection::new(GridPoint::new(y, 0), GridPoint::new(y, self.cols - 1))))
        }
        out.join("\n")
    }
}
fn has_output(l: &Line) -> bool {
    l.cells.iter().any(|c| c.cp != 0 && c.cp != 32 && !c.has(EOL_MARK))
}
fn known_command(c: &Card) -> Option<&str> {
    c.command.as_deref().filter(|s| !s.trim().is_empty())
}
