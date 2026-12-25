#!/usr/bin/env bash
# runs the iphone app in a simulator and looks at what it shows, so a version that opens to an empty page is noticed
# run it as scripts/check-ios.sh on a mac with xcode and an iphone simulator, the pictures end up in dist/ios-check

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

TARGET=aarch64-apple-ios-sim
[ "$(uname -m)" = x86_64 ] && TARGET=x86_64-apple-ios
ID=com.hummoth.check
OUT=dist/ios-check
rm -rf "$OUT" && mkdir -p "$OUT/Hummoth.app"

rustup target add "$TARGET"
# the simulator's own system is as new as xcode's, so there's no old one to build for
(cd native && IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build --bin mochy-native --target "$TARGET")
cp "native/target/$TARGET/debug/mochy-native" "$OUT/Hummoth.app/Hummoth"
sed -e "s/__BUNDLE_ID__/$ID/" -e "s/__VERSION__/1.0.0/" -e "s/__BUILD__/1/" -e "s/__MIN_IOS__/15.0/" -e "s/iPhoneOS/iPhoneSimulator/" native/ios/Info.plist >"$OUT/Hummoth.app/Info.plist"

PHONE=$(xcrun simctl list devices available | grep -m1 -E '^ +iPhone' | grep -oE '[0-9A-F-]{36}')
xcrun simctl list devices available | grep "$PHONE"
xcrun simctl boot "$PHONE"
xcrun simctl bootstatus "$PHONE" >/dev/null
xcrun simctl install "$PHONE" "$OUT/Hummoth.app"
sleep 15
shot() { xcrun simctl io "$PHONE" screenshot "$OUT/$1.png" >/dev/null 2>&1 && sips -Z 400 -s format bmp "$OUT/$1.png" --out "$OUT/$1.bmp" >/dev/null; }
shot home
xcrun simctl launch --console-pty "$PHONE" "$ID" >"$OUT/said.txt" 2>&1 &

# what's on the screen: still the home screen, one empty colour, or something to look at
seen() {
  python3 - "$OUT/home.bmp" "$OUT/$1.bmp" <<'PY'
import collections, sys
def pixels(path):
    data = open(path, "rb").read()
    return data[int.from_bytes(data[10:14], "little"):], data[28] // 8
(home, step), (now, _) = pixels(sys.argv[1]), pixels(sys.argv[2])
spots = [now[i:i + 3] for i in range(0, len(now) - 3, step)]
changed = sum(any(abs(a - b) > 12 for a, b in zip(home[i * step:i * step + 3], spot)) for i, spot in enumerate(spots)) / len(spots)
# colours a hair apart count as one, and the clock and the notch are on every page
common = collections.Counter(tuple(v // 12 for v in spot) for spot in spots).most_common(3)
print("home" if changed < 0.5 else "empty" if sum(n for _, n in common) / len(spots) > 0.965 else "app")
PY
}
SAW=nothing
for try in $(seq 1 18); do
  sleep 10
  shot now
  SAW=$(seen now)
  echo "after $((try * 10)) seconds: $SAW"
  [ "$SAW" = app ] && break
done
# the opening has played by then
if [ "$SAW" = app ]; then sleep 12; shot now; SAW=$(seen now); fi
xcrun simctl spawn "$PHONE" launchctl list | grep -F "$ID" || echo "It isn't running any more."
xcrun simctl shutdown "$PHONE" || true
echo "--- what the app said"
head -c 6000 "$OUT/said.txt"
echo
for crash in "$HOME"/Library/Logs/DiagnosticReports/Hummoth*; do
  [ -f "$crash" ] && echo "--- it crashed" && head -c 9000 "$crash"
done
sips -Z 500 -s format jpeg -s formatOptions 60 "$OUT/now.png" --out "$OUT/last.jpg" >/dev/null
echo "--- picture"
base64 -i "$OUT/last.jpg" | fold -w 200
echo "--- end of picture"
if [ "$SAW" != app ]; then
  echo "The app never showed itself: $SAW." >&2
  exit 1
fi
