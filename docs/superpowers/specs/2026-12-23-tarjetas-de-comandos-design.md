# Tarjetas de comandos

Estado: aprobado · 2026-12-23

## Intención

antTerm muestra hoy un flujo continuo de texto: no sabe dónde empieza ni acaba cada comando. Con las tarjetas, cada comando y su salida forman una unidad que se reconoce de un vistazo y con la que se puede actuar. Es la primera pieza de la experiencia de desarrollo de antTerm; los errores con clic, las tareas y los agentes de antFlow se apoyarán en ella.

**Objetivos**

- Ver al instante qué falló y cuánto tardó.
- Copiar un comando o su salida sin seleccionar a mano.
- Saltar entre comandos y repetirlos.
- Funcionar igual en macOS y Linux, sin configurar nada.

**Fuera de esta versión:** editor propio, plegar salidas, avisos de comandos largos, guardar tarjetas entre sesiones, tarjetas dentro de SSH o tmux.

**Sería un fracaso si** cambia el prompt, el autocompletado, el historial o los plugins del usuario; si modifica sus archivos; si un programa interactivo se ve peor que ahora; o si antTerm va más lento.

## Enfoques

| Enfoque | A cambio | Resultado |
|---|---|---|
| Marca lateral sobre la terminal normal | Lo más sencillo; menos separación visual | Descartado por el usuario |
| **Tarjetas, escribiendo en el prompt del shell** | Hay que adaptar dibujo, ratón y desplazamiento en las dos apps | **Elegido por el usuario** |
| Tarjetas con editor propio | Obliga a rehacer autocompletado, historial y plugins | Descartado por el usuario; puede añadirse después |

Para detectar los comandos se usan marcas que envía el shell. Adivinarlos por la forma del prompt falla con temas como agnoster y no da el código de salida.

## Qué ve el usuario

```text
╭ ~/tienda · main ─────────────────────── Error 1 · 12,4 s ╮
│ npm test                                                 │
│ FAIL carrito.test.ts                                     │
│ 1 failed, 34 passed          Copiar comando · Copiar salida · Repetir │
╰──────────────────────────────────────────────────────────╯
╭──────────────────────────────────────────────────────────╮
│  ~/tienda  main  npm run ▮                               │
╰──────────────────────────────────────────────────────────╯
```

### Estados de una tarjeta

| Estado | Aspecto |
|---|---|
| Escribiendo | El prompt real del shell, sin cabecera, con borde de acento |
| En marcha | La cabecera ocupa el lugar del prompt en cuanto se ejecuta el comando. El tiempo aparece a partir de 1 s y se actualiza cada segundo |
| Correcta (código 0) | Borde discreto y duración |
| Interrumpida (código 130) | Borde discreto y «Interrumpido» |
| Suspendida con Ctrl+Z (146 en macOS, 148 en Linux) | Borde discreto y «Suspendido». Al reanudar con `fg` se abre otra tarjeta |
| Fallida (otro código) | Borde rojo y «Error N». El texto lo dice también: no depende solo del color |

- La cabecera muestra la carpeta (con `~`), la rama y la duración. Si no hay sitio, se recorta primero la carpeta por la izquierda.
- Al ejecutar un comando desaparece su prompt, también el derecho y las líneas extra de los prompts de varias líneas. Queda el comando, alineado al borde de la tarjeta.
- Un comando de varias líneas se ve entero.
- Un Intro sin comando, o una línea cancelada con Ctrl+C, no deja tarjeta.
- El texto anterior al primer prompt (mensajes de bienvenida) se muestra sin tarjeta.
- Si un proceso en segundo plano escribe mientras hay un prompt, su texto queda en la tarjeta donde se está escribiendo.

### Marco y espacio

- El marco se dibuja en el margen de la ventana y en las separaciones entre tarjetas, nunca sobre el texto. Activar o quitar las tarjetas no cambia las columnas ni las filas del programa.
- Si `window-padding-x` no deja sitio, se omiten los lados y quedan la cabecera y las líneas de separación. Con `window-padding-y`, lo mismo para el borde inferior de la última tarjeta.

