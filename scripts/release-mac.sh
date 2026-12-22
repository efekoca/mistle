#!/bin/bash
# Prepares a verified, Developer ID-signed Mistle.app and compressed read-only
# Mistle.dmg from an existing bundle.sh build without modifying the input app.
# The default command is strictly local and never uploads anything.
#
# Usage examples:
#   SIGN="Developer ID Application: Example Corp (TEAMID)" \
#     scripts/release-mac.sh target/bundle/Mistle.app target/release/v0.1.0
#
#   scripts/release-mac.sh notarize target/release/v0.1.0/Mistle.dmg my-notary-profile
#
#   scripts/release-mac.sh notarize --resume target/release/v0.1.0/Mistle.dmg my-notary-profile
set -euo pipefail

source "$(dirname "$0")/mac-code.sh"

APP_BUNDLE_ID="app.getmistle.mistle"
HELPER_BUNDLE_ID="app.getmistle.mistle.home"
PLIST_BUDDY="/usr/libexec/PlistBuddy"

work=""
created_out=""
published=0

cleanup() {
    if [[ -n "${work:-}" && -d "$work" ]]; then
        rm -rf "$work"
    fi
    if [[ "${published:-0}" -eq 0 && -n "${created_out:-}" && -d "$created_out" ]]; then
        rmdir "$created_out" 2>/dev/null || true
    fi
}
trap cleanup EXIT

usage() {
    cat >&2 <<'EOF'
Usage:
  SIGN="Developer ID Application: ..." scripts/release-mac.sh <input>/Mistle.app <new-output-dir>
  scripts/release-mac.sh notarize [--resume] <path>/Mistle.dmg <keychain-profile>
EOF
}

die() {
    echo "release-mac: $*" >&2
    exit 1
}

strip_trailing_slashes() {
    local p=$1
    while [[ "$p" != "/" && "$p" == */ ]]; do
        p=${p%/}
    done
    printf '%s\n' "$p"
}

