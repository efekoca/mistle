#!/bin/bash
# Local signed-feed fixture. Only the notarization ticket check is stubbed.
set -euo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d /private/tmp/mistle-appcast.XXXXXX)
trap 'rm -rf "$work"' EXIT
cd "$work"
umask 077
mkdir bin releases
export SPARKLE_KEY_FILE="$work/test.key"
openssl rand -base64 32 > "$SPARKLE_KEY_FILE"
umask 022
public=$(swift - "$SPARKLE_KEY_FILE" <<'SWIFT'
import CryptoKit
import Foundation
let data = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
let key = try Curve25519.Signing.PrivateKey(rawRepresentation: Data(base64Encoded: data, options: .ignoreUnknownCharacters)!)
print(key.publicKey.rawRepresentation.base64EncodedString())
SWIFT
)
cat > bin/xcrun <<'MOCK'
#!/bin/bash
[[ "$1" == stapler && "$2" == validate && -f "$3" ]]
MOCK
chmod +x bin/xcrun
app="disk/Mistle.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp /usr/bin/true "$app/MacOS/Mistle"
openssl rand -out "$app/Resources/data" 524288
archive() {
    cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>test.mistle.appcast</string>
<key>CFBundleName</key><string>Mistle</string>
<key>CFBundleExecutable</key><string>Mistle</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$1</string>
<key>CFBundleVersion</key><string>$2</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>SUFeedURL</key><string>https://getmistle.app/appcast.xml</string>
<key>SUPublicEDKey</key><string>$public</string>
<key>SURequireSignedFeed</key><true/>
<key>SURequireFeedBundleIdentifier</key><true/>
<key>SUVerifyUpdateBeforeExtraction</key><true/>
</dict></plist>
PLIST
    codesign --force -s - disk/Mistle.app
    hdiutil create -quiet -srcfolder disk -format UDZO "releases/Mistle-$1.dmg"
    echo "Changes in $1" > "releases/Mistle-$1.txt"
}
generate() {
    PATH="$work/bin:$PATH" CFFIXED_USER_HOME="$work" HOME="$work" "$scripts/appcast.sh" releases
}
archive 1.0 70
generate
cp releases/appcast.xml before
if generate; then echo "Accepted an equal build" >&2; exit 1; fi
cmp before releases/appcast.xml
archive 1.1 71
generate
feed=releases/appcast.xml
grep -Fq '/v1.0/Mistle-1.0.dmg' "$feed"
grep -Fq 'https://github.com/efekoca/mistle/releases/download/v1.1/Mistle-1.1.dmg' "$feed"
grep -Fq 'Changes in 1.1' "$feed"
grep -Fq 'sparkle:deltaFrom="70"' "$feed"
test -s releases/*.delta
cp "$feed" before
rm releases/Mistle-1.1.dmg
if generate; then echo "Accepted an older build" >&2; exit 1; fi
cmp before "$feed"
echo "Verified signed feed, notes, URLs, delta and increasing builds."
