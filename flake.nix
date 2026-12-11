{
  description = "simbox: a bounded arm64 Mach-O instruction interpreter";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems f;
      packageFor =
        system: nixpkgs.legacyPackages.${system}.callPackage ./nix/default.nix { };
    in
    {
      packages = forAllSystems (
        system:
        let
          simbox = packageFor system;
        in
        {
          default = simbox;
          inherit simbox;
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          simbox = packageFor system;
          extra = pkgs.callPackage ./nix/checks.nix { inherit (simbox) src cargoDeps; };
        in
        {
          inherit simbox;
          inherit (extra) clippy fmt;
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              clang
              clippy
              lld
              llvm
              rustc
              rustfmt
            ];
          };
        }
      );
    };
}
