# Pestañas: fijar, colorear, renombrar y colocar en vertical

Estado: aprobado en conversación · 2026-12-24. Lo marcado con «(propuesta)» se decidió al escribirlo.

## Intención

Reconocer de un vistazo cada proyecto abierto y tener siempre a mano los habituales. (Motivo supuesto por Claude; el usuario no lo corrigió.)

**Objetivos:** fijar, colorear y renombrar pestañas; barra arriba, a la izquierda o a la derecha; elegirlo en la configuración; lo mismo en macOS y Linux.

**Fuera de esta versión:** ventana de preferencias, sacar una pestaña a otra ventana, grupos de pestañas, recuperar programas en marcha, divisiones o pestañas sin fijar.

**Sería un fracaso si** se pierde una pestaña fijada sin que el usuario la cierre, si se estropea su archivo de configuración o si cambian los atajos actuales.

## Enfoques

| Enfoque | A cambio | Resultado |
|---|---|---|
| **Barra propia en las dos apps** | En Mac se dejan las pestañas del sistema y, con ellas, arrastrarlas fuera de la ventana | **Aprobado** |
| Pestañas del sistema en Mac y barra propia solo en vertical | Dos comportamientos que mantener en Mac | Descartado |
| Pestañas del sistema con adornos | No permiten la posición vertical | Descartado: no cumple lo pedido |

Al cerrar la app, el usuario eligió **recordar las fijadas** en vez de que duren solo la sesión.

## Qué ve el usuario

```text
┌ FIJADAS ─────────┬───────────────────────┬─────────┐
│ ▌📌 antOs        │                       │         │
│ ▌📌 servidor     │       terminal        │   Git   │
├──────────────────┤                       │         │
│ ▌ antTerm      × │                       │         │
│   ~/descargas  × │                       │         │
│ + Nueva pestaña  │                       │         │
└──────────────────┴───────────────────────┴─────────┘
```

- **Fijar:** las fijadas van primero, con una chincheta en lugar del botón de cerrar. Cerrarlas pide confirmación siempre, aunque `confirm-close-surface` sea `false`.
- **Color:** rojo, naranja, amarillo, verde, cian, azul, morado, gris o ninguno, como franja lateral (inferior en la barra de arriba). Salen de la paleta del tema y cambian con él.
- **Nombre:** doble clic para editar; Intro o perder el foco guarda, Escape cancela. Vacío recupera el título automático. El nombre también se usa como título de la ventana.
- **Clic derecho:** Renombrar, Color, Fijar o Soltar, Cerrar. Las mismas acciones están en el menú de la app.
- **Reordenar:** arrastrando. Una fijada no pasa de su zona y una normal no entra en ella.
- **Pestaña nueva:** detrás de la actual, y siempre después de las fijadas.
- **Posición:** `tab-position = top | left | right`, `top` por defecto. El menú Visualización la cambia al momento y solo escribe esa línea en la configuración.
- **Ancho:** `tab-bar-width`, 200 por defecto, de 120 a 400. Arrastrar el borde lo cambia en esa ventana, sin guardarlo.
- **A la derecha:** pestañas en el borde de la ventana y Git junto al terminal.
- **Cuándo se ve la barra (propuesta):** en vertical, siempre. Arriba, con dos o más pestañas, o si la única tiene nombre o color, está fijada o se está renombrando.

## Recordar las fijadas

- Se guardan nombre, color, carpeta y orden en `~/.local/state/antterm/tabs` (o `$XDG_STATE_HOME/antterm/tabs`), legible solo por el usuario. Se actualiza con cada cambio, no solo al salir.
- Al abrir antTerm vuelven con un shell nuevo en su carpeta, en la primera ventana, junto a la pestaña normal de siempre, que queda activa (propuesta). Si la carpeta ya no existe, se abre en la personal.
- Una fijada con divisiones vuelve con un solo panel, en la carpeta del que estaba activo (propuesta).
- **Se olvida** al soltarla, cerrar la pestaña o terminar su shell con `exit`.
- **No se olvida** al cerrar la ventana o salir de la app. Si queda la app abierta sin ventanas, la siguiente ventana las recupera (propuesta).

## Errores

- Configuración de solo lectura (habitual en NixOS): la posición cambia en esta sesión y se avisa de que no se guardó.
- Si la configuración es un enlace simbólico, se escribe en su destino y el enlace se conserva.
- Las líneas dañadas del archivo de estado se ignoran.
- Si una fijada no se puede abrir, se avisa y sigue guardada.

## A cargo de quien lo construya

Medidas, tipografía y animaciones de la barra, dentro del estilo actual. Accesibilidad mínima: cada pestaña y botón con nombre para el lector de pantalla, y estado seleccionado visible sin depender del color.
