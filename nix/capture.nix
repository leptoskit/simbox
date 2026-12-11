{
  lib,
  writeShellApplication,
  writeShellScriptBin,
  simbox,
  touchHLE,
  xvfb,
  xdotool,
  imagemagick,
}:

let
  # Keep the display available between the short-lived discovery and input clients.
  captureXvfb = writeShellScriptBin "Xvfb" ''
    exec ${lib.getExe' xvfb "Xvfb"} -noreset "$@"
  '';
in
writeShellApplication {
  name = "simbox";
  runtimeInputs = [
    captureXvfb
    xdotool
    imagemagick
  ];

  text = ''
    if [[ "''${1-}" == capture ]]; then
      shift
      exec ${lib.getExe simbox} capture \
        --touchhle ${lib.getExe touchHLE} \
        --resources ${touchHLE}/share/touchHLE "$@"
    fi
    exec ${lib.getExe simbox} "$@"
  '';
}
