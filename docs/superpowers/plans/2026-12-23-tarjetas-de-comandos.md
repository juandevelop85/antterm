# Plan de construcción: tarjetas de comandos

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** mostrar cada comando y su salida como una tarjeta con resultado y acciones, escribiendo en el prompt del propio shell, en macOS y Linux.

**Architecture:** el shell envía marcas OSC 133 con clave; el motor guarda las tarjetas, calcula la disposición en píxeles y compone las cabeceras como celdas. Las dos interfaces solo dibujan esa disposición y le devuelven puntos y acciones.

**Tech Stack:** Rust (`rust/core`, `rust/ffi`, `rust/linux` con GTK 4), Swift 6 con AppKit y Metal, zsh, bash y fish. Sin dependencias nuevas.

**Spec:** `docs/superpowers/specs/2026-12-23-tarjetas-de-comandos-design.md`

## Global Constraints

- No se modifican archivos del usuario, ajustes del sistema, el repositorio de antOS ni los contenedores `redis-db` y `postgres-db`.
- Ninguna descarga sin permiso previo. Los paquetes `zsh` y `fish` de Debian, solo en `antterm-dev`, se piden en la tarea 10.
- Los commits los hace el usuario. Donde la guía dice «commit», se le entrega el mensaje completo en español.
- Textos de interfaz, comentarios y README en español. Claves de configuración y acciones, en inglés.
- Lo que no es interfaz va en `rust/core`. `rust/ffi/src/wire.rs` y `Sources/AntBridge/Bridge.swift` cambian a la vez.
- macOS 14 o posterior; bash 4.4 o posterior; el bash 3.2 de macOS usa la vista clásica.
- El tamaño que ve el programa no cambia al activar o quitar las tarjetas.
- Salida masiva: como mucho un 5 % más lenta. Fotograma en Mac: menos de 0,05 ms.
- Pruebas con límite de tiempo: `ANT_TIMEOUT=100 Tools/test.sh`, `Tools/test-linux.sh`, `Tools/test-nix.sh`.

## Review Focus

1. **Comando que empieza por espacio en bash** (`HISTCONTROL=ignorespace`): el historial devolvería el comando anterior. «Repetir» debe escribir el que se ejecutó o no estar disponible. → tarea 3.
2. **Salida de un proceso en segundo plano entre dos Intros vacíos:** no debe desaparecer junto con el prompt oculto. → tarea 1.
3. **Cambiar el ancho con un prompt a medio escribir y tarjetas partidas en varias filas:** las tarjetas siguen a su texto. → tarea 1.
4. **`clear && npm run dev`:** la tarjeta en marcha se queda con la pantalla y conserva su cabecera. → tarea 1.
5. **Leer el historial mientras llega salida y se descartan líneas:** lo que se ve no se mueve hasta que se descarta. → tarea 4.

## Archivos

| Archivo | Responsabilidad |
|---|---|
| `rust/core/src/cards.rs` (nuevo) | Tarjetas, marcas y a quién pertenece cada fila |
| `rust/core/src/card_view.rs` (nuevo) | Cabecera en celdas, textos y acciones |
| `rust/core/src/layout.rs` (nuevo) | Disposición, desplazamiento y paso de punto a celda |
| `rust/core/src/shell.rs` y `rust/core/shell/ant.{zsh,bash,fish}` (nuevos) | Arranque del shell con marcas |
| `rust/core/src/git/head.rs` (nuevo) | Rama actual leyendo archivos |
| `rust/core/src/tests/{cards,layout,shell}.rs` (nuevos) | Pruebas |
| `terminal.rs`, `parser.rs`, `selection.rs`, `session.rs`, `config.rs` | Enganches con lo anterior |
| `rust/ffi/src/lib.rs`, `Sources/CAnt/ant.h`, `Sources/TerminalCore/Layout.swift` (nuevo) | Paso a Swift |
| `Renderer.swift`, `TerminalView.swift`, `SmokeTest.swift` | macOS |
| `draw.rs`, `view.rs`, `ui.rs`, `smoke.rs`, `linux/input-test.py` | Linux |

---

### Task 1: Tarjetas en el motor

