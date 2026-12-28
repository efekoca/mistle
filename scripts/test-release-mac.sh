#!/bin/bash
# Lightweight offline test suite for scripts/release-mac.sh using mock binaries
# under /tmp. Never invokes real codesign, hdiutil, xcrun, spctl, or network.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
script="$root/scripts/release-mac.sh"

bash -n "$script"

tmp=$(mktemp -d /tmp/mistle-release-test.XXXXXX)
trap 'rm -rf "$tmp"' EXIT

mock_bin="$tmp/bin"
log_file="$tmp/mock.log"
mkdir -p "$mock_bin"

# Mock lipo: reads "#ARCH: <archs>" from stub executable files.
cat > "$mock_bin/lipo" <<'EOF'
#!/bin/bash
set -euo pipefail
[[ "${1-}" == "-archs" && $# -eq 2 ]] || { echo "mock lipo: unexpected args: $*" >&2; exit 2; }
line=$(grep -m1 '^#ARCH:' "$2" || true)
[[ -n "$line" ]] || { echo "mock lipo: not a stub binary: $2" >&2; exit 1; }
printf '%s\n' "${line#\#ARCH: }"
EOF

# Mock codesign: stores signature metadata inside app bundles or as DMG trailer lines.
cat > "$mock_bin/codesign" <<'EOF'
#!/bin/bash
set -euo pipefail
printf 'codesign %s\n' "$*" >> "$MOCK_LOG"

mode=""
sign_id=""
runtime=0
timestamp=""
deep=0
target=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        -f|--force) shift ;;
        -s|--sign) mode="sign"; sign_id=$2; shift 2 ;;
        --options)
            [[ "$2" == "runtime" ]] && runtime=1
            shift 2
            ;;
        --timestamp) timestamp="Dec 21, 2026 at 15:00:00"; shift ;;
        --timestamp=none) timestamp="none"; shift ;;
        --verify) mode="verify"; shift ;;
        --display|-d) mode="display"; shift ;;
        --deep) deep=1; shift ;;
        --strict) shift ;;
        --verbose=*|-v|-vv|-vvv|-vvvv) shift ;;
        *) target=$1; shift ;;
    esac
done

sig_file_for() {
    local t=$1
    if [[ -d "$t" ]]; then
        printf '%s/Contents/_CodeSignature/mock-sig\n' "$t"
    else
        printf '%s\n' "$t"
    fi
}

read_sig_block() {
    local t=$1
    if [[ -d "$t" ]]; then
        local sf="$t/Contents/_CodeSignature/mock-sig"
        [[ -f "$sf" ]] || return 1
        cat "$sf"
    else
        grep -q '^#MOCK_SIG_BEGIN$' "$t" 2>/dev/null || return 1
        awk '/^#MOCK_SIG_BEGIN$/{p=1;next} /^#MOCK_SIG_END$/{p=0} p{print}' "$t"
    fi
}

