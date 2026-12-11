# Run an Objective-C logic test on Linux

`simbox test Suite.xctest` discovers and executes synchronous Objective-C test methods from a thin ARM64 iOS Simulator bundle. Simbox interprets the test bodies and the linked message-send stub on Linux. The only callable framework method records an assertion against the current test.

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

## Supported profile

- A flat `.xctest` directory with an XML or binary manifest declaring package type `BNDL` and a single regular executable. The manifest limit is 1 MiB, the executable limit is 4 MiB and the virtual image limit is 8 MiB.
- A simulator `MH_BUNDLE` linked with classic pointer rebases and flat-namespace binds. The loader applies a slide and eagerly resolves the supported lazy message-send binding. It accepts only the section layout and imports needed for these bundles.
- Direct `XCTestCase` subclasses with relative Objective-C method lists. Each instance method must have a selector starting with `test`, take no explicit arguments and return void. Discovery follows the class list, superclass binding, class metadata, selector references and relative implementation offsets. Discovery rejects lifecycle overrides, extra methods, class methods and ivars before running tests.
- Each invocation starts at its discovered implementation with a fresh receiver, registers, condition state, 64 KiB stack and failure log. The fixed-up image is immutable during execution. Guest stores go to the private stack. Instruction fetch stays inside the marked text and stub sections.
- The test ABI extends the freestanding instruction subset with NOP, ADR, W/X literal loads, unsigned-offset X loads, CMP W immediate, B.EQ/NE, B, BR, CBNZ W, TBZ/TBNZ, MOV X register and stack pair prologues/epilogues. The public failure selector accepts the test receiver, constant ASCII NSStrings, an unsigned line number and a Boolean.
- Up to 256 test methods per bundle. Each method has a 250 ms wall-clock deadline and a 1,024-step ceiling. `--max-steps N` can lower the ceiling. A method that encounters an unsupported instruction, message, memory access or execution limit reports `UNSUPPORTED`. Other discovered methods still run. Any unsupported outcome takes exit status 2, including discovery errors.

The runner checks method implementation addresses against `LC_FUNCTION_STARTS` before it reports any results. It limits manifest traversal to 4,096 events, 32 collection levels and 512 KiB of decoded strings and data.

A separate reference suite uses Apple's `XCTAssertEqual`. It was built with Xcode 27.2 and iOS Simulator SDK 27.2. On Apple's iOS 27.1 simulator both tests passed with input 42. With input 41 the equality test failed and the control passed. On Linux the same executable stopped at `__TEXT,__objc_stubs` during loading, before test discovery. Swift XCTest, Apple's assertion macros and private assertion functions, full Foundation objects, async tests, hosted suites, XCUITest and `.xctestrun` orchestration are outside the verified profile.

The loader and interpreter use original Rust code and published binary interfaces. The fixture declares the public failure method directly. [Mach-O loader and dyld opcodes](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/loader.h) · [Objective-C metadata layouts](https://github.com/apple-oss-distributions/objc4/blob/main/runtime/objc-runtime-new.h) · [XCTest failure method](https://developer.apple.com/documentation/xctest/xctestcase/recordfailure%28withdescription%3Ainfile%3Aatline%3Aexpected%3A%29)
