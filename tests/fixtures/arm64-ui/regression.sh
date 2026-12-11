#!/usr/bin/env bash
set -euo pipefail
umask 077
out=${1:?usage: regression.sh NEW-DIRECTORY}
src=$(cd -- "$(dirname -- "$0")" && pwd)
example=$src/../../../examples/signal-board
mkdir -- "$out"

"$example/build.sh" "$out/RenderRegression" "$src/RenderRegression.m"
"$example/build.sh" "$out/InvalidAction" "$src/InvalidAction.m"
read -ra cairo_flags <<< "$(pkg-config --cflags --libs cairo)"
cc -std=c11 -Wall -Wextra -Werror -O2 "$example/pixels.c" "${cairo_flags[@]}" -o "$out/pixels"

dir=$out/valid
simbox render --profile 160x112@2 --tap 60,176 --tap 240,176 --output "$dir" -- "$out/RenderRegression"
status=0
if ! jq -es '
    def events($name): .[] | select(.event == $name);
    def texts($class; $frame):
        [events("view") | select(.class == $class and .global == $frame) | .text];
    [events("register").selector] == ["fillClippedText","changeVisibleText:"] and
    [events("capture").actions] == [0,1,2] and
    [events("guest-entry") | select(.action) | [.stage,.selector]]
        == [["001","fillClippedText"],["002","changeVisibleText:"]] and
    texts("UILabel"; [32,26,8,10]) == ["","WWWW","WWWW"] and
    texts("UIButton"; [110,36,0,18]) == ["","WWWW","WWWW"] and
    texts("UILabel"; [20,54,120,22]) == ["Before","Before","After"]
' "$dir/trace.jsonl" >/dev/null; then
    printf '%s\n' 'Expected both supported actions to run and change the guest text.' >&2
    status=1
fi

clipped=$("$out/pixels" "$dir/000.png" "$dir/001.png")
visible=$("$out/pixels" "$dir/001.png" "$dir/002.png")
printf 'Decoded pixels changed after clipped and visible text updates: %s %s\n' "$clipped" "$visible"
if [[ $clipped != 0 || $visible -eq 0 ]]; then
    printf '%s\n' 'Expected clipped text to preserve pixels and visible text to change pixels.' >&2
    status=1
fi

log=$out/invalid-action.log
if simbox render --profile 160x112@2 --output "$out/invalid" -- "$out/InvalidAction" >"$log" 2>&1; then
    printf '%s\n' 'Two-argument action was accepted at registration.' >&2
    status=1
elif [[ -e $out/invalid ]] || ! grep -Fq -- 'unsupported control action signature for eventAction:forEvent:' "$log"; then
    printf '%s\n' 'Expected a registration error for the two-argument action and no published capture.' >&2
    cat -- "$log" >&2
    status=1
else
    printf '%s\n' 'Two-argument action was rejected before any taps.'
fi
exit "$status"