make_abs() {
    local p=$1
    if [[ "$p" == /* ]]; then
        printf '%s\n' "$p"
    else
        printf '%s/%s\n' "$PWD" "$p"
    fi
}

# Resolves a path whose final components do not exist yet without creating anything.
resolve_future_path() {
    local target=$1
    local cur=$target
    local tail=""
    local base next real_base
    while [[ ! -e "$cur" && ! -L "$cur" ]]; do
        base=$(basename "$cur")
        case "$base" in
            .|..) die "Output path must not contain '.' or '..' under nonexistent directories: $target" ;;
        esac
        if [[ -n "$tail" ]]; then
            tail="$base/$tail"
        else
            tail="$base"
        fi
        next=$(dirname "$cur")
        [[ "$next" != "$cur" ]] || break
        cur=$next
    done
    [[ -d "$cur" ]] || die "Output path parent is not a directory: $cur"
    real_base=$(cd "$cur" && pwd -P)
    if [[ -z "$tail" ]]; then
        printf '%s\n' "$real_base"
    elif [[ "$real_base" == "/" ]]; then
        printf '/%s\n' "$tail"
    else
        printf '%s/%s\n' "$real_base" "$tail"
    fi
}

plist_get() {
    local plist=$1 key=$2 value
    # PlistBuddy also writes parse errors to stdout for empty or truncated files.
    if value=$("$PLIST_BUDDY" -c "Print :$key" "$plist" 2>/dev/null); then
        printf '%s\n' "$value"
    fi
}

verify_bundle_plist() {
    local bundle=$1 expected_id=$2 expected_exec=$3
    local plist="$bundle/Contents/Info.plist"
    local actual_id actual_exec pkg_type short_ver bundle_ver
    [[ -f "$plist" && ! -L "$plist" ]] || die "Missing Info.plist: $plist"
    actual_id=$(plist_get "$plist" CFBundleIdentifier)
    actual_exec=$(plist_get "$plist" CFBundleExecutable)
    pkg_type=$(plist_get "$plist" CFBundlePackageType)
    short_ver=$(plist_get "$plist" CFBundleShortVersionString)
    bundle_ver=$(plist_get "$plist" CFBundleVersion)
    [[ "$actual_id" == "$expected_id" ]] || die "Unexpected CFBundleIdentifier in $plist: '${actual_id:-missing}' (expected $expected_id)"
    [[ "$actual_exec" == "$expected_exec" ]] || die "Unexpected CFBundleExecutable in $plist: '${actual_exec:-missing}' (expected $expected_exec)"
    [[ "$pkg_type" == "APPL" ]] || die "Unexpected CFBundlePackageType in $plist: '${pkg_type:-missing}' (expected APPL)"
    [[ -n "$short_ver" ]] || die "Missing CFBundleShortVersionString in $plist"
    [[ -n "$bundle_ver" ]] || die "Missing CFBundleVersion in $plist"
}

verify_universal_binary() {
    local bin=$1
    local archs has_arm64=0 has_x86_64=0 arch
    [[ -f "$bin" && ! -L "$bin" && -x "$bin" ]] || die "Missing executable: $bin"
    archs=$(lipo -archs "$bin") || die "Failed to inspect architectures: $bin"
    for arch in $archs; do
        case "$arch" in
            arm64) has_arm64=1 ;;
            x86_64) has_x86_64=1 ;;
            *) die "Unexpected architecture '$arch' in $bin (expected arm64 and x86_64 only)" ;;
        esac
    done
    if [[ $has_arm64 -ne 1 || $has_x86_64 -ne 1 ]]; then
        die "Expected universal arm64+x86_64 binary ($bin), found: ${archs:-none}"
    fi
}

verify_signature_identifier() {
    local target=$1 expected_id=$2
    local info
    if ! info=$(codesign --display --verbose=4 "$target" 2>&1); then
        printf '%s\n' "$info" >&2
        die "Failed to inspect code signature: $target"
    fi
    if ! grep -Fqx "Identifier=$expected_id" <<< "$info"; then
        printf '%s\n' "$info" >&2
        die "Unexpected code signature identifier for $target (expected $expected_id)"
    fi
}

verify_developer_id_signature() {
    local target=$1 kind=$2 expected_id=$3
    local info
    if ! info=$(codesign --display --verbose=4 "$target" 2>&1); then
        printf '%s\n' "$info" >&2
        die "Failed to inspect code signature: $target"
    fi
    if grep -Fqx "Signature=adhoc" <<< "$info"; then
        die "Ad-hoc signature is not allowed for release: $target"
    fi
    if ! grep -Eq '^Authority=Developer ID Application: .+' <<< "$info"; then
        printf '%s\n' "$info" >&2
        die "Expected Developer ID Application signature: $target"
    fi
    if ! grep -Eq '^Timestamp=.+' <<< "$info" || grep -Fqx "Timestamp=none" <<< "$info"; then
        printf '%s\n' "$info" >&2
        die "Expected secure timestamp on signature: $target"
    fi
    if [[ -n "$expected_id" ]] && ! grep -Fqx "Identifier=$expected_id" <<< "$info"; then
        printf '%s\n' "$info" >&2
        die "Expected signature Identifier=$expected_id: $target"
    fi
    if [[ "$kind" == "app" ]]; then
        if ! grep -Eq '^CodeDirectory .*flags=0x[0-9a-fA-F]+\(([^)]*,)?runtime(,[^)]*)?\)' <<< "$info"; then
            printf '%s\n' "$info" >&2
            die "Expected hardened runtime flag on signature: $target"
        fi
    fi
}

verify_input_app() {
    local app=$1
    local helper="$app/Contents/Helpers/Home.app"
    [[ -d "$app" && ! -L "$app" ]] || die "Input must be an existing Mistle.app directory (not a symlink): $app"
    [[ "$(basename "$app")" == "Mistle.app" ]] || die "Input bundle must be named Mistle.app: $app"
    [[ -d "$helper" && ! -L "$helper" ]] || die "Missing helper bundle: $helper"

    verify_bundle_plist "$app" "$APP_BUNDLE_ID" "Mistle"
    verify_bundle_plist "$helper" "$HELPER_BUNDLE_ID" "Home"
    verify_universal_binary "$app/Contents/MacOS/Mistle"
    verify_universal_binary "$helper/Contents/MacOS/Home"

    codesign --verify --strict "$helper" || die "Input helper signature is invalid: $helper"
    codesign --verify --deep --strict "$app" || die "Input app signature is invalid: $app"
    verify_signature_identifier "$helper" "$HELPER_BUNDLE_ID"
    verify_signature_identifier "$app" "$APP_BUNDLE_ID"
}

validate_sign_identity() {
    local sha1_re='^[0-9A-Fa-f]{40}$'
    case "${SIGN-}" in
        "")
            die "SIGN must be set to a Developer ID Application signing identity."
            ;;
        "Developer ID Application: "?*)
            ;;
        *)
            if [[ ! "$SIGN" =~ $sha1_re ]]; then
                die "SIGN must be a 'Developer ID Application: ...' identity (or 40-char SHA-1), got: $SIGN"
            fi
            ;;
    esac
}

sha256_file() {
    shasum -a 256 "$1" | awk '{print $1}'
}

write_notary_state() {
    local path=$1 id=$2 sha=$3 stapled=$4
    local dir tmp
    dir=$(dirname "$path")
    tmp=$(mktemp "$dir/.notary-id.XXXXXX")
    if ! {
        printf 'id=%s\n' "$id"
        printf 'sha256=%s\n' "$sha"
        printf 'stapled=%s\n' "$stapled"
    } > "$tmp"; then
        rm -f "$tmp"
        die "Failed to write notarization state: $path"
    fi
    if ! mv "$tmp" "$path"; then
        rm -f "$tmp"
        die "Failed to save notarization state: $path"
    fi
}

notary_id=""
notary_sha256=""
notary_stapled="0"

read_notary_state() {
    local path=$1 line key val
    notary_id=""
    notary_sha256=""
    notary_stapled="0"
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ -z "$line" ]] && continue
        case "$line" in
            *=*)
                key=${line%%=*}
                val=${line#*=}
                case "$key" in
                    id) notary_id=$val ;;
                    sha256) notary_sha256=$val ;;
                    stapled) notary_stapled=$val ;;
                esac
                ;;
        esac
    done < "$path"
}

sign_release() {
    local path=$1
    set -- --force --sign "$SIGN" --options runtime --timestamp
    if [[ "$path" == */Downloader.xpc ]]; then
        set -- "$@" --preserve-metadata=entitlements
    fi
    codesign "$@" "$path"
    codesign --verify --strict --verbose=2 "$path"
    verify_developer_id_signature "$path" app ""
}

