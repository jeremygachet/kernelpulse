# Shared by install.sh and uninstall.sh, and installed next to uninstall.sh. POSIX sh.

app=kernelpulse
collector=kernelpulse-collector

die() {
    echo "error: $*" >&2
    exit 1
}

# Sets bin, lib and desktop for an accepted prefix. No link is followed, the prefix included:
# what is removed is what install.sh wrote, where it wrote it.
set_places() {
    case $1 in
    /*[!/]*) ;;
    *) die "refused: '$1' is not an absolute folder" ;;
    esac
    case "$1/" in
    */../* | */./*) die "refused: '$1' contains . or .." ;;
    esac
    # These characters have a meaning in the Exec line of a .desktop file.
    case $1 in
    *[\"\`\$\\%]*) die "refused: '$1' contains a special character" ;;
    esac
    prefix=${1%/}
    bin=$prefix/bin
    lib=$prefix/lib/$app
    desktop=$prefix/share/applications/$app.desktop
    for folder in "$prefix" "$bin" "$prefix/lib" "$lib" "$prefix/share" "$prefix/share/applications"; do
        [ ! -L "$folder" ] || die "refused: $folder is a symbolic link"
    done
}

# Calls "$1 FILE" for every installed file, the scripts last: what stops halfway can be started
# again.
each_file() {
    for file in "$bin/$app" "$bin/$collector" "$desktop" "$lib/common.sh" "$lib/uninstall.sh"; do
        "$1" "$file" || return 1
    done
}

# An installation writes FILE.new, then keeps the previous file as FILE.old until it is complete.
# Cleans up after one that was interrupted: a file that only exists as FILE.old is put back.
repair() {
    if [ -e "$1.old" ] && [ ! -e "$1" ]; then
        mv "$1.old" "$1" || return 1
    fi
    rm -f "${1:?}.old" "${1:?}.new"
}

# Process ids of the programs started from this very folder. The kernel gives the real path (a
# home folder can be behind a link), and adds " (deleted)" once the file was replaced.
running() {
    real=$(cd "$bin" 2>/dev/null && pwd -P) || return 0
    for process in /proc/[0-9]*; do
        exe=$(readlink "$process/exe" 2>/dev/null) || continue
        for program in "$@"; do
            case $exe in
            "$real/$program" | "$real/$program (deleted)") echo "${process#/proc/}" ;;
            esac
        done
    done
}

# Stops these programs, and no other: the collector writes its history on SIGTERM. By force after
# 10 seconds.
stop_running() {
    pids=$(running "$app" "$collector")
    [ -n "$pids" ] || return 0
    # shellcheck disable=SC2086 # a list of numbers
    kill $pids 2>/dev/null || true
    how=stopped
    tries=0
    while [ -n "$(running "$app" "$collector")" ]; do
        tries=$((tries + 1))
        if [ "$tries" -gt 50 ]; then
            # shellcheck disable=SC2046 # a list of numbers
            kill -9 $(running "$app" "$collector") 2>/dev/null || true
            how="stopped by force, what was not written yet is lost"
            break
        fi
        sleep 0.2
    done
    echo "$how: $(echo "$pids" | tr '\n' ' ')"
}
