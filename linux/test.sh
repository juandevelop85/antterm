#!/bin/bash
# Dentro del contenedor: pruebas del motor, prueba interna de la app y prueba con teclado y ratón, a la vez.
out=${1:-/tmp/salida}; mkdir -p "$out/interna" "$out/entrada" /tmp/r && cp -r /src/rust/. /tmp/r && cd /tmp/r
cargo build --locked -p antterm && cargo test --locked -p antterm-core --no-run || exit 1
app=${CARGO_TARGET_DIR:-target}/debug/antterm
cargo test --locked -p antterm-core > /tmp/1.log 2>&1 & a=$!
/src/linux/desktop.sh timeout 90 "$app" --smoke-test "$out/interna" > /tmp/2.log 2>&1 & b=$!
/src/linux/desktop.sh timeout 90 /src/linux/input-test.py "$app" "$out/entrada" > /tmp/3.log 2>&1 & c=$!
bad=0; for p in $a $b $c; do wait $p || bad=1; done
cat /tmp/[123].log; exit $bad
