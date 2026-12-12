//! Linux identification: desktop entries and package ownership.
//!
//! Sources, in this order: the catalog (path decides, the system folders belong to root), the
//! `.desktop` file that launches the program (name and icon), `dpkg -S` (which package ships
//! the file). Nothing here is signed: the signature of a program is `Packaged` when a package
//! manager owns the file (`dpkg`, `rpm`, `pacman`, or a snap / flatpak location), `Unsigned` when
//! at least one package manager was asked and none owns it, and `Unknown` when no package
//! manager could be asked (so "no package manager owns it" is never claimed without asking).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::catalog::{self, CatalogMatch};
use super::{AppIdentity, Env, IconSource, Identifier, Impersonation, Signature};
use crate::config::Os;
use crate::lang::Lang;

/// Folders that hold `.desktop` files, from the most specific to the system ones.
pub fn default_desktop_dirs(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for base in data_dirs(var) {
        dirs.push(base.join("applications"));
    }
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));
    dirs
}

/// Icon roots: theme folders (holding `hicolor/<size>/apps`) and flat icon folders.
pub fn default_icon_roots(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = var("HOME") {
        roots.push(PathBuf::from(home).join(".icons"));
    }
    for base in data_dirs(var) {
        roots.push(base.join("icons"));
        roots.push(base.join("pixmaps"));
    }
    roots
}

