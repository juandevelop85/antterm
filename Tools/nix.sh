#!/bin/bash
# Ejecuta un comando en un contenedor de Nix (Podman), con el proyecto en solo lectura en /src.
# El almacén de Nix se conserva en el volumen antterm-nix. ANT_OUT=<carpeta> se monta en /salida.
set -euo pipefail
cd "$(dirname "$0")/.."
PODMAN=$(command -v podman || echo /opt/podman/bin/podman)
exec "$PODMAN" run --rm --init --cpus 4 --memory 4g -v "$PWD":/src:ro ${ANT_OUT:+-v "$ANT_OUT":/salida} \
  -v antterm-nix:/nix -e NIX_CONFIG="extra-experimental-features = nix-command flakes" -w /src docker.io/nixos/nix "$@"
