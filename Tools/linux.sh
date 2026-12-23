#!/bin/bash
# Ejecuta un comando en el entorno Linux de desarrollo (Podman), con la carpeta del proyecto en solo lectura.
# Uso: Tools/linux.sh cargo test        Compila en un volumen propio; no toca otros contenedores.
set -euo pipefail
cd "$(dirname "$0")/.."
PODMAN=$(command -v podman || echo /opt/podman/bin/podman)
"$PODMAN" image exists antterm-dev || "$PODMAN" build -t antterm-dev -f linux/Containerfile linux
exec "$PODMAN" run --rm --init --cpus 4 --memory 4g -v "$PWD":/src:ro ${ANT_OUT:+-v "$ANT_OUT":/salida} \
  -v antterm-target:/target -v antterm-cargo:/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/target -e LANG=C.UTF-8 -w /src/rust antterm-dev "$@"
