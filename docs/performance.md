# Interpreter performance

The CLI chooses the trace callback before execution. Its untraced call uses an
empty callback, so the compiler can remove trace work from the instruction
loop. Inlining the decoder lets the loop dispatch on decoded fields without
an out-of-line call and return for each guest instruction. Both modes use
the same decoder and interpreter.

## Results

The comparison uses the native Cargo release profile on x86-64 Linux with an
Intel Xeon at 2.20 GHz. All three host binaries were built with
`mbx build --release --locked` and rustc 1.100.0-nightly (574ff7d98,
LLVM 23.1.1). Hyperfine 2.0.0 ran with affinity to logical CPU 4. Each build
and guest pair had 10 warmups and 100 measured runs in each of two batches
with reversed command order. The figures combine both batches and include
process startup, cached guest reads, Mach-O parsing, execution, and output.
The p95 is the nearest-rank percentile over 200 samples.

| Guest | Build | Median (ms) | p95 (ms) | Std. dev. (ms) |
| --- | --- | ---: | ---: | ---: |
| Arithmetic | Compiled-C milestone `705765a` | 18.166 | 20.084 | 1.020 |
| Arithmetic | Optimized | 10.983 | 11.545 | 0.313 |
| Arithmetic | Earlier runtime `829ced2` | 11.710 | 12.486 | 0.563 |
| Mixed | Compiled-C milestone `705765a` | 9.986 | 11.384 | 0.699 |
| Mixed | Optimized | 5.802 | 6.317 | 0.407 |
| Short | Compiled-C milestone `705765a` | 1.084 | 1.197 | 0.058 |
| Short | Optimized | 1.074 | 1.150 | 0.047 |
| Short | Earlier runtime `829ced2` | 1.040 | 1.126 | 0.051 |

Median time dropped 40% for arithmetic and 42% for the mixed guest versus
`705765a`. Arithmetic also ran 6% faster than the like-for-like native build
of `829ced2`. The short guest stayed within 0.011 ms of the compiled-C
milestone. The optimized release executable grew by 3,928 bytes. The earlier
runtime supports the arithmetic and short guests and predates the instructions
needed by the mixed guest. These results measure the untraced CLI path.

| Guest | Workload | Steps | X0 |
| --- | --- | ---: | ---: |
| `arith` | One million sequential ADDs | 1,000,002 | 1,000,007 |
| `mixed` | 50,000 helper calls with stack loads, stores, and forward and backward branches | 550,006 | 150,007 |
| `short` | MOVZ, ADD, RET | 3 | 42 |

The baseline and optimized builds produced byte-identical untraced stdout on
all guests and byte-identical traced stdout on the mixed and short guests.
With a budget of 550,005, both builds exited with status 1 at file offset
`0x2c8` on the mixed guest and emitted identical stdout and stderr.

## Reproduce

From a checkout with the optimization applied to `705765a`, build the
candidate and both reference commits with the same toolchain.

```bash
bench=$(mktemp -d)
mbx build --release --locked
cp target/release/simbox "$bench/optimized"

reference="../simbox-worktrees/performance-${bench##*/}"
mkdir -p ../simbox-worktrees
git worktree add --detach "$reference" 705765a
(
    cd "$reference"
    mbx build --release --locked
    cp target/release/simbox "$bench/baseline"
    git switch --detach 829ced2
    mbx build --release --locked
    cp target/release/simbox "$bench/prior"
)
git worktree remove "$reference"
```

Build the guests with Clang 18.1.3 and LLD 21.1.8 on Linux. The arithmetic
recipe reproduces the original fixture byte for byte with these tool versions.

```bash
cat > "$bench/arith.s" <<'ASM'
.text
.globl _main
_main:
  movz w0, #7
  .rept 1000000
    add w0, w0, #1
  .endr
  ret
ASM
clang --target=arm64-apple-ios16.0-simulator -c "$bench/arith.s" -o "$bench/arith.o"
ld64.lld -arch arm64 -e _main -platform_version ios-simulator 16.0 16.0 \
    "$bench/arith.o" -o "$bench/arith"

clang --target=arm64-apple-macos11 -fuse-ld=lld -nostdlib \
    -Wl,-e,_main,-platform_version,macos,11.0,11.0 \
    tests/fixtures/benchmark_mixed.s -o "$bench/mixed"
clang --target=arm64-apple-macos11 -fuse-ld=lld -nostdlib \
    -Wl,-e,_main,-platform_version,macos,11.0,11.0 \
    tests/fixtures/movz_add_ret.s -o "$bench/short"

cd "$bench"
sha256sum -c <<'HASHES'
a2925b161fb8ca32a27105ff9c7b57081623bb87a46fa1fc83fb568624406013  arith
4d56d8b9390bbf34ffa2922b9569a085024fac655b80775b4975cbc998498c14  mixed
e6133ad7eaa9175b4d167316babdd36e1debf13d6bddbe826d8d7766707c35cf  short
HASHES

for guest in arith mixed short; do
    baseline="./baseline --max-steps 1000002 $guest"
    optimized="./optimized --max-steps 1000002 $guest"
    prior="./prior --max-steps 1000002 $guest"
    ./baseline --max-steps 1000002 "$guest" > baseline.out
    ./optimized --max-steps 1000002 "$guest" > optimized.out
    cmp baseline.out optimized.out
    if [[ "$guest" == mixed ]]; then
        forward=("$baseline" "$optimized")
        reverse=("$optimized" "$baseline")
    else
        ./prior --max-steps 1000002 "$guest" > prior.out
        cmp baseline.out prior.out
        forward=("$baseline" "$optimized" "$prior")
        reverse=("$prior" "$optimized" "$baseline")
    fi
    taskset -c 4 hyperfine --shell=none --warmup 10 --runs 100 \
        --export-json "$guest-forward.json" "${forward[@]}"
    taskset -c 4 hyperfine --shell=none --warmup 10 --runs 100 \
        --export-json "$guest-reverse.json" "${reverse[@]}"
done
```

Compute the combined median and p95 in milliseconds from Hyperfine v2's
per-run wall-clock measurements.

```bash
jq -rs '
  map(.results[]) | group_by(.command)[] |
  .[0].command as $command |
  [.[].measurements[].time_wall_clock.value * 1000] | sort |
  [ $command, ((.[99] + .[100]) / 2), .[189] ] | @tsv
' {arith,mixed,short}-{forward,reverse}.json
```
