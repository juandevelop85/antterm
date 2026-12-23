#!/bin/bash
# Se ejecuta dentro del contenedor: copia el código (montado en solo lectura) y lanza cargo.
set -e
mkdir -p /tmp/r && cp -r /src/rust/. /tmp/r && cd /tmp/r
exec "$@"
