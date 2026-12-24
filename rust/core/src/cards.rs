//! Tarjetas de comandos: tramos contiguos de la pantalla principal y su historial, marcados por el shell con OSC 133.
use crate::cell::{Cell, Line, EOL_MARK, SPACER, SPACER_HEAD, WIDE_HEAD};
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
    /// `None` también si se cerró en un prompt sin marcas: no se sabe cuándo acabó.
    pub duration: Option<Duration>,
    pub status: Option<i32>,
    /// Puede faltarle salida, porque el prompt siguiente empezó a mitad de fila o no llevaba marcas: no se copia.
    pub incomplete: bool,
    /// Final de la primera línea del comando, siempre por encima de `output`; `None` si no coincide con lo escrito.
    pub(crate) command_end: Option<GridPoint>,
    /// Filas ocultas en medio: lo que sigue a `command_end` en su línea lógica (parte derecha del prompt).
    /// Quedan entre `first_shown` y `output`. Cambia solo al llegar C, en `claim`, al recortar y al cambiar el ancho.
    pub(crate) hidden: Range<usize>,
    /// El comando borró la pantalla entera.
    cleared: bool,
    pub(crate) above: Above,
}
/// Cabeceras, separaciones y filas ocultas de todas las tarjetas anteriores, también las descartadas. Solo cambian las
/// últimas tarjetas, así que basta con calcularlo al añadir cada una.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Above {
    pub headers: usize,
    pub gaps: usize,
    pub hidden: usize,
}
impl Card {
    /// Primera fila visible: al ejecutar se oculta el prompt hasta la fila de B.
    pub(crate) fn first_shown(&self, cols: usize) -> usize {
        match self.input {
            Some(p) if self.state != Writing => input_row(p, cols),
            _ => self.prompt,
        }
    }
    pub(crate) fn framed(&self) -> bool {
        self.state != Loose
    }
    pub(crate) fn headed(&self) -> bool {
        matches!(self.state, Running | Done)
    }
    /// Filas ocultas de la tarjeta por encima de `line`, que está en ella o es la que la sigue.
    pub(crate) fn hidden_before(&self, line: usize, cols: usize) -> usize {
        line.min(self.first_shown(cols)).saturating_sub(self.start) + line.clamp(self.hidden.start, self.hidden.end) - self.hidden.start
    }
    fn hidden_rows(&self, cols: usize) -> usize {
        self.hidden_before(usize::MAX, cols)
    }
    /// Pasa a empezar en `first` sin mover las tarjetas siguientes: las filas ocultas que pierde quedan contadas encima.
    fn trim(&mut self, first: usize, cols: usize) {
        let hidden = self.above.hidden + self.hidden_rows(cols);
        self.start = first;
        self.prompt = self.prompt.max(first);
        self.input = self.input.filter(|p| p.line >= first);
        self.output = self.output.map(|o| o.max(first));
        if self.command_end.is_some_and(|p| p.line < first) {
            // Las filas ocultas que queden pasan al principio de la tarjeta.
            self.prompt = first.max(self.hidden.end);
            self.command_end = None;
            self.hidden = 0..0
        }
        self.above.hidden = hidden.saturating_sub(self.hidden_rows(cols))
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
    /// Fila en la que D llegó con el cursor al principio: lo que haya delante de A ya es del prompt.
    clean_row: Option<usize>,
    /// Fila del cursor al llegar D con un prompt sin ejecutar: lo escrito acaba por encima.
    ended: Option<usize>,
    /// Lo mismo, según el momento en que el shell dejó de leer: antes de que PROMPT_COMMAND escriba algo.
    stopped: Option<usize>,
    /// Este prompt no lleva tarjeta: quizá lo empezó a escribir PROMPT_COMMAND.
    glued: bool,
    /// Última fila en la que alguien empezó a leer (pegado entre corchetes) con la tarjeta en marcha.
    reading: Option<usize>,
    /// Esa lectura empezó a mitad de fila. En bash es la columna en la que empieza el prompt.
    reading_mid_row: bool,
    /// fish avisó de que lo siguiente que lee es un `read` del comando, no un prompt.
    asking: bool,
    /// Final de la salida, si no acabó en salto de línea: fish escribe detrás su marca `⏎`.
    tail: Option<GridPoint>,
    /// fish avisó de que va a escribir un prompt y aún no ha ejecutado nada: valen las marcas `A` que envía él, sin clave.
    prompting: bool,
    /// Dónde llegó el aviso, si aún no se ha medido ese prompt y no habrá nada escrito cuando fish empiece a leer.
    unmeasured: Option<GridPoint>,
    /// Filas y columna de B respecto a A en el último prompt de fish que se midió.
    offset: Option<(usize, usize)>,
    /// El shell usa el pegado entre corchetes en sus prompts.
    brackets: bool,
    /// Tarjeta que se cerró al ver el shell parado, por si después llega su código.
    unsure: Option<u32>,
    /// Hay una B desde el último D.
    has_input: bool,
    next_id: u32,
    /// Última carpeta recibida por OSC 7.
    pub directory: String,
    /// Tarjetas cuya rama debe buscar la sesión.
    lookups: Vec<u32>,
    /// Vacía hasta `enable_cards`; después cubre todas las líneas de la pantalla principal.
    pub list: VecDeque<Card>,
    /// Escribir por encima de esta línea obliga a revisar la tarjeta actual.
    pub guard: usize,
}
impl Cards {
    fn push(&mut self, state: CardState, start: usize, prompt: usize, cols: usize) {
        self.next_id += 1;
        let c = Card {
            id: self.next_id, state, start, prompt, input: None, output: None, command: None, directory: String::new(), branch: None,
            started: None, duration: None, status: None, incomplete: false, command_end: None, hidden: 0..0, cleared: false,
            above: Above::default(),
        };
        self.put(c, cols)
    }
    /// Añade una tarjeta al final. La anterior ya no debe cambiar de alto.
    fn put(&mut self, mut c: Card, cols: usize) {
        c.above = self.list.len().checked_sub(1).map_or(Above::default(), |i| self.below(i, cols));
        self.list.push_back(c)
    }
    /// Lo acumulado hasta el final de la tarjeta `i`.
    fn below(&self, i: usize, cols: usize) -> Above {
        let c = &self.list[i];
        Above {
            headers: c.above.headers + c.headed() as usize,
            gaps: c.above.gaps + self.gap_above(i),
            hidden: c.above.hidden + c.hidden_rows(cols),
        }
    }
    /// 1 si hay que separar la tarjeta `i` de la anterior: un marco no puede quedar sobre el texto de al lado.
    pub fn gap_above(&self, i: usize) -> usize {
        (i > 0 && (self.list[i].framed() || self.list[i - 1].framed())) as usize
    }
    /// Quita la primera tarjeta sin mover las demás.
    fn drop_first(&mut self) {
        let gap = self.gap_above(1);
        self.list.pop_front();
        self.list[0].above.gaps += gap
    }
    /// Posición de la tarjeta de una línea. No puede estar vacía.
    pub fn index(&self, line: usize) -> usize {
        self.list.partition_point(|c| c.start <= line).saturating_sub(1)
    }
    /// El prompt siguiente se queda la última fila de la salida.
    fn cut_output(&mut self) {
        if let Some(c) = self.list.back_mut().filter(|c| matches!(c.state, Running | Done)) {
            c.incomplete = true
        }
    }
    fn update_guard(&mut self) {
        self.guard = self.list.back().map_or(0, |c| c.output.unwrap_or(c.prompt))
    }
}

impl Terminal {
    /// Activa las marcas OSC 133 que lleven esta clave; sin llamarla se ignoran.
    pub fn enable_cards(&mut self, key: String) {
        self.cards.key = Some(key);
        (self.cards.broken, self.cards.has_input, self.cards.prompting) = (false, false, false);
        self.settle_view();
        if self.cards.list.is_empty() {
            let first = self.history.dropped;
            self.cards.push(Loose, first, first, self.cols);
            self.cards.update_guard()
        }
    }
    pub fn set_cards_visible(&mut self, on: bool) {
        if on != self.cards.visible {
            self.cards.visible = on;
            // Las cabeceras y separaciones aparecen o desaparecen: queda la misma fila arriba.
            let cell = self.metrics.cell as i64;
            if let Some(a) = &mut self.view {
                a.dy = a.dy.clamp(0, cell - 1)
            }
            self.settle_view()
        }
    }
    pub fn cards_active(&self) -> bool {
        self.cards.visible && self.cards.seen && !self.cards.broken && !self.is_alt
    }
    pub fn cards(&self) -> impl DoubleEndedIterator<Item = &Card> {
        self.cards.list.iter()
    }
    pub fn card(&self, id: u32) -> Option<&Card> {
        // Los números crecen con la posición.
        let i = self.cards.list.binary_search_by_key(&id, |c| c.id).ok()?;
        self.cards.list.get(i)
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
    /// Algunos temas acortan el prompt al ejecutar y lo redibujan sin marcas, y en fish puede faltar B: busca dónde quedó el
    /// comando.
    fn moved_input(&self, c: &Card, command: Option<&str>) -> Option<GridPoint> {
        let mut probe = Card { command: Some(command?.split('\n').next()?.into()), ..c.clone() };
        if probe.command.as_ref().is_some_and(|s| s.trim().is_empty()) || self.find_command_end(&probe).is_some() {
            return None;
        }
        // El más cercano al cursor: el propio prompt puede contener el mismo texto.
        let rows = (c.prompt..self.screen_top() + self.cur.y).rev();
        let mut places = rows.flat_map(|y| (0..self.cols).map(move |x| GridPoint::new(y, x)));
        places.find(|p| {
            probe.input = Some(*p);
            self.find_command_end(&probe).is_some()
        })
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
    /// Texto de una línea lógica desde `p` hasta el primer hueco sin escribir, y la fila que la sigue.
    fn typed_text(&self, p: GridPoint) -> (String, usize) {
        let (mut row, mut from, mut text, mut gap) = (p.line, p.col, String::new(), false);
        while let Some(l) = self.line(row) {
            for c in l.cells.iter().skip(from).filter(|c| !c.has(SPACER | SPACER_HEAD)) {
                gap |= c.cp == 0;
                if !gap {
                    c.push_text(&mut text)
                }
            }
            (row, from) = (row + 1, 0);
            if !l.wrapped {
                break;
            }
        }
        (text, row)
    }
    /// Lo que se ve desde `p` hasta el cursor es `command`. Si tiene varias líneas, el historial las une y la pantalla
    /// enseña `ps2` delante de cada una.
    fn typed_as(&self, mut p: GridPoint, command: &str, ps2: Option<&str>) -> bool {
        let end = self.screen_top() + self.cur.y;
        let (mut rest, mut first, mut joined) = (command, true, false);
        loop {
            let (text, next) = self.typed_text(p);
            let Some(line) = (if first { Some(text.as_str()) } else { ps2.and_then(|s| text.strip_prefix(s)) }) else { return false };
            if !first {
                let separator = if joined { "" } else { ["; ", "\n", " "].into_iter().find(|s| rest.starts_with(s)).unwrap_or("") };
                rest = &rest[separator.len()..]
            }
            // Una barra al final une las dos líneas y no se guarda.
            let forms = [(line, false), (line.trim_end_matches(' '), false), (line.strip_suffix('\\').unwrap_or(line), true)];
            let Some((after, cut)) = forms.into_iter().find_map(|(s, cut)| Some((rest.strip_prefix(s)?, cut))) else { return false };
            if next >= end {
                return next == end && !cut && after.trim_matches(' ').is_empty() && !command.trim().is_empty() && shown_as_typed(command);
            }
            // Cada línea acaba donde el historial pone un separador.
            if !cut && !after.starts_with([';', '\n', ' ']) && !after.is_empty() {
                return false;
            }
            (rest, first, joined, p) = (after, false, cut, GridPoint::new(next, 0))
        }
    }
    /// Dónde se ve `command`, que puede no ser lo que se ejecutó: en B, o debajo si el shell enseña lo que resulta de `!!`.
    fn verified_input(&self, c: &Card, command: &str, ps2: Option<&str>) -> Option<GridPoint> {
        let input = c.input?;
        let first = input_row(input, self.cols);
        let start = GridPoint::new(first, if first == input.line { input.col } else { 0 });
        if self.typed_as(start, command, ps2) {
            return c.input;
        }
        let (text, next) = self.typed_text(start);
        let expanded = GridPoint::new(next, 0);
        ((text.contains('!') || text.starts_with('^')) && self.typed_as(expanded, command, None)).then_some(expanded)
    }
    /// El shell terminó: para el tiempo de la tarjeta en marcha.
    pub fn finish_cards(&mut self) {
        if let Some(c) = self.cards.list.back_mut().filter(|c| c.state == Running) {
            c.finish(None)
        }
    }

    // --- Marcas

    /// `A|B|C|D|N|L|P|R ; k=clave [; v=1] [; p=texto] [; cmd=texto] [; url=texto] [; e=código] [; l=1] [; w=1] [; m=texto]`.
    /// `v=1`: el shell no sabe si ese es el comando ejecutado. `p`: prompt de continuación. `l=1`: PROMPT_COMMAND pudo
    /// escribir algo justo antes, o el prompt ya está en una fila nueva. `m`: lo que zsh escribe tras una salida sin salto
    /// final. `P`: fish va a escribir su prompt, con `w=1` si ya hay algo escrito. `R`: el comando va a leer como un
    /// prompt. `dropped`: a la marca le faltan controles.
    pub(crate) fn shell_mark(&mut self, arg: &str, dropped: bool) {
        let (kind, mut rest) = arg.split_once(';').unwrap_or((arg, ""));
        let (mut key, mut command, mut status, mut ps2, mut eol, mut verify, mut late, mut written) = (None, None, None, None, None, false, false, false);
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
                Some(("v", v)) => verify = v == "1",
                Some(("l", v)) => late = v == "1",
                Some(("w", v)) => written = v == "1",
                Some(("p", v)) => ps2 = Some(v),
                Some(("m", v)) => eol = Some(v),
                _ => {}
            }
            rest = next
        }
        let by_fish = kind == "A" && key.is_none() && self.cards.prompting;
        if self.is_alt || !by_fish && (key.is_none() || key != self.cards.key.as_deref()) {
            return;
        }
        match kind {
            "A" => {
                let clean = self.cards.clean_row.take() == Some(self.screen_top() + self.cur.y);
                if std::mem::take(&mut self.cards.fresh_line) && !clean && (self.cur.x > 0 || self.cur.pending_wrap) {
                    // La salida no acabó en salto de línea: su última fila no es del prompt.
                    (self.cur.x, self.cur.pending_wrap) = (0, false);
                    self.index()
                }
                // Lo que hay en la fila puede ser del prompt o de una salida sin salto final: se deja como está, sin tarjeta.
                let glued = late && (self.cur.x > 0 || self.cur.pending_wrap);
                if glued {
                    self.cards.cut_output()
                }
                let seen = self.cards.seen;
                // El mismo prompt redibujado, u otro igual más abajo.
                let last = self.cards.list.back().filter(|c| c.state == Writing);
                let offset = last.and_then(|c| c.input.map(|p| (p.line - c.prompt, p.col))).or(self.cards.offset);
                self.prompt_mark();
                if by_fish {
                    self.cards.has_input = true;
                    let y = self.screen_top() + self.cur.y;
                    if let Some(c) = self.cards.list.back_mut().filter(|_| self.cards.unmeasured.is_none()) {
                        c.input = offset.map(|(rows, col)| GridPoint::new(y + rows, col))
                    }
                }
                self.cards.glued = glued;
                if let Some(c) = self.cards.list.back_mut().filter(|_| glued) {
                    c.state = Loose;
                    self.cards.seen = seen
                }
            }
            "B" | "C" if self.cards.glued => {}
            "B" => self.input_mark(),
            "C" => {
                // Un byte que no es UTF-8 llega aquí como U+FFFD: ese comando no se puede repetir igual.
                let exact = |s: &String| !dropped && !s.contains('\u{FFFD}');
                self.run_mark(command.map(|s| Some(s).filter(exact)), verify, ps2)
            }
            "D" => {
                if let Some(s) = eol.filter(|_| self.is_running()) {
                    self.find_eol_mark(&percent_decode(s))
                }
                self.done_mark(status, late)
            }
            // El shell avisa de que ya empezó a escribir el prompt.
            "N" => {
                self.cards.fresh_line = false;
                if self.cards.reading_mid_row {
                    self.cards.cut_output()
                }
            }
            // El prompt salió sin marcas: lo escrito en él no es de la tarjeta anterior.
            "L" => self.end_current(true),
            "P" => {
                if self.cards.list.back().is_some_and(|c| c.state == Writing) {
                    self.done_mark(None, true)
                }
                (self.cards.prompting, self.cards.unmeasured, self.cards.has_input) = (true, Some(self.cursor_point()).filter(|_| !written), false)
            }
            "R" => self.cards.asking = true,
            _ => {}
        }
        self.cards.update_guard()
    }
    fn prompt_mark(&mut self) {
        self.cards.seen = true;
        if let Some(p) = self.cards.tail.take() {
            self.hide_tail_mark(p)
        }
        let (y, cols) = (self.screen_top() + self.cur.y, self.cols);
        // Sin D, lo escrito llega como mucho hasta este prompt.
        let ended = self.cards.ended.take().unwrap_or(y);
        (self.cards.stopped, self.cards.reading, self.cards.unsure) = (None, None, None);
        self.cards.reading_mid_row = false;
        let Some(mut c) = self.cards.list.pop_back() else { return };
        let mut start = y;
        match c.state {
            Writing if y <= c.prompt => {
                // El shell redibujó el mismo prompt.
                self.cards.put(c, self.cols);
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
                    if ended <= end + 1 || !glued {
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
                    self.cards.put(c, self.cols)
                }
                _ => start = c.start,
            }
        } else {
            self.cards.put(c, self.cols)
        }
        let start = self.cut_cards(start);
        self.unwrap_above(y);
        self.cards.push(Writing, start, y, self.cols);
        // Con el prompt y no al ejecutar: el propio comando puede cambiar la rama.
        self.request_branch()
    }
    fn input_mark(&mut self) {
        let p = self.cursor_point();
        if self.cards.list.back().is_some_and(|c| c.state != Writing || p.line < c.prompt) {
            // Falta A: el prompt lleva algo delante.
            if self.cards.reading_mid_row {
                self.cards.cut_output()
            }
            self.prompt_mark()
        }
        (self.cards.has_input, self.cards.fresh_line) = (true, false);
        if let Some(c) = self.cards.list.back_mut() {
            c.input = Some(p)
        }
    }
    /// `command`: `None` si la marca no lo trae; `Some(None)` si lo trae pero no se puede reproducir.
    /// Con `verify` solo vale si coincide con lo que se ve.
    fn run_mark(&mut self, command: Option<Option<String>>, verify: bool, ps2: Option<&str>) {
        let by_fish = std::mem::take(&mut self.cards.prompting);
        if !verify && self.is_running() && self.cards.reading.is_some() {
            // Hubo un prompt sin marcas en medio. bash, el de `verify`, avisa antes con D.
            self.end_current(true)
        }
        if !self.cards.has_input {
            self.cards.broken = true;
            return self.end_current(true);
        }
        let (y, cols) = (self.screen_top() + self.cur.y, self.cols);
        let Some(mut c) = self.cards.list.pop_back() else { return };
        if c.state != Writing {
            if c.state == Running {
                // Varias órdenes pegadas, sin prompt en medio: la salida ya no es de una sola.
                c.command = None
            }
            return self.cards.put(c, self.cols);
        }
        c.state = Running;
        (self.cards.asking, self.cards.unmeasured) = (false, None);
        (self.cards.brackets, self.cards.reading, self.cards.reading_mid_row) = (self.cards.stopped.is_some(), None, false);
        let text = command.as_ref().and_then(|s| s.as_deref());
        let found = if verify { text.and_then(|s| self.verified_input(&c, s, ps2)) } else if c.input.is_some() || by_fish { self.moved_input(&c, text) } else { None };
        c.input = found.or(c.input).filter(|p| input_row(*p, cols) < y);
        c.output = Some(y.max(c.first_shown(cols)));
        c.command = match command {
            Some(s) if !verify || found.is_some() => s,
            _ => self.read_command(&c),
        };
        c.started = Some(Instant::now());
        let end = self.find_command_end(&c);
        let mut tail = end.map_or(0, |p| p.line);
        while self.wraps(tail) {
            tail += 1
        }
        c.set_command_end(end, tail + 1, cols);
        let moved = c.directory != self.cards.directory;
        self.cards.put(c, self.cols);
        if moved {
            self.request_branch()
        }
    }
    /// El shell desactiva el pegado entre corchetes al dejar de leer: tras el salto de línea si se aceptó lo escrito,
    /// y antes, detrás de `^C`, si se canceló.
    pub(crate) fn input_stopped(&mut self) {
        if self.is_alt || self.cards.list.back().is_none_or(|c| c.state != Writing) {
            return;
        }
        let end = self.screen_top() + self.cur.y + (self.cur.x > 0) as usize;
        self.cards.stopped = self.cards.stopped.max(Some(end))
    }
    /// Lo contrario: empieza a leer el shell, o un programa.
    pub(crate) fn input_started(&mut self) {
        // Con un prompt vacío, fish no envía ni A.
        let empty = !self.cards.has_input && self.cards.unmeasured == Some(self.cursor_point());
        if !self.is_alt && self.cards.unmeasured.is_some() && (self.cards.has_input || empty) {
            // fish no marca B, pero empieza a leer justo ahí.
            self.cards.unmeasured = None;
            if empty {
                self.prompt_mark()
            }
            self.input_mark();
            self.cards.offset = self.cards.list.back().and_then(|c| c.input.map(|p| (p.line - c.prompt, p.col)));
            self.cards.update_guard()
        }
        if !self.is_alt && self.is_running() && !std::mem::take(&mut self.cards.asking) {
            self.cards.reading = Some(self.screen_top() + self.cur.y);
            self.cards.reading_mid_row = self.cur.x > 0 || self.cur.pending_wrap
        }
    }
    pub(crate) fn is_running(&self) -> bool {
        self.cards.list.back().is_some_and(|c| c.state == Running)
    }
    /// El shell espera órdenes y nadie avisó del final: cambió su prompt y se perdieron las marcas.
    pub(crate) fn shell_idle(&mut self) -> bool {
        let known = !self.cards.brackets || self.cards.reading.is_some() && self.modes.bracketed_paste;
        if self.is_alt || !self.is_running() || !known {
            return false;
        }
        self.cards.unsure = self.cards.list.back().map(|c| c.id);
        self.end_current(false);
        self.cards.update_guard();
        self.settle_view();
        true
    }
    /// Acaba la tarjeta actual en el prompt sin marcas; lo que sigue queda suelto. Si no se sabe dónde está, es la línea
    /// del cursor o, si ya se aceptó lo escrito, la de encima.
    fn end_current(&mut self, accepted: bool) {
        let mut y = self.screen_top() + self.cur.y;
        let from = self.cards.list.back().and_then(|c| c.output).unwrap_or(0);
        if let Some(row) = self.cards.reading.take() {
            y = row.min(self.screen_top() + self.rows - 1).max(from)
        } else {
            if accepted && y > from {
                y -= 1
            }
            while y > from && self.wraps(y - 1) {
                y -= 1
            }
        }
        let Some(c) = self.cards.list.back_mut().filter(|c| matches!(c.state, Running | Done)) else { return };
        if c.state == Running {
            c.finish(None)
        }
        (c.incomplete, c.duration) = (true, None);
        let start = self.cut_cards(y);
        self.cards.has_input = false;
        self.cards.push(Loose, start, y, self.cols)
    }
    fn done_mark(&mut self, status: Option<i32>, late: bool) {
        (self.cards.has_input, self.cards.fresh_line, self.cards.glued) = (false, !late, false);
        if let Some(c) = self.cards.unsure.take().and_then(|id| self.card_mut(id)) {
            c.status = status
        }
        let y = self.screen_top() + self.cur.y;
        self.cards.clean_row = (self.cur.x == 0).then_some(y);
        self.cards.tail = Some(self.cursor_point()).filter(|p| p.col > 0 && self.is_running());
        let Some(c) = self.cards.list.back_mut() else { return };
        if c.state == Writing {
            self.cards.ended = self.cards.stopped.filter(|_| late).or(Some(y))
        }
        if c.state != Running {
            return;
        }
        c.finish(status);
        if !c.cleared {
            return;
        }
        let (start, prompt) = (c.start, c.prompt);
        let mut rows = c.first_shown(self.cols)..self.screen_top() + self.rows;
        if rows.all(|y| self.line(y).is_none_or(is_empty)) {
            // Sus filas quedan sueltas hasta que las tome el siguiente prompt.
            self.cards.list.pop_back();
            self.cards.push(Loose, start, prompt, self.cols)
        }
    }

