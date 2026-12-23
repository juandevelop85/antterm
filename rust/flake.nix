{
  description = "antTerm — terminal con panel Git";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      paraCada = nixpkgs.lib.genAttrs [ "aarch64-linux" "x86_64-linux" ];
    in
    {
      packages = paraCada (s: rec {
        antterm = nixpkgs.legacyPackages.${s}.callPackage ./package.nix { };
        default = antterm;
      });
      # Para otro flake (p. ej. antOS): añade `pkgs.antterm`.
      overlays.default = final: _prev: { antterm = final.callPackage ./package.nix { }; };
    };
}