case "$mode" in
    sign)
        [[ $deep -eq 0 ]] || exit 2
        flags="0x0(none)"
        [[ $runtime -eq 1 ]] && flags="0x10000(runtime)"
        if [[ -d "$target" ]]; then
            id=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$target/Contents/Info.plist")
            mkdir -p "$target/Contents/_CodeSignature"
            {
                printf 'Executable=%s\n' "$target"
                printf 'Identifier=%s\n' "$id"
                printf 'CodeDirectory v=20500 size=100 flags=%s hashes=1+1 location=embedded\n' "$flags"
                if [[ "$sign_id" == "-" ]]; then
                    printf 'Signature=adhoc\n'
                else
                    printf 'Authority=%s\n' "$sign_id"
                    printf 'Authority=Developer ID Certification Authority\n'
                fi
                if [[ -n "$timestamp" ]]; then
                    printf 'Timestamp=%s\n' "$timestamp"
                fi
            } > "$target/Contents/_CodeSignature/mock-sig"
        else
            # Strip any prior mock signature block from DMG before appending new one.
            awk '/^#MOCK_SIG_BEGIN$/{skip=1;next} /^#MOCK_SIG_END$/{skip=0;next} !skip{print}' "$target" > "$target.tmp"
            mv "$target.tmp" "$target"
            {
                printf '#MOCK_SIG_BEGIN\n'
                printf 'Executable=%s\n' "$target"
                printf 'Identifier=%s\n' "$(basename "$target" .dmg)"
                printf 'Format=disk image\n'
                printf 'CodeDirectory v=20100 size=100 flags=%s hashes=1+1 location=embedded\n' "$flags"
                if [[ "$sign_id" == "-" ]]; then
                    printf 'Signature=adhoc\n'
                else
                    printf 'Authority=%s\n' "$sign_id"
                    printf 'Authority=Developer ID Certification Authority\n'
                fi
                if [[ -n "$timestamp" ]]; then
                    printf 'Timestamp=%s\n' "$timestamp"
                fi
                printf '#MOCK_SIG_END\n'
            } >> "$target"
        fi
        ;;
    verify)
        if [[ -d "$target" ]]; then
            [[ -f "$target/Contents/_CodeSignature/mock-sig" ]] || { echo "code object is not signed at all: $target" >&2; exit 1; }
            if [[ -f "$target/Contents/_CodeSignature/invalid" ]]; then
                echo "invalid signature: $target" >&2
                exit 1
            fi
            if [[ $deep -eq 1 && -d "$target/Contents/Helpers/Home.app" ]]; then
                [[ -f "$target/Contents/Helpers/Home.app/Contents/_CodeSignature/mock-sig" ]] || exit 1
                [[ ! -f "$target/Contents/Helpers/Home.app/Contents/_CodeSignature/invalid" ]] || exit 1
            fi
        else
            grep -q '^#MOCK_SIG_BEGIN$' "$target" 2>/dev/null || { echo "not signed: $target" >&2; exit 1; }
            if grep -q '^#MOCK_INVALID$' "$target" 2>/dev/null; then
                echo "invalid signature: $target" >&2
                exit 1
            fi
        fi
        ;;
    display)
        read_sig_block "$target" >&2 || { echo "not signed: $target" >&2; exit 1; }
        ;;
    *)
        echo "mock codesign: unknown mode: $*" >&2
        exit 2
        ;;
esac
EOF

# Mock hdiutil: verifies create args and Applications symlink, writes/verifies fake DMG.
cat > "$mock_bin/hdiutil" <<'EOF'
#!/bin/bash
set -euo pipefail
printf 'hdiutil %s\n' "$*" >> "$MOCK_LOG"

sub=${1-}
shift || true
case "$sub" in
    create)
        volname="" srcfolder="" format="" out=""
        while [[ $# -gt 0 ]]; do
            case "$1" in
                -volname) volname=$2; shift 2 ;;
                -srcfolder) srcfolder=$2; shift 2 ;;
                -format) format=$2; shift 2 ;;
                -imagekey) shift 2 ;;
                *) out=$1; shift ;;
            esac
        done
        [[ "$volname" == "Mistle" ]] || { echo "mock hdiutil: bad volname $volname" >&2; exit 1; }
        [[ "$format" == "UDZO" ]] || { echo "mock hdiutil: bad format $format" >&2; exit 1; }
        [[ -d "$srcfolder/Mistle.app" ]] || { echo "mock hdiutil: missing Mistle.app in srcfolder" >&2; exit 1; }
        [[ -L "$srcfolder/Applications" && "$(readlink "$srcfolder/Applications")" == "/Applications" ]] || {
            echo "mock hdiutil: missing /Applications symlink" >&2
            exit 1
        }
        [[ -s "$srcfolder/.DS_Store" && -s "$srcfolder/.background/window.tiff" ]] || {
            echo "mock hdiutil: missing the window's layout or picture" >&2
            exit 1
        }
        [[ ! -e "$out" ]] || { echo "mock hdiutil: refusing overwrite $out" >&2; exit 1; }
        {
            printf 'MOCK-UDZO-DMG\n'
            printf 'volname=%s\n' "$volname"
            printf 'app_sig=%s\n' "$(grep -m1 '^Authority=' "$srcfolder/Mistle.app/Contents/_CodeSignature/mock-sig" || true)"
        } > "$out"
        echo "created: $out"
        ;;
    verify)
        dmg=${1-}
        [[ -f "$dmg" ]] && head -n 1 "$dmg" | grep -qx 'MOCK-UDZO-DMG' || {
            echo "mock hdiutil: corrupt dmg $dmg" >&2
            exit 1
        }
        ;;
    *)
        echo "mock hdiutil: unsupported subcommand: $sub" >&2
        exit 2
        ;;
