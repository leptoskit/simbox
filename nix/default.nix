{ lib, rustPlatform }:

let
  cargo = builtins.fromTOML (builtins.readFile ../Cargo.toml);
in
rustPlatform.buildRustPackage {
  pname = "simbox";
  inherit (cargo.package) version;

  src = lib.cleanSourceWith {
    src = ../.;
    filter =
      path: _type:
      let
        name = baseNameOf (toString path);
      in
      name != ".git" && name != ".direnv" && name != "result" && name != "target";
  };

  cargoLock.lockFile = ../Cargo.lock;

  strictDeps = true;

  meta = {
    description = "A bounded interpreter for a tiny arm64 Mach-O instruction subset";
    license = with lib.licenses; [
      mit
      unlicense
    ];
    mainProgram = "simbox";
    platforms = lib.platforms.linux;
  };
}