    /// Tras la salida, zsh escribe su marca, espacios hasta dar una vuelta completa, `\r`, tantos espacios como ocupa la
    /// marca y `\r`. Los que caen en la segunda fila dicen en qué columna está. Si algo no encaja, no se toca.
    fn find_eol_mark(&mut self, mark: &str) {
        let (top, cols) = (self.screen_top(), self.cols);
        let from = self.cards.list.back().and_then(|c| c.output).unwrap_or(top);
        // Un `precmd` pudo saltar líneas después.
        let written = |y: &usize| self.line(*y).is_some_and(|l| l.cells.first().is_some_and(|c| c.cp != 0));
        let Some(below) = (from + 1..=top + self.cur.y).rev().find(written).filter(|_| self.cur.x == 0) else { return };
        let Some(row) = self.line(below - 1).filter(|l| l.wrapped) else { return };
        let mut drawn = Terminal::new(cols, 2, 0);
        drawn.feed(mark.as_bytes());
        let (width, mark) = (drawn.cur.x, &drawn.lines[0].cells);
        // Si la salida ya acababa en salto de línea, los espacios llenan la fila y borran la marca.
        let spaces = self.line(below).map_or(cols, |l| l.cells.iter().take_while(|c| c.cp == 32).count());
        if drawn.cur.y > 0 || width == 0 || spaces < width || spaces >= cols {
            return;
        }
        let same = |a: &Cell, b: &Cell| a.cp == b.cp && a.flags & b.flags == b.flags;
        let fits = |x: &usize| {
            let (seen, rest) = row.cells[*x..].split_at(width.min(cols - x));
            seen.iter().zip(mark).all(|(a, b)| same(a, b)) && rest.iter().all(|c| c.cp == 32)
        };
        // Con menos columnas de salida que de marca, los espacios no bastan.
        let mut places = (if spaces > width { spaces } else { 1 }..=spaces).filter(fits);
        if let (Some(x), None) = (places.next(), places.next()) {
            let row = self.main_line_mut(below - 1 - self.history.dropped);
            row.cells[x..(x + width).min(cols)].iter_mut().for_each(|c| c.flags |= EOL_MARK)
        }
    }

