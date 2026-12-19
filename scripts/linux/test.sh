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
'') echo started >>"$KP_TEST_LOG"; exit "${KP_TEST_START_EXIT:-0}" ;;
esac
echo "$*" >>"$KP_TEST_LOG"
[ -z "${KP_TEST_SIGNAL-}" ] || kill -TERM "$PPID"
exit "${KP_TEST_EXIT:-0}"
FAKE
    chmod 755 "$src/$name"
done
newer="$root/newer"
mkdir -p "$newer"
for name in kernelpulse kernelpulse-collector; do
    sed 's/9\.8\.7/9.9.0/' "$src/$name" >"$newer/$name"
    chmod 755 "$newer/$name"
done
# Everything an update can change.
state() { find "$prefix" -type f -exec cksum {} + | sort; }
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
check "  the automatic start is left alone" [ "$(calls)" = "--refresh-autostart," ]

# Updates that fail.
before=$(state)
mkdir "$prefix/bin/kernelpulse.new"
run '' "$here/install.sh" --source "$newer"
check "an obstacle is reported: $(cat "$root/out")" grep -q "Nothing was changed" "$root/out"
rmdir "$prefix/bin/kernelpulse.new"
start "$prefix/bin/kernelpulse-collector"
mine=$started
running=$(state)
# A disk that fills up at the second copy.
mkdir "$root/tools"
cat >"$root/tools/cp" <<'CP'
#!/bin/sh
case $2 in */kernelpulse-collector.new) echo "No space left on device" >&2; exit 1 ;; esac
exec /bin/cp "$@"
CP
chmod 755 "$root/tools/cp"
saved=$PATH
PATH="$root/tools:$PATH"
run '' "$here/install.sh" --source "$newer"
PATH=$saved
check "a full disk is reported: $(cat "$root/out")" grep -q "Nothing was updated" "$root/out"
check "  nothing was stopped" runs_from "$mine" "$prefix/bin/kernelpulse-collector"
check "  the previous version is intact" [ "$(state)" = "$running" ]
export KP_TEST_EXIT=1
run '' "$here/install.sh" --source "$newer" --autostart
unset KP_TEST_EXIT
check "an automatic start that fails is reported: $(cat "$root/out")" [ "$code" -ne 0 ]
check "  with the version in place" grep -q "is still in place in $prefix" "$root/out"
check "  the previous version is intact" [ "$(state)" = "$running" ]
check "  its collector is started again" grep -q "collector started again" "$root/out"
cp "$src/kernelpulse-collector" "$prefix/bin/kernelpulse-collector.new"
mv -f "$prefix/bin/kernelpulse-collector.new" "$prefix/bin/kernelpulse-collector"
check "  (back to the first version)" [ "$(state)" = "$before" ]

# A first installation that fails leaves nothing.
export KP_TEST_EXIT=1
run '' "$here/install.sh" --source "$src" --prefix "$root/fresh"
unset KP_TEST_EXIT
check "a first installation that fails is reported" grep -q "Nothing was installed" "$root/out"
check "  and leaves no file" [ -z "$(find "$root/fresh" -type f)" ]

# The leftovers of an installation that the computer stopped halfway.
mv "$prefix/bin/kernelpulse" "$prefix/bin/kernelpulse.old"
echo half >"$prefix/lib/kernelpulse/common.sh.new"

start "$root/other/bin/kernelpulse-collector"
theirs=$started
start "$prefix/bin/kernelpulse-collector"
mine=$started
run '' "$here/install.sh" --source "$newer"
check "update: $(cat "$root/out")" [ "$code" -eq 0 ]
check "  the running program is stopped" not runs_from "$mine" "$prefix/bin/kernelpulse-collector"
check "  the one of another folder is not" runs_from "$theirs" "$root/other/bin/kernelpulse-collector"
tries=0
until grep -q started "$KP_TEST_LOG" || [ "$tries" -ge 100 ]; do
    tries=$((tries + 1))
    sleep 0.05
done
check "  the hash is recorded, then the collector runs again" [ "$(calls)" = "--refresh-autostart,started," ]
check "  the new version is there" cmp -s "$newer/kernelpulse" "$prefix/bin/kernelpulse"
check "  no temporary file is left" [ "$(find "$prefix" -type f | wc -l)" -eq 5 ]

# Stopped while the new hash is recorded: the hash and the program in place must agree.
run '' "$here/install.sh" --source "$src"
export KP_TEST_SIGNAL=1
run '' "$here/install.sh" --source "$newer"
unset KP_TEST_SIGNAL
check "a signal after the hash was recorded keeps the new version: $(cat "$root/out")" cmp -s "$newer/kernelpulse-collector" "$prefix/bin/kernelpulse-collector"
check "  and completes the installation" [ "$code" -eq 0 ]

start "$prefix/bin/kernelpulse-collector"
export KP_TEST_START_EXIT=1
run '' "$here/install.sh" --source "$newer"
unset KP_TEST_START_EXIT
check "a collector that does not start again is reported: $(cat "$root/out")" [ "$code" -ne 0 ]
check "  in plain words" grep -q "collector is stopped and could not be started again" "$root/out"
check "  and not as started" not grep -q "collector started again" "$root/out"

export KP_TEST_EXIT=1
run '' "$prefix/lib/kernelpulse/uninstall.sh" --quiet
unset KP_TEST_EXIT
check "uninstall reports a failure of the collector" [ "$code" -ne 0 ]
check "  and can be started again" [ -e "$prefix/bin/kernelpulse-collector" ]

touch "$prefix/bin/mine" "$prefix/bin/kernelpulse.new"
mv "$prefix/bin/kernelpulse-collector" "$prefix/bin/kernelpulse-collector.old"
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
