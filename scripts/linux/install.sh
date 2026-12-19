#!/bin/sh
# Installs KernelPulse for the current user, under ~/.local. Run it again to update. The
# installation is complete or it changes nothing: when a step fails, the previous version is put
# back and started again. An update never switches the automatic start on or off.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"

usage() {
    cat <<'TEXT'
Usage: install.sh [--source DIR] [--prefix DIR] [--autostart]

  --source DIR   folder of the two programs (default: this folder if they are there,
                 otherwise target/release of the repository)
  --prefix DIR   where to install (default: ~/.local)
  --autostart    also start the collector with the session
TEXT
}

source=
prefix=${HOME:?}/.local
autostart=
while [ $# -gt 0 ]; do
    case $1 in
    --source) source=${2:?"--source needs a folder"}; shift ;;
    --prefix) prefix=${2?"--prefix needs a folder"}; shift ;;
    --autostart) autostart=1 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
    esac
    shift
done
set_places "$prefix"
if [ -z "$source" ]; then
    source=$here
    [ -f "$source/$collector" ] || source=$here/../../target/release
fi
for name in $app $collector; do
    [ -f "$source/$name" ] || die "$source/$name is missing"
done
# Also proves that these programs run on this machine.
version=$("$source/$collector" --version) || die "$source/$collector does not run"

refuse_folder() {
    for path in "$1" "$1.new" "$1.old"; do
        [ ! -d "$path" ] || die "refused: $path is a folder"
    done
}
replace() {
    if [ -e "$1" ]; then
        mv "$1" "$1.old" || return 1
    fi
    mv "$1.new" "$1"
}
undo() {
    if [ -e "$1.old" ]; then
        mv -f "$1.old" "$1" || lost="$lost $1"
    elif [ ! -e "$1.new" ]; then
        # Moved in, with nothing to replace.
        rm -f "${1:?}" || lost="$lost $1"
    fi
}
# On every way out: complete or undo, start the collector again, say what is in place.
stage=checking
before=
restart=
stopped=
lost=
finish() {
    code=$?
    trap - EXIT
    trap '' INT TERM HUP
    set +e
    [ "$stage" != replacing ] || each_file undo
    # Once complete the .old files go; after a failure, the .new ones.
    if [ "$stage" != checking ] && [ -z "$lost" ]; then
        each_file repair
        rmdir "${lib:?}" 2>/dev/null
    fi
    if [ -n "$restart" ] && [ -z "$(running "$collector")" ]; then
        detach=setsid
        command -v setsid >/dev/null || detach=nohup
        (
            # The collector must not inherit the ignored signals.
            trap - INT TERM HUP
            exec "$detach" "$bin/$collector"
        ) >/dev/null 2>&1 </dev/null &
        pid=$!
        sleep 1
        # Still running, or ended without an error.
        if kill -0 "$pid" 2>/dev/null || wait "$pid"; then
            echo "collector started again"
        else
            stopped=1
            echo "The collector is stopped and could not be started again." >&2
        fi
    fi
    if [ "$stage" = complete ]; then
        echo "$version is installed in $prefix"
        echo "to remove it: sh \"$lib/uninstall.sh\" --prefix \"$prefix\""
        exit "${stopped:-0}"
    fi
    [ "$code" -ne 0 ] || code=1
    if [ -n "$lost" ]; then
        echo "The installation is incomplete and could not be undone for:$lost. Install again." >&2
    elif [ "$stage" = checking ]; then
        echo "Nothing was changed." >&2
    elif [ -n "$before" ]; then
        echo "Nothing was updated: $before is still in place in $prefix." >&2
    else
        echo "Nothing was installed." >&2
    fi
    exit "$code"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

each_file refuse_folder
restart=$(running "$collector")
each_file repair
if [ -e "$bin/$collector" ]; then
    before=$("$bin/$collector" --version 2>/dev/null </dev/null) || before="the previous version"
fi

# Every copy is complete and checked before anything is stopped or replaced.
stage=copying
mkdir -p "$bin" "$lib" "${desktop%/*}"
for name in $app $collector; do
    cp "$source/$name" "$bin/$name.new"
    chmod 755 "$bin/$name.new"
    cmp -s "$source/$name" "$bin/$name.new" || die "$bin/$name.new differs from $source/$name"
done
for name in common.sh uninstall.sh; do
    cp "$here/$name" "$lib/$name.new"
done
cat >"$desktop.new" <<TEXT
[Desktop Entry]
Type=Application
Name=KernelPulse
Comment=Process monitor
Exec="$bin/$app"
Terminal=false
Categories=System;Monitor;
TEXT

stage=replacing
stop_running
each_file replace || die "a file could not be replaced"
echo "copied and checked: $bin/$app, $bin/$collector"
echo "menu entry: $desktop"

# From here a signal waits: the recorded hash and the program in place must agree.
trap '' INT TERM HUP
# Last: it changes nothing when it fails. The recorded hash has to follow the program, but
# whether it starts with the session is the choice of the user.
if [ -n "$autostart" ]; then
    "$bin/$collector" --install-autostart || die "the automatic start could not be set"
else
    "$bin/$collector" --refresh-autostart || die "the automatic start could not be set"
fi
stage=complete