**Files:** Create `cards.rs`, `tests/cards.rs`. Modify `lib.rs`, `terminal.rs`, `parser.rs` (`dispatch_osc`), `tests/mod.rs`.

**Interfaces — Produces:**

```rust
pub enum CardState { Loose, Writing, Running, Done }   // Loose: texto sin tarjeta
pub struct Card {
    pub id: u32, pub state: CardState,
    pub start: usize,               // primera línea absoluta; acaba donde empieza la siguiente
    pub prompt: usize,              // fila de A; start..prompt está oculto
    pub input: Option<GridPoint>,   // B
    pub output: Option<usize>,      // fila del cursor al llegar C
    pub command: Option<String>, pub directory: String, pub branch: Option<String>,
    pub started: Option<Instant>, pub duration: Option<Duration>, pub status: Option<i32>,
}
impl Terminal {
    pub fn enable_cards(&mut self, key: String);      // sin llamarla, OSC 133 se ignora
    pub fn set_cards_visible(&mut self, on: bool);    // command-cards; por defecto false
    pub fn cards_active(&self) -> bool;               // visibles, no alternativa, marcas válidas y sin romper
    pub fn cards(&self) -> impl DoubleEndedIterator<Item = &Card>;
    pub fn card(&self, id: u32) -> Option<&Card>;
    pub fn card_at(&self, line: usize) -> Option<&Card>;          // búsqueda binaria
    pub fn visible_columns(&self, line: usize) -> Option<(usize, usize)>; // [a, b); None = oculta
    pub fn finish_cards(&mut self);                   // el shell terminó: para el tiempo
}
```

**Formato de las marcas:** `OSC 133 ; A|B|C|D ; k=<clave> [; cmd=<texto>] [; url=<texto>] [; e=<código>] ST`. `cmd` lleva el entrecomillado de shell de zsh `(q)` y bash `%q` (barra invertida, `'…'` y `$'…'` con `\n`, `\t`, `\'`, `\\`, octal). `url` va con escapes `%XX` (fish). `cmd` y `url` son siempre el último campo y pueden contener `;`.

**Reglas que fijan el modelo:**

- Las tarjetas son tramos contiguos ordenados por `start`. El historial descartado recorta o quita las primeras; si se pierde el inicio, la tarjeta conserva sus datos.
- `A` sin comando en medio: si la fila es igual o anterior a `prompt`, la mueve. Si es posterior (Intro vacío o Ctrl+C), se ocultan las filas del prompt anterior hasta la línea lógica de `B`; las filas no vacías que queden después pasan a un tramo `Loose` visible.
- Una escritura, borrado o desplazamiento por encima del `start` de la tarjeta actual llama a `claim(y)`: su `start` sube hasta ahí, las anteriores se recortan y las vacías desaparecen. Si se pisa la zona del comando, `input` pasa a `None` y no se oculta nada. La comprobación se hace una vez por tira de texto, no por carácter.
- Al llegar `D`, una tarjeta que borró la pantalla y no tiene texto visible se elimina.
- `C` sin `B` desde el último `D`: el tema quitó las marcas; `cards_active` pasa a `false` para toda la sesión.
- Columnas de la primera fila del comando: empiezan en `B` y acaban donde termina la primera línea de `command`. Si el texto de la fila no coincide con `command`, acaban al final de la fila.
- `clear_all` y `full_reset` dejan solo la tarjeta actual, o ninguna.

- [ ] **Step 1: Escribir las pruebas** en `tests/cards.rs`, con `fn marks(t: &mut Terminal, s: &str)` que cambia `<A>`, `<B>`, `<C:cmd>` y `<D:n>` por la marca con la clave de prueba:

