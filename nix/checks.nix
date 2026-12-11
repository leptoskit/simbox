{
  stdenv,
  cargo,
  rustc,
  rustPlatform,
  clippy,
  rustfmt,
  src,
  cargoDeps,
}:

{
  fmt = stdenv.mkDerivation {
    name = "simbox-fmt";
    inherit src;

    nativeBuildInputs = [
      cargo
      rustfmt
    ];

    buildPhase = ''
      runHook preBuild
      export CARGO_HOME="$TMPDIR/cargo-home"
      cargo fmt --check
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      touch $out
      runHook postInstall
    '';
  };

  clippy = stdenv.mkDerivation {
    name = "simbox-clippy";
    inherit src cargoDeps;

    nativeBuildInputs = [
      cargo
      rustc
      clippy
      rustPlatform.cargoSetupHook
    ];

    buildPhase = ''
      runHook preBuild
      export CARGO_HOME="$TMPDIR/cargo-home"
      cargo clippy --frozen --all-targets -- -D warnings
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      touch $out
      runHook postInstall
    '';
  };
}
