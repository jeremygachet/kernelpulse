#!/bin/sh
# Removes what install.sh installed. The history, the settings and the API keys are kept unless
# their removal is asked for. Only files named here are deleted, never a whole folder.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"

usage() {
    cat <<'TEXT'
Usage: uninstall.sh [--prefix DIR] [--purge-data] [--quiet]

  --prefix DIR   where KernelPulse is installed (default: ~/.local)
  --purge-data   also delete the history, the settings and the API keys (cannot be undone)
  --quiet        ask nothing: the data is kept unless --purge-data is given
TEXT
}

prefix=${HOME:?}/.local
purge=
quiet=
while [ $# -gt 0 ]; do
    case $1 in
    --prefix) prefix=${2?"--prefix needs a folder"}; shift ;;
    --purge-data) purge=--purge-data ;;
    --quiet) quiet=1 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
    esac
    shift
done
set_places "$prefix"
[ -e "$bin/$app" ] || [ -e "$bin/$collector" ] || [ -e "$lib/uninstall.sh" ] ||
    die "refused: $prefix holds no file of KernelPulse"

if [ -z "$quiet$purge" ]; then
    echo "The programs of $bin will be removed."
    printf 'Also delete the history, the settings and the API keys? This cannot be undone [y/N] '
    read -r answer || answer=
    case $answer in
    y | Y | yes | o | O | oui) purge=--purge-data ;;
    esac
fi

stop_running

code=0
if [ -e "$bin/$collector" ]; then
    # The collector is still needed to try again: nothing else is removed after a failure.
    # shellcheck disable=SC2086 # empty or one option
    "$bin/$collector" --uninstall $purge ||
        die "the automatic start or the data could not be removed; the programs are still installed"
else
    echo "warning: $bin/$collector is missing, so the automatic start and the data are left as they are. Install again, then uninstall, to remove them."
    code=1
fi

# The scripts come last: an uninstallation that stops halfway can be started again.
rm -f "${desktop:?}" "${bin:?}/${app:?}" "${bin:?}/${collector:?}"
rm -f "${lib:?}/common.sh" "${lib:?}/uninstall.sh"
rmdir "${lib:?}" 2>/dev/null || true
echo "KernelPulse is removed from $prefix"
exit $code