| Prueba | Afirma |
|---|---|
| `comando_correcto_y_fallido` | dos `Done` con `status` 0 y 1, comando y duración presentes |
| `prompt_oculto_tras_ejecutar` | prompt de dos filas y parte derecha: `visible_columns` da `None` y `(2, 2 + len)` |
| `sin_clave_se_ignora` | `OSC 133;A` y `133;C;k=otra;cmd=rm` no crean tarjetas |
| `intro_vacio_no_deja_tarjeta` | sin `Done` nuevos y filas ocultas |
| `salida_de_fondo_se_conserva` | `[1] listo` entre dos `A` sigue visible en un tramo `Loose` |
| `redibujar_mueve_el_inicio` | repetir `A` en la misma fila no crea otra |
| `clear_no_deja_tarjeta` | `H`, `2J`, `3J` y `D` dejan solo el prompt nuevo |
| `limpiar_y_seguir` | `2J` más texto: una `Running` con `start` en la primera fila de pantalla |
| `escribir_encima_recorta_la_anterior` | la anterior termina donde empieza la actual |
| `historial_descartado` | límite 10, 50 filas de salida: se conservan comando y estado |
| `cambio_de_ancho` | 80 → 20 → 80 columnas con texto largo y prompt a medias: `card_at` devuelve la misma tarjeta para cada texto |
| `pantalla_alternativa` | `cards_active` es `false` dentro y vuelve a `true` al salir |
| `comillas_de_zsh_y_bash` | `echo\ ñ$'\n'done` → `"echo ñ\ndone"`; `$'\303\261'` → `"ñ"` |
| `marcas_perdidas` | `C` sin `B` desactiva las tarjetas |
| `entrada_aleatoria` | 20 000 trozos aleatorios de texto, secuencias, marcas y cambios de tamaño: sin fallos, `start` creciente y dentro de `first_abs()..first_abs()+total_lines()` |

- [ ] **Step 2:** `ANT_TIMEOUT=100 Tools/test.sh` → no compila: falta `enable_cards`.
- [ ] **Step 3: Implementar.** `reflow` recibe una lista ordenada de `GridPoint` y devuelve dónde queda cada uno, tratándolos como ya trata el cursor. `insert_lines`, `delete_lines`, `scroll_up` y `scroll_down` reclaman desde la primera fila que mueven.
- [ ] **Step 4:** la misma orden → pasan las pruebas nuevas, las 79 del motor y las 80 de Swift.
- [ ] **Step 5:** entregar el mensaje de commit.

### Task 2: Rama, cabecera y acciones

**Files:** Create `card_view.rs`, `git/head.rs`. Modify `selection.rs`, `session.rs` (`read_loop`), `git/mod.rs`, `tests/cards.rs`, `tests/git.rs`.

**Interfaces — Consumes:** tarea 1. **Produces:**

```rust
pub fn git::head::current(dir: &Path) -> Option<String>;     // rama, o 7 primeros caracteres del hash
pub enum CardAction { CopyCommand, CopyOutput, Repeat, CopyAll }
pub struct Button { pub action: CardAction, pub from: usize, pub to: usize }  // columnas [from, to)
pub struct Header { pub cells: Vec<Cell>, pub buttons: Vec<Button> }
impl Terminal {
    pub fn card_header(&self, id: u32, buttons: bool, now: Instant) -> Option<Header>;  // cols() celdas
    pub fn card_text(&self, id: u32, action: CardAction) -> Option<String>;
    pub fn can_repeat(&self, id: u32) -> bool;
    pub fn next_tick(&self, now: Instant) -> Option<Duration>;    // cuándo cambia el tiempo mostrado
    pub fn accessible_text(&self) -> String;                      // cabeceras y texto visible
}
pub fn duration_text(d: Duration) -> String;
```

- La sesión lee la rama **fuera del cerrojo**, después de `feed`, y la guarda por `id` de tarjeta. La carpeta es la última recibida por OSC 7.
- `current` sube por las carpetas hasta `.git`; si es un archivo `gitdir:`, lo sigue (worktrees y submódulos).
- Colores de las celdas: 1 de la paleta para el fallo, atenuado para el resto.
- `can_repeat`: hay una tarjeta `Writing`, el cursor está en `B`, la celda de `B` está vacía y se conoce el comando. Si el comando tiene varias líneas o caracteres de control, exige pegado delimitado.
- Si `C` llega sin comando, se lee de la pantalla cuando ocupa una sola línea lógica; si no, queda desconocido.

