# List and run Objective-C tests on Linux

`simbox test Suite.xctest` discovers and executes synchronous Objective-C test methods from a thin ARM64 iOS Simulator bundle. Simbox interprets the test bodies and their linked ARM64 stubs on Linux. Guest calls to supported failure interfaces record diagnostics against the current method.

## Build a test from Objective-C source

On Linux, `simbox build-test` compiles one caller-owned `.m` file into a new flat `.xctest` bundle. The static release binary and the Nix package both embed the independently authored, Unlicense header. [XCTest.h](../src/build_test/include/XCTest/XCTest.h)

The build needs standalone `clang` and Mach-O `ld64.lld` with `-objc_relative_method_lists`. The commands below were verified with Clang 18.1.3 and LLD 21.1.8. Use `CLANG` and `LD64_LLD` to select tool executables. Running the resulting bundle only needs Simbox.

Run the example from the repository root. [ReadingTests.m](../examples/ReadingTests.m)

```sh
simbox build-test examples/ReadingTests.m --output build/Seven.xctest
simbox build-test examples/ReadingTests.m --output build/Eight.xctest -DREADING=8
simbox test build/Seven.xctest
simbox test build/Eight.xctest
```

The command accepts repeatable `-DNAME[=VALUE]` definitions. It creates missing output parents and publishes the complete bundle at a path that must be new. With a reading of 7, both methods pass and `simbox test` exits 0. A reading of 8 records three failures in order, runs the rest of `testReading`, and passes `testControl`. The process exits 1.

### Source profile

- Import `<XCTest/XCTest.h>`, declare a direct `XCTestCase` subclass, and implement synchronous `- (void)testName` methods with no explicit arguments. The build uses Clang Objective-C without ARC, Objective-C exceptions, system headers, or an Apple SDK. Clang treats warnings as errors.
- Use `XCTAssertEqual(left, right[, description])`, `XCTAssertTrue(value[, description])`, and `XCTAssertFalse(value[, description])` as statements. Equality uses C integer promotions and the usual arithmetic conversions. True accepts any nonzero value and false accepts zero. The assertions evaluate each operand once. C leaves the order of equality operands unspecified, so keep their side effects independent.
- The header accepts `_Bool`, `char`, and signed and unsigned `char`, `short`, `int`, `long`, and `long long`, including aliases and enums compatible with those types. Clang rejects floats, pointers, Objective-C objects, and extended integers. The runner still needs to support the emitted instructions and reports unsupported code with exit status 2.
- Omit the description for a default such as `XCTAssertEqual failed`, or supply a constant ASCII Objective-C string such as `@"reading out of range"`. The message is used verbatim, including percent signs. Clang rejects formatting arguments, C strings, and runtime string expressions. The runner rejects emitted strings containing non-ASCII bytes or embedded NULs. Clang may remove a description when it proves the assertion passes.
- Failure diagnostics use the source's `__FILE__` and `__LINE__`. Pass a relative ASCII source path to keep the host working directory out of these diagnostics. Clang reserves a leading `@` in the filename for response-file expansion.

## Test a live app window on Linux

Supply a thin ARM64 iOS Simulator app executable, a device profile in points and a compiled test bundle. Install the optional `simbox-arm64-ui` provider on `PATH`. The following commands build the app and suite from source with Linux Clang and Mach-O LLD. [Provider setup](arm64-ui.md) · [Compiled UI fixture](../tests/fixtures/xctest-ui/SignalBoardUITests.m)

```sh
work=$(mktemp -d)
examples/signal-board/build.sh "$work/SignalBoard"
tests/fixtures/xctest-ui/build.sh "$work/suite"
simbox test --app "$work/SignalBoard" --profile 834x1194@2 "$work/suite/CompiledUI.xctest"
```

The Nix `simbox-render` package includes the provider. Run it against the app and suite built above.

```sh
nix run .#simbox-render -- test --app "$work/SignalBoard" --profile 834x1194@2 "$work/suite/CompiledUI.xctest"
```

Each method gets a fresh app on its first `launch`. The supported SDK-free Objective-C ABI covers `[[XCUIApplication alloc] init]`, synchronous `launch`, `buttons`, keyed subscripting, sole-button `element`, `tap`, `label` and `UTF8String`. A subscript such as `[app buttons][@"Send signal"]` requires a constant ASCII `NSString` and matches the title exactly. A tap checks that the live button covers its logical center and receives the pointer at the nearest pixel. When pixels are equally close, any of them can receive the tap if it hits that button. The guest waits for the registered touch-up-inside callback, reads the updated label, and executes its own comparison and assertion branch.

A pass exits 0. A recorded assertion exits 1 with its guest file, line and description. A missing or ambiguous required button also exits 1 and ends that method with a query diagnostic. Unsupported selectors, provider errors, malformed bundles and exhausted budgets exit 2. Other discovered methods still run, and an unsupported result takes precedence. Use `--list` on its own to inspect a suite without starting the provider.

