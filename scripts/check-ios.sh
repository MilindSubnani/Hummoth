#!/usr/bin/env bash
# runs the iphone app in a simulator and looks at what it shows, so a version that opens to an empty page never gets out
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
xcrun simctl launch --console-pty "$PHONE" "$ID" >"$OUT/said.txt" 2>&1 &
for at in 10 20 40; do
  sleep "$at"
  xcrun simctl io "$PHONE" screenshot "$OUT/after-$at.png" >/dev/null 2>&1
done
xcrun simctl shutdown "$PHONE" || true
echo "--- what the app said"
head -c 6000 "$OUT/said.txt"
echo
# a page of one flat colour squeezes down to almost nothing, and one with words and buttons on it doesn't
sips -Z 400 -s format jpeg -s formatOptions 60 "$OUT/after-40.png" --out "$OUT/last.jpg" >/dev/null
SIZE=$(wc -c <"$OUT/last.jpg")
echo "--- picture ($SIZE bytes)"
base64 -i "$OUT/last.jpg" | fold -w 200
echo "--- end of picture"
if [ "$SIZE" -lt 7000 ]; then
  echo "The app opened to an empty page." >&2
  exit 1
fi