/// `$XDG_DATA_HOME` then the `$XDG_DATA_DIRS`, with the specification's defaults, plus the
/// Flatpak export folders.
fn data_dirs(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = var("HOME").filter(|h| !h.is_empty());
    match var("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => dirs.push(PathBuf::from(dir)),
        None => {
            if let Some(home) = &home {
                dirs.push(PathBuf::from(home).join(".local/share"));
            }
        }
    }
    match var("XDG_DATA_DIRS").filter(|d| !d.is_empty()) {
        Some(list) => dirs.extend(list.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)),
        None => {
            dirs.push(PathBuf::from("/usr/local/share"));
            dirs.push(PathBuf::from("/usr/share"));
        }
    }
    if let Some(home) = &home {
        dirs.push(PathBuf::from(home).join(".local/share/flatpak/exports/share"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    dirs
}

/// The two spellings of a path on systems with a merged `/usr` (`/usr/bin/ls` and `/bin/ls`):
/// package databases may record either. The given path comes first.
pub fn path_aliases(path: &Path) -> Vec<PathBuf> {
    let mut aliases = vec![path.to_path_buf()];
    if let Ok(rest) = path.strip_prefix("/usr") {
        for dir in ["bin", "sbin", "lib", "lib32", "lib64", "libx32"] {
            if rest.starts_with(dir) {
                aliases.push(Path::new("/").join(rest));
                break;
            }
        }
    } else if let Ok(rest) = path.strip_prefix("/") {
        for dir in ["bin", "sbin", "lib", "lib32", "lib64", "libx32"] {
            if rest.starts_with(dir) {
                aliases.push(Path::new("/usr").join(rest));
                break;
            }
        }
    }
    aliases
}

pub(super) fn identify(env: &Env, exe: &Path, lang: Lang) -> AppIdentity {
    let path = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let exists = path.is_file();

    let (package, signature) = if !exists {
        (None, Signature::Unknown)
    } else {
        match package_owner(env, &path) {
            Ownership::Owned { manager, package } => {
                (Some(package), Signature::Packaged { manager })
            }
            Ownership::NotOwned => (None, Signature::Unsigned),
            Ownership::Undetermined => (None, Signature::Unknown),
        }
    };
    let base = AppIdentity {
        display_name: name.clone(),
        publisher: None,
        signature,
        description: None,
        icon_key: None,
        package,
        impersonation: None,
    };

    match catalog::catalog_check_with(&name, &path, Os::Linux, &*env.vars) {
        // A program that borrows the name of a system program but lives elsewhere gets neither
        // the trusted description nor the (spoofable) look of a desktop entry.
        CatalogMatch::WrongPath { claimed } => AppIdentity {
            impersonation: Some(Impersonation { claimed }),
            ..base
        },
        CatalogMatch::Genuine(entry) => {
            let desktop = find_desktop_entry(env, &path, &name, lang);
            AppIdentity {
                display_name: entry
                    .title
                    .as_ref()
                    .map(|t| t.get(lang).to_string())
                    .or_else(|| desktop.as_ref().map(|d| d.name.clone()))
                    .unwrap_or(base.display_name),
                description: Some(entry.description.clone()),
                icon_key: desktop.and_then(|d| resolve_icon(env, &d.icon?)),
                ..base
            }
        }
        CatalogMatch::NotListed => match find_desktop_entry(env, &path, &name, lang) {
            Some(desktop) => AppIdentity {
                display_name: desktop.name.clone(),
                icon_key: desktop.icon.as_deref().and_then(|i| resolve_icon(env, i)),
                ..base
            },
            None => base,
        },
    }
}

pub(super) fn icon(identifier: &Identifier, exe: &Path) -> Option<IconSource> {
    let key = identifier.identify(exe, Lang::En).icon_key?;
    Some(IconSource::PngFile(PathBuf::from(key)))
}

// ---------------------------------------------------------------------------------------------
// Package ownership
// ---------------------------------------------------------------------------------------------

/// Who ships a file, as far as the installed package managers can tell.
enum Ownership {
    Owned {
        manager: String,
        package: String,
    },
    /// At least one package manager was asked and none owns the file.
    NotOwned,
    /// No package manager could be asked (none installed, or asking is turned off).
    Undetermined,
}

/// The snap or flatpak that holds `path`, from its location: those applications live in their
/// own folders (`/snap/<name>/<rev>/...`, `.../flatpak/app/<id>/...`) that no `dpkg` knows.
fn container_owner(path: &Path) -> Option<(&'static str, String)> {
    let text = path.to_string_lossy();
    for prefix in ["/snap/", "/var/lib/snapd/snap/"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            // `/snap/bin/<name>` is a launcher folder, not a snap.
            let name = rest.split('/').next().filter(|n| !n.is_empty())?;
            return (rest.contains('/') && name != "bin").then(|| ("snap", name.to_string()));
        }
    }
    let rest = flatpak_app_rest(&text)?;
    let id = rest.split('/').next().filter(|n| !n.is_empty())?;
    rest.contains('/').then(|| ("flatpak", id.to_string()))
}

/// The part of `text` below a real flatpak install root: the system one, or the per-user one
/// directly under a home folder. A `flatpak/app` folder anywhere else (`/tmp/x/flatpak/app/...`)
/// is not an install, so a binary dropped there must not be taken for a packaged one.
fn flatpak_app_rest(text: &str) -> Option<&str> {
    if let Some(rest) = text.strip_prefix("/var/lib/flatpak/app/") {
        return Some(rest);
    }
    let home_rest = text.strip_prefix("/root/").or_else(|| {
        text.strip_prefix("/home/")
            .and_then(|r| r.split_once('/'))
            .map(|(_, r)| r)
    })?;
    home_rest.strip_prefix(".local/share/flatpak/app/")
}

fn package_owner(env: &Env, path: &Path) -> Ownership {
    if let Some((manager, package)) = container_owner(path) {
        return Ownership::Owned {
            manager: manager.into(),
            package,
        };
    }
    if !env.use_package_managers {
        return Ownership::Undetermined;
    }
    let mut asked = false;
    for manager in MANAGERS {
        match manager.owner(path) {
            Answer::Owned(package) => {
                return Ownership::Owned {
                    manager: manager.name.into(),
                    package,
                };
            }
            Answer::NotOwned => asked = true,
            Answer::NotInstalled => {}
        }
    }
    if asked {
        Ownership::NotOwned
    } else {
        Ownership::Undetermined
    }
}

enum Answer {
    Owned(String),
    NotOwned,
    NotInstalled,
}

/// A system package manager that can say which package owns a file.
struct Manager {
    name: &'static str,
    program: &'static str,
    /// Arguments before the path.
    args: &'static [&'static str],
    /// Package name from the standard output of a successful run.
    parse: fn(&str) -> Option<String>,
}

