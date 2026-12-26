#!/bin/bash
# Dentro del contenedor, a la vez: pruebas del motor (las del shell, con bash y después con zsh y fish), prueba interna de la app (a escala 1 y 1,25) y prueba con teclado y ratón (las pestañas, aparte).
out=${1:-/tmp/salida}; mkdir -p "$out/interna" "$out/interna-125" "$out/entrada" /tmp/r && cp -r /src/rust/. /tmp/r && cd /tmp/r
cargo build --locked -p antterm && cargo test --locked -p antterm-core --no-run || exit 1
app=${CARGO_TARGET_DIR:-target}/debug/antterm
tests=$(cargo test --locked -p antterm-core --no-run --message-format=json 2> /dev/null | grep -o '"executable":"[^"]*"' | tail -1 | cut -d'"' -f4)
useradd -m -s /usr/bin/zsh con-zsh && useradd -m -s /usr/bin/fish con-fish || exit 1
shells() {
  cargo test --locked -p antterm-core || return
  # Entran con otro shell: el motor lo busca en la cuenta del usuario.
  echo "— Con zsh"; runuser -u con-zsh -- "$tests" tests::shell --include-ignored --skip shell::bash --skip shell::fish || return
  echo "— Con fish"; runuser -u con-fish -- "$tests" tests::shell --include-ignored --skip shell::bash --skip shell::zsh
}
shells > /tmp/1.log 2>&1 & a=$!
/src/linux/desktop.sh timeout 240 "$app" --smoke-test "$out/interna" > /tmp/2.log 2>&1 & b=$!
/src/linux/desktop.sh timeout 240 /src/linux/input-test.py "$app" "$out/entrada" > /tmp/3.log 2>&1 & c=$!
ANT_SCALE=1.25 /src/linux/desktop.sh timeout 240 "$app" --smoke-test "$out/interna-125" > /tmp/4.log 2>&1 & d=$!
/src/linux/desktop.sh timeout 240 /src/linux/input-test.py "$app" "$out/entrada" pestanas > /tmp/5.log 2>&1 & e=$!
bad=0; for p in $a $b $c $d $e; do wait $p || bad=1; done
cat /tmp/[12345].log; exit $bad