esac
EOF

# Mock xcrun: handles notarytool submit/wait and stapler staple/validate with real XML plists.
cat > "$mock_bin/xcrun" <<'EOF'
#!/bin/bash
set -euo pipefail
printf 'xcrun %s\n' "$*" >> "$MOCK_LOG"

tool=${1-}
shift || true
case "$tool" in
    notarytool)
        sub=${1-}
        shift || true
        case "$sub" in
            submit)
                [[ "${MOCK_SUBMIT_FAIL:-0}" == "0" ]] || { echo "mock submit error" >&2; exit 1; }
                dmg=$1; shift
                profile="" fmt=""
                while [[ $# -gt 0 ]]; do
                    case "$1" in
                        --keychain-profile) profile=$2; shift 2 ;;
                        --output-format) fmt=$2; shift 2 ;;
                        --wait) echo "mock notarytool: --wait must not be used on submit" >&2; exit 2 ;;
                        *) shift ;;
                    esac
                done
                [[ -n "$profile" && "$fmt" == "plist" ]] || { echo "mock submit: missing profile/plist" >&2; exit 2; }
                id=${MOCK_SUBMISSION_ID:-11111111-2222-3333-4444-555555555555}
                cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>id</key><string>$id</string>
<key>message</key><string>Successfully uploaded file</string>
<key>path</key><string>$dmg</string>
</dict></plist>
PLIST
                ;;
            wait)
                id=$1; shift
                profile="" fmt=""
                while [[ $# -gt 0 ]]; do
                    case "$1" in
                        --keychain-profile) profile=$2; shift 2 ;;
                        --output-format) fmt=$2; shift 2 ;;
                        *) shift ;;
                    esac
                done
                [[ -n "$profile" && "$fmt" == "plist" ]] || { echo "mock wait: missing profile/plist" >&2; exit 2; }
                if [[ "${MOCK_WAIT_FAIL:-0}" == "1" ]]; then
                    echo "mock wait interrupted" >&2
                    exit 130
                fi
                status=${MOCK_WAIT_STATUS:-Accepted}
                cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>id</key><string>$id</string>
<key>message</key><string>Processing complete</string>
<key>status</key><string>$status</string>
</dict></plist>
PLIST
                ;;
            *)
                echo "mock notarytool: unexpected subcommand: $sub" >&2
                exit 2
                ;;
        esac
        ;;
    stapler)
        sub=${1-}
        shift || true
        [[ "${1-}" == "-v" ]] && shift
        dmg=${1-}
        case "$sub" in
            staple)
                printf '#MOCK_TICKET_STAPLED\n' >> "$dmg"
                echo "The staple and validate action worked!"
                ;;
            validate)
                grep -q '^#MOCK_TICKET_STAPLED$' "$dmg" || { echo "No ticket stapled" >&2; exit 65; }
                echo "The validate action worked!"
                ;;
            *)
                echo "mock stapler: unexpected subcommand: $sub" >&2
                exit 2
                ;;
        esac
        ;;
    *)
        echo "mock xcrun: unexpected tool: $tool" >&2
        exit 2
        ;;
esac
EOF

# Mock spctl: requires --assess --type open --context context:primary-signature and stapled ticket.
cat > "$mock_bin/spctl" <<'EOF'
#!/bin/bash
set -euo pipefail
printf 'spctl %s\n' "$*" >> "$MOCK_LOG"

has_assess=0 has_open=0 has_ctx=0 dmg=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --assess|-a) has_assess=1; shift ;;
        --type|-t)
            [[ "$2" == "open" ]] && has_open=1
            shift 2
            ;;
        --context)
            [[ "$2" == "context:primary-signature" ]] && has_ctx=1
            shift 2
            ;;
        --verbose=*|-v|-vv) shift ;;
        *) dmg=$1; shift ;;
    esac
