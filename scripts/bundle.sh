#!/bin/bash
# Builds the agent and Home for Apple Silicon and Intel and assembles
# target/bundle/Mistle.app, with Home in Contents/Helpers.
# SIGN=<identity> signs both with that identity; otherwise they are signed ad hoc.
set -euo pipefail
cd "$(dirname "$0")/.."

for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release -p agent --target "$target"
done
home=(swift build -c release --package-path apps/home --arch arm64 --arch x86_64)
"${home[@]}"
home_bin="$("${home[@]}" --show-bin-path)/Home"

app=target/bundle/Mistle.app
helper="$app/Contents/Helpers/Home.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$helper/Contents/MacOS"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/agent -output "$app/Contents/MacOS/Mistle"
cp "$home_bin" "$helper/Contents/MacOS/Home"

plist() { # <path> <identifier> <name> <executable> <extra keys>
    cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$2</string>
<key>CFBundleName</key><string>$3</string>
<key>CFBundleExecutable</key><string>$4</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
$5
</dict></plist>
PLIST
}
plist "$app" app.getmistle.mistle Mistle Mistle "<key>LSUIElement</key><true/>"
plist "$helper" app.getmistle.mistle.home Mistle Home ""

# The helper first: signing the outer bundle seals what is inside it.
codesign -f --timestamp=none -s "${SIGN:--}" "$helper"
codesign -f --timestamp=none -s "${SIGN:--}" "$app"
echo "$app"