cmd_package() {
    if [[ $# -ne 2 ]]; then
        usage
        exit 1
    fi
    local raw_input=$1 raw_out=$2
    [[ -n "$raw_input" && "$raw_input" != -* ]] || die "Invalid input path: $raw_input"
    [[ -n "$raw_out" && "$raw_out" != -* ]] || die "Invalid output directory: $raw_out"

    validate_sign_identity

    local input_app out_dir repo_root input_real out_real out_parent
    input_app=$(make_abs "$(strip_trailing_slashes "$raw_input")")
    out_dir=$(make_abs "$(strip_trailing_slashes "$raw_out")")
    [[ "$out_dir" != "/" ]] || die "Output directory cannot be /"
    [[ ! -e "$out_dir" && ! -L "$out_dir" ]] || die "Output directory already exists (must be a new directory): $out_dir"

    verify_input_app "$input_app"

    repo_root=$(cd "$(dirname "$0")/.." && pwd -P)
    input_real=$(cd "$input_app" && pwd -P)
    out_real=$(resolve_future_path "$out_dir")

    case "$out_real" in
        "$input_real"|"$input_real"/*)
            die "Output directory must not be inside input bundle: $out_dir"
            ;;
        "$repo_root/target/bundle"|"$repo_root/target/bundle"/*|"$repo_root/target/review"|"$repo_root/target/review"/*)
            die "Output directory must not use standard bundle.sh paths: $out_dir"
            ;;
    esac

    out_parent=$(dirname "$out_dir")
    mkdir -p "$out_parent"
    mkdir "$out_dir"
    created_out=$out_dir

    # Stage beside out_dir so final mv into out_dir is an atomic same-filesystem rename.
    work=$(mktemp -d "$out_parent/.mistle-release.XXXXXX")
    local staged_app="$work/Mistle.app"
    local staged_helper="$staged_app/Contents/Helpers/Home.app"
    local dmg_root="$work/dmg-root"
    local staged_dmg="$work/Mistle.dmg"

    ditto "$input_app" "$staged_app"
    find "$staged_app" -name '.DS_Store' -delete
    xattr -cr "$staged_app" 2>/dev/null || true

    mac_code "$staged_app" sign_release
    verify_signature_identifier "$staged_helper" "$HELPER_BUNDLE_ID"
    verify_signature_identifier "$staged_app" "$APP_BUNDLE_ID"
    codesign --verify --deep --strict --verbose=2 "$staged_app"

    mkdir "$dmg_root"
    ditto "$staged_app" "$dmg_root/Mistle.app"
    ln -s /Applications "$dmg_root/Applications"
    # The window's picture and icon positions, from scripts/art/dmg-window.sh.
    mkdir "$dmg_root/.background"
    cp "$repo_root/packaging/mac/window.tiff" "$dmg_root/.background/"
    cp "$repo_root/packaging/mac/DS_Store" "$dmg_root/.DS_Store"

    hdiutil create \
        -volname "Mistle" \
        -srcfolder "$dmg_root" \
        -format UDZO \
        -imagekey zlib-level=9 \
        "$staged_dmg"

    codesign --force --sign "$SIGN" --timestamp "$staged_dmg"

    hdiutil verify "$staged_dmg"
    codesign --verify --strict --verbose=2 "$staged_dmg"
    verify_developer_id_signature "$staged_dmg" dmg ""

    mv "$staged_app" "$out_dir/Mistle.app"
    mv "$staged_dmg" "$out_dir/Mistle.dmg"
    published=1

    cat <<EOF
Prepared local release artifacts (not uploaded):
  $out_dir/Mistle.app
  $out_dir/Mistle.dmg

Next step (manual notarization):
  $0 notarize "$out_dir/Mistle.dmg" <keychain-profile>
EOF
}

cmd_notarize() {
    local resume=0
    case "${1-}" in
        --resume|resume)
            resume=1
            shift
            ;;
    esac
    if [[ $# -ne 2 ]]; then
        usage
        exit 1
    fi

    local raw_dmg=$1 profile=$2
    [[ -n "$raw_dmg" && "$raw_dmg" != -* ]] || die "Invalid DMG path: $raw_dmg"
    [[ -n "$profile" && "$profile" != -* ]] || die "Invalid keychain profile: $profile"

    local dmg dmg_dir dmg_base state_file
    dmg=$(make_abs "$(strip_trailing_slashes "$raw_dmg")")
    [[ -f "$dmg" && ! -L "$dmg" && -r "$dmg" ]] || die "DMG must be an existing readable file (not a symlink): $dmg"
    [[ "$dmg" == *.dmg ]] || die "Notarize target must be a .dmg file: $dmg"

    dmg_dir=$(cd "$(dirname "$dmg")" && pwd -P)
    dmg_base=$(basename "$dmg")
    dmg="$dmg_dir/$dmg_base"
    state_file="${dmg}.notary-id"

    [[ ! -L "$state_file" && ! -d "$state_file" ]] || die "Invalid notarization state path: $state_file"

    codesign --verify --strict --verbose=2 "$dmg"
    verify_developer_id_signature "$dmg" dmg ""

    work=$(mktemp -d "${TMPDIR:-/tmp}/mistle-notary.XXXXXX")

    local id_re='^[0-9A-Za-z-]+$'
    local sha_re='^[0-9a-fA-F]{64}$'
    local submission_id="" current_sha256="" already_stapled="0"
    current_sha256=$(sha256_file "$dmg")
    [[ "$current_sha256" =~ $sha_re ]] || die "Failed to compute SHA-256 for $dmg"

    if [[ $resume -eq 0 ]]; then
        if [[ -e "$state_file" ]]; then
            read_notary_state "$state_file"
            die "Existing notarization state found ($state_file, id=${notary_id:-unknown}). Refusing to re-submit. Resume with: $0 notarize --resume \"$dmg\" \"$profile\""
        fi
        [[ -w "$dmg" ]] || die "DMG must be writable for stapling: $dmg"

        local submit_plist="$work/submit.plist"
        xcrun notarytool submit "$dmg" \
            --keychain-profile "$profile" \
            --output-format plist > "$submit_plist"

        submission_id=$(plist_get "$submit_plist" id)
        if [[ -z "$submission_id" || ! "$submission_id" =~ $id_re ]]; then
            cat "$submit_plist" >&2
            die "Failed to parse submission ID from notarytool submit output."
        fi
        write_notary_state "$state_file" "$submission_id" "$current_sha256" "0"
        echo "Submitted to Apple notarization: $submission_id (saved in $state_file)" >&2
    else
        [[ -f "$state_file" ]] || die "No saved notarization state found at $state_file; cannot resume."
        read_notary_state "$state_file"
        [[ -n "$notary_id" && "$notary_id" =~ $id_re ]] || die "Corrupt submission ID in $state_file"
        [[ -n "$notary_sha256" && "$notary_sha256" =~ $sha_re ]] || die "Corrupt SHA-256 in $state_file"
        case "$notary_stapled" in
            0|1) ;;
            *) die "Corrupt stapled flag in $state_file" ;;
        esac
        if [[ "$current_sha256" != "$notary_sha256" ]]; then
            die "DMG checksum does not match $state_file (expected $notary_sha256, got $current_sha256). Refusing to resume."
        fi
        submission_id=$notary_id
        already_stapled=$notary_stapled
        echo "Resuming Apple notarization wait: $submission_id (from $state_file)" >&2
    fi

    local wait_plist="$work/wait.plist"
    local wait_rc=0 status=""
    xcrun notarytool wait "$submission_id" \
        --keychain-profile "$profile" \
        --output-format plist > "$wait_plist" || wait_rc=$?
    status=$(plist_get "$wait_plist" status)

    if [[ $wait_rc -ne 0 ]]; then
        if [[ -n "$status" && "$status" != "Accepted" ]]; then
            die "Notarization status for $submission_id is '$status'. Inspect log: xcrun notarytool log \"$submission_id\" --keychain-profile \"$profile\""
        fi
        die "notarytool wait failed (exit $wait_rc) for $submission_id. Resume without re-uploading: $0 notarize --resume \"$dmg\" \"$profile\""
    fi
    if [[ "$status" != "Accepted" ]]; then
        die "Notarization status for $submission_id is '${status:-unknown}' (expected Accepted). Inspect log: xcrun notarytool log \"$submission_id\" --keychain-profile \"$profile\""
    fi

    if [[ "$already_stapled" != "1" ]]; then
        [[ -w "$dmg" ]] || die "DMG must be writable for stapling: $dmg"
        xcrun stapler staple -v "$dmg"
        current_sha256=$(sha256_file "$dmg")
        write_notary_state "$state_file" "$submission_id" "$current_sha256" "1"
    fi

    codesign --verify --strict --verbose=2 "$dmg"
    xcrun stapler validate -v "$dmg"

    local spctl_out=""
    if ! spctl_out=$(spctl --assess --type open --context context:primary-signature --verbose=4 "$dmg" 2>&1); then
        printf '%s\n' "$spctl_out" >&2
        die "Gatekeeper assessment failed for $dmg"
    fi
    printf '%s\n' "$spctl_out" >&2
    if ! grep -Fq "accepted" <<< "$spctl_out" || ! grep -Fq "source=Notarized Developer ID" <<< "$spctl_out"; then
        die "Expected Gatekeeper acceptance with 'source=Notarized Developer ID' for $dmg"
    fi

    cat <<EOF
Notarized, stapled, and Gatekeeper-verified:
  $dmg
  Submission ID: $submission_id ($state_file)
EOF
}

case "${1-}" in
    -h|--help)
        usage
        exit 0
        ;;
    "")
        usage
        exit 1
        ;;
    notarize)
        shift
        cmd_notarize "$@"
        ;;
    *)
        cmd_package "$@"
        ;;
esac
