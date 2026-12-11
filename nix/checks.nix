{
  stdenv,
  cargo,
  rustc,
  clippy,
  rustfmt,
  src,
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
    inherit src;

    nativeBuildInputs = [
      cargo
      rustc
      clippy
    ];

    buildPhase = ''
      runHook preBuild
      export CARGO_HOME="$TMPDIR/cargo-home"
      export CARGO_NET_OFFLINE=true
      cargo clippy --all-targets -- -D warnings
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      touch $out
      runHook postInstall
    '';
  };
}