done
[[ $has_assess -eq 1 && $has_open -eq 1 && $has_ctx -eq 1 ]] || {
    echo "mock spctl: bad flags" >&2
    exit 2
}
if [[ "${MOCK_SPCTL_MODE:-pass}" == "disabled" ]]; then
    echo "assessments disabled" >&2
    exit 0
fi
if [[ "${MOCK_SPCTL_MODE:-pass}" == "fail" ]] || ! grep -q '^#MOCK_TICKET_STAPLED$' "$dmg"; then
    printf '%s: rejected\nsource=Unnotarized Developer ID\n' "$dmg" >&2
    exit 3
fi
printf '%s: accepted\nsource=Notarized Developer ID\norigin=Developer ID Application: Test Corp (TEAM123456)\n' "$dmg" >&2
EOF

chmod +x "$mock_bin"/{lipo,codesign,hdiutil,xcrun,spctl}

export PATH="$mock_bin:$PATH"
export MOCK_LOG="$log_file"

make_plist() {
    local dest=$1 id=$2 exec_name=$3
    cat > "$dest" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleName</key><string>Mistle</string>
<key>CFBundleExecutable</key><string>$exec_name</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>42</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
}

make_fake_app() {
    local app=$1 main_arch=${2:-"arm64 x86_64"} helper_arch=${3:-"arm64 x86_64"} main_id=${4:-"app.getmistle.mistle"}
    local helper="$app/Contents/Helpers/Home.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" \
             "$helper/Contents/MacOS" "$helper/Contents/Resources"
    make_plist "$app/Contents/Info.plist" "$main_id" "Mistle"
    make_plist "$helper/Contents/Info.plist" "app.getmistle.mistle.home" "Home"
    printf '#!/bin/sh\n#ARCH: %s\n' "$main_arch" > "$app/Contents/MacOS/Mistle"
    printf '#!/bin/sh\n#ARCH: %s\n' "$helper_arch" > "$helper/Contents/MacOS/Home"
    chmod +x "$app/Contents/MacOS/Mistle" "$helper/Contents/MacOS/Home"
    local framework="$app/Contents/Frameworks/Sparkle.framework"
    local version="$framework/Versions/B"
    mkdir -p "$framework/Contents" "$version/Updater.app/Contents"
    make_plist "$framework/Contents/Info.plist" org.sparkle-project.Sparkle Sparkle
    make_plist "$version/Updater.app/Contents/Info.plist" org.sparkle-project.Updater Updater
    echo "Autoupdate" > "$version/Autoupdate"
    chmod +x "$version/Autoupdate"
    # Ad-hoc sign like bundle.sh does by default.
    codesign -f --timestamp=none -s - "$helper"
    codesign -f --timestamp=none -s - "$app"
}

assert_fail() {
    local desc=$1
    shift
    if "$@" >/dev/null 2>&1; then
        echo "FAIL: expected failure for: $desc" >&2
        exit 1
    fi
}

snapshot_dir() {
    (cd "$1" && find . -type f | sort | while IFS= read -r f; do shasum -a 256 "$f"; done)
}

DEV_ID="Developer ID Application: Test Corp (TEAM123456)"

# 1. Input validation and safety checks.
valid_app="$tmp/input/Mistle.app"
make_fake_app "$valid_app"
before_snap=$(snapshot_dir "$valid_app")

assert_fail "missing SIGN" env -u SIGN "$script" "$valid_app" "$tmp/out-no-sign"
assert_fail "ad-hoc SIGN=-" env SIGN="-" "$script" "$valid_app" "$tmp/out-adhoc"
assert_fail "Apple Development SIGN" env SIGN="Apple Development: Test" "$script" "$valid_app" "$tmp/out-dev"
assert_fail "empty Developer ID name" env SIGN="Developer ID Application:" "$script" "$valid_app" "$tmp/out-empty-dev"
assert_fail "standard target/bundle path" env SIGN="$DEV_ID" "$script" "$valid_app" "$root/target/bundle/should-not-create"

