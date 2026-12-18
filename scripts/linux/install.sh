#!/bin/sh
# Installs KernelPulse for the current user, under ~/.local. Run it again to update.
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
# Also proves that these programs run on this machine, before anything is replaced.
version=$("$source/$collector" --version) || die "$source/$collector does not run"

# The automatic start records the hash of the program: an update has to record the new one.
if [ -e "$bin/$collector" ]; then
    case $("$source/$collector" --autostart-status) in
    *"autostart: installed"*) autostart=1 ;;
    esac
fi
restart=$(running "$collector")
stop_running

mkdir -p "$bin" "$lib" "${desktop%/*}"
# A new file each time (`--remove-destination`): writing into a running program fails, and
# writing through a link would change its target.
for name in $app $collector; do
    cp --remove-destination "$source/$name" "$bin/$name"
    chmod 755 "$bin/$name"
    cmp -s "$source/$name" "$bin/$name" || die "$bin/$name differs from $source/$name"
    echo "copied and checked: $bin/$name"
done
for name in common.sh uninstall.sh; do
    cp --remove-destination "$here/$name" "$lib/$name"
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
mv -f "$desktop.new" "$desktop"
echo "menu entry: $desktop"

if [ -n "$autostart" ]; then
    "$bin/$collector" --install-autostart || die "the programs are installed, not the automatic start"
fi
if [ -n "$restart" ]; then
    setsid "$bin/$collector" >/dev/null 2>&1 </dev/null &
    echo "collector started again"
fi
echo "$version is installed in $prefix"
echo "to remove it: sh \"$lib/uninstall.sh\" --prefix \"$prefix\""
