{
  lib,
  rustPlatform,
  fetchFromGitHub,
  fetchurl,
  boost,
  cmake,
  pkg-config,
  makeWrapper,
  SDL2,
  openal,
  libglvnd,
  mesa,
}:

let
  rev = "ca1de89c578e79746f33c1332e28efd106c334ba";
  dynarmic = fetchFromGitHub {
    owner = "touchHLE";
    repo = "dynarmic";
    rev = "e0f6bd9d0b48ed6e536672c0c9abbe87961be861";
    hash = "sha256-wOBfrXaDzzupcta/ho6DJs874JhmEqo7wfWgd7rOqK4=";
  };
  stb = fetchFromGitHub {
    owner = "nothings";
    repo = "stb";
    rev = "9f1776a36d2a3d63c52f705c3a84b372cfed4340";
    hash = "sha256-yGdDIX02LzvKp+6+vuoJaODog06HCnNT7VXEZ8f4bu4=";
  };
  gpl3 = fetchurl {
    url = "https://www.gnu.org/licenses/gpl-3.0.txt";
    hash = "sha256-OXLcl0T2SZ8Pmy2/dmlvKuetivmyPd5m1q+Gyd+zaYY=";
  };
in
rustPlatform.buildRustPackage {
  pname = "touchHLE";
  version = "0.3.0-unstable-${builtins.substring 0 7 rev}";

  src = fetchFromGitHub {
    owner = "touchHLE";
    repo = "touchHLE";
    inherit rev;
    hash = "sha256-Woeb9hFBfH8NTCuP+MjDuid43/Qt5ZgNiJHX5ttHhqo=";
  };

  cargoHash = "sha256-QXiFMHT+qg2XNZ07eXnGH9kkCyfxgAKsOG90GB6oc2I=";
  buildNoDefaultFeatures = true;
  cargoBuildFlags = [
    "--bin"
    "touchHLE"
  ];

  nativeBuildInputs = [
    cmake
    pkg-config
    makeWrapper
  ];
  buildInputs = [
    boost
    SDL2
    openal
  ];
  strictDeps = true;

  # Cargo drives the Dynarmic CMake build from its build script.
  dontUseCmakeConfigure = true;
  postPatch = ''
    cp -R ${dynarmic}/. vendor/dynarmic/
    cp -R ${stb}/. vendor/stb/
    rm -r touchHLE_dylibs
  '';

  # Run the end-to-end capture against Simbox's source fixture instead.
  doCheck = false;

  postInstall = ''
    resources="$out/share/touchHLE"
    licenses="$out/share/licenses/touchHLE"
    install -Dm644 touchHLE_default_options.txt "$resources/touchHLE_default_options.txt"
    install -Dm644 -t "$resources/touchHLE_fonts" touchHLE_fonts/*.{ttf,otf} \
      touchHLE_fonts/LICENSE.* touchHLE_fonts/README.md
    install -Dm644 LICENSE "$licenses/MPL-2.0.txt"
    install -Dm644 ${gpl3} "$licenses/GPL-3.0.txt"
    {
      printf '%s\n\n' 'Source: https://github.com/touchHLE/touchHLE/tree/${rev}'
      "$out/bin/touchHLE" --copyright 2>&1
    } > "$licenses/NOTICE"

    # SDL loads EGL at runtime. Select Nix Mesa even on hosts without a NixOS driver setup.
    wrapProgram "$out/bin/touchHLE" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [ libglvnd ]}" \
      --set __EGL_VENDOR_LIBRARY_FILENAMES "${mesa}/share/glvnd/egl_vendor.d/50_mesa.json" \
      --set LIBGL_DRIVERS_PATH "${mesa}/lib/dri"
  '';

  meta = {
    description = "High-level emulator for early iOS apps";
    homepage = "https://touchhle.org/";
    license = lib.licenses.gpl3Plus;
    mainProgram = "touchHLE";
    platforms = [ "x86_64-linux" ];
  };
}
