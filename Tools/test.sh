#!/bin/bash
# Pruebas del motor (Rust) y de la app a través de él (Swift).
# Con argumentos solo ejecuta `swift test` con ellos (p. ej. --filter PTYTests).
set -euo pipefail
cd "$(dirname "$0")/.."
source Tools/env.sh
engine
if [[ $# == 0 ]]; then engine_tests; fi
FW=/Library/Developer/CommandLineTools/Library/Developer/Frameworks
LIB=/Library/Developer/CommandLineTools/Library/Developer/usr/lib
if [[ "$(xcode-select -p)" == *CommandLineTools* && -d $FW/Testing.framework ]]; then
  # Con Xcode completo no hace falta; con Command Line Tools hay que dar las rutas.
  FLAGS+=(-Xswiftc -F -Xswiftc $FW -Xlinker -F -Xlinker $FW
          -Xlinker -rpath -Xlinker $FW -Xlinker -rpath -Xlinker $LIB)
fi
limit "${ANT_TIMEOUT:-300}" swift test "${FLAGS[@]}" --scratch-path .build/tests "$@"