const MANAGERS: &[Manager] = &[
    Manager {
        name: "dpkg",
        program: "dpkg",
        args: &["-S", "--"],
        parse: parse_dpkg_output,
    },
    Manager {
        name: "rpm",
        program: "rpm",
        args: &["-qf", "--queryformat", "%{NAME}\\n", "--"],
        parse: parse_first_line,
    },
    Manager {
        name: "pacman",
        program: "pacman",
        args: &["-Qoq", "--"],
        parse: parse_first_line,
    },
];

impl Manager {
    /// Asks the manager, trying both spellings of the path (`/bin` and `/usr/bin`).
    fn owner(&self, path: &Path) -> Answer {
        let mut asked = false;
        for alias in path_aliases(path) {
            let text = alias.to_string_lossy();
            // `dpkg -S` takes glob patterns: never pass one.
            if text.contains(['*', '?', '[', '\\']) {
                continue;
            }
            let output = match Command::new(self.program)
                .args(self.args)
                .arg(&alias)
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            {
                Ok(output) => output,
                // Not installed: no point in trying the other spelling.
                Err(_) => return Answer::NotInstalled,
            };
            asked = true;
            if output.status.success()
                && let Some(package) = (self.parse)(&String::from_utf8_lossy(&output.stdout))
            {
                return Answer::Owned(package);
            }
        }
        if asked {
            Answer::NotOwned
        } else {
            Answer::NotInstalled
        }
    }
}

/// First non-empty line of the output (`rpm -qf`, `pacman -Qoq`).
fn parse_first_line(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// First package name of `dpkg -S` output (`coreutils: /usr/bin/ls`, `pkg1, pkg2: /path`,
/// `libc6:amd64: /lib/...`); diversion lines are skipped.
fn parse_dpkg_output(output: &str) -> Option<String> {
    output
        .lines()
        .filter(|line| !line.starts_with("diversion by"))
        .find_map(|line| {
            let (packages, _file) = line.split_once(": ")?;
            let first = packages.split(',').next()?.trim();
            let package = first.split(':').next()?.trim();
            (!package.is_empty()).then(|| package.to_string())
        })
}

// ---------------------------------------------------------------------------------------------
// Desktop entries
// ---------------------------------------------------------------------------------------------

struct DesktopEntry {
    name: String,
    icon: Option<String>,
}

/// How a desktop entry relates to the executable, from the weakest to the strongest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    WindowClass,
    ExecName,
    ExecPath,
}

/// Programs that run other programs: a desktop entry whose `Exec` is one of them (`java -jar
/// game.jar`, `flatpak run org.x.App`, `python3 script.py`) says nothing about the program
/// itself, so such entries never label a process by its file name.
const GENERIC_LAUNCHERS: [&str; 33] = [
    "java",
    "javaw",
    "python",
    "perl",
    "ruby",
    "node",
    "nodejs",
    "php",
    "lua",
    "mono",
    "dotnet",
    "wine",
    "wine64",
    "wine-preloader",
    "flatpak",
    "snap",
    "sh",
    "bash",
    "dash",
    "zsh",
    "fish",
    "env",
    "sudo",
    "pkexec",
    "xdg-open",
    "gtk-launch",
    "gio",
    "systemd-run",
    "bwrap",
    "electron",
    "appimagelauncher",
    "gamemoderun",
    "xterm",
];

