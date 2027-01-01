#!/bin/bash
# Builds the agent and Home for Apple Silicon and Intel and assembles
# target/bundle/Mistle.app, with Home in Contents/Helpers.
# SIGN=<identity> signs all nested code with that identity; otherwise signing is ad hoc.
# ICON_SEASON selects the app icon for both bundles (default: winter).
# Pass --review to keep a running copy in target/bundle untouched.
# Pass --output <new-path>/Mistle.app to leave both standard bundles untouched.
set -euo pipefail

case "$#:${1-}" in
    0:) output=target/bundle/Mistle.app ;;
    1:--review) output=target/review/Mistle.app ;;
    2:--output)
        output=$2
        [[ "$output" = /* ]] || output="$PWD/$output"
        if [[ "${output##*/}" != Mistle.app || -e "$output" || -L "$output" ]]; then
            echo "--output must point to a Mistle.app that does not exist yet: $output" >&2
            exit 1
        fi
        ;;
    *) echo "Usage: scripts/bundle.sh [--review | --output <path>/Mistle.app]" >&2; exit 1 ;;
esac
cd "$(dirname "$0")/.."

season=${ICON_SEASON-winter}
case "$season" in
    spring|summer|autumn|winter) ;;
    *)
        echo "Invalid ICON_SEASON '$season'. Expected spring, summer, autumn or winter." >&2
        exit 1
        ;;
esac