- [ ] **Step 1: Pruebas.** Textos exactos: `duration_text` de 0,34 s, 12,4 s, 125 s y 3 780 s → `0,3 s`, `12,4 s`, `2 min 5 s`, `1 h 3 min`. Cabeceras: `~/tienda · main` a la izquierda; a la derecha `Error 1 · 12,4 s`, `Interrumpido · 3,0 s`, `Suspendido · 5,0 s` (128 + `SIGTSTP`), `0,1 s`; en marcha, nada antes de 1 s y después `7 s`. Botones: `Copiar comando · Copiar salida · Repetir`; si no caben, no aparecen. Con poco ancho, `…/tienda · main`. Además: `copiar_salida_sin_cabecera_ni_prompt`, `seleccion_omite_lo_oculto`, `busqueda_omite_prompts`, `repetir_solo_con_prompt_vacio`, `repetir_varias_lineas_exige_pegado_delimitado`, `rama_en_worktree_y_head_separado`.
- [ ] **Step 2:** ejecutar → fallan por funciones inexistentes.
- [ ] **Step 3: Implementar.** `text_in` y `search` usan `visible_columns` solo si `cards_active()`.
- [ ] **Step 4:** `ANT_TIMEOUT=100 Tools/test.sh` → todo pasa.
- [ ] **Step 5:** mensaje de commit.

### Task 3: Arranque de los shells y configuración

**Files:** Create `shell.rs`, `rust/core/shell/ant.zsh`, `ant.bash`, `ant.fish`, `tests/shell.rs`. Modify `session.rs`, `config.rs`, `rust/ffi/src/lib.rs` (`ant_session_open`), `Sources/TerminalCore/{Session,Config}.swift`.

**Interfaces — Produces:**

```rust
pub struct Launch { pub argv0: String, pub args: Vec<String>, pub env: Vec<(String, String)>, pub key: String }
pub fn shell::integrate(shell: &str, env: &HashMap<String, String>, cache: &Path) -> Option<Launch>;
// SessionOptions gana `pub cards: bool` (false por defecto); solo actúa si `command` es None.
// Config gana `pub command_cards: bool` (clave `command-cards`, true por defecto).
// Acciones nuevas: previous_command, next_command.
```

- Atajos: `cmd+up` y `cmd+down` en Mac; `ctrl+shift+up` y `ctrl+shift+down` en Linux.
- Clave: 16 bytes de `/dev/urandom` en hexadecimal, en `ANTTERM_KEY`. El script la pasa a una variable no exportada y la borra del entorno antes de leer los archivos del usuario.
- Los scripts se incluyen con `include_str!` y se escriben, si cambian, en la caché con permisos 0700 y sustitución atómica. Si no se puede escribir, `None`.
- `None` también para `/bin/bash` en macOS, para fish hasta la tarea 10 y para cualquier otro shell.
- **zsh:** `ZDOTDIR` propio; el `.zshenv` restaura el del usuario y lee el suyo. **bash:** `-bash --posix` con `ENV`; el script hace `set +o posix`, restaura `ENV`, `HISTFILE` y `POSIXLY_CORRECT`, y lee `/etc/profile` y el primero que exista de `~/.bash_profile`, `~/.bash_login` y `~/.profile`. Con bash anterior a 4.4 carga todo igual y no envía marcas. Antes de 5.1, `PROMPT_COMMAND` es texto, no lista.
- El aviso `D` va primero en su cola y conserva `$?` para los demás; el cambio del prompt, el último. `A` y `B` van dentro del prompt. La carpeta se envía por OSC 7 con `%` escapado.
- bash compara el número de `history 1` con el del prompt anterior. Si no cambió, envía `C` sin `cmd`.

