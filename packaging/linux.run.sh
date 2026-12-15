#!/bin/sh
set -eu

umask 077
data_dir=${XDG_DATA_HOME:-${HOME:?}/.local/share}
root="$data_dir/hutr-browser-app"
target="$root/@RELEASE_VERSION@"

complete() {
    [ -x "$1/hutr-browser" ] && [ -x "$1/chromium/chrome" ]
}

if ! complete "$target"; then
    if [ -e "$target" ]; then
        printf 'Incomplete installation: %s\n' "$target" >&2
        exit 1
    fi
    mkdir -p "$root"
    stage=$(mktemp -d "$root/.install-XXXXXXXX")
    trap 'rm -rf -- "$stage"' EXIT
    trap 'exit 1' HUP INT TERM
    start=$(awk '/^__HUTR_PAYLOAD__$/ { print NR + 1; exit }' "$0")
    [ -n "$start" ]
    tail -n "+$start" "$0" | tar -xzf - -C "$stage" --no-same-owner
    complete "$stage"
    if ! mv -T -- "$stage" "$target" && ! complete "$target"; then
        exit 1
    fi
    rm -rf -- "$stage"
    trap - EXIT HUP INT TERM
fi

if [ "${1-}" = "--install-only" ]; then
    printf '%s\n' "$target"
    exit 0
fi
exec "$target/hutr-browser" "$@"
exit 1
__HUTR_PAYLOAD__
