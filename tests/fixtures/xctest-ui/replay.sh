#!/usr/bin/env bash
# Build the suites and keep their CLI logs, executed text and native frames.
set -euo pipefail
umask 077
app=$(realpath -- "${1:?usage: replay.sh MACHO NEW-DIRECTORY}")
out=${2:?usage: replay.sh MACHO NEW-DIRECTORY}
src=$(cd -- "$(dirname -- "$0")" && pwd)
mkdir -- "$out"
out=$(cd -- "$out" && pwd)
mkdir "$out/bin" "$out/tmp"
export TMPDIR="$out/tmp"
export NATIVE_PROVIDER
NATIVE_PROVIDER=$(realpath -- "$(command -v simbox-arm64-ui)")

# Capture native proof outside the per-method working directory. The CLI still
# owns its private directory and the process group on every exit path.
cat > "$out/bin/simbox-arm64-ui" <<'WRAPPER'
#!/usr/bin/env bash
set -eu
frames="$EVIDENCE/window.$$"
mkdir "$frames"
if [[ -n ${REPLACE_APP:-} ]]; then printf 'replaced' > "$REPLACE_APP"; fi
"$NATIVE_PROVIDER" "$@" > "$frames/trace.jsonl"
cp -- ./*.png "$frames/"
WRAPPER
chmod +x "$out/bin/simbox-arm64-ui"
export PATH="$out/bin:$PATH"

run_case() {
    local name=$1 expected=$2 profile=$3 diagnostic=$4
    shift 4
    export EVIDENCE="$out/$name"
    "$src/build.sh" "$EVIDENCE" "$@"
    local status=0
    simbox test --app "$app" --profile "$profile" "$EVIDENCE/CompiledUI.xctest" >"$EVIDENCE/cli.log" 2>&1 || status=$?
    printf '%s (exit %s)\n' "$name" "$status"
    cat "$EVIDENCE/cli.log"
    [[ $status == "$expected" ]]
    grep -Fq -- "$diagnostic" "$EVIDENCE/cli.log"
    [[ -z $(ls -A "$TMPDIR") ]]
}

tablet=834x1194@2
run_case positive 0 "$tablet" 'total=1 passed=1 failed=0 unsupported=0'
run_case wrong-expected 1 "$tablet" 'The selected button should show its updated label' '-DEXPECTED_LABEL="Stop signam"'
run_case missing-button 1 "$tablet" 'missing required element' '-DBUTTON_QUERY="Absent button"'
run_case unsupported-api 2 "$tablet" 'unsupported selector terminate' -DPROBE_UNSUPPORTED
run_case phone-renamed 0 393x852@3 'PASS SignalBoardUITests.testRetainedControlOnPhone' -DTEST_METHOD=testRetainedControlOnPhone

for name in positive wrong-expected; do
    dir=$out/$name
    "${LLVM_OBJCOPY:-llvm-objcopy}" --dump-section "__TEXT,__text=$dir/text.bin" \
        --dump-section "__TEXT,__cstring=$dir/strings.bin" "$dir/CompiledUI.xctest/CompiledUI" /dev/null
done
cmp "$out/positive/text.bin" "$out/wrong-expected/text.bin"
printf 'Identical compiled test instructions: %s bytes\n' "$(wc -c < "$out/positive/text.bin")"
delta=0
cmp -l "$out/positive/strings.bin" "$out/wrong-expected/strings.bin" > "$out/strings.diff" || delta=$?
[[ $delta == 1 && $(wc -l < "$out/strings.diff") == 1 ]]
printf '%s\n' 'One byte changed in the expected C string.'
for file in 000.png 001.png trace.jsonl; do
    cmp "$out/positive"/window.*/"$file" "$out/wrong-expected"/window.*/"$file"
done
for name in missing-button unsupported-api; do
    test -f "$out/$name"/window.*/000.png
    ! compgen -G "$out/$name/window.*/001.png" >/dev/null || exit 1
done

# Replay the independently selected coordinates through the ordinary renderer.
# Both captures and the complete trace must agree, including the guest callback.
for name in positive phone-renamed; do
    frames=("$out/$name"/window.*)
    profile=$tablet
    expected_point=577,1391
    if [[ $name == phone-renamed ]]; then profile=393x852@3; expected_point=590,1499; fi
    point=$(jq -r 'select(.event == "pointer" and .phase == "up") | .pixels | join(",")' "${frames[0]}/trace.jsonl")
    [[ $point == "$expected_point" ]]
    jq -es '([.[] | select(.event == "register") | .control] == [.[] | select(.event == "pointer" and .phase == "up") | .hit])
        and ([.[] | select(.event == "guest-entry" and .action) | .selector] == ["toggleSignal:"])
        and ([.[] | select(.event == "capture") | .actions] == [0,1])' "${frames[0]}/trace.jsonl" >/dev/null
    simbox render --provider "$NATIVE_PROVIDER" --profile "$profile" --tap "$point" --output "$out/$name/direct" "$app"
    for file in 000.png 001.png trace.jsonl; do cmp "${frames[0]}/$file" "$out/$name/direct/$file"; done
    printf '%s at %s: both frames and trace match fixed-tap render\n' "$profile" "$point"