/// Whether `name` (a file name) is an interpreter or a launcher; versioned names such as
/// `python3.12` count.
fn is_generic_launcher(name: &str) -> bool {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let lowered = base.to_ascii_lowercase();
    GENERIC_LAUNCHERS.contains(&lowered.as_str())
}

/// Folders only root can write to. A program found there is what its name says; anywhere else
/// (`/tmp`, a home folder...) a file name proves nothing.
const SYSTEM_FOLDERS: [&str; 10] = [
    "/usr/",
    "/bin/",
    "/sbin/",
    "/lib/",
    "/lib32/",
    "/lib64/",
    "/libx32/",
    "/opt/",
    "/snap/",
    "/var/lib/flatpak/",
];

fn in_system_folder(path: &Path) -> bool {
    let text = path.to_string_lossy();
    SYSTEM_FOLDERS.iter().any(|dir| text.starts_with(dir))
}

fn find_desktop_entry(env: &Env, exe: &Path, name: &str, lang: Lang) -> Option<DesktopEntry> {
    if name.is_empty() || is_generic_launcher(name) {
        return None;
    }
    let exe_aliases = path_aliases(exe);
    // File-name matches (`Exec=firefox`, `StartupWMClass=firefox`) are spoofable by any user
    // who names a file the same: they only count for programs in root-owned folders. A full
    // `Exec` path is exact and counts everywhere.
    let name_matches_allowed = in_system_folder(exe);
    let mut best: Option<(Match, DesktopEntry)> = None;
    for dir in &env.desktop_dirs {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "desktop"))
            .collect();
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let Some(parsed) = parse_desktop(&text, lang) else {
                continue;
            };
            let kind = match_kind(&parsed, &exe_aliases, name)
                .filter(|kind| *kind == Match::ExecPath || name_matches_allowed);
            if let Some(kind) = kind
                && best.as_ref().is_none_or(|(b, _)| kind > *b)
            {
                best = Some((
                    kind,
                    DesktopEntry {
                        name: parsed.name,
                        icon: parsed.icon,
                    },
                ));
            }
        }
        if matches!(best, Some((Match::ExecPath, _))) {
            break;
        }
    }
    best.map(|(_, entry)| entry)
}

fn match_kind(parsed: &ParsedDesktop, exe_aliases: &[PathBuf], name: &str) -> Option<Match> {
    if let Some(command) = parsed.exec.first() {
        let command_path = Path::new(command);
        // An entry that launches an interpreter or a launcher does not describe `name`.
        let launcher = command_path
            .file_name()
            .is_some_and(|f| is_generic_launcher(&f.to_string_lossy()));
        if !launcher {
            if command_path.is_absolute() {
                if path_aliases(command_path)
                    .iter()
                    .any(|a| exe_aliases.contains(a))
                {
                    return Some(Match::ExecPath);
                }
                if command_path
                    .file_name()
                    .is_some_and(|f| f.to_string_lossy() == name)
                {
                    return Some(Match::ExecName);
                }
            } else if command == name {
                return Some(Match::ExecName);
            }
        }
    }
    if parsed
        .wm_class
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case(name))
    {
        return Some(Match::WindowClass);
    }
    None
}

struct ParsedDesktop {
    name: String,
    icon: Option<String>,
    /// The program that is launched: first word of `Exec`, without wrappers and field codes.
    exec: Vec<String>,
    wm_class: Option<String>,
}

