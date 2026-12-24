#!/bin/bash
# Dentro del contenedor, a la vez: pruebas del motor, prueba interna de la app (a escala 1 y 1,25) y prueba con teclado y ratón.
out=${1:-/tmp/salida}; mkdir -p "$out/interna" "$out/interna-125" "$out/entrada" /tmp/r && cp -r /src/rust/. /tmp/r && cd /tmp/r
cargo build --locked -p antterm && cargo test --locked -p antterm-core --no-run || exit 1
app=${CARGO_TARGET_DIR:-target}/debug/antterm
cargo test --locked -p antterm-core > /tmp/1.log 2>&1 & a=$!
/src/linux/desktop.sh timeout 240 "$app" --smoke-test "$out/interna" > /tmp/2.log 2>&1 & b=$!
/src/linux/desktop.sh timeout 240 /src/linux/input-test.py "$app" "$out/entrada" > /tmp/3.log 2>&1 & c=$!
ANT_SCALE=1.25 /src/linux/desktop.sh timeout 240 "$app" --smoke-test "$out/interna-125" > /tmp/4.log 2>&1 & d=$!
bad=0; for p in $a $b $c $d; do wait $p || bad=1; done
cat /tmp/[1234].log; exit $bad