    /// Tras una salida que acaba en `p`, a mitad de fila, fish escribe `⏎` y espacios hasta pasar a la fila siguiente.
    fn hide_tail_mark(&mut self, p: GridPoint) {
        if p.line < self.history.dropped || p.line + 1 != self.screen_top() + self.cur.y {
            return;
        }
        let row = self.main_line_mut(p.line - self.history.dropped);
        if let Some([mark, rest @ ..]) = row.cells.get_mut(p.col..).filter(|_| row.wrapped) {
            if mark.cp == '⏎' as u32 && rest.iter().all(|c| c.cp == 32) {
                mark.flags |= EOL_MARK
            }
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
        self.cards.put(c, self.cols);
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
                self.cards.put(c, self.cols);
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
        self.main_line_mut(i).wrapped = false
    }
    /// Línea `i` de las conservadas en la pantalla principal, que debe ser la activa.
    fn main_line_mut(&mut self, i: usize) -> &mut Line {
        match i.checked_sub(self.history.len()) {
            Some(y) => &mut self.lines[y],
            None => self.history.get_mut(i),
        }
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
            self.cards.drop_first()
        }
        let cols = self.cols;
        let Some(c) = self.cards.list.front_mut().filter(|c| c.start < first) else { return };
        let cut = c.command_end.is_some_and(|p| p.line < first);
        c.trim(first, cols);
        // Si no le queda nada visible, sus filas ocultas pasan a la siguiente.
        let shown = c.prompt;
        if cut && self.cards.list.get(1).is_some_and(|n| n.start <= shown) {
            self.cards.drop_first();
            let c = &mut self.cards.list[0];
            let hidden = c.above.hidden + c.hidden_rows(cols);
            c.start = first;
            c.above.hidden = hidden.saturating_sub(c.hidden_rows(cols))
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
            self.cards.put(c, self.cols)
        } else {
            self.cards.push(Loose, top, top, self.cols)
        }
        self.cards.update_guard()
    }