- [ ] **Step 1: Pruebas en PTY** con un `HOME` temporal y los shells instalados (zsh en Mac, bash en Linux):
  - `ciclo_completo`: correcto, `false`, Ctrl+C en `sleep 9` (130), vacío y bucle de varias líneas.
  - `mismo_entorno`: `env | sort`, `$-`, `shopt`/`setopt` e `$HISTFILE` iguales con y sin integración.
  - `sigue_siendo_login`: `[[ -o login ]]` o `shopt -q login_shell`, y `.bash_logout`/`.zlogout` se ejecutan.
  - `la_clave_no_se_hereda`: `env` dentro del shell no contiene `ANTTERM_`.
  - `no_toca_archivos`: contenido y fecha de los archivos del `HOME` iguales, salvo el historial.
  - `espacio_inicial_en_bash`: ` echo secreto` con `ignoreboth`: el comando de la tarjeta es ese o desconocido, nunca el anterior.
  - `prompts`: varias líneas, parte derecha, uno que se acorta al ejecutar y modo vi, imitados con scripts propios.
  - `oh_my_zsh`: con agnoster y robbyrussell si existe `~/.oh-my-zsh`, sin escribir en él; si no existe, se omite y se dice.
- [ ] **Step 2:** `Tools/test.sh` y `Tools/test-linux.sh` → fallan.
- [ ] **Step 3: Implementar** scripts, `integrate` y configuración. `Session` llama a `finish_cards` al terminar el proceso.
- [ ] **Step 4:** ambas órdenes → pasan.
- [ ] **Step 5:** mensaje de commit.

### Task 4: Disposición y desplazamiento en el motor

**Files:** Create `layout.rs`, `tests/layout.rs`. Modify `terminal.rs` (`view_offset`), `lib.rs`.

**Interfaces — Produces:**

```rust
pub struct Metrics { pub cell: i32, pub header: i32, pub gap: i32 }   // píxeles físicos
pub struct RowSpot { pub line: usize, pub y: i32, pub from: usize, pub to: usize }
pub struct Frame { pub card: u32, pub top: i32, pub bottom: i32, pub header: Option<i32>, pub state: CardState, pub status: Option<i32> }
pub struct Layout { pub rows: Vec<RowSpot>, pub frames: Vec<Frame>, pub cursor: Option<(i32, i32)>, pub scroll: Option<(i64, i64)> } // columna y `y`; posición y total
pub enum Hit { Cell(GridPoint), Header { card: u32, col: usize }, Gap(GridPoint) }   // Gap: la celda más cercana
impl Terminal {
    pub fn set_metrics(&mut self, m: Metrics);
    pub fn layout(&self) -> Layout;                    // y = 0 en la primera fila de la rejilla
    pub fn hit(&self, col: usize, y: i32) -> Hit;
    pub fn screen_cell(&self, col: usize, y: i32) -> (usize, usize);   // para el ratón de los programas
    pub fn scroll_px(&mut self, delta: i64);           // > 0 hacia lo antiguo
    pub fn at_bottom(&self) -> bool;
    pub fn reveal_card(&mut self, id: u32);
    pub fn step_card(&self, from: Option<u32>, delta: isize) -> Option<u32>;  // solo Running y Done
}
```

**Cálculo.** Cada línea tiene una altura absoluta estable: `line * cell + cabeceras_antes * (header + gap) − filas_ocultas_antes * cell`. Cada tarjeta guarda esos dos contadores acumulados, así que cualquier línea se sitúa con una búsqueda binaria. La posición de lectura se guarda como altura absoluta; al cambiar las medidas o el ancho se convierte a través de su línea.

Al final del todo, con `H = rows * cell`, `S` la altura de la primera fila de pantalla (con su cabecera si la tarjeta empieza ahí) y `E` el final de la última fila con texto o cursor: si la última fila de la rejilla está en uso, o `E − S > H`, se alinea con `E − H`; si no, con `S`. Nunca por encima de la primera línea conservada.

Con `cards_active()` falso, o en pantalla alternativa, las filas van pegadas y sin marcos, igual que hoy.

