{
  lib,
  stdenv,
  writeShellApplication,
  makeWrapper,
  pkg-config,
  simbox,
  unicorn,
  cairo,
  fontconfig,
  dejavu_fonts,
}:

let
  platforms = [
    "aarch64-linux"
    "x86_64-linux"
  ];

  # The linked program includes Unicorn's GPL-covered engine. See the
  # installed notices for the terms of the original sources and fonts.
  license = unicorn.meta.license;
  fonts = dejavu_fonts.full-ttf;
  provider = stdenv.mkDerivation {
    pname = "simbox-arm64-ui";
    inherit (simbox) version;

    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../providers/arm64-ui
        ../LICENSE-MIT
        ../LICENSE-UNLICENSE
      ];
    };

    strictDeps = true;
    nativeBuildInputs = [
      fontconfig
      makeWrapper
      pkg-config
    ];
    buildInputs = [
      unicorn
      cairo
    ];

    buildPhase = ''
      runHook preBuild
      make -C providers/arm64-ui
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      install -Dm755 providers/arm64-ui/simbox-arm64-ui "$out/bin/simbox-arm64-ui"

      data="$out/share/simbox-arm64-ui"
      install -Dm444 -t "$data/fonts" \
        ${fonts}/share/fonts/truetype/DejaVuSans{,-Bold}.ttf
      mkdir -p "$data/cache"
      cat > "$data/fonts.conf" <<EOF
      <?xml version="1.0"?>
      <!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
      <fontconfig>
        <dir>$data/fonts</dir>
        <cachedir>$data/cache</cachedir>
      </fontconfig>
      EOF
      # Nix normalizes directory mtimes when it registers the output.
      touch -d @1 "$data/fonts"
      FONTCONFIG_FILE="$data/fonts.conf" fc-cache
      wrapProgram "$out/bin/simbox-arm64-ui" \
        --set FONTCONFIG_FILE "$data/fonts.conf" \
        --set FONTCONFIG_PATH "$data" \
        --unset FONTCONFIG_SYSROOT

      notices="$out/share/licenses/simbox-arm64-ui"
      install -Dm444 -t "$notices/Simbox" LICENSE-MIT LICENSE-UNLICENSE
      install -Dm444 -t "$notices/Unicorn" \
        ${unicorn.src}/COPYING ${unicorn.src}/COPYING.LGPL2 ${unicorn.src}/COPYING_GLIB
      install -Dm444 -t "$notices/Unicorn/QEMU" \
        ${unicorn.src}/qemu/COPYING ${unicorn.src}/qemu/COPYING.LIB ${unicorn.src}/qemu/LICENSE
      mkdir -p "$notices/Cairo" "$notices/Fontconfig"
      tar -xJf ${cairo.src} --strip-components=1 -C "$notices/Cairo" \
        cairo-${cairo.version}/COPYING cairo-${cairo.version}/COPYING-LGPL-2.1 cairo-${cairo.version}/COPYING-MPL-1.1
      tar -xJf ${fontconfig.src} --strip-components=1 -C "$notices/Fontconfig" \
        fontconfig-${fontconfig.version}/COPYING
      install -Dm444 ${fonts.src}/LICENSE "$notices/DejaVu/LICENSE"
      runHook postInstall
    '';

    meta = {
      description = "Unicorn and Cairo provider for Simbox's ARM64 simulator renderer";
      mainProgram = "simbox-arm64-ui";
      inherit license platforms;
    };
  };
in
writeShellApplication {
  name = "simbox";
  passthru = { inherit provider; };

  text = ''
    case "''${1-}" in
      render|test) export PATH="${lib.makeBinPath [ provider ]}''${PATH:+:$PATH}" ;;
    esac
    exec ${lib.getExe simbox} "$@"
  '';

  meta = {
    description = "Simbox with the optional ARM64 simulator renderer";
    mainProgram = "simbox";
    inherit license platforms;
  };
}
