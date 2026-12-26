#!/bin/sh
# Dentro del contenedor de Nix: construye el paquete y prueba el resultado en un escritorio virtual.
# Usa el nixpkgs incluido en la imagen, no el de flake.lock.
set -e
out=${1:-/tmp/salida}; mkdir -p "$out/interna" "$out/entrada"
# En la imagen puede ser un enlace roto; las pruebas entran en esa carpeta.
[ -d /usr/share ] && [ ! -L /usr/share ] || { rm -f /usr/share; mkdir -p /usr/share; }
n=path:$(nix-instantiate --find-file nixpkgs)
nix build -L --no-write-lock-file --override-input nixpkgs "$n" path:/src/rust --out-link /nix/antterm-result
nix eval --raw --no-write-lock-file --override-input nixpkgs "$n" path:/src/rust#packages.x86_64-linux.default.drvPath > /dev/null
echo "✓ el paquete se construye y también se evalúa para x86_64"
export FONTCONFIG_FILE=$(nix-build --no-out-link -E 'with import <nixpkgs> {}; makeFontsConf { fontDirectories = [ dejavu_fonts ]; }')
# La prueba interna va sin los alias de fontconfig (la app debe encontrar sola una letra
# monoespaciada); la de teclado y ratón, con ellos, como en NixOS.
conf=$(nix-build --no-out-link -E 'with import <nixpkgs> {}; fontconfig.out')/etc/fonts/conf.d
nix eval --raw --impure --expr "builtins.replaceStrings [ \"</fontconfig>\" ] [ \"<include>$conf</include></fontconfig>\" ] (builtins.readFile $FONTCONFIG_FILE)" > /tmp/fonts.conf
exec nix-shell -p bashInteractive sway-unwrapped wtype grim vim less python3 git procps ncurses --run "
cd /src
bash linux/desktop.sh timeout 240 /nix/antterm-result/bin/antterm --smoke-test $out/interna > /tmp/1.log 2>&1 & a=\$!
FONTCONFIG_FILE=/tmp/fonts.conf bash linux/desktop.sh timeout 240 python3 linux/input-test.py /nix/antterm-result/bin/antterm $out/entrada > /tmp/2.log 2>&1 & b=\$!
FONTCONFIG_FILE=/tmp/fonts.conf bash linux/desktop.sh timeout 240 python3 linux/input-test.py /nix/antterm-result/bin/antterm $out/entrada pestanas > /tmp/3.log 2>&1 & c=\$!
bad=0; wait \$a || bad=1; wait \$b || bad=1; wait \$c || bad=1; cat /tmp/1.log /tmp/2.log /tmp/3.log; exit \$bad"