min_macos=14.0
export MACOSX_DEPLOYMENT_TARGET="$min_macos"
mkdir -p "$(dirname "$output")"
work=$(mktemp -d "$(dirname "$output")/.mistle.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/Mistle.app"
helper="$app/Contents/Helpers/Home.app"
xcrun actool "$PWD/assets/art/brand/icons/$season/AppIcon.icon" \
    --compile "$work" --app-icon AppIcon --platform macosx --target-device mac \
    --minimum-deployment-target "$min_macos" --output-partial-info-plist /dev/null \
    --output-format human-readable-text >&2

for bundle in "$app" "$helper"; do
    mkdir -p "$bundle/Contents/"{MacOS,Resources}
    # The icns that actool writes stops at 256 px; the shipped one has every size.
    cp "$work/Assets.car" "assets/art/brand/icons/$season/AppIcon.icns" "$bundle/Contents/Resources/"
done
scripts/fetch-sparkle.sh "$work/sparkle"
framework="$app/Contents/Frameworks/Sparkle.framework"
mkdir "$app/Contents/Frameworks"
mv "$work/sparkle/Sparkle.framework" "$framework"
cp "$work/sparkle/LICENSE" "$app/Contents/Resources/Sparkle-LICENSE.txt"
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
cp assets/LICENSE.md "$app/Contents/Resources/Art-LICENSE.md"
# Non-sandboxed apps run the downloader and installer launcher in-process.
rm -rf "$framework"/{,Versions/B/}{Headers,PrivateHeaders,Modules,XPCServices}

swift scripts/bundle-wallpapers.swift assets/art/wallpapers/winter "$app"
cat=assets/art/cat-3d/kiri.mcat
if [[ -f $cat ]]; then
    signature=$(sed -n 's/.*SIGNATURE.*b"\(MCAT3D[0-9]*\)".*/\1/p' crates/effects-render/src/cat/frames.rs)
    [[ -n $signature && "$(head -c 8 "$cat")" == "$signature" ]] || { echo "Build the cat again: $cat is from another version" >&2; exit 1; }
    mkdir "$app/Contents/Resources/Cat3D"
    cp "$cat" "$app/Contents/Resources/Cat3D/"
else
    echo "$cat is missing: this copy has no cat." >&2
fi
cp assets/art/Tree.png assets/art/Gifts.png assets/art/Snowman.png assets/art/flakes.svg assets/art/flakes.json \
    crates/effects-core/src/tr.json "$helper/Contents/Resources/"

# Copy the exact Metal library embedded in the agent. Other Cargo profiles can
# leave older builds in the same directory, so use this build's reported OUT_DIR.
target_dir=${CARGO_TARGET_DIR:-target}
cargo build --locked --release -p agent --target-dir "$target_dir" --target aarch64-apple-darwin \
    --message-format=json-render-diagnostics > "$work/build.jsonl"
swift - "$work/build.jsonl" "$helper/Contents/Resources/Aurora.metallib" <<'SWIFT'
import Foundation
let args = CommandLine.arguments
let lines = try String(contentsOfFile: args[1], encoding: .utf8).split(separator: "\n")
let libraries = try lines.compactMap { line -> URL? in
    guard let event = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
          event["reason"] as? String == "build-script-executed",
          let package = event["package_id"] as? String, package.contains("/crates/platform-mac#"),
          let path = event["out_dir"] as? String else { return nil }
    return URL(fileURLWithPath: path).appendingPathComponent("snow.metallib")
}
guard libraries.count == 1 else {
    fputs("Expected one Metal library from platform-mac\n", stderr)
    exit(1)
}
try FileManager.default.copyItem(at: libraries[0], to: URL(fileURLWithPath: args[2]))
SWIFT
cargo build --locked --release -p agent --target-dir "$target_dir" --target x86_64-apple-darwin
home=(swift build -c release --package-path apps/home --arch arm64 --arch x86_64)
"${home[@]}"
home_bin="$("${home[@]}" --show-bin-path)/Home"

lipo -create "$target_dir"/{aarch64,x86_64}-apple-darwin/release/agent -output "$app/Contents/MacOS/Mistle"
cp "$home_bin" "$helper/Contents/MacOS/Home"
cp -R "$(dirname "$home_bin")/Home_HomeCore.bundle" "$helper/Contents/Resources/"
swift - "$helper" assets/art/ui/png <<'SWIFT'
import Foundation
import ImageIO
let args = CommandLine.arguments
guard let home = Bundle(path: args[1]),
      let url = home.url(forResource: "Home_HomeCore", withExtension: "bundle"),
      let icons = Bundle(url: url) else { fatalError("Missing Home resources") }
let names = try FileManager.default.contentsOfDirectory(atPath: args[2]).filter { $0.hasSuffix(".png") }
guard !names.isEmpty else { fatalError("Missing UI artwork") }
for name in names {
    guard let file = icons.url(forResource: name, withExtension: nil),
          let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          CGImageSourceCreateImageAtIndex(source, 0, nil) != nil else { fatalError("Missing or invalid \(name)") }
}
print("Verified \(names.count) Home PNG resources")
SWIFT

version=${VERSION:-$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)"/\1/p' Cargo.toml | head -n 1)}
version=${version:-0.0.0}
build=${BUILD_NUMBER:-$(git rev-list --count HEAD 2>/dev/null || echo 1)}

plist() { # <path> <identifier> <name> <executable> <extra keys>
    cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$2</string>
<key>CFBundleName</key><string>$3</string>
<key>CFBundleExecutable</key><string>$4</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>tr</string></array>
<key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
<key>NSHumanReadableCopyright</key><string>Copyright © 2026 Efe Koca</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleIconName</key><string>AppIcon</string>
<key>LSMinimumSystemVersion</key><string>$min_macos</string>
<key>NSSupportsAutomaticGraphicsSwitching</key><true/>
$5
</dict></plist>
PLIST
}
plist "$app" app.getmistle.mistle Mistle Mistle "<key>LSUIElement</key><true/>
<key>SUFeedURL</key><string>https://getmistle.app/appcast.xml</string>
<key>SUPublicEDKey</key><string>/h+VMSULFs8YJ3bVWrTW7hEMEbFd2Jg9P3jdt1MPtKg=</string>
<key>SURequireSignedFeed</key><true/>
<key>SURequireFeedBundleIdentifier</key><true/>
<key>SUVerifyUpdateBeforeExtraction</key><true/>
<key>SUAllowsPackageUpdates</key><false/>
<key>SUEnableJavaScript</key><false/>
<key>SUEnableSystemProfiling</key><false/>
<key>SUEnableAutomaticChecks</key><true/>
<key>SUScheduledCheckInterval</key><integer>86400</integer>
<key>SUAllowsAutomaticUpdates</key><false/>
<key>SUAutomaticallyUpdate</key><false/>"
plist "$helper" app.getmistle.mistle.home Mistle Home ""

source scripts/mac-code.sh
sign_local() {
    codesign -f --timestamp=none -s "${SIGN:--}" "$1"
}
mac_code "$app" sign_local
codesign --verify --deep --strict "$app"

# Publish atomically. Only our standard builds can be swapped back into the
# scratch directory for cleanup. Even a concurrent --output must never overwrite.
swift - "$app" "$output" "${1-}" <<'SWIFT'
import Foundation
let args = CommandLine.arguments
let output = URL(fileURLWithPath: args[2])
let replace = args[3] != "--output"
    && (try? output.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == false
    && Bundle(url: output)?.bundleIdentifier == "app.getmistle.mistle"
if renamex_np(args[1], args[2], UInt32(replace ? RENAME_SWAP : RENAME_EXCL)) != 0 {
    perror("Cannot install bundle at \(args[2])")
    exit(1)
}
SWIFT
echo "$output"
