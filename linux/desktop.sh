#!/bin/bash
# Dentro del contenedor: ejecuta un comando en un escritorio Wayland virtual (sway sin pantalla).
# Cada llamada usa su propia carpeta, así que varias pueden ir a la vez.
base=$(mktemp -d)
export XDG_RUNTIME_DIR=$base/run HOME=$base/home XDG_CACHE_HOME=$base/home/.cache WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman XDG_SESSION_TYPE=wayland SHELL=$(command -v bash)
mkdir -p "$XDG_RUNTIME_DIR" "$HOME"; chmod 700 "$XDG_RUNTIME_DIR"
printf 'output HEADLESS-1 resolution 1280x800 scale %s\ndefault_border none\nxwayland disable\n' "${ANT_SCALE:-1}" > "$base/conf"
sway -c "$base/conf" > "$base/log" 2>&1 &
sway=$!
for _ in $(seq 50); do s=$(ls "$XDG_RUNTIME_DIR" | grep -E '^wayland-[0-9]+$' | head -1); [ -n "$s" ] && break; sleep 0.1; done
[ -n "$s" ] || { cat "$base/log"; exit 1; }
export WAYLAND_DISPLAY=$s
"$@"; code=$?
kill $sway; exit $code
