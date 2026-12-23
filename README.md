# antTerm

Terminal nativa para macOS y Linux. Inicia tu shell real en un PTY e interpreta su salida con un emulador VT propio.

| | macOS | Linux |
|---|---|---|
| Interfaz | AppKit, SwiftUI y Metal | GTK 4 (Wayland o X11) |
| Motor | Swift, sin dependencias de terceros | Rust (`rust/core`) |
| Código | `Sources/` | `rust/` |

Lo que sigue describe la app de macOS; [antTerm en Linux](#antterm-en-linux) recoge lo que cambia.
 [Ghostty](https://ghostty.org/docs) sirvió de referencia de interfaz y documentación pública; no se ha copiado código suyo.

## Por qué Swift en macOS

- Acceso directo a AppKit, Metal y CoreText: pestañas nativas, teclas muertas/IME y menús sin capas intermedias.
- Compila a código nativo; las rutas críticas trabajan sobre búferes contiguos.
- Un módulo mínimo en C crea el PTY, porque `fork` no es seguro desde Swift.

## Compilar y ejecutar

Requisitos: macOS 14 o posterior, un Mac con Metal y las Command Line Tools con Swift 6 (no hace falta Xcode). No descarga nada.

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
- **Interfaz:** ventanas, pestañas nativas, divisiones anidadas y redimensionables, ampliar panel, arrastrar archivos, copiar/pegar, selección por palabra, línea o rectángulo (⌥).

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
```

| Ruta | Contenido |
|---|---|
| `Sources/CPty` | `forkpty`/`execve`, tamaño del PTY, proceso y directorio actuales |
| `Sources/TerminalCore` | Analizador, pantalla, historial, selección, codificación de entrada, sesión, configuración y árbol de divisiones; sin AppKit |
| `Sources/GitKit` | Repositorio (`git`), PR (`gh`) y trazado del grafo; sin interfaz |
| `Sources/antTerm` | Ventanas, vista, menús, panel Git (SwiftUI), atlas de glifos (CoreText), render (Metal) y prueba de humo |
| `Tools` | Compilación, pruebas, tablas Unicode e icono |

Cada panel tiene un hilo que lee el PTY y actualiza el estado; el hilo principal dibuja, como máximo, una vez por refresco de pantalla. Sin cambios no dibuja, salvo el parpadeo del cursor.

El panel Git ejecuta el `git` instalado en una cola aparte, sin pasar por un shell. Las lecturas automáticas no toman bloqueos ni ejecutan `fsmonitor`, diffs externos o verificadores de firma definidos por el repositorio. La primera acción lee el `PATH` de tu shell de inicio para que los hooks encuentren sus herramientas.

## Pruebas

```bash
Tools/test.sh
```

Son 78 pruebas: secuencias VT, Unicode, historial, entrada, configuración, divisiones, entrada aleatoria y Git (repositorios temporales con remotos en disco). Doce ejecutan procesos en PTY reales, entre ellos zsh, vim, Neovim, less, top y curses. La de Neovim se omite si no está en `/opt/homebrew/bin`; la de curses necesita `python3`.

```bash
build/antTerm.app/Contents/MacOS/antTerm --smoke-test /tmp/ant-humo
```

La prueba de humo abre la app real durante unos segundos y hace 52 comprobaciones con eventos de teclado y ratón: comandos, Ctrl+C, copiar/pegar, búsqueda, vim, redimensionado, divisiones, pestañas y panel Git. La parte de PR usa un `gh` simulado; no se ha creado ninguna PR real. Guarda capturas del render y usa un portapapeles privado. Los eventos son sintéticos: no sustituye a usarla a mano, sobre todo con IME, varios monitores o pantalla completa.

Última medición de referencia (M3 Pro, 110×34, una sola ejecución): `seq 1 400000` en 0,61 s. No se ha comparado con Ghostty.

## Limitaciones frente a Ghostty

Ghostty es mucho más maduro, completo y probado. antTerm no tiene:

- ligaduras ni shaping de texto complejo (árabe, índicos) o bidireccional;
- imágenes (Kitty, Sixel, iTerm2);
- integración con el shell: saltar entre prompts, `sudo`/`ssh`, cursor en el prompt. Al cambiar el ancho, un prompt largo puede dejar restos;
- terminfo propio (usa `TERM=xterm-256color`), terminal rápida desplegable, paleta de comandos, inspector, AppleScript, notificaciones de escritorio, entrada segura de teclado ni restauración de sesiones;
- catálogo de temas (solo hay tres), desenfoque de fondo, actualizaciones ni notarización;
- versión para Windows.

Además:

- El protocolo Kitty no informa de pulsaciones de modificadores solos ni distingue el teclado numérico. Los modos rectangulares y la protección de caracteres DEC no están implementados, y no se ha pasado `vttest` ni `esctest`. Todo esto vale también para Linux.
- La anchura de algunos emoji compuestos puede diferir de la que calcula el shell y descolocar la edición de esa línea.
- OSC 52 permite copiar, pero no leer el portapapeles.
- Los atajos con `[` y `]` no son accesibles en algunos teclados, como el español; usa ⌃Tab y ⌘⌥ flechas o reasígnalos.
- El panel Git no prepara fragmentos sueltos de un archivo, no edita conflictos ni hace rebase interactivo, y no gestiona submódulos. Las claves SSH con contraseña deben estar en el agente. Un filtro `clean` definido en `.git/config` sí puede ejecutarse al leer el estado, como con `git status`.
- El panel sigue el directorio del shell, no el de programas o sesiones SSH que ejecutes dentro.
- La búsqueda y la recomposición recorren todo el historial: con límites muy altos se notarán.

## antTerm en Linux

Una app GTK 4 sobre un motor en Rust que porta el de Swift: mismas funciones, mismo panel Git y el mismo formato de configuración.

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
| Tamaño de letra | Ctrl++ / Ctrl+− / Ctrl+0 |
| Limpiar pantalla e historial | Ctrl+Mayús+K |
| Pantalla completa | F11 |
| Abrir / recargar configuración | Ctrl+, / Ctrl+Mayús+, |

El botón central pega la selección. Mayús al arrastrar selecciona texto aunque el programa use el ratón, y Ctrl+clic abre enlaces. En el panel, Ctrl+Intro crea el commit.

La configuración está en `~/.config/antterm/config`; las opciones, en [rust/linux/data/config.example](rust/linux/data/config.example).

### Arquitectura

| Ruta | Contenido |
|---|---|
| `rust/core` | Terminal, PTY, configuración, divisiones y Git; sin interfaz, compila en Linux y macOS |
| `rust/linux` | Ventanas, vista, panel Git y prueba interna, en GTK 4 |
| `linux`, `Tools/linux.sh` | Instalación y entorno de pruebas en un contenedor |

Cada fila se guarda ya dibujada y solo se rehace si cambia; GTK la compone con la GPU cuando está disponible.

### Pruebas

```bash
Tools/test-linux.sh
```

Necesita Podman. La primera vez crea una imagen a partir de `rust:slim` con paquetes de Debian ([linux/Containerfile](linux/Containerfile)). Ejecuta tres grupos y guarda capturas en `build/pruebas-linux`:

- **Motor:** 79 pruebas, las mismas de Swift adaptadas. Pasan en Linux y en macOS. La de Neovim se omite si no está instalado, como en ese contenedor.
- **App por dentro:** 68 comprobaciones de terminal, pestañas, divisiones y panel Git, con repositorios temporales y un `gh` simulado.
- **Teclado y ratón:** 24 comprobaciones con un teclado y un ratón virtuales en un escritorio Wayland (sway) sin pantalla.

Para construir el paquete Nix en un contenedor y pasar los dos últimos grupos con el resultado (capturas en `build/pruebas-nix`):

```bash
Tools/test-nix.sh
```

Usa el nixpkgs incluido en la imagen `nixos/nix` (GTK 4.24), no el fijado en `flake.lock`.

Velocidad del motor en un M3 Pro con la misma entrada (mejor de 5; mide el análisis, sin dibujar):

| Entrada | Rust | Swift |
|---|---|---|
| Texto sencillo | 300 MB/s | 187 MB/s |
| Color y UTF-8 | 173 MB/s | 52 MB/s |

### Límites propios de Linux

- Solo se ha probado en ARM64, dentro de contenedores de Debian 13 y de Nix, con sway y dibujando por software. Faltan por probar x86_64 (el paquete Nix se evalúa, pero no se ha compilado), una GPU real, X11, GNOME, KDE y un NixOS o antOS arrancado.
- No se han probado métodos de entrada como IBus o Fcitx, ni emoji y caracteres chinos o japoneses en pantalla: el contenedor no tiene esas fuentes.
- Los cambios hechos por otros programas en subcarpetas pueden tardar unos 3 segundos en aparecer en el panel, y solo se consultan con la ventana activa.
- La app de macOS sigue usando el motor en Swift. Hasta que se unifiquen, cada corrección del motor hay que hacerla en los dos.

## Licencias

La app de macOS no incluye código ni fuentes de terceros; usa frameworks del sistema y las fuentes instaladas. La de Linux usa GTK (LGPL) como biblioteca del sistema y enlaza crates de Rust, entre ellos `gtk4` y `libc`; casi todos MIT o Apache-2.0; incluye sus avisos si distribuyes binarios. Las tablas de anchura derivan de la Unicode Character Database (© Unicode, Inc., [Unicode License v3](https://www.unicode.org/license.txt)). El proyecto aún no declara licencia propia: decídela antes de distribuirlo.