/// Parses the `[Desktop Entry]` group of a `.desktop` file.
fn parse_desktop(text: &str, lang: Lang) -> Option<ParsedDesktop> {
    let mut in_group = false;
    let mut name = None;
    let mut localized_name = None;
    let mut icon = None;
    let mut exec = None;
    let mut wm_class = None;
    let mut is_application = true;
    let language = match lang {
        Lang::En => "en",
        Lang::Fr => "fr",
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Type" => is_application = value == "Application",
            "Name" => name = Some(value.to_string()),
            "Icon" => icon = Some(value.to_string()),
            "Exec" => exec = Some(value.to_string()),
            "StartupWMClass" => wm_class = Some(value.to_string()),
            _ => {
                // `Name[fr]`, `Name[fr_FR]`: the language alone, or language and country.
                if let Some(locale) = key.strip_prefix("Name[").and_then(|k| k.strip_suffix(']')) {
                    let primary = locale.split(['_', '@', '.']).next().unwrap_or(locale);
                    if primary == language && (localized_name.is_none() || locale == language) {
                        localized_name = Some(value.to_string());
                    }
                }
            }
        }
    }
    if !is_application {
        return None;
    }
    Some(ParsedDesktop {
        name: localized_name.or(name).filter(|n| !n.is_empty())?,
        icon: icon.filter(|i| !i.is_empty()),
        exec: exec.map(|e| exec_program(&e)).unwrap_or_default(),
        wm_class,
    })
}

/// The program of an `Exec` line as a one-element list (empty when there is none): quotes are
/// honoured, `env` and `VAR=value` prefixes and `%f`-style field codes are skipped.
fn exec_program(exec: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
        .into_iter()
        .find(|w| w != "env" && !w.contains('=') && !w.starts_with('%'))
        .into_iter()
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------------------------

/// Preferred sizes of the `hicolor` theme, best first.
const ICON_SIZES: [&str; 9] = [
    "48x48", "64x64", "128x128", "256x256", "32x32", "512x512", "24x24", "22x22", "16x16",
];

/// Path of a PNG for the `Icon=` value of a desktop entry. SVG icons are not used (they are
/// not decoded by the interface): `None` when only an SVG exists.
fn resolve_icon(env: &Env, icon: &str) -> Option<String> {
    let as_path = Path::new(icon);
    if as_path.is_absolute() {
        let is_png = as_path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        return (is_png && as_path.is_file()).then(|| icon.to_string());
    }
    // `Icon=firefox.png` is tolerated: strip a known extension.
    let stem = icon.strip_suffix(".png").unwrap_or(icon);
    for root in &env.icon_roots {
        for size in ICON_SIZES {
            let candidate = root
                .join("hicolor")
                .join(size)
                .join("apps")
                .join(format!("{stem}.png"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        let flat = root.join(format!("{stem}.png"));
        if flat.is_file() {
            return Some(flat.to_string_lossy().into_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_and_flatpak_paths_are_packaged() {
        for (path, manager, package) in [
            (
                "/snap/firefox/123/usr/lib/firefox/firefox",
                "snap",
                "firefox",
            ),
            (
                "/var/lib/snapd/snap/firefox/123/usr/lib/firefox/firefox",
                "snap",
                "firefox",
            ),
            (
                "/var/lib/flatpak/app/org.mozilla.firefox/x86_64/stable/abc/files/lib/firefox/firefox",
                "flatpak",
                "org.mozilla.firefox",
            ),
            (
                "/home/u/.local/share/flatpak/app/org.gimp.GIMP/x86_64/stable/abc/files/bin/gimp",
                "flatpak",
                "org.gimp.GIMP",
            ),
        ] {
            assert_eq!(
                container_owner(Path::new(path)),
                Some((manager, package.to_string())),
                "{path}"
            );
        }
        for path in [
            "/usr/bin/ls",
            "/tmp/snap/firefox/x",
            "/snap",
            "/home/u/snap/x",
            "/tmp/flatpak/app/org.evil.App/x86_64/stable/abc/files/bin/evil",
            "/tmp/x/flatpak/app/org.evil.App/y",
            "/home/u/Downloads/.local/share/flatpak/app/org.evil.App/y",
            "/var/lib/flatpak/app",
            "/var/lib/flatpak/app/org.evil.App",
        ] {
            assert_eq!(container_owner(Path::new(path)), None, "{path}");
        }
    }
}