    // --- Cambio de ancho

    /// Puntos que deben seguir a su texto, en orden: inicio, prompt, B, final del comando y de su línea, y salida de cada
    /// tarjeta. Al final, la fila en la que alguien empezó a leer.
    pub(crate) fn card_points(&self) -> Vec<GridPoint> {
        let mut v = Vec::with_capacity(4 * self.cards.list.len());
        for c in &self.cards.list {
            v.extend([GridPoint::new(c.start, 0), GridPoint::new(c.prompt, 0)]);
            v.extend(c.input);
            v.extend(c.command_end.into_iter().flat_map(|p| [p, GridPoint::new(c.hidden.end, 0)]));
            let same_row = |o| c.input.filter(|p| p.line == o).map_or(0, |p| p.col);
            v.extend(c.output.map(|o| GridPoint::new(o, same_row(o))))
        }
        let last = v.last().map_or(0, |p| p.line);
        v.extend(self.cards.reading.map(|y| GridPoint::new(y.max(last), 0)));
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
            if c.state != Writing && c.input.is_some_and(|p| input_row(p, self.cols) > last) {
                // Llena la última fila: no quedaría nada visible.
                c.input = None
            }
            if let Some((end, tail)) = end {
                c.set_command_end(Some(end).filter(|_| c.input.is_some()), tail, self.cols)
            }
        }
        self.cards.reading = self.cards.reading.map(|_| next().line);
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
        for i in 0..self.cards.list.len() {
            self.cards.list[i].above = if i == 0 { Above::default() } else { self.cards.below(i - 1, self.cols) }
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
