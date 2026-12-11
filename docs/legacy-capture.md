# Legacy iOS window capture

`simbox capture` runs an extracted ARMv7 `.app` through a separately installed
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

## Requirements

- A Linux touchHLE build with the
  [device family and GLES1-on-GL2 options](https://github.com/touchHLE/touchHLE/blob/trunk/OPTIONS_HELP.txt).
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

Pick `iphone` for 320×480 or `ipad` for 768×1024. Both sizes are portrait.
The app must support the requested device family and keep a single visible
touchHLE window of that size. Tap coordinates start at `0,0` in the top-left
corner of the window. Repeated `--tap` flags run in order and only the final
frame is saved. Use `--settle-ms` to adjust the delay after the window appears
and after each tap. The default is 2000 ms. The delay allows the app to render
and has no app-specific readiness signal. The capture deadline defaults to 30
seconds and can be set to 1–120 seconds using `--timeout`.

Compatibility follows touchHLE's implementation of early iOS APIs. The
bundled source fixture is the verification target. Supply an extracted
`.app` with a UTF-8 path, `Info.plist` and an unencrypted executable
supported by touchHLE. Archive extraction, encrypted apps, modern ARM64
apps, landscape, and scaled windows are outside this workflow. Use trusted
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
directory. Build the Simbox binary with `cargo build --bin simbox` and run
the following from the repository root.

```bash
for device in iphone ipad; do
  out="$work/$device"
  mkdir "$out"
  capture() {
    target/debug/simbox capture --touchhle "$runtime" --resources "$resources" \
      --device "$device" "$@" "$app"
  }
  capture --output "$out/initial.png"
  capture --tap 30,100 --output "$out/outside.png"
  capture --tap 160,232 --output "$out/enabled.png"
  capture --tap 160,232 --tap 160,232 --output "$out/restored.png"

  case "$device" in
    iphone) geometry=320x480 ;;
    ipad) geometry=768x1024 ;;
  esac
  for state in initial outside enabled restored; do
    test "$(magick identify -format '%wx%h' "$out/$state.png")" = "$geometry" || exit 1
  done

  pixel() {
    magick "$1" -crop 1x1+30+100 +repage -depth 8 RGB:- | od -An -tx1 | tr -d ' \n'
  }
  test "$(pixel "$out/initial.png")" = 0000ff || exit 1
  test "$(pixel "$out/enabled.png")" = 00ff00 || exit 1
  for state in outside restored; do
    magick compare -metric AE "$out/initial.png" "$out/$state.png" null: || exit 1
  done
done
```

The untouched, outside-tap and restored frames match pixel for pixel.
The enabled frame changes the blue background to green and the button label
from “Turn signal on” to “Turn signal off” on both devices.