- [ ] **Step 1: Pruebas:** `clasica_igual_que_antes` (`y = i * cell`, `line = view_top() + i`), `punto_y_celda_ida_y_vuelta` para todas las celdas visibles, `ultima_fila_pegada_abajo`, `poco_contenido_arriba`, `clear_no_ensena_historial`, `programa_de_pantalla_completa_se_ve_entero` (salida que ocupa todas las filas: todas en `rows`), `leer_historial_no_se_mueve` con salida nueva, `historial_descartado_mientras_se_lee`, `zoom_conserva_la_linea`, `cabecera_de_tarjeta_cortada_arriba`, `no_depende_del_historial` (100 000 líneas y 5 000 tarjetas: `layout` por debajo de 50 µs en modo release).
- [ ] **Step 2:** ejecutar → fallan.
- [ ] **Step 3: Implementar.** `view_offset`, `view_top`, `scroll_view` y `reveal` siguen existiendo sobre la nueva posición; `scroll_view(n)` equivale a `scroll_px(n * cell)`.
- [ ] **Step 4:** `ANT_TIMEOUT=100 Tools/test.sh` → pasan también las pruebas de desplazamiento anteriores sin cambiarlas.
- [ ] **Step 5:** mensaje de commit.

### Task 5: macOS dibuja con la disposición, en vista clásica

**Files:** Modify `rust/ffi/src/lib.rs`, `Sources/CAnt/ant.h`, `Renderer.swift`, `TerminalView.swift`. Create `Sources/TerminalCore/Layout.swift`. Test `Tests/TerminalCoreTests/TerminalTests.swift`.

**Interfaces — Consumes:** tareas 1 a 4. **Produces** en Swift: `Terminal.layout() -> Layout`, `hit(col:y:)`, `screenCell(col:y:)`, `scroll(px:)`, `atBottom`, `setMetrics(cell:header:gap:)`, `cardHeader(_:buttons:)`, `cardText(_:_:)`, `canRepeat(_:)`, `stepCard(from:by:)`, `revealCard(_:)`, `nextTick`, `accessibleText`, con los mismos tipos y nombres de campo que en Rust. Las celdas de cabecera viajan como un bloque de `AntCell`, no campo a campo.

- [ ] **Step 1: Pruebas en Swift:** `disposicionClasica` y `disposicionConTarjetas`: los valores coinciden con los de las pruebas de Rust.
- [ ] **Step 2:** `Tools/test.sh --filter TerminalTests` → falla.
- [ ] **Step 3: Implementar.** `buildOnce` recorre `layout.rows`; cursor, texto en composición, enlaces, `cell`, `point`, `firstRect`, rueda, arrastre con desplazamiento y barra de posición salen de la disposición. La rueda precisa se mueve por píxeles.
- [ ] **Step 4:** `ANT_TIMEOUT=100 Tools/test.sh && Tools/build.sh && build/antTerm.app/Contents/MacOS/antTerm --smoke-test <carpeta temporal>` → 52 de 52, y capturas iguales a las tomadas antes de la tarea.
- [ ] **Step 5:** mensaje de commit.

### Task 6: Linux dibuja con la disposición, en vista clásica

**Files:** Modify `rust/linux/src/{view,draw}.rs`.

**Interfaces — Consumes:** tarea 4, directamente en Rust. `draw::row` recibe las celdas ya recortadas a `[from, to)`; el hueco inicial no se dibuja.

- [ ] **Step 1:** guardar las capturas actuales de `Tools/test-linux.sh` como referencia.
- [ ] **Step 2: Implementar** los mismos cambios que en la tarea 5 en `draw`, `cell_at`, `point`, `report`, `scroll`, arrastre, `im_area` y `scroll_mark`. Los nodos de fila se guardan por línea absoluta para que desplazarse no obligue a rehacerlos.
- [ ] **Step 3:** `Tools/test-linux.sh` → 68 y 24 comprobaciones, `fallos: 0`, y capturas iguales.
- [ ] **Step 4:** mensaje de commit.

### Task 7: Tarjetas en macOS

**Files:** Modify `Renderer.swift`, `TerminalView.swift`, `AppDelegate.swift` (menú contextual), `SmokeTest.swift`.

**Interfaces — Consumes:** tareas 2, 3 y 5.

