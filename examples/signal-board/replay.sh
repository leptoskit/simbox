#!/usr/bin/env bash
# End-to-end acceptance for the example. The renderer has no knowledge of these expectations.
set -euo pipefail
umask 077
guest=${1:?usage: replay.sh MACHO NEW-DIRECTORY}
out=${2:?usage: replay.sh MACHO NEW-DIRECTORY}
src=$(cd -- "$(dirname -- "$0")" && pwd)
mkdir -- "$out"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
read -ra cairo_flags <<< "$(pkg-config --cflags --libs cairo)"
cc -std=c11 -Wall -Wextra -Werror -O2 "$src/pixels.c" "${cairo_flags[@]}" -o "$work/pixels"

sha256sum -- "$guest"
simbox render --profile 393x852@3 --tap 15,15 --tap 300,1500 --tap 300,1500 --output "$out/phone" -- "$guest"
simbox render --profile 834x1194@2 --tap 10,10 --tap 300,1400 --tap 300,1400 --output "$out/tablet" -- "$guest"
simbox render --profile 834x1194@2 --tap 200,1000 --output "$out/tablet-same-point" -- "$guest"

for profile in phone tablet; do
    dir=$out/$profile
    jq -es '
      def events($name): .[] | select(.event == $name);
      [events("register")] as [$registration] |
      [events("view") | select(.registeredControl)] as $buttons |
      [events("capture").actions] == [0,0,1,2] and
      [$buttons[].text] == ["Send signal","Send signal","Stop signal","Send signal"] and
      [events("view") | select(.text == "Standing by" or .text == "Signal live") | .text]
        == ["Standing by","Standing by","Signal live","Standing by"] and
      [events("pointer") | select(.phase == "up") | .hit == $registration.control] == [false,true,true] and
      [events("guest-entry") | select(.action and .selector == $registration.selector) | .stage] == ["002","003"]
    ' "$dir/trace.jsonl" >/dev/null
    counts=()
    for stage in 001 002 003; do
        counts+=("$("$work/pixels" "$dir/000.png" "$dir/$stage.png")")
    done
    [[ ${counts[0]} == 0 && ${counts[1]} -gt 0 && ${counts[2]} == 0 ]]
    printf '%s decoded pixels changed after outside, inside, and repeat taps: %s\n' "$profile" "${counts[*]}"
done

same=$out/tablet-same-point
[[ $("$work/pixels" "$out/tablet/000.png" "$same/001.png") == 0 ]]
jq -es '
    def hit($stage): .[] | select(.event == "pointer" and .stage == $stage and .phase == "up");
    [hit("002") | select(.points == [100,500]) | .kind] == ["UIButton"] and
    [hit("001") | select(.points == [100,500]) | .kind] == ["UIView"]
' "$out/phone/trace.jsonl" "$same/trace.jsonl" >/dev/null
printf '%s\n' 'Point (100,500) hit UIButton on the phone and UIView on the tablet.'