UI execution supports one synchronous launch and up to 16 taps per method, one window, at most 192 provider objects and 159 ASCII bytes per label. Both images are limited to 4 MiB. The test retains the 1,024-step cap and accepts `--max-steps`. All native sessions in one suite share a 30-second deadline. Each method's temporary frames and process group are cleaned up on completion or failure. The source-only replay keeps copies of the frames and callback trace for inspection. [Replay script](../tests/fixtures/xctest-ui/replay.sh)

## List methods without executing a suite

`simbox test --list Suite.xctest` writes one `Class.selector` per line in the order stored in the bundle. It exits 0 after validating the complete list. An unsupported bundle exits 2 with a diagnostic on stderr. Listing reads the executable named by the manifest, follows Objective-C metadata and checks each implementation against the linker’s function-start table. It requires no SDK, simulator, dynamic libraries or tools at run time.

Listing the original Xcode 27.2 / iOS Simulator SDK 27.2 reference bundle produces the following output.

```text
ReferenceTests.testPassingControl
ReferenceTests.testInputEquality
```

These are the two test cases observed on Apple’s simulator. The Linux listing reads direct instance methods of `XCTestCase` subclasses whose selectors start with `test`, take no explicit arguments and return void. Helper and lifecycle methods are omitted. The current profile requires relative method lists, a known metaclass layout and at most 256 instance method records. Class methods, ivars, properties, protocols and indirect subclasses are outside this profile.