- Medidas: cabecera `cell + 6 pt`, separación 8 pt. El marco ocupa hasta la mitad del margen; con `window-padding-x` menor de 4 pt se dibujan solo las líneas horizontales, y con `window-padding-y` menor de 4 pt se omite el borde inferior de la última.
- Marco como un tipo nuevo de rectángulo redondeado en el sombreador (radio 6 pt, línea de 1 pt). Colores: `palette[1]` para el fallo, cursor para la que se escribe y para la seleccionada (2 pt), y texto al 25 % para el resto.
- Botones visibles con el ratón encima o con la tarjeta seleccionada. El menú contextual añade «Copiar comando», «Copiar salida», «Copiar todo» y «Repetir» si se abre sobre una tarjeta.
- ⌘C: primero el texto seleccionado; si no hay, la salida de la tarjeta seleccionada. Escape y escribir quitan la selección; ese Escape no llega al programa.
- «Repetir» baja al final y usa `Session.paste`, sin Intro.
- El tiempo se refresca con `nextTick`, sin temporizador cuando no hay nada en marcha.
- `accessibilityValue` devuelve `accessibleText`.

- [ ] **Step 1: Ampliar la prueba interna** con un `HOME` temporal y el shell integrado. Comprobaciones: `tarjeta fallida en rojo` (color del borde en la captura), `copiar salida`, `repetir no ejecuta`, `⌘↑ selecciona` y `Escape la quita`, `selección entre dos tarjetas sin cabeceras`, `clic en la celda correcta bajo una cabecera`, `buscar dentro de una tarjeta`, `vim ocupa todo y al salir vuelven`, `clear deja el panel limpio`, `vista clásica al recargar con command-cards = false`, `ventana sin márgenes`.
- [ ] **Step 2:** ejecutar → fallan las nuevas.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4:** pruebas y prueba interna → todo pasa. Mirar las capturas en tema claro y oscuro.
- [ ] **Step 5:** abrir la app para que el usuario la pruebe con su zsh. Entregar el mensaje de commit.

### Task 8: Tarjetas en Linux

**Files:** Modify `view.rs`, `draw.rs`, `ui.rs`, `smoke.rs`, `linux/input-test.py`.

**Interfaces — Consumes:** tareas 2, 3 y 6. Mismas medidas, colores, textos y reglas que la tarea 7, con Ctrl+Mayús+C y Ctrl+Mayús+↑/↓. El marco usa `Snapshot::append_border`.

- La vista no expone hoy su texto a los lectores de pantalla. Al terminar un comando se actualiza la descripción accesible con la cabecera y el comando.

- [ ] **Step 1:** añadir a `smoke.rs` las comprobaciones de la tarea 7, y a `input-test.py` clic en «Repetir», arrastre entre tarjetas y Ctrl+Mayús+↑ con teclado y ratón reales.
- [ ] **Step 2:** `Tools/test-linux.sh` → fallan las nuevas.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4:** `Tools/test-linux.sh` → `fallos: 0`. Mirar las capturas.
- [ ] **Step 5:** mensaje de commit.

### Task 9: Velocidad y regresión

- [ ] **Step 1:** medir texto, color y salida por PTY antes y después con los programas de medida ya usados, tres veces cada uno, intercalando las versiones. Aceptación: como mucho un 5 % peor.
- [ ] **Step 2:** fotograma en Mac con 60 filas y 10 tarjetas: menos de 0,05 ms.
- [ ] **Step 3:** corregir lo que no cumpla y repetir la medida.
- [ ] **Step 4:** ejecutar las suites de Mac, Linux y Nix completas.

### Task 10: fish, zsh en Linux y documentación

**Files:** Modify `linux/Containerfile`, `shell.rs`, `README.md`, `Resources/config.example`, `rust/linux/data/config.example`.

- [ ] **Step 1: Pedir permiso** para instalar `zsh` y `fish` desde los repositorios de Debian en `antterm-dev`. Sin permiso: fish sigue en vista clásica y zsh queda probado solo en Mac; pasar al paso 3.
- [ ] **Step 2:** ejecutar las pruebas de la tarea 3 con ambos. Quitar a fish de la lista de excluidos solo si pasan todas.
- [ ] **Step 3: README:** qué son las tarjetas, atajos, `command-cards`, shells admitidos, cómo se arranca cada uno sin tocar archivos, y límites: SSH y tmux son una sola tarjeta, bash 3.2 usa la vista clásica, y Powerlevel10k y Starship no están probados.
- [ ] **Step 4:** pasada final de las tres suites y mensaje de commit.
