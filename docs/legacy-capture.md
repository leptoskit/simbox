# Legacy iOS window capture

`simbox capture` runs an extracted ARMv7 `.app` through
[touchHLE](https://github.com/touchHLE/touchHLE) on Linux. It creates an Xvfb
display for each run, with a per-run X authority cookie and TCP disabled.
It finds a visible window using the touchHLE process ID and expected dimensions,
sends mouse input in window coordinates, and captures the window to a PNG.

## Signal screenshots

These captures show the same guest app before and after a tap at `160,232`.
An outside tap left each initial frame unchanged. A second tap on the button
restored the original frame on both screen sizes.

| Portrait window | Before input | After tapping the button |
| --- | --- | --- |
| Phone, 320 × 480 | ![Blue phone screen with Turn signal on](https://github.com/user-attachments/assets/7393f1d1-c2cb-4e94-a673-e3645b9692c2) | ![Green phone screen with Turn signal off](https://github.com/user-attachments/assets/b7233b66-442d-4360-99c9-59dcec76f3f8) |
| Tablet, 768 × 1024 | ![Blue tablet screen with Turn signal on](https://github.com/user-attachments/assets/23d8e305-a737-4a64-b714-aa7f0e7c7ceb) | ![Green tablet screen with Turn signal off](https://github.com/user-attachments/assets/80ad9cfc-e376-4c2f-9ca9-f83e24b842a6) |

## Capture with Nix on x86-64 Linux

Run this from a checkout with flakes enabled.

```sh
nix run .#simbox-capture -- capture \
  --device ipad --tap 160,232 --tap 160,232 --output restored.png /path/to/Example.app
```

The optional package supplies Xvfb, xdotool, ImageMagick, software Mesa and a
touchHLE build from [the pinned upstream revision](https://github.com/touchHLE/touchHLE/commit/ca1de89c578e79746f33c1332e28efd106c334ba).
It supplies touchHLE's default options and its Liberation and Noto fonts.
The font notices live beside the fonts under `share/touchHLE/touchHLE_fonts`
in the touchHLE store path, with runtime notices under
`share/licenses/touchHLE`. The package excludes the upstream prebuilt guest
dylibs and Apple/Xcode data. Apps that require additional guest libraries are
outside the bundled setup. You can supply your own runtime or resource
directory with `--touchhle` and `--resources`.

The default Nix package provides the core Simbox CLI. Use the manual setup for
that package, for a Cargo build, or for other Linux architectures.

## Manual setup

- A Linux touchHLE build with the
  [device family and GLES1-on-GL2 options](https://github.com/touchHLE/touchHLE/blob/trunk/OPTIONS_HELP.txt).
  Landscape also requires touchHLE's `--landscape-left` and `--landscape-right` options.
  Verification used x86-64 Linux with touchHLE at
  [`ca1de89`](https://github.com/touchHLE/touchHLE/commit/ca1de89c578e79746f33c1332e28efd106c334ba).
- `Xvfb` with `-displayfd`, `xdotool` with XTEST support, and ImageMagick's
  `import` executable on `PATH`. The fixture comparison also uses ImageMagick 7's
  `magick`.
- Working SDL2 X11 and software Mesa OpenGL/EGL libraries, plus OpenAL for
  builds that link it dynamically. Capture selects SDL's X11/EGL path, software
  rendering, and the OpenAL null audio driver.
- Pass touchHLE's resource directory using `--resources`. It defaults to the
  calling directory. Simbox links `touchHLE_default_options.txt`,
  `touchHLE_fonts` and `touchHLE_dylibs` from there when present, then launches
  touchHLE in a writable temporary working directory. The runtime uses fresh
  guest data for each capture. Install any resources required by your touchHLE
  build and app separately.
- If the runtime needs libraries outside the host loader's normal search
  paths, pass their absolute directories in a colon-separated
  `--library-path /first/lib:/second/lib`. This sets `LD_LIBRARY_PATH` for
  touchHLE alone. Omit the flag to inherit the environment.
- Use an existing writable directory on a filesystem that supports hard links
  for the PNG. The command publishes the image after a successful capture.
  Existing outputs, including symlinks, are preserved.

```sh
simbox capture --touchhle /path/to/touchHLE --resources /path/to/runtime \
  --device ipad --tap 160,232 --tap 160,232 --output restored.png /path/to/Example.app
```

| Device | Portrait (default) | Landscape left or right |
| --- | --- | --- |
| `iphone` (default) | 320×480 | 480×320 |
| `ipad` | 768×1024 | 1024×768 |

Use `--orientation landscape-left` to start touchHLE with the simulated display
rotated 90° counterclockwise, or `--orientation landscape-right` for clockwise.
Portrait uses touchHLE's existing startup behavior and expects a portrait window.
Simbox captures the actual touchHLE window at the selected size. The app must
support the requested device family and keep a single visible window at those
dimensions. TouchHLE controls app layout and may change the window geometry if
the app requests its own orientation. Signal keeps its portrait layout, so
its button and label appear sideways in both landscape modes.

Tap coordinates start at `0,0` in the top-left corner of the captured window.
Pick coordinates from the rendered landscape frame when using either landscape
mode. Repeated `--tap` flags run in order and only the final frame is saved.
Use `--settle-ms` to adjust the delay after the window appears and after each
tap. The default is 2000 ms. The delay allows the app to render and has no
app-specific readiness signal. The capture deadline defaults to 30 seconds and
can be set to 1–120 seconds using `--timeout`.

Compatibility follows touchHLE's implementation of early iOS APIs. The
bundled source fixture is the verification target. Supply an extracted
`.app` with a UTF-8 path, `Info.plist` and an unencrypted executable
supported by touchHLE. Archive extraction, encrypted apps, modern ARM64
apps, and scaled windows are outside this workflow. Use trusted
apps and runtimes. Display isolation leaves the runtime running with the
user's normal host permissions.

## Build and capture the SDK-free fixture

[Signal](../tests/fixtures/legacy-signal/Signal.m) is a portrait UIKit app with
a single button. The button toggles the background and its label. The
[build script](../tests/fixtures/legacy-signal/build.sh) needs Bash, Clang,
`llvm-objcopy`, and LLVM 13's LLD with the `darwinold` flavor. Set `MACHO_LLD`
to the absolute path to that LLD if it is unavailable as `lld-13` on `PATH`.
For an unpacked linker with additional shared libraries, set
`MACHO_LLD_LIBRARY_PATH` to their absolute directories. The script generates
throwaway linker stubs and emits an app with an ARMv7 executable and
`Info.plist`. It requires no Apple SDK, frameworks, binaries, assets, or
signing.

```sh
work=$(mktemp -d)
app=$(tests/fixtures/legacy-signal/build.sh "$work")
```

Set `runtime` and `resources` to your touchHLE executable and resource
directory for manual verification. If the runtime needs an explicit library
path, set `runtime_library_path`. Build Simbox with `cargo build --bin simbox`.
For packaged verification, run this instead from the repository root.

```sh
package=$(nix build .#simbox-capture --no-link --print-out-paths)
mkdir -p "$work/home" "$work/tmp"
```

The following Bash recipe checks portrait and both landscape directions for
each device. It uses ImageMagick 7's `magick` from the verification shell.
Set `reference` to a previous run's output directory to compare frames.
Mesa versions can round blended colors differently.

```bash
set -euo pipefail
if [[ -n ${package:-} ]]; then
  capture_command=(env -i HOME="$work/home" TMPDIR="$work/tmp" PATH=/nonexistent
                   "$package/bin/simbox" capture)
else
  capture_command=(target/debug/simbox capture --touchhle "$runtime" --resources "$resources")
  if [[ -n ${runtime_library_path:-} ]]; then
    capture_command+=(--library-path "$runtime_library_path")
  fi
fi

changed_pixels() {
  magick "$1" "$2" -alpha off -compose Difference -composite \
    -separate -evaluate-sequence Max -threshold 0 -format '%[fx:round(mean*w*h)]' info:
}

while read -r device orientation geometry button label_region; do
  out="$work/$device-$orientation"
  mkdir "$out"
  orientation_args=()
  if [[ "$orientation" != portrait ]]; then
    orientation_args=(--orientation "$orientation")
  fi
  capture() {
    "${capture_command[@]}" --device "$device" \
      "${orientation_args[@]}" "$@" "$app"
  }
  capture --output "$out/initial.png"
  capture --tap 30,100 --output "$out/outside.png"
  capture --tap "$button" --output "$out/enabled.png"
  capture --tap "$button" --tap "$button" --output "$out/restored.png"

  for state in initial outside enabled restored; do
    test "$(magick identify -format '%wx%h' "$out/$state.png")" = "$geometry"
    if [[ -n ${reference:-} ]]; then
      baseline="$reference/$device-$orientation/$state.png"
      test "$(magick identify -format '%wx%h' "$baseline")" = "$geometry"
      count=$(changed_pixels "$baseline" "$out/$state.png")
      printf '%s %s differs from baseline by %s pixels\n' "$device" "$state" "$count"
    fi
  done

  pixel() {
    magick "$1" -crop 1x1+30+100 +repage -depth 8 RGB:- | od -An -tx1 | tr -d ' \n'
  }
  label() {
    magick "$1[$label_region]" -depth 8 RGB:- | sha256sum
  }
  test "$(pixel "$out/initial.png")" = 0000ff
  test "$(pixel "$out/enabled.png")" = 00ff00
  test "$(label "$out/initial.png")" != "$(label "$out/enabled.png")"
  for state in outside restored; do
    test "$(changed_pixels "$out/initial.png" "$out/$state.png")" = 0
  done
done <<'CASES'
iphone portrait        320x480  160,232 110x26+105+219
iphone landscape-left  480x320  232,160 26x110+219+105
iphone landscape-right 480x320  248,160 26x110+235+105
ipad   portrait        768x1024 160,232 110x26+105+219
ipad   landscape-left  1024x768 232,608 26x110+219+553
ipad   landscape-right 1024x768 792,160 26x110+779+105
CASES
```

The untouched, outside-tap and restored frames match pixel for pixel.
The enabled frame changes the blue background to green and the button label
from “Turn signal on” to “Turn signal off” in each mode on both devices.
