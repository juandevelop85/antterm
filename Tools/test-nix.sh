#!/bin/bash
# Construye y prueba el paquete Nix con Podman. Las capturas quedan en build/pruebas-nix.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build/pruebas-nix
ANT_OUT="$PWD/build/pruebas-nix" exec Tools/nix.sh sh /src/linux/test-nix.sh /salida
