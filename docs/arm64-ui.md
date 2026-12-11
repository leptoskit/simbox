# Render an ARM64 simulator guest on Linux

`simbox render` runs a thin ARM64 iOS Simulator executable and captures its whole window at startup and after each tap. The SignalBoard example reads the screen dimensions, positions its own views and registers an Objective-C action. Its compiled action flips an instance variable, changes two strings and updates the button and indicator colors.

## Build and run

From this checkout on Ubuntu 24.04 x86-64, use the project's Rust toolchain and the following distro packages. The optional C provider uses the system Unicorn 2 and Cairo libraries. The guest build uses LLVM and the example's original declarations and text-based linker stubs.

```sh
sudo apt-get install build-essential pkg-config libunicorn-dev libcairo2-dev \
    fonts-dejavu-core clang-18 lld-18 jq

cargo build --release --locked
work=$(mktemp -d)
make -C providers/arm64-ui OUTPUT="$work/simbox-arm64-ui"
CLANG=clang-18 LD64_LLD=/usr/lib/llvm-18/bin/ld64.lld \
    examples/signal-board/build.sh "$work/SignalBoard"
export PATH="$PWD/target/release:$work:$PATH"

simbox render --profile 393x852@3 --tap 300,1500 \
    --output "$work/phone" "$work/SignalBoard"
```

Open `phone/000.png` for the initial frame and `phone/001.png` for the result of the tap. Both cover 1179 × 2556 pixels. Tap coordinates are integer framebuffer pixels from the top left, so this tap lands at (100,500) in the guest's logical point space. With no taps the command produces just the initial frame and the trace. Use `--provider /path/to/simbox-arm64-ui` to select a particular build.

The output directory must be new and its parent must exist. Simbox stages the series privately, checks each PNG's signature, dimensions and end marker, then publishes the directory with a no-replace rename. The trace is JSON Lines and includes the profile, registered target and selector, pointer hit results, guest method entry addresses, view geometry and text at each capture.

## Replay the example

```sh
examples/signal-board/replay.sh "$work/SignalBoard" "$work/replay"
jq -c 'select(.event == "guest-entry" and .action)' "$work/replay/phone/trace.jsonl"
```

The replay uses the same executable for all three runs. It compares decoded pixels at zero tolerance, checks guest-written labels and button titles, and verifies that button taps enter the registered guest action.

| Logical profile | Outside tap (pixels) | Button tap (pixels) | Output size |
| --- | --- | --- | --- |
| 393 × 852 @ 3× | (15,15) | (300,1500) | 1179 × 2556 |
| 834 × 1194 @ 2× | (10,10) | (300,1400) | 1668 × 2388 |

The outside tap preserves every pixel. The first button tap changes “Standing by” to “Signal live” and “Send signal” to “Stop signal”. The next tap restores the original pixels. A separate tablet run delivers (100,500) points at (200,1000) pixels and hits the surrounding view. The example and its acceptance checks own these strings and coordinates.

## Provider interface and coverage

The Rust CLI validates the executable with Simbox's Mach-O parser. It starts the provider as a separate Linux process, passes the validated bytes on standard input, and sets a new private working directory for the frames and trace. The positional arguments are `WIDTH_PT HEIGHT_PT SCALE [X_PX Y_PX ...]`. The provider writes `000.png` through the last tap's numbered frame, emits JSON Lines on standard output and diagnostics on standard error. A nonzero exit discards the whole series. The CLI supervises the process group with a 30-second deadline.

The provider maps segments at their preferred virtual addresses, binds classic dyld pointer imports to its own implementations, reads Clang Objective-C metadata and starts Unicorn at `LC_MAIN`. The guest's custom `main` must return zero after making one window visible. The integer and floating-point ARM64 arguments carry receivers, selectors, colors, fonts and rectangles. The provider dispatches a touch-up-inside action when down and up hit the same registered control. No guest-specific symbol or exported state accessor is required.

The supported interfaces are declared in [ui.h](../examples/signal-board/ui.h). Coverage includes direct guest subclasses of NSObject, ASCII constant strings, parent-relative frames, rectangular fills, single-line labels, a normal button title and one explicit target/action per control. At registration the provider checks that the target implements a void instance method with either zero arguments or one object argument for the sender. Other action signatures return an error before the first frame. Cairo clips each label and button title to its frame and paints the text using host DejaVu Sans at two weights. Font selection and rasterization can vary with the host. The implementation covers foreground, headless execution of trusted examples. Apple UIKit, UIApplication lifecycle, dyld framework loading, SwiftUI, Auto Layout, safe areas, accessibility, arbitrary apps and device fidelity are outside its scope.

A guest can use up to 4 MiB of input, 16 guest classes, 32 instance methods per class and 192 allocated objects. Each guest entry or tap callback has a 100,000-instruction budget. A screen has 1–2048 points per axis, a scale of 1–4 and at most 8,388,608 pixels. A run accepts up to 16 taps.

## Source and dependencies

The guest, declarations, linker stubs, loader, ABI bridge, renderer and replay code in this tree are independently authored and offered under the repository's MIT OR Unlicense terms. Install names in the guest describe public interfaces. The Linux provider resolves supported imports itself, without an Apple SDK, Apple libraries or Apple resources.

Cargo has no provider dependency. The default binary and release archives omit the provider and its native dependencies. The build above links the provider dynamically to the user's separately installed libraries. The original source license covers the Simbox-authored portion. The optional linked engine and its dependencies carry their own terms.

| Optional component | Package terms and role |
| --- | --- |
| Unicorn 2 | CPU emulation. Ubuntu's package records LGPL-2-or-later core files and GPL-2-or-later QEMU code with per-file notices. The linked engine includes the GPL-covered implementation. See `/usr/share/doc/libunicorn2t64/copyright`. |
| Cairo | Font and image rendering and PNG encoding. The implementation is available under LGPL 2.1 or MPL 1.1, with additional per-file notices at `/usr/share/doc/libcairo2/copyright`. Its system graphics, font and compression dependencies retain their package notices. |
| DejaVu Sans | Host font, distributed under the Bitstream Vera terms with public-domain DejaVu changes. See `/usr/share/doc/fonts-dejavu-core/copyright`. |
| Clang and LLD | Guest build tools, distributed under Apache 2.0 with LLVM exceptions and component notices. The guest links only its own object file and the example's text stubs. |

The recipe builds locally. It does not redistribute an engine, system library or font. Consult the installed packages' copyright and source records when distributing a separately built provider.
