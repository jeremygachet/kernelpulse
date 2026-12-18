#!/bin/sh
# Tests of install.sh and uninstall.sh (run by `cargo test -p kernelpulse-collector --test
# setup_scripts`). Fake programs and a temporary home: an installed KernelPulse is never touched.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
root=$(cd "$root" && pwd -P)
failed=0
started_pids=
cleanup() {
    for pid in $started_pids; do kill -9 "$pid" 2>/dev/null || true; done
    rm -rf "${root:?}"
}
trap cleanup EXIT

export HOME="$root/home t é st"
export KP_TEST_LOG="$root/calls.log"
src="$root/source"
prefix="$HOME/.local"
mkdir -p "$src" "$HOME" "$root/outside/bin" "$root/other/bin"
: >"$KP_TEST_LOG"

check() {
    what=$1
    shift
    if "$@"; then echo "ok   $what"; else echo "FAIL $what"; failed=$((failed + 1)); fi
}
not() { ! "$@"; }
# run ANSWER SCRIPT [ARGUMENT...]
run() {
    answer=$1
    shift
    : >"$KP_TEST_LOG"
    code=0
    echo "$answer" | sh "$@" >"$root/out" 2>&1 || code=$?
}
calls() { tr '\n' ',' <"$KP_TEST_LOG"; }
runs_from() { [ "$(readlink "/proc/$1/exe" 2>/dev/null)" = "$2" ]; }

# The fake programs log their arguments.
for name in kernelpulse kernelpulse-collector; do
    cat >"$src/$name" <<'FAKE'
#!/bin/sh
case ${1-} in
--version) echo "kernelpulse-collector 9.8.7"; exit 0 ;;
--autostart-status) echo "autostart: ${KP_TEST_STATUS:-not installed}"; exit 0 ;;
esac
echo "$*" >>"$KP_TEST_LOG"
exit "${KP_TEST_EXIT:-0}"
FAKE
    chmod 755 "$src/$name"
done
# A running program is recognised by its executable: a copy of the shell, waiting. Sets started.
start() {
    cat /bin/sh >"$1.new"
    chmod 755 "$1.new"
    mv -f "$1.new" "$1"
    "$1" -c 'while :; do sleep 1; done' >/dev/null 2>&1 &
    started=$!
    started_pids="$started_pids $started"
    tries=0
    until runs_from "$started" "$1"; do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || { echo "FAIL cannot start $1"; exit 1; }
        sleep 0.05
    done
}

ln -s "$root/outside" "$root/link"
for bad in '' / relative "$root/../x" "$root/link" "$root/a\$b"; do
    run '' "$here/install.sh" --source "$src" --prefix "$bad"
    check "install refuses '$bad'" grep -q refused "$root/out"
    run '' "$here/uninstall.sh" --prefix "$bad" --quiet --purge-data
    check "uninstall refuses '$bad'" grep -q refused "$root/out"
    check "  and runs nothing" [ ! -s "$KP_TEST_LOG" ]
done
run '' "$here/uninstall.sh" --quiet
check "uninstall refuses a folder without our files" grep -q refused "$root/out"

run '' "$here/install.sh" --source "$src"
check "install: $(cat "$root/out")" [ "$code" -eq 0 ]
check "  the programs are there" [ -x "$prefix/bin/kernelpulse-collector" ]
check "  so is the menu entry" grep -qF "Exec=\"$prefix/bin/kernelpulse\"" "$prefix/share/applications/kernelpulse.desktop"
check "  the automatic start is left alone" [ ! -s "$KP_TEST_LOG" ]

start "$root/other/bin/kernelpulse-collector"
theirs=$started
start "$prefix/bin/kernelpulse"
mine=$started
export KP_TEST_STATUS='installed (Ok)'
run '' "$here/install.sh" --source "$src"
unset KP_TEST_STATUS
check "update: $(cat "$root/out")" [ "$code" -eq 0 ]
check "  the running program is stopped" not runs_from "$mine" "$prefix/bin/kernelpulse"
check "  the one of another folder is not" runs_from "$theirs" "$root/other/bin/kernelpulse-collector"
check "  the new hash is recorded" [ "$(calls)" = "--install-autostart," ]

export KP_TEST_EXIT=1
run '' "$prefix/lib/kernelpulse/uninstall.sh" --quiet
unset KP_TEST_EXIT
check "uninstall reports a failure of the collector" [ "$code" -ne 0 ]
check "  and can be started again" [ -e "$prefix/bin/kernelpulse-collector" ]

touch "$prefix/bin/mine"
run '' "$prefix/lib/kernelpulse/uninstall.sh"
check "uninstall: $(cat "$root/out")" [ "$code" -eq 0 ]
check "  the data is kept by default" [ "$(calls)" = "--uninstall," ]
check "  only our files are deleted" [ "$(find "$prefix" -type f)" = "$prefix/bin/mine" ]

run '' "$here/install.sh" --source "$src" --autostart
check "install --autostart registers the collector" [ "$(calls)" = "--install-autostart," ]
run y "$prefix/lib/kernelpulse/uninstall.sh"
check "the data goes when the answer is yes" [ "$(calls)" = "--uninstall --purge-data," ]

run '' "$here/install.sh" --source "$src"
mv "$prefix/bin/kernelpulse-collector" "$root/away"
run '' "$here/uninstall.sh" --quiet
check "a missing collector is reported" [ "$code" -eq 1 ]
check "  the rest is removed" [ ! -e "$prefix/bin/kernelpulse" ]

[ "$failed" -eq 0 ] || { echo "$failed failed"; exit 1; }
echo "all passed"