done

# Provider lookup is relative to the CLI caller even when the provider runs
# in its own private working directory.
cli=$(realpath -- "$(command -v simbox)")
mkdir "$out/relative-bin"
ln -s -- "$NATIVE_PROVIDER" "$out/relative-bin/simbox-arm64-ui"
(
    cd "$out/relative-bin"
    PATH=. "$cli" test --app "$app" --profile "$tablet" "$out/positive/CompiledUI.xctest"
) > "$out/relative-bin/cli.log"
grep -Fxq 'total=1 passed=1 failed=0 unsupported=0' "$out/relative-bin/cli.log"

# The first provider sends an invalid refresh and remains alive. Discard it
# immediately so the second method can launch a healthy window.
mkdir "$out/refresh-bin"
cat > "$out/refresh-bin/simbox-arm64-ui" <<'REFRESH'
#!/usr/bin/env bash
set -eu
if ! mkdir "$EVIDENCE/first-provider" 2>/dev/null; then exec "$NATIVE_PROVIDER" "$@"; fi
dd bs="$5" count=1 iflag=fullblock status=none of=/dev/null
printf '\001\000\000\000\000\000\000\000\013Send signal\000\000\000\000\000\000\000\000' >&0
dd bs=8 count=1 iflag=fullblock status=none of=/dev/null
printf '%s\n' 'fixture sent an invalid refresh' >&2
printf '\001\000\000\000\000\000\000\000\240' >&0
sleep 3
touch "$EVIDENCE/waited-for-provider"
exit 9
REFRESH
chmod +x "$out/refresh-bin/simbox-arm64-ui"
PATH="$out/refresh-bin:$PATH" run_case bad-refresh 2 "$tablet" 'oversized button label: fixture sent an invalid refresh' -DSECOND_METHOD
grep -Fq 'PASS SignalBoardUITests.testFreshWindow' "$out/bad-refresh/cli.log"
grep -Fxq 'total=2 passed=1 failed=0 unsupported=1' "$out/bad-refresh/cli.log"
test ! -e "$out/bad-refresh/waited-for-provider"

# Both methods launch fresh windows from the original validated bytes, even
# when a new build replaces the app path during the first provider launch.
cp "$app" "$out/replaceable-app"
app=$out/replaceable-app
export REPLACE_APP=$app
run_case isolated 0 "$tablet" 'total=2 passed=2 failed=0 unsupported=0' -DSECOND_METHOD
unset REPLACE_APP
windows=("$out/isolated"/window.*/000.png)
test "${#windows[@]}" = 2
cmp "${windows[0]}" "${windows[1]}"

# The regression app starts with multiple untitled buttons.
app=$out/Regression
"$src/../../../examples/signal-board/build.sh" "$app" "$src/../arm64-ui/RenderRegression.m"
run_case ambiguous 1 160x112@2 'ambiguous required element' '-DBUTTON_QUERY=""'

# An overlapping registered control covers the selected button's center.
app=$out/Covered
"$src/../../../examples/signal-board/build.sh" "$app" "$src/CoveredButton.m"
run_case covered 2 160x112@2 'selected button is not the registered pointer hit' '-DBUTTON_QUERY="Under"'
jq -es 'all(.[]; .event != "pointer")' "$out/covered"/window.*/trace.jsonl >/dev/null

# Rounding (101.5, 37.5) up misses this one-pixel button on both axes.
app=$out/OnePixelButton
"$src/../../../examples/signal-board/build.sh" "$app" "$src/OnePixelButton.m"
run_case one-pixel 0 160x112@1 'total=1 passed=1 failed=0 unsupported=0'
jq -es '([.[] | select(.event == "pointer" and .phase == "up") | .pixels] == [[101,37]])
    and ([.[] | select(.event == "guest-entry" and .action) | .selector] == ["pressed:"])' \
    "$out/one-pixel"/window.*/trace.jsonl >/dev/null

# Leave a worker holding the session socket after an early provider failure.
# It must be stopped before it writes the marker. The CLI must reap its group
# and discard the partial capture, including for a malformed/incomplete reply.
cat > "$out/bin/simbox-arm64-ui" <<'BROKEN'
#!/usr/bin/env bash
set -eu
dd bs="$5" count=1 iflag=fullblock status=none of=/dev/null
(sleep 1; touch "$EVIDENCE/survived") <&0 &
printf partial > 000.png
exit 9
BROKEN
run_case broken-provider 2 "$tablet" 'UNSUPPORTED SignalBoardUITests.'
sleep 1.1
test ! -e "$out/broken-provider/survived"
printf '%s\n' 'Early provider failure left no running worker or temporary capture.'