mkdir -p "$tmp/existing-out"
assert_fail "existing output directory" env SIGN="$DEV_ID" "$script" "$valid_app" "$tmp/existing-out"
assert_fail "output inside input app" env SIGN="$DEV_ID" "$script" "$valid_app" "$valid_app/Contents/out"

ln -s "$valid_app" "$tmp/Mistle.app"
assert_fail "symlinked input app" env SIGN="$DEV_ID" "$script" "$tmp/Mistle.app" "$tmp/out-sym"

bad_arch_app="$tmp/bad-arch/Mistle.app"
make_fake_app "$bad_arch_app" "arm64" "arm64 x86_64"
assert_fail "single-arch main executable" env SIGN="$DEV_ID" "$script" "$bad_arch_app" "$tmp/out-arch1"

bad_helper_arch="$tmp/bad-helper-arch/Mistle.app"
make_fake_app "$bad_helper_arch" "arm64 x86_64" "x86_64"
assert_fail "single-arch helper executable" env SIGN="$DEV_ID" "$script" "$bad_helper_arch" "$tmp/out-arch2"

bad_id_app="$tmp/bad-id/Mistle.app"
make_fake_app "$bad_id_app" "arm64 x86_64" "arm64 x86_64" "com.wrong.app"
assert_fail "wrong bundle identifier" env SIGN="$DEV_ID" "$script" "$bad_id_app" "$tmp/out-id"

bad_sig_app="$tmp/bad-sig/Mistle.app"
make_fake_app "$bad_sig_app"
touch "$bad_sig_app/Contents/_CodeSignature/invalid"
assert_fail "invalid input signature" env SIGN="$DEV_ID" "$script" "$bad_sig_app" "$tmp/out-sig"

missing="$tmp/missing/Mistle.app"
make_fake_app "$missing"
rm "$missing/Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate"
assert_fail "missing Autoupdate" env SIGN="$DEV_ID" "$script" "$missing" "$tmp/out-missing"

# 2. Local packaging & Developer ID signing happy path.
: > "$log_file"
out_dir="$tmp/release-1"
SIGN="$DEV_ID" "$script" "$valid_app" "$out_dir" >/dev/null

# Input bundle must remain untouched.
after_snap=$(snapshot_dir "$valid_app")
[[ "$before_snap" == "$after_snap" ]] || { echo "FAIL: input app was modified" >&2; exit 1; }

# Output directory must contain strictly Mistle.app and Mistle.dmg.
entries=$(ls -A "$out_dir" | sort)
expected_entries=$(printf 'Mistle.app\nMistle.dmg')
[[ "$entries" == "$expected_entries" ]] || {
    echo "FAIL: unexpected output entries: $entries" >&2
    exit 1
}

# Must not call xcrun or spctl during default local mode.
if grep -Eq '^(xcrun|spctl) ' "$log_file"; then
    echo "FAIL: local packaging must not invoke xcrun or spctl" >&2
    cat "$log_file" >&2
    exit 1
fi

assert_signed() { # <code, innermost first>
    local got
    got=$(grep '^codesign --force --sign .* --options runtime --timestamp ' "$log_file" | sed 's|.*/||')
    [[ "$got" == "$(printf '%s\n' "$@")" ]] || { echo "FAIL: signed in the wrong order:" $got >&2; exit 1; }
}
assert_signed Autoupdate Updater.app Sparkle.framework Home.app Mistle.app
# Verify signing order and exact flags: helper before main app (with runtime+timestamp) before DMG (timestamp, no runtime).
helper_line=$(grep -n '^codesign --force --sign .* --options runtime --timestamp .*Home\.app$' "$log_file" | head -n 1 | cut -d: -f1)
app_line=$(grep -n '^codesign --force --sign .* --options runtime --timestamp .*Mistle\.app$' "$log_file" | head -n 1 | cut -d: -f1)
dmg_line=$(grep -n '^codesign --force --sign .* --timestamp .*Mistle\.dmg$' "$log_file" | head -n 1 | cut -d: -f1)
[[ -n "$helper_line" && -n "$app_line" && -n "$dmg_line" ]] || { echo "FAIL: missing expected codesign calls" >&2; cat "$log_file" >&2; exit 1; }
[[ $helper_line -lt $app_line && $app_line -lt $dmg_line ]] || { echo "FAIL: wrong signing order" >&2; exit 1; }
if grep -q '^codesign --force --sign .*--options runtime.*Mistle\.dmg$' "$log_file"; then
    echo "FAIL: DMG should not be signed with --options runtime" >&2
    exit 1
