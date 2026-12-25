#!/bin/bash
# Compila en modo release y monta build/antTerm.app (firma ad hoc local).
set -euo pipefail
cd "$(dirname "$0")/.."
source Tools/env.sh
engine
limit 600 swift build "${FLAGS[@]}" -c release --product antTerm
if [[ ! -f Resources/antTerm.icns ]]; then
  T=.build/icon; mkdir -p $T/antTerm.iconset
  swiftc Tools/make_icon.swift -o $T/make_icon
  limit 60 $T/make_icon $T/antTerm.iconset
  iconutil -c icns $T/antTerm.iconset -o Resources/antTerm.icns
fi
APP=.build/bundle/antTerm.app
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp .build/release/antTerm "$APP/Contents/MacOS/"
cp Resources/Info.plist "$APP/Contents/"
cp Resources/antTerm.icns Resources/config.example "$APP/Contents/Resources/"
codesign --force --sign - "$APP"
# Aparta el paquete anterior en vez de borrarlo: una instancia abierta sigue funcionando.
mkdir -p build
if [[ -d build/antTerm.app ]]; then
  OLD=.build/anterior-$(date +%s); mkdir -p "$OLD"; mv build/antTerm.app "$OLD/"
fi
mv "$APP" build/
echo "Listo: build/antTerm.app"
