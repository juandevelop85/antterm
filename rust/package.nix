# Paquete Nix de antTerm para Linux. Se usa con `callPackage`; ver flake.nix.
{ lib
, rustPlatform
, pkg-config
, wrapGAppsHook4
, gtk4
, gitMinimal
}:

rustPlatform.buildRustPackage {
  pname = "antterm";
  version = (lib.importTOML ./Cargo.toml).workspace.package.version;

  # Solo lo que influye en el binario.
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./core ./linux ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ pkg-config wrapGAppsHook4 ];
  buildInputs = [ gtk4 ];

  # Las pruebas usan programas en rutas de Debian y macOS (/usr/bin/vim…): se ejecutan con
  # Tools/test-linux.sh. El paquete ya construido se prueba con Tools/test-nix.sh.
  doCheck = false;

  postInstall = ''
    install -Dm644 linux/data/dev.antterm.app.desktop -t $out/share/applications
    install -Dm644 linux/data/dev.antterm.app.svg -t $out/share/icons/hicolor/scalable/apps
  '';

  # El panel necesita git; al final del PATH, para que gane el que tengas instalado.
  preFixup = ''
    gappsWrapperArgs+=(--suffix PATH : ${lib.makeBinPath [ gitMinimal ]})
  '';

  meta = {
    description = "Terminal con panel Git (GTK 4)";
    mainProgram = "antterm";
    platforms = lib.platforms.linux;
  };
}
