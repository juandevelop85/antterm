# Opciones comunes. SwiftPM con solo Command Line Tools necesita el motor nativo.
FLAGS=(--build-system native --disable-automatic-resolution)
limit() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV or die' "$s" "$@"; }