### Limpiar o redibujar la pantalla

- Cada fila pertenece a la última tarjeta que la usó. Si un comando borra la pantalla o escribe por encima de su inicio, su tarjeta crece hasta ahí y las anteriores pierden esas filas. Una tarjeta sin filas desaparece.
- Las tarjetas que ya están en el historial se conservan, salvo que el programa borre también el historial.
- Un comando que borra la pantalla y no deja texto, como `clear`, no deja tarjeta.
- Si lo que se pierde es el inicio de una tarjeta larga por el límite del historial, se conserva su cabecera.

### Acciones

- **Con el ratón:** los botones aparecen al pasar por la tarjeta. El menú contextual ofrece lo mismo y «Copiar todo».
- **Con el teclado:** `previous_command` y `next_command` seleccionan la tarjeta anterior o siguiente y la llevan a la vista. En Mac son ⌘↑ y ⌘↓; en Linux, Ctrl+Mayús+↑ y ↓. Se pueden reasignar. Escape o escribir quitan la selección; Escape solo llega al programa si no había tarjeta seleccionada.
- **Copiar** (⌘C, Ctrl+Mayús+C) sin texto seleccionado copia la salida de la tarjeta seleccionada.
- **Repetir** escribe el comando en el prompt; el usuario pulsa Intro. Solo está disponible si el prompt está vacío y no hay nada en marcha. Un comando de varias líneas exige además pegado delimitado, para que nada se ejecute solo.
- **Selección con ratón:** puede cruzar varias tarjetas. Copia solo texto del terminal, sin cabeceras ni prompts ocultos.
- **Búsqueda:** recorre los comandos y salidas visibles, y omite los prompts ocultos.
- **Limpiar pantalla e historial** elimina también las tarjetas y conserva el prompt actual.

### Programas interactivos

- Los que usan la pantalla alternativa (vim, less) ocupan todo el panel, como ahora. Al salir vuelven las tarjetas.
- Los que dibujan en la pantalla normal conservan todas sus filas: el tamaño que ve el programa no cambia por usar tarjetas.
- SSH, tmux o un shell abierto dentro de otro son una sola tarjeta hasta que terminan.

### Configuración y vista clásica

`command-cards = true | false`, activada por defecto. Con `false`, todo queda como hoy y los paneles nuevos arrancan el shell sin cambios. Al recargar la configuración, los paneles abiertos cambian su dibujo al momento.

También se usa la vista clásica, sin avisar, cuando no llegan marcas válidas: shell no compatible o aún sin comprobar, `command` en la configuración, `antterm -e` o un tema del prompt que quita las marcas.

## Cómo funciona

### Marcas del shell

El shell envía OSC 133: `A` al empezar el prompt, `B` donde empieza lo escrito, `C` con el texto del comando al ejecutarlo y `D` con el código de salida. La carpeta llega por OSC 7. `A` y `B` van dentro del propio prompt, para que un redibujado como Ctrl+L las repita; una `A` repetida mueve el inicio de la tarjeta actual, no crea otra.

Cada marca lleva una clave aleatoria por sesión. El script la lee del entorno y la borra antes de ejecutar nada. Las marcas sin esa clave se ignoran: así un archivo mostrado con `cat` o un servidor remoto no pueden crear tarjetas falsas ni colar un comando en «Repetir».

La rama se lee de los archivos de Git, sin ejecutar `git`, al empezar cada comando. Con HEAD separado se muestra el hash corto.

### Arranque de cada shell

Los scripts van dentro del binario. antTerm los escribe en su carpeta de caché (`~/Library/Caches/antterm` o `$XDG_CACHE_HOME/antterm`), solo accesible para el usuario. Nunca toca los archivos del usuario.

| Shell | Método | Estado |
|---|---|---|
| zsh | `ZDOTDIR` temporal con un `.zshenv` que restaura el original, carga el del usuario y añade los avisos | Comprobado en macOS con oh-my-zsh y agnoster: sigue siendo shell de inicio de sesión y conserva su archivo de historial |
| bash 4.4 o posterior | Arranca con `--posix` y `ENV`; el script vuelve al modo normal y carga los archivos de inicio del usuario | Comprobado con bash 5.2 en Linux: sigue siendo shell de inicio de sesión, conserva el historial y ejecuta `.bash_logout` |
| fish | `--init-command` | Sin comprobar. Usa la vista clásica hasta que pase las pruebas |

