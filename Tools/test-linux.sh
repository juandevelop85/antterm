#!/bin/bash
# Todas las pruebas de Linux, desde macOS o Linux con Podman. Las capturas quedan en build/pruebas-linux.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build/pruebas-linux
ANT_OUT="$PWD/build/pruebas-linux" exec Tools/linux.sh /src/linux/test.sh /salida
