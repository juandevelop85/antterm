# Opciones comunes. SwiftPM con solo Command Line Tools necesita el motor nativo.
FLAGS=(--build-system native --disable-automatic-resolution)
limit() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV or die' "$s" "$@"; }
# Compila el motor en Rust sin acceder a la red. Desde la raíz del proyecto.
engine() {
  local cargo lib=.build/rust/release/libantterm_ffi.a mark=.build/rust/enlazado
  cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
  [[ -x $cargo ]] || { echo "Hace falta Rust (cargo) para compilar el motor: https://rustup.rs" >&2; return 1; }
  CARGO_TARGET_DIR=$PWD/.build/rust MACOSX_DEPLOYMENT_TARGET=14.0 \
    limit 300 "$cargo" build --release --locked --offline --manifest-path rust/ffi/Cargo.toml || {
    echo "Si falta la dependencia libc, descárgala una vez: cargo fetch --locked --manifest-path rust/ffi/Cargo.toml" >&2; return 1; }
  # SwiftPM no vigila la biblioteca: si cambió, se quitan los ejecutables para que los enlace de nuevo.
  if ! cmp -s "$lib" "$mark"; then rm -rf .build/release/antTerm .build/tests/debug/antTermPackageTests.xctest; cp "$lib" "$mark"; fi
}
# Pruebas propias del motor. Se copian aparte porque su espacio de trabajo incluye la interfaz GTK, que aquí no se descarga.
engine_tests() {
  local cargo dir=.build/motor
  cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
  rm -rf "$dir"; mkdir -p "$dir"; cp -R rust/core "$dir/"; sed 's/, "linux"//' rust/Cargo.toml > "$dir/Cargo.toml"
  CARGO_TARGET_DIR=$PWD/.build/rust limit 200 "$cargo" test --offline --quiet --manifest-path "$dir/Cargo.toml"
}