fi

# 2b. Paths with spaces and fresh single-command notarize happy path.
spaced_app="$tmp/my input dir/Mistle.app"
make_fake_app "$spaced_app"
xpc="$spaced_app/Contents/Frameworks/Sparkle.framework/Versions/B/XPCServices/Downloader.xpc"
mkdir -p "$xpc/Contents"
make_plist "$xpc/Contents/Info.plist" org.sparkle-project.Downloader Downloader
spaced_out="$tmp/my release dir"
: > "$log_file"
SIGN="$DEV_ID" "$script" "$spaced_app" "$spaced_out" >/dev/null
assert_signed Autoupdate Updater.app Downloader.xpc Sparkle.framework Home.app Mistle.app
grep -q 'preserve-metadata=entitlements .*Downloader.xpc$' "$log_file"
"$script" notarize "$spaced_out/Mistle.dmg" "my-notary-profile" >/dev/null
[[ -f "$spaced_out/Mistle.dmg.notary-id" ]] || { echo "FAIL: missing state file after fresh notarize" >&2; exit 1; }
grep -q '^xcrun notarytool submit ' "$log_file" || { echo "FAIL: missing submit on fresh notarize" >&2; exit 1; }
grep -q '^xcrun notarytool wait ' "$log_file" || { echo "FAIL: missing wait on fresh notarize" >&2; exit 1; }
grep -q '^xcrun stapler staple ' "$log_file" || { echo "FAIL: missing staple on fresh notarize" >&2; exit 1; }
grep -q '^xcrun stapler validate ' "$log_file" || { echo "FAIL: missing validate on fresh notarize" >&2; exit 1; }
grep -q '^spctl --assess --type open --context context:primary-signature ' "$log_file" || { echo "FAIL: missing spctl on fresh notarize" >&2; exit 1; }

# 3. Notarize rejects unsigned / ad-hoc DMG without uploading.
: > "$log_file"
unsigned_dmg="$tmp/unsigned.dmg"
printf 'MOCK-UDZO-DMG\n' > "$unsigned_dmg"
assert_fail "unsigned dmg notarize" "$script" notarize "$unsigned_dmg" "test-profile"
adhoc_dmg="$tmp/adhoc.dmg"
cp "$unsigned_dmg" "$adhoc_dmg"
codesign --force --sign - "$adhoc_dmg"
grep -qx 'Signature=adhoc' "$adhoc_dmg" || { echo "FAIL: the ad hoc DMG is not signed" >&2; exit 1; }
assert_fail "ad hoc dmg notarize" "$script" notarize "$adhoc_dmg" "test-profile"
if grep -q '^xcrun ' "$log_file"; then
    echo "FAIL: an unsigned or ad hoc DMG triggered xcrun" >&2
    exit 1
fi

# 4. Interrupted notarize -> refuse duplicate submit -> resume without re-upload.
: > "$log_file"
dmg="$out_dir/Mistle.dmg"
state_file="${dmg}.notary-id"
assert_fail "resume without saved ID" "$script" notarize --resume "$dmg" "test-profile"

if MOCK_WAIT_FAIL=1 "$script" notarize "$dmg" "test-profile" >"$tmp/wait.log" 2>&1; then
    echo "FAIL: interrupted wait succeeded" >&2
    exit 1
