# antTerm

Terminal nativa para macOS y Linux. Inicia tu shell real en un PTY e interpreta su salida con un emulador VT propio.

| | macOS | Linux |
|---|---|---|
| Interfaz | AppKit, SwiftUI y Metal | GTK 4 (Wayland o X11) |
| Motor | Rust (`rust/core`) | El mismo |
| Código de la interfaz | `Sources/` | `rust/linux` |

Lo que sigue describe la app de macOS; [antTerm en Linux](#antterm-en-linux) recoge lo que cambia.
 [Ghostty](https://ghostty.org/docs) sirvió de referencia de interfaz y documentación pública; no se ha copiado código suyo.

## Por qué Rust y Swift

- **Motor en Rust:** emulador, PTY, configuración y Git se escriben una sola vez para los dos sistemas. En las mediciones fue tan rápido o más que el motor anterior en Swift.
- **Interfaz de macOS en Swift:** acceso directo a AppKit, Metal y CoreText, con teclas muertas/IME y menús sin capas intermedias.

## Compilar y ejecutar

Requisitos: macOS 14 o posterior, un Mac con Metal y las Command Line Tools con Swift 6 (no hace falta Xcode) y Rust con Cargo (probado con 1.90). La única dependencia externa del motor en Mac es el crate `libc`; si no lo tienes ya, descárgalo una vez:

```bash
cargo fetch --locked --manifest-path rust/ffi/Cargo.toml
```

El resto se compila sin red:

```bash
Tools/build.sh
```

```bash
open build/antTerm.app
```

La firma es ad hoc: sirve para este Mac, no para distribuir la app. Los scripts usan `--build-system native` porque el motor predeterminado de SwiftPM 6.4 falló aquí sin Xcode completo; SwiftPM avisa de que esa opción está obsoleta.

## Funciones

- **Terminal:** PTY con shell de inicio de sesión, UTF-8 incremental, 16/256/24 bits de color, estilos SGR (incluidos subrayados ondulados y de color), pantalla alternativa, regiones y márgenes, tabuladores y gráficos DEC.
- **Unicode:** caracteres anchos, acentos combinados, emoji ZWJ, banderas y tonos de piel. Marcos, bloques, braille y Powerline se dibujan a medida.
- **Programas interactivos:** ratón (X10, 1000/1002/1003, SGR, píxeles), pegado delimitado, foco, salida sincronizada, protocolo de teclado Kitty (parcial), hipervínculos OSC 8, colores OSC 4/10/11/12 y copia OSC 52.
- **Historial:** 10 000 líneas por defecto, recomposición al cambiar el ancho y búsqueda.
- **Interfaz:** ventanas, [pestañas](#pestañas) que se fijan, colorean y renombran, divisiones anidadas y redimensionables, ampliar panel, arrastrar archivos, copiar/pegar, selección por palabra, línea o rectángulo (⌥).

### Tarjetas de comandos

Cada comando y su salida forman una tarjeta. Al ejecutarlo, el prompt deja paso a una cabecera con la carpeta, la rama de Git, cómo terminó y cuánto tardó. Los que fallan llevan el borde rojo y el texto «Error N». Se sigue escribiendo en el prompt de tu shell, con tu tema, tu autocompletado, tu historial y tus plugins.

- **Con el ratón:** al pasar por una tarjeta aparecen «Copiar comando», «Copiar salida» y «Repetir». El menú contextual ofrece lo mismo y «Copiar todo».
- **Con el teclado:** ⌘↑ y ⌘↓ seleccionan la tarjeta anterior o la siguiente, y ⌘C copia su salida. Escape, o escribir, quita la selección. En la vista clásica y en los programas a pantalla completa, como vim, ⌘↑ y ⌘↓ llegan al programa.
- **Repetir** solo escribe el comando; tú pulsas Intro. Está disponible con el prompt vacío y sin nada en marcha.

Para volver a la vista clásica, `command-cards = false`. Los paneles abiertos cambian al recargar la configuración; los que se abrieron sin tarjetas siguen sin ellas aunque las actives después.

| Shell | Tarjetas | Probado con |
|---|---|---|
| zsh | Sí | 5.9 en macOS, con oh-my-zsh (agnoster y robbyrussell), y 5.9 de Debian |
| bash 4.4 o posterior | Sí | 5.2 en Linux |
| fish 4 | Sí | 4.0.2 en Linux; sin probar en macOS ni con la 4.1 o posteriores |
| `/bin/bash` de macOS (3.2), fish anterior a la 4 y los demás | No: vista clásica | |

antTerm no modifica tus archivos. Guarda un script propio en su carpeta de caché y arranca con él el shell, que carga tu configuración como siempre: zsh con `ZDOTDIR`, bash con `--posix` y `ENV`, y fish con `--init-command`. Los programas que ejecutes no ven esos ajustes. También hay vista clásica si pones `command` en la configuración o abres un programa concreto.

**Lo que conviene saber**

- SSH, tmux o un shell abierto dentro de otro son una sola tarjeta hasta que terminan.
- `exec zsh` (o `bash`, o `fish`) deja ese panel sin tarjetas. Para volver a cargar tu configuración, usa `source` con su archivo o abre otro panel.
- No se han probado Powerlevel10k, Starship, direnv, zoxide ni atuin. Con un tema que rehaga el prompt a su manera, algún comando puede ir sin tarjeta o verse todo en la vista clásica.
- «Copiar salida» se desactiva si puede faltar parte de ella. «Repetir» y «Copiar comando», si no se sabe con certeza qué se ejecutó.
- En zsh, una trampa `DEBUG` lleva ese panel a la vista clásica, porque saltaría con cada línea de antTerm. Si la pones con la sesión empezada, el cambio llega en el prompt siguiente, y las tarjetas no vuelven hasta abrir otro panel.
- Una línea cancelada con Ctrl+C se oculta, salvo si ocupaba varias líneas.
- Si buscar la rama se queda bloqueado, por ejemplo en un disco de red, las tarjetas siguientes de ese panel no la muestran.

En bash, además:

- «Repetir» y «Copiar comando» necesitan que el comando quede en el historial de bash. No los tienen, por ejemplo, los que empiezan por espacio con `HISTCONTROL=ignorespace` o `ignoreboth`, los que salta `HISTIGNORE` ni varias líneas pegadas de una vez. «Copiar salida» funciona igual.
- Si tus archivos de inicio ponen una trampa `DEBUG`, se usa la vista clásica. Algunas herramientas la instalan sin avisar.
- Con `PROMPT_COMMAND`, lo que este escribe cuenta como salida del comando anterior, y su tiempo, como duración. Si un comando termina sin salto de línea (`printf`, `curl`), su salida no se puede copiar y el siguiente va sin tarjeta.
- Lo de antTerm va al final de `PROMPT_COMMAND`. Si tu configuración comprueba la variable entera, o cómo acaba, antes de añadir algo, lo añadirá otra vez al recargarla.
- Recargar unos archivos que cambian `PS1` y `PROMPT_COMMAND` deja un comando sin tarjeta, o la vista clásica si la variable está exportada o hay una trampa `DEBUG`.
- `read -e` cierra su tarjeta antes de tiempo, y en zsh lo hace `vared`. Con `shopt -u promptvars` se ve texto de antTerm en el prompt.
- Si desactivas el pegado delimitado (`enable-bracketed-paste off`) pueden fallar casos raros: una salida a la que le falta la última línea sin que se avise, o una tarjeta que sigue en marcha tras recargar la configuración.

En fish, además:

- Un comando suspendido con Ctrl+Z figura como terminado, porque fish no lo trata como un error.
- Las tarjetas dependen de las marcas que fish 4 envía por su cuenta al dibujar el prompt. Si una versión no las envía, se usa la vista clásica.
- «Repetir» puede quedar desactivado en un prompt cuya última línea cambia mientras se ve, como los que consultan Git aparte. Vuelve con el primero que no cambie.
- Lo que escriban tus funciones de los eventos `fish_prompt` y `fish_postexec` cuenta como salida del comando anterior.

### Pestañas

La barra va arriba, a la izquierda o a la derecha: Visualización ▸ Pestañas, o `tab-position = top | left | right`. Arriba solo aparece si hace falta; en vertical está siempre y su borde se arrastra (`tab-bar-width` es el ancho inicial).

- **Nombre:** doble clic en la pestaña. Intro guarda, Escape cancela y vacío recupera el título automático.
- **Color y fijar:** clic derecho en la pestaña, o el menú Ventana. Los ocho colores salen del tema.
- **Orden:** arrastrando. Las fijadas van siempre primero.

Las fijadas vuelven al abrir antTerm, con su nombre, su color y un shell nuevo en su carpeta. Cerrar la ventana o la app no las olvida; soltarlas, cerrar la pestaña (pide confirmación) o terminar su shell, sí. Si su carpeta no está (un disco sin montar), el shell se abre en `working-directory` o en la personal y se sigue recordando la original hasta que te muevas a otra. Si su shell falla al abrir, sigue guardada. Se guardan en `~/.local/state/antterm/tabs`, o en `$XDG_STATE_HOME/antterm/tabs`.

Elegir la posición en el menú cambia solo esa línea de tu configuración. Si el archivo es de solo lectura, se aplica en esa sesión y te avisa. Las acciones `rename_tab`, `toggle_tab_pin`, `tab_color:red` (o `none`) y `tab_position:left` no tienen atajo; puedes ponérselo:

```ini
keybind = cmd+shift+r=rename_tab
```

### Panel Git

Al entrar con `cd` en un repositorio aparece un panel a la derecha (si la ventana mide al menos 700 puntos). ⌘⌥G lo muestra u oculta; el divisor se puede arrastrar. Se actualiza solo cuando cambian los archivos, también si usas `git` en el terminal.

- **Origen de la rama:** de qué rama sale, en qué commit se bifurcó y cuántos commits lleva cada lado. Git no guarda ese dato: se toma de `gh-merge-base`, del reflog o, si no hay nada mejor, de la rama principal («origen supuesto»). Puedes elegir otra base; la elección dura mientras sigas en ese repositorio.
- **Grafo:** rama actual y su origen, todas las ramas o comparación con otra. Clic selecciona, ⌘clic selecciona varios y doble clic muestra los cambios. Permite cherry-pick (varios, en orden cronológico), revertir y crear ramas; el menú contextual añade más.
- **Cambios:** preparar y quitar archivos, ver diffs, descartar, commit (⌘↩), enmendar, y commit y push. Si hay un conflicto ofrece continuar, omitir o abortar.
- **PR:** estado, revisión y checks de la PR de la rama, y formulario para crearla con [`gh`](https://cli.github.com) y la sesión que ya tengas. Sin `gh`, o en GitLab y Bitbucket, abre la página web de creación.
- **Remoto:** fetch, pull (solo avance rápido; rebase y merge en el menú •••), push y stash.

Fetch, pull, push y la creación de PR solo ocurren si los pides. La única consulta de red automática es leer la PR de la rama en GitHub con `gh` (se desactiva con `git-pull-requests = false`). Push siempre publica en una rama remota del mismo nombre, nunca en otra que figure como upstream. Descartar, revertir, rebase, abortar, deshacer commit, forzar push (con `--force-with-lease`) y crear PR piden confirmación. Los archivos nuevos descartados van a la Papelera.

### Atajos

| Acción | Atajo |
|---|---|
| Ventana / pestaña nueva | ⌘N / ⌘T |
| Dividir a la derecha / abajo | ⌘D / ⌘⇧D |
| Cerrar panel / pestaña / ventana | ⌘W / ⌘⌥W / ⌘⇧W |
| Cambiar de pestaña | ⌃Tab, ⌃⇧Tab, ⌘1…⌘8, ⌘9 (última) |
| Moverse entre paneles | ⌘⌥ flechas |
| Redimensionar / igualar / ampliar panel | ⌘⌃ flechas / ⌘⌃0 / ⌘⇧↩ |
| Copiar / pegar / seleccionar todo | ⌘C / ⌘V / ⌘A |
| Mostrar u ocultar el panel Git | ⌘⌥G |
| Buscar; más antiguo / más reciente | ⌘F; ⌘G / ⌘⇧G |
| Tarjeta anterior / siguiente | ⌘↑ / ⌘↓ |
| Tamaño de letra | ⌘+ / ⌘− / ⌘0 |
| Limpiar pantalla e historial | ⌘K |
| Abrir / recargar configuración | ⌘, / ⌘⇧, |

⇧ al arrastrar selecciona texto aunque el programa use el ratón. ⌘clic abre enlaces.

### Configuración

La app lee `~/.config/antterm/config` (o `$XDG_CONFIG_HOME/antterm/config`). El archivo solo se crea si eliges «Abrir configuración…». El formato es `clave = valor`, con nombres de Ghostty cuando el significado coincide. Todas las opciones están en [Resources/config.example](Resources/config.example).

```ini
font-family = Menlo
font-size = 14
theme = light:ant-light,dark:ant-dark
cursor-style = bar
macos-option-as-alt = left
keybind = cmd+shift+e=equalize_splits
```

Para usar otro archivo: `open -n build/antTerm.app --args --config /ruta/config`.

## Arquitectura

```
teclado/ratón → TerminalView → Session → PTY → shell
                                  ↑ hilo lector
pantalla ← Metal ← Renderer ← Terminal (estado VT, protegido por un cerrojo)

Session y Terminal son envoltorios de Swift; el PTY, los hilos y el estado viven en Rust.
```

| Ruta | Contenido |
|---|---|
| `rust/core` | Motor: analizador, pantalla, historial, selección, codificación de entrada, sesión, configuración y Git; sin interfaz |
| `rust/ffi`, `Sources/CAnt` | El motor como biblioteca estática con funciones de C, y su cabecera |
| `Sources/AntBridge` | Paso de datos entre Swift y Rust |
| `Sources/TerminalCore` | El terminal, las sesiones y la configuración como tipos de Swift, y el árbol de divisiones; sin AppKit |
| `Sources/GitKit` | Repositorio, PR y grafo como tipos de Swift; sin interfaz |
| `Sources/antTerm` | Ventanas, vista, menús, panel Git (SwiftUI), atlas de glifos (CoreText), render (Metal) y prueba de humo |
| `Tools` | Compilación, pruebas, tablas Unicode e icono |

Cada panel tiene un hilo que lee el PTY y actualiza el estado; el hilo principal dibuja, como máximo, una vez por refresco de pantalla. Sin cambios no dibuja, salvo el parpadeo del cursor.

El panel Git ejecuta el `git` instalado en una cola aparte, sin pasar por un shell. Las lecturas automáticas no toman bloqueos ni ejecutan `fsmonitor`, diffs externos o verificadores de firma definidos por el repositorio. La primera acción lee el `PATH` de tu shell de inicio para que los hooks encuentren sus herramientas.

## Pruebas

```bash
Tools/test.sh
```

Primero pasa las 220 pruebas del motor en Rust que corresponden a macOS, tarjetas incluidas, y después 89 en Swift, que lo recorren entero a través de los envoltorios: secuencias VT, Unicode, historial, entrada, configuración, divisiones, entrada aleatoria y Git (repositorios temporales con remotos en disco). Catorce de las de Swift ejecutan procesos en PTY reales, entre ellos zsh, vim, Neovim, less, top y curses. La de Neovim se omite si no está en `/opt/homebrew/bin`; la de curses necesita `python3`.

```bash
build/antTerm.app/Contents/MacOS/antTerm --smoke-test /tmp/ant-humo
```

La prueba de humo abre la app real durante unos segundos y hace 276 comprobaciones con eventos de teclado y ratón: comandos, tarjetas, Ctrl+C, copiar/pegar, búsqueda, vim, redimensionado, divisiones, pestañas y panel Git. La parte de PR usa un `gh` simulado; no se ha creado ninguna PR real. Guarda capturas del render y usa un portapapeles privado. Los eventos son sintéticos: no sustituye a usarla a mano, sobre todo con IME, varios monitores o pantalla completa.

Última medición de referencia (M3 Pro): `seq 1 400000` en 0,5 s. Preparar un fotograma de 100×60 con 10 tarjetas cuesta 0,026 ms de CPU con líneas cortas, como las de `seq`, y de 0,045 a 0,050 ms con líneas largas, como las de `ls -l`. No se ha comparado con Ghostty.

## Limitaciones frente a Ghostty

Ghostty es mucho más maduro, completo y probado. antTerm no tiene:

- ligaduras ni shaping de texto complejo (árabe, índicos) o bidireccional;
- imágenes (Kitty, Sixel, iTerm2);
- integración con `sudo` y `ssh`, ni mover el cursor del prompt con un clic. Al cambiar el ancho, un prompt largo puede dejar restos;
- plegar tarjetas, avisar cuando acaba un comando largo ni guardarlas al cerrar;
- terminfo propio (usa `TERM=xterm-256color`), terminal rápida desplegable, paleta de comandos, inspector, AppleScript, notificaciones de escritorio, entrada segura de teclado ni restauración de sesiones;
- catálogo de temas (solo hay tres), desenfoque de fondo, actualizaciones ni notarización;
- versión para Windows.

Además:

- El protocolo Kitty no informa de pulsaciones de modificadores solos ni distingue el teclado numérico. Los modos rectangulares y la protección de caracteres DEC no están implementados, y no se ha pasado `vttest` ni `esctest`. Todo esto vale también para Linux.
- La anchura de algunos emoji compuestos puede diferir de la que calcula el shell y descolocar la edición de esa línea.
- OSC 52 permite copiar, pero no leer el portapapeles.
- Los atajos con `[` y `]` no son accesibles en algunos teclados, como el español; usa ⌃Tab y ⌘⌥ flechas o reasígnalos.
- El panel Git no prepara fragmentos sueltos de un archivo, no edita conflictos ni hace rebase interactivo, y no gestiona submódulos. Las claves SSH con contraseña deben estar en el agente. Un filtro `clean` definido en `.git/config` sí puede ejecutarse al leer el estado, como con `git status`.
- De una pestaña fijada no vuelven los programas ni las divisiones. Las pestañas no se pueden sacar a otra ventana. Con dos copias de la app abiertas a la vez, vale lo último que guarde cualquiera de ellas.
- El panel sigue el directorio del shell, no el de programas o sesiones SSH que ejecutes dentro.
- El árbol de divisiones es lo único del motor que sigue escrito dos veces (Swift y Rust): en cada sistema organiza vistas de su propia interfaz.
- La búsqueda y la recomposición recorren todo el historial: con límites muy altos se notarán.

## antTerm en Linux

Una app GTK 4 sobre el mismo motor: mismas funciones, con las [pestañas](#pestañas) (en el menú de la ventana y con clic derecho), las [tarjetas de comandos](#tarjetas-de-comandos), mismo panel Git y el mismo formato de configuración.

### Compilar e instalar

Requisitos: Rust con Cargo (probado con 1.98), GTK 4.12 o posterior con sus archivos de desarrollo, `pkg-config`, un compilador de C y `git`. La primera compilación descarga de crates.io las versiones fijadas en [rust/Cargo.lock](rust/Cargo.lock) (`gtk4`, `libc` y lo que necesitan).

```bash
linux/install.sh
```

Instala el programa, el icono y la entrada del menú en `~/.local`. En Debian los paquetes son `libgtk-4-dev pkg-config git`. En NixOS usa el paquete de abajo.

```bash
antterm --working-directory ~/proyecto
```

`antterm -e programa` abre ese programa en lugar del shell.

### Paquete Nix y antOS

`rust/` es un flake con el paquete `antterm` y un overlay. `flake.lock` fija el mismo nixpkgs que antOS. Para construirlo en Linux:

```bash
nix build path:./rust
```

Para que sea la terminal de antOS, añade antTerm como entrada en su `flake.nix` y selecciónala en la opción que ya existe:

```nix
inputs.antterm = { url = "path:/ruta/a/NovaTerminal/rust"; inputs.nixpkgs.follows = "nixpkgs"; };

# en los módulos de la máquina:
nixpkgs.overlays = [ antterm.overlays.default ];
services.antos.desktop.terminal = pkgs.antterm;
```

El nombre `antterm` debe figurar también en los argumentos de `outputs`. Con una ruta local solo se construye en ese equipo; para la ISO o la CI de antOS, antTerm tendrá que estar en un repositorio Git accesible.

### Atajos

| Acción | Atajo |
|---|---|
| Ventana / pestaña nueva | Ctrl+Mayús+N / Ctrl+Mayús+T |
| Dividir a la derecha / abajo | Ctrl+Mayús+O / Ctrl+Mayús+E |
| Cerrar panel / salir | Ctrl+Mayús+W / Ctrl+Mayús+Q |
| Cambiar de pestaña | Ctrl+Tab, Ctrl+Mayús+Tab, Alt+1…Alt+8, Alt+9 (última) |
| Moverse entre paneles | Ctrl+Alt+flechas |
| Redimensionar / igualar / ampliar panel | Ctrl+Alt+Mayús+flechas / Ctrl+Alt+0 / Ctrl+Mayús+Intro |
| Copiar / pegar / seleccionar todo | Ctrl+Mayús+C / Ctrl+Mayús+V / Ctrl+Mayús+A |
| Mostrar u ocultar el panel Git | Ctrl+Mayús+G |
| Buscar | Ctrl+Mayús+F |
| Tarjeta anterior / siguiente | Ctrl+Mayús+↑ / Ctrl+Mayús+↓ |
| Tamaño de letra | Ctrl++ / Ctrl+− / Ctrl+0 |
| Limpiar pantalla e historial | Ctrl+Mayús+K |
| Pantalla completa | F11 |
| Abrir / recargar configuración | Ctrl+, / Ctrl+Mayús+, |

El botón central pega la selección. Mayús al arrastrar selecciona texto aunque el programa use el ratón, y Ctrl+clic abre enlaces. En el panel, Ctrl+Intro crea el commit.

La configuración está en `~/.config/antterm/config`; las opciones, en [rust/linux/data/config.example](rust/linux/data/config.example).

### Arquitectura

| Ruta | Contenido |
|---|---|
| `rust/core` | El motor compartido, y las divisiones de la versión de Linux |
| `rust/linux` | Ventanas, vista, panel Git y prueba interna, en GTK 4 |
| `linux`, `Tools/linux.sh` | Instalación y entorno de pruebas en un contenedor |

Cada fila se guarda ya dibujada y solo se rehace si cambia; GTK la compone con la GPU cuando está disponible.

### Pruebas

```bash
Tools/test-linux.sh
```

Necesita Podman. La primera vez crea una imagen a partir de `rust:slim` con paquetes de Debian ([linux/Containerfile](linux/Containerfile)). Ejecuta tres grupos y guarda capturas en `build/pruebas-linux`:

- **Motor:** 221 pruebas con bash, y después las de integración con el shell otra vez con zsh (31) y con fish (35). La de Neovim se omite si no está instalado, como en ese contenedor.
- **App por dentro:** 425 comprobaciones, a escala 1 y 1,25, de terminal y desplazamiento (con y sin tarjetas), tarjetas de comandos, pestañas, divisiones y panel Git, con repositorios temporales y un `gh` simulado.
- **Teclado y ratón:** 122 comprobaciones con un teclado, un ratón, un trackpad y un método de entrada virtuales en un escritorio Wayland (sway) sin pantalla.

Para construir el paquete Nix en un contenedor y pasar los dos últimos grupos con el resultado (capturas en `build/pruebas-nix`):

```bash
Tools/test-nix.sh
```

Usa el nixpkgs incluido en la imagen `nixos/nix` (GTK 4.24), no el fijado en `flake.lock`.

### Velocidad del motor

Un M3 Pro, la misma entrada y el mismo programa de medida contra el motor actual y el anterior en Swift, ya retirado:

| Prueba | Rust | Swift (retirado) |
|---|---|---|
| Analizar texto sencillo | 315 MB/s | 193 MB/s |
| Analizar color y UTF-8 | 167 MB/s | 51 MB/s |
| `cat` de 12 MB con color, por el PTY | 136 ms | 355 ms |
| `seq 1 400000`, por el PTY | 380 ms | 370 ms |
| Buscar en 10 000 líneas | 2,2 ms | 11,7 ms |
| Leer una pantalla de 200×60 para dibujarla | 6,9 µs | 1,9 µs |

### Límites propios de Linux

- Solo se ha probado en ARM64, dentro de contenedores de Debian 13 y de Nix, con sway y dibujando por software. Faltan por probar x86_64 (el paquete Nix se evalúa, pero no se ha compilado), una GPU real, X11, GNOME, KDE y un NixOS o antOS arrancado.
- No se han probado métodos de entrada como IBus o Fcitx, ni emoji y caracteres chinos o japoneses en pantalla: el contenedor no tiene esas fuentes.
- Los cambios hechos por otros programas en subcarpetas pueden tardar unos 3 segundos en aparecer en el panel, y solo se consultan con la ventana activa.

## Licencias

La app de macOS usa frameworks del sistema y las fuentes instaladas, y enlaza la biblioteca estándar de Rust y el crate `libc` (ambos MIT o Apache-2.0). La de Linux usa GTK (LGPL) como biblioteca del sistema y enlaza crates de Rust, entre ellos `gtk4` y `libc`; casi todos MIT o Apache-2.0; incluye sus avisos si distribuyes binarios. Las tablas de anchura derivan de la Unicode Character Database (© Unicode, Inc., [Unicode License v3](https://www.unicode.org/license.txt)). El proyecto aún no declara licencia propia: decídela antes de distribuirlo.