In addition to the classic fixture below, listing supports version 0 chained fixups with plain imports, uncompressed symbol names and one chain per 4 KiB or 16 KiB page. It reads aligned `DYLD_CHAINED_PTR_64` and `DYLD_CHAINED_PTR_64_OFFSET` slots, with up to 65,536 fixups. Other pointer formats, tagged targets and nonzero bind addends produce an error. The loader recognizes the SDK’s ARC class flag and the `NSObject` root metaclass. Listing requires no execution of imported functions. [Chained fixup format](https://github.com/apple-oss-distributions/dyld/blob/main/include/mach-o/fixup-chains.h) · [Objective-C metadata layouts](https://github.com/apple-oss-distributions/objc4/blob/main/runtime/objc-runtime-new.h)

These commands reproduce a stripped, renamed suite using Linux LLVM alone.

```sh
cargo build --locked
tests/fixtures/xctest/build.sh target/fixtures/discovery --chained \
    -DCASE_CLASS=MeridianTests -DCASE_METHOD=testWest
PATH='' target/debug/simbox test --list target/fixtures/discovery/Probe.xctest
```

The two lines are `MeridianTests.testWest` and `MeridianTests.testSouth`. This fixture includes a lifecycle method, a method with an argument and one with a non-void return. [Discovery fixture](../tests/fixtures/xctest/Discovery.m)

## Reproduce the fixture

From the repository root, build two copies of the original fixture with Linux Clang and a Mach-O LLD supporting `-objc_relative_method_lists`. The recipe was verified with Clang 18.1.3 and LLD 19.1.1 and 21.1.8. The resulting bundles run using the Simbox executable alone.

```sh
cargo build --locked
tests/fixtures/xctest/build.sh target/fixtures/pass
tests/fixtures/xctest/build.sh target/fixtures/fail -DSAMPLE=8
target/debug/simbox test target/fixtures/pass/Probe.xctest
target/debug/simbox test target/fixtures/fail/Probe.xctest
```

With the default reading of 7, both tests pass and the process exits 0. With a reading of 8, the guest takes its failure branch and the process exits 1.

```text
FAIL GaugeTests.testReading steps=17
  Cases.m:35: reading out of range (expected=true)
PASS GaugeTests.testControl steps=4
total=2 passed=1 failed=1 unsupported=0
```

The guest supplies the description, file, line and expected flag. A recorded failure counts even when the expected flag is true. The source also accepts `-DCASE_CLASS=DialTests -DCASE_METHOD=testNeedle`, `-DEXTRA_MESSAGE`, `-DSPIN` and `-DSETUP`. The linker strips local symbols in every build. [Fixture source](../tests/fixtures/xctest/Cases.m) · [Build recipe](../tests/fixtures/xctest/build.sh)

## Execution profile

- A flat `.xctest` directory with an XML or binary manifest declaring package type `BNDL` and a single regular executable. The manifest limit is 1 MiB, the executable limit is 4 MiB and the virtual image limit is 8 MiB.
- A simulator `MH_BUNDLE` with classic pointer rebases or the checked chained layout described above. The SDK-free logic fixture uses classic flat-namespace binds. The compiled UI fixture uses classic two-level binds that identify the supplying library. The loader applies a slide and eagerly resolves the supported lazy message-send binding. It accepts only the section layouts and imports needed for these bundles.
- Direct `XCTestCase` subclasses with relative Objective-C method lists. Each instance method must have a selector starting with `test`, take no explicit arguments and return void. Discovery follows the class list, superclass binding, class metadata, selector references and relative implementation offsets. Discovery rejects lifecycle overrides, extra methods, class methods and ivars before running tests.
- Each invocation starts at its discovered implementation with a fresh receiver, registers, condition state, 64 KiB stack and failure log. The fixed-up image is immutable during execution. Guest stores go to the private stack. Instruction fetch stays inside the marked text and stub sections.
- The test ABI extends the freestanding instruction subset with NOP, ADR, W/X literal loads, unsigned-offset X loads, W/X immediate and shifted-register CMP, B.EQ/NE, B, BR, CBNZ W, TBZ/TBNZ, MOV X register, stack pair prologues/epilogues and signed-offset STP W without writeback. B.EQ, B.NE and the compiled UI test's CSET EQ consume the comparison flag. The UI string loop also uses a post-indexed byte load. The public failure selector accepts the test receiver, constant ASCII NSStrings, an unsigned line number and a Boolean.
- Up to 256 test methods per bundle. Without `--app`, each method has a 250 ms wall-clock deadline. With `--app`, all provider sessions in the suite share a 30-second deadline. All methods have a 1,024-step ceiling including external dispatches. `--max-steps N` can lower the ceiling. A method that encounters an unsupported instruction, message, memory access or execution limit reports `UNSUPPORTED`. Other discovered methods still run. Any unsupported outcome takes exit status 2, including discovery errors.

The runner checks method implementation addresses against `LC_FUNCTION_STARTS` before it reports any results. It limits manifest traversal to 4,096 events, 32 collection levels and 512 KiB of decoded strings and data.

## Run an Xcode-built integer equality test

The Xcode 27.2 reference suite executes both methods directly on Linux. Pass each guest environment variable explicitly. Each run starts with an empty environment. Keys and values accept up to 1,024 ASCII bytes each, with at most 256 distinct keys and 64 KiB for value storage.

```sh
simbox test --env SIMBOX_TEST_VALUE=42 ReferenceTests.xctest
simbox test --env SIMBOX_TEST_VALUE=41 ReferenceTests.xctest
```

With 42, both methods pass (exit 0). With 41, `testInputEquality` reports 41 versus 42 at `ReferenceTests.m:15`, and `testPassingControl` passes (exit 1). These results match the native iOS 27.1 simulator. The test executable supplies the environment key, expected integer, comparison, failure branch, source location and message. A supported failure path must finish guest cleanup and return with its stack restored.

The chained execution profile models `getenv`, signed 32-bit `atoi`, Objective-C messaging for integer boxing and equality formatting, the exercised XCTest description, format and failure calls, and ARC return-value claims, releases and strong-slot clearing. Two-level bindings check the library identity. An unmodeled GOT binding can remain dormant. A guest load from that binding, a different assertion format, or an unhandled call stops that method with status 2. Apple framework code, exception unwinding, general Foundation formatting, Swift XCTest, async tests, hosted suites, XCUITest and `.xctestrun` orchestration are outside this profile.

The independently authored Altitude fixture calls `objc_msgSend` directly and compares the guest's `SUMMIT` value with 17. Verified builds at `-O0`, `-O1` and `-Os` use Clang 18.1.3 or 21.1.8 with LLD 21.1.8. Both optimized builds use a signed-offset `STP` to write two 32-bit values to the private stack. They also pass the same checks with LLD 22.1.2, 22.1.8 and 23.1.1. The Xcode-built reference also exercises selector-specific stubs and two-level library bindings. Instructions outside this profile, such as `CSEL`, return status 2. [Altitude.m](../tests/fixtures/xctest/Altitude.m)

The model accepts a single ownership claim per temporary object. A repeated claim returns status 2. Guest `getenv` stops at the first equals sign in its argument, matching Darwin's variable-name lookup. [Darwin libc implementation](https://github.com/apple-oss-distributions/Libc/blob/main/stdlib/FreeBSD/getenv.c#L43-L73)

```sh
cargo build --locked
for opt in -O1 -Os; do
    out="target/fixtures/altitude${opt}"
    tests/fixtures/xctest/build.sh "$out" --modern "$opt"
    PATH='' target/debug/simbox test --env SUMMIT=17 "$out/Probe.xctest"
    PATH='' target/debug/simbox test --env SUMMIT=-11 "$out/Probe.xctest" || test "$?" -eq 1
done
```

With 17, `testSummit` and `testHorizon` pass (exit 0). With -11, `testSummit` reports -11 versus 17 at `Altitude.m:31`, and `testHorizon` passes (exit 1).

The loader and interpreter use original Rust code and published binary interfaces. The fixture declares the public failure method directly. [Mach-O loader and dyld opcodes](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/loader.h) · [Objective-C metadata layouts](https://github.com/apple-oss-distributions/objc4/blob/main/runtime/objc-runtime-new.h) · [XCTest failure method](https://developer.apple.com/documentation/xctest/xctestcase/recordfailure%28withdescription%3Ainfile%3Aatline%3Aexpected%3A%29)