fi
grep -q 'exit 130.*notarize --resume' "$tmp/wait.log" || {
    echo "FAIL: interrupted wait lost its exit code or resume hint" >&2
    exit 1
}
[[ -f "$state_file" ]] || { echo "FAIL: submission ID was not saved before wait" >&2; exit 1; }
submit_count=$(grep -c '^xcrun notarytool submit ' "$log_file")
[[ $submit_count -eq 1 ]] || { echo "FAIL: expected 1 submit, got $submit_count" >&2; exit 1; }
if grep -Eq '^xcrun stapler|^spctl ' "$log_file"; then
    echo "FAIL: stapler/spctl must not run after interrupted wait" >&2
    exit 1
fi

# Plain notarize must refuse to re-submit when state file already exists.
assert_fail "refuse duplicate submit" "$script" notarize "$dmg" "test-profile"
submit_count=$(grep -c '^xcrun notarytool submit ' "$log_file")
[[ $submit_count -eq 1 ]] || { echo "FAIL: duplicate submit occurred" >&2; exit 1; }

# Resume completes wait, staple, validate, and spctl without re-submitting.
"$script" notarize --resume "$dmg" "test-profile" >/dev/null
submit_count=$(grep -c '^xcrun notarytool submit ' "$log_file")
[[ $submit_count -eq 1 ]] || { echo "FAIL: resume re-submitted DMG" >&2; exit 1; }
grep -q '^xcrun stapler staple ' "$log_file" || { echo "FAIL: missing stapler staple" >&2; exit 1; }
grep -q '^xcrun stapler validate ' "$log_file" || { echo "FAIL: missing stapler validate" >&2; exit 1; }
grep -q '^spctl --assess --type open --context context:primary-signature ' "$log_file" || { echo "FAIL: missing spctl" >&2; exit 1; }

# 5. Tampered DMG refused on --resume.
out_dir2="$tmp/release-2"
SIGN="$DEV_ID" "$script" "$valid_app" "$out_dir2" >/dev/null
dmg2="$out_dir2/Mistle.dmg"
assert_fail "interrupted wait 2" env MOCK_WAIT_FAIL=1 "$script" notarize "$dmg2" "test-profile"
# Re-sign after modification so signature is still valid, testing checksum mismatch.
printf 'tampered\n' >> "$dmg2"
codesign --force --sign "$DEV_ID" --timestamp "$dmg2"
assert_fail "checksum mismatch on resume" "$script" notarize --resume "$dmg2" "test-profile"

# 6. Invalid Apple notarization status stops safely without stapling.
out_dir3="$tmp/release-3"
SIGN="$DEV_ID" "$script" "$valid_app" "$out_dir3" >/dev/null
dmg3="$out_dir3/Mistle.dmg"
: > "$log_file"
assert_fail "invalid notarization status" env MOCK_WAIT_STATUS=Invalid "$script" notarize "$dmg3" "test-profile"
if grep -Eq '^xcrun stapler|^spctl ' "$log_file"; then
    echo "FAIL: stapler/spctl ran on Invalid status" >&2
    exit 1
fi
[[ -f "${dmg3}.notary-id" ]] || { echo "FAIL: state file lost on Invalid status" >&2; exit 1; }

# 7. Gatekeeper assessments disabled or failed after staple -> resume verifies without re-stapling.
out_dir4="$tmp/release-4"
SIGN="$DEV_ID" "$script" "$valid_app" "$out_dir4" >/dev/null
dmg4="$out_dir4/Mistle.dmg"
: > "$log_file"
assert_fail "spctl assessments disabled" env MOCK_SPCTL_MODE=disabled "$script" notarize "$dmg4" "test-profile"
staple_count=$(grep -c '^xcrun stapler staple ' "$log_file")
[[ $staple_count -eq 1 ]] || { echo "FAIL: expected 1 staple, got $staple_count" >&2; exit 1; }

"$script" notarize --resume "$dmg4" "test-profile" >/dev/null
submit_count=$(grep -c '^xcrun notarytool submit ' "$log_file")
staple_count=$(grep -c '^xcrun stapler staple ' "$log_file")
[[ $submit_count -eq 1 && $staple_count -eq 1 ]] || {
    echo "FAIL: resume after staple re-submitted ($submit_count) or re-stapled ($staple_count)" >&2
    exit 1
}

echo "All release-mac.sh mock tests passed."
