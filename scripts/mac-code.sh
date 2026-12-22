# Visit nested code inside out. Both local and Developer ID builds seal the same tree.
mac_code() {
    local app=$1 visit=$2 framework version path
    framework="$app/Contents/Frameworks/Sparkle.framework"
    version="$framework/Versions/B"
    for path in "$app/Contents" "$app/Contents/Frameworks" "$framework" "$framework/Versions" \
                "$version" "$version/Updater.app" "$app/Contents/Helpers" "$app/Contents/Helpers/Home.app"; do
        [[ -d "$path" && ! -L "$path" ]] || { echo "Invalid bundle directory: $path" >&2; return 1; }
    done
    [[ -x "$version/Autoupdate" && ! -L "$version/Autoupdate" && ! -L "$version/XPCServices" ]] || return 1
    "$visit" "$version/Autoupdate"
    "$visit" "$version/Updater.app"
    for path in "$version"/XPCServices/*.xpc; do
        [[ -d "$path" ]] || continue
        [[ ! -L "$path" ]] || return 1
        "$visit" "$path"
    done
    "$visit" "$framework"
    "$visit" "$app/Contents/Helpers/Home.app"
    "$visit" "$app"
}