El bash 3.2 de macOS usa la vista clásica. El aviso de fin se coloca siempre el primero de su cola para leer el código correcto, y el cambio del prompt el último, porque algunos temas lo reescriben.

### Motor (`rust/core`)

- **Tarjetas:** posición de inicio, comando, salida y fin; texto del comando, carpeta, rama, hora de inicio, duración y código. Deben seguir a sus líneas al cambiar el ancho, desplazarse la pantalla, borrar líneas o descartar historial.
- **Disposición:** el motor calcula qué se ve y dónde, y las dos interfaces solo dibujan. Recibe el alto del panel, el de la celda y los márgenes. Devuelve los marcos, las cabeceras y las filas visibles, cada una con su posición vertical y su primera y última columna. La misma pieza traduce un punto del panel a una celda, y al revés.
- **Desplazamiento:** en píxeles desde el final, porque ya no todas las filas están pegadas. Si llega salida mientras el usuario mira más arriba, lo que ve no se mueve.
- **Al final del todo:** la última fila queda pegada al borde inferior; las cabeceras y separaciones empujan hacia arriba lo más antiguo. Si la pantalla tiene poco contenido, se alinea arriba y no enseña el historial. Así `clear` deja el panel limpio, y un programa que use todas las filas se ve entero.
- El coste de dibujar no debe crecer con el tamaño del historial.

### Interfaces

macOS (`Renderer`, `TerminalView`) y Linux (`draw`, `view`) dejan de calcular filas y piden la disposición al motor. Afecta a dibujo, cursor, ratón, enlaces, selección, rueda, barra de posición, búsqueda y ventana de métodos de entrada. En la vista clásica la disposición devuelve filas pegadas: hay un solo camino de dibujo.

Colores: los del tema activo; rojo de la paleta para los fallos y color del cursor para el acento. Los lectores de pantalla reciben la cabecera de cada tarjeta junto a su texto.

## Pruebas

- **Motor:** marcas válidas, repetidas, incompletas y sin clave; cambio de ancho; historial descartado; `clear`; prompts de varias líneas; ida y vuelta entre punto y celda; entrada aleatoria con marcas.
- **Shells reales en un PTY:** zsh, bash y fish con comando correcto, fallido, interrumpido, vacío y de varias líneas. Se comprueba también que cargan los archivos del usuario y no los modifican.
- **Prompts:** oh-my-zsh con agnoster y robbyrussell; prompts de varias líneas, con parte derecha, que se acortan al ejecutar y con modo vi, imitados con scripts propios. Powerlevel10k, Starship y otros no se prueban en esta versión, y el README lo dirá.
- **Las dos apps:** los estados, las acciones, la selección entre tarjetas, la búsqueda, vim y el cambio a vista clásica, con eventos de teclado y ratón y capturas.
- **Regresión:** pasan todas las pruebas actuales con las dos vistas donde tenga sentido.
- **Velocidad:** la salida masiva no empeora más de un 5 % y preparar un fotograma en Mac se queda por debajo de 0,05 ms (hoy, 0,014).

**Descarga pendiente de permiso:** los paquetes `zsh` y `fish` de Debian, solo dentro del contenedor de pruebas `antterm-dev`. Se pedirá al llegar a esas pruebas. Sin ella, fish sale con la vista clásica y zsh solo se prueba en Mac.

## Orden de trabajo

1. Marcas, scripts de arranque y tarjetas en el motor.
2. Disposición en el motor, con las dos apps pasando por ella en vista clásica, sin cambios visibles.
3. Tarjetas en macOS.
4. Tarjetas en Linux.
5. Configuración de ejemplo y README.

## A criterio de quien lo construya

La estructura interna que sigue a las líneas, el formato exacto de los campos en las marcas, los márgenes y radios, la forma de los botones y cómo repartir la disposición por la interfaz de C.
