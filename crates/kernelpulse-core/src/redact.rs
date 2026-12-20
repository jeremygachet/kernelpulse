//! Masking of secrets in command lines before anything is sent to an external service.

const SENSITIVE: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "pass",
    "secret",
    "token",
    "apikey",
    "api-key",
    "api_key",
    "key",
    "auth",
    "credential",
    "bearer",
    "session",
    "cookie",
    "private",
];

const MASK: &str = "<masked>";

fn is_sensitive_name(name: &str) -> bool {
    let n = name.trim_start_matches('-').to_ascii_lowercase();
    SENSITIVE.iter().any(|s| n == *s || n.contains(s))
}

/// Long string that looks like a token (base64 / hex / jwt).
fn looks_like_token(s: &str) -> bool {
    s.len() >= 32
        && !s.contains('/')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+'))
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars().any(|c| c.is_ascii_alphabetic())
}

/// Masks `user:password@` in URLs.
fn redact_url_credentials(s: &str) -> String {
    if let Some(scheme_end) = s.find("://") {
        let rest = &s[scheme_end + 3..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        if let Some(at) = rest[..host_end].rfind('@') {
            return format!("{}://{MASK}@{}", &s[..scheme_end], &rest[at + 1..]);
        }
    }
    s.to_string()
}

/// Flags whose value is an HTTP header (`curl -H "Authorization: Bearer ..."`).
const HEADER_FLAGS: &[&str] = &["-H", "--header", "--proxy-header"];

/// Flags whose value is `user[:password]` (`curl -u alice:secret`).
const USER_FLAGS: &[&str] = &["-u", "--user", "--username", "--proxy-user", "-U"];

/// What replaces an account name; the same word as for a profile folder.
const USER_MASK: &str = "<user>";

/// Well-known single-dash options that start with `-p` and are not a glued password.
const P_FLAG_WORDS: &[&str] = &["print", "print0", "profile", "preset", "port", "path"];

/// What the next argument is, given the flag just seen.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Nothing,
    /// A secret value: masked whole.
    Secret,
    /// An HTTP header: its value is masked when the header looks sensitive.
    Header,
    /// `user[:password]`: the account and the password are masked.
    User,
}

/// Masks the value of a sensitive header (`Authorization: Bearer x` becomes
/// `Authorization: <masked>`).
fn redact_header(header: &str) -> String {
    if !is_sensitive_name(header) {
        return header.to_string();
    }
    match header.split_once(':') {
        Some((name, _)) => format!("{name}: {MASK}"),
        None => MASK.to_string(),
    }
}

/// Masks the account of `user[:password]`, whoever it is, and the password.
fn redact_user(user: &str) -> String {
    if user == MASK {
        // Already masked whole (an open quote): masking again must change nothing.
        user.to_string()
    } else if user.contains(':') {
        format!("{USER_MASK}:{MASK}")
    } else {
        USER_MASK.to_string()
    }
}

/// `-p<value>` glued to the flag (`mysql -pSecret`), as opposed to a port (`-p8080`) or a
/// well-known option (`-profile`). A sensitive lowercase word (`-pass`) is a flag whose value
/// follows as the next argument, not a glued value.
fn is_glued_p_value(arg: &str) -> bool {
    let Some(rest) = arg.strip_prefix("-p") else {
        return false;
    };
    let flag_like = rest
        .chars()
        .all(|c| c.is_ascii_lowercase() || matches!(c, '_' | '-'));
    !rest.is_empty()
        && !rest
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ':' | '-' | ',' | '.'))
        && !P_FLAG_WORDS.contains(&&arg[1..])
        && !(flag_like && is_sensitive_name(arg))
}

/// An argument that holds whitespace and a sensitive word, and that no rule could take apart.
fn has_sensitive_word(arg: &str) -> bool {
    !arg.contains(MASK)
        && arg
            .split(|c: char| c.is_whitespace() || matches!(c, '=' | ':'))
            .any(|w| !w.is_empty() && is_sensitive_name(w))
}

/// Returns a copy of the arguments where sensitive values are masked.
///
/// Masking is best effort: it understands `--password x`, `KEY=x`, URL credentials, long
/// tokens, `-H "Authorization: ..."`, `-u user:password`, a glued `-p<value>` and shell
/// snippets (`sh -c "mysql --password x"`, re-split and masked recursively). An argument that
/// holds whitespace and a sensitive word that no rule understands is masked whole (fail
/// closed). The first argument (the program) only gets the name-based rules.
pub fn redact_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut pending = Pending::Nothing;
    for (i, arg) in args.iter().enumerate() {
        match std::mem::replace(&mut pending, Pending::Nothing) {
            Pending::Nothing => {}
            Pending::Secret => {
                out.push(MASK.to_string());
                continue;
            }
            Pending::Header => {
                out.push(redact_header(arg));
                continue;
            }
            // A flag with no value (`systemd --user --foo`) does not eat the next option.
            Pending::User if !arg.starts_with('-') => {
                out.push(redact_user(arg));
                continue;
            }
            Pending::User => {}
        }
        // `runas /user:CORP\bob`
        if let Some((flag, _)) = arg.split_once(':')
            && matches!(flag.to_ascii_lowercase().as_str(), "/user" | "/username")
        {
            out.push(format!("{flag}:{USER_MASK}"));
            continue;
        }
        // --password=xxx, TOKEN=xxx, -Dapi.key=xxx, --header=Authorization: x, --user=a:b
        if let Some((k, val)) = arg.split_once('=') {
            if is_sensitive_name(k.rsplit('.').next().unwrap_or(k)) {
                out.push(format!("{k}={MASK}"));
                continue;
            }
            if HEADER_FLAGS.contains(&k) {
                out.push(format!("{k}={}", redact_header(val)));
                continue;
            }
            if USER_FLAGS.contains(&k) {
                out.push(format!("{k}={}", redact_user(val)));
                continue;
            }
        }
        if i > 0 && is_glued_p_value(arg) {
            out.push(format!("-p{MASK}"));
            continue;
        }
        // Glued -H"Authorization: x" and -ualice:secret
        if !arg.starts_with("--") {
            if let Some(h) = arg.strip_prefix("-H").filter(|h| h.contains(':')) {
                out.push(format!("-H{}", redact_header(h)));
                continue;
            }
            if let Some(u) = arg.strip_prefix("-u").filter(|u| u.contains(':')) {
                out.push(format!("-u{}", redact_user(u)));
                continue;
            }
        }
        // --password xxx
        if arg.starts_with('-') && !arg.contains('=') && is_sensitive_name(arg) {
            out.push(arg.clone());
            pending = Pending::Secret;
            continue;
        }
        if HEADER_FLAGS.contains(&arg.as_str()) {
            out.push(arg.clone());
            pending = Pending::Header;
            continue;
        }
        if USER_FLAGS.contains(&arg.as_str()) {
            out.push(arg.clone());
            pending = Pending::User;
            continue;
        }
        let a = redact_url_credentials(arg);
        if looks_like_token(&a) {
            out.push(MASK.to_string());
            continue;
        }
        if i > 0 && a.contains(char::is_whitespace) {
            // A shell snippet or a multi-word value: take it apart and mask recursively; keep
            // the original text when nothing was masked.
            let words = split_command_line(&a);
            let masked = redact_args(&words);
            if masked != words {
                out.push(
                    masked
                        .iter()
                        .map(|w| quote_if_needed(w))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            } else if has_sensitive_word(&a) {
                out.push(MASK.to_string());
            } else {
                out.push(a);
            }
            continue;
        }
        out.push(a);
    }
    out
}

/// Whether `before` ends with a Windows drive written for a `/Users/` path: `C:`, `/mnt/c`, the
/// cygwin `/cygdrive/c` and the git-bash `/c`.
fn is_windows_drive_prefix(before: &str) -> bool {
    let b = before.as_bytes();
    let letter = |i: usize| b.get(i).is_some_and(u8::is_ascii_alphabetic);
    match b.len() {
        0 | 1 => false,
        n if b[n - 1] == b':' => letter(n - 2),
        n if letter(n - 1) && b[n - 2] == b'/' => {
            let before_slash = &before[..n - 2];
            before_slash.ends_with("/mnt")
                || before_slash.ends_with("/cygdrive")
                // `/c` that opens a word, not a folder named `c` inside a longer path.
                || before_slash
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')))
        }
        _ => false,
    }
}

/// Where a user name ends in `tail` (the text after a `Users` or `home` folder), at the first of
/// `stops`, or at a double quote, or at an apostrophe that does not sit between two letters or
/// digits: `O'Brien` is a name, the apostrophe that closes `'C:\Users\alice'` is not.
fn name_stop(tail: &str, stops: &[char]) -> Option<usize> {
    let mut prev: Option<char> = None;
    let mut chars = tail.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let in_word = c == '\''
            && prev.is_some_and(char::is_alphanumeric)
            && chars
                .peek()
                .is_some_and(|&(_, next)| next.is_alphanumeric());
        if c == '"' || (c == '\'' && !in_word) || stops.contains(&c) {
            return Some(at);
        }
        prev = Some(c);
    }
    None
}

/// Where the user name ends in `tail` (the text after `/Users/` on a Windows drive written with
/// forward slashes) when the profile folder is not a known one: at the next slash or quote, and at
/// whitespace unless the name is followed by a slash with no whitespace before it (`Alice
/// Martin/work`), which makes it one name.
fn forward_slash_name_end(tail: &str) -> usize {
    let stop = name_stop(tail, &['/']);
    let space = tail.find(char::is_whitespace);
    match (stop, space) {
        (None, None) => tail.len(),
        (Some(s), None) => s,
        (None, Some(w)) => w,
        (Some(s), Some(w)) if w > s => s,
        (Some(s), Some(w)) => {
            if tail[..s].ends_with(char::is_whitespace) || !tail[s..].starts_with('/') {
                w
            } else {
                s
            }
        }
    }
}

/// The names of the current user's profile folder and account, which are masked whole when they
/// appear after a `Users` or `home` folder, even with a space in them.
fn own_profile_names() -> Vec<String> {
    let folder = |var: &str| {
        std::env::var(var).ok().and_then(|path| {
            path.rsplit(['/', '\\'])
                .find(|part| !part.is_empty())
                .map(str::to_string)
        })
    };
    let mut names: Vec<String> = ["USERPROFILE", "HOME"]
        .iter()
        .filter_map(|v| folder(v))
        .chain(
            ["USERNAME", "USER"]
                .iter()
                .filter_map(|v| std::env::var(v).ok()),
        )
        .filter(|n| !n.is_empty())
        .collect();
    names.dedup();
    names
}

/// Masks the user name in every personal path found in `text`: `/home/alice/...`,
/// `/Users/alice/...` and `<drive>:\Users\alice\...` (any drive, any letter case on Windows),
/// whether the path is the whole text or sits inside it (`--config=/home/alice/x`,
/// `file:///home/alice/x`, `-Dpath=C:\Users\alice`), and the git-bash and cygwin forms
/// `/c/Users/alice` and `/cygdrive/c/Users/alice`, and the same path inside a JSON string
/// (`C:\\Users\\alice`). The profile folder and account name of the
/// current user are masked whole, spaces included.
pub fn redact_home(text: &str) -> String {
    let own = own_profile_names();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    redact_home_for(text, &own)
}

/// [`redact_home`] with the names of the profile folders to mask whole given (tests; the
/// current user's otherwise).
pub fn redact_home_for(text: &str, known: &[&str]) -> String {
    /// Marker, separator that ends the user name, and whether the marker ignores letter case.
    const MARKERS: [(&str, char, bool); 3] = [
        ("/home/", '/', false),
        ("/users/", '/', true),
        ("\\users\\", '\\', true),
    ];
    let find = |hay: &str, marker: &str, ignore_case: bool| {
        if ignore_case {
            hay.as_bytes()
                .windows(marker.len())
                .position(|w| w.eq_ignore_ascii_case(marker.as_bytes()))
        } else {
            hay.find(marker)
        }
    };
    let ends_a_word = |c: Option<char>, sep: char| {
        c.is_none_or(|c| c == sep || c == '"' || c == '\'' || c.is_whitespace())
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let next = MARKERS
            .iter()
            .filter_map(|&(marker, sep, ci)| find(rest, marker, ci).map(|i| (i, marker.len(), sep)))
            .min_by_key(|&(i, ..)| i);
        let Some((at, marker_len, sep)) = next else {
            out.push_str(rest);
            return out;
        };
        let drive = sep == '/' && is_windows_drive_prefix(&rest[..at]);
        // `/users/` in lowercase is a profile folder only on a Windows drive.
        if sep == '/' && &rest[at..at + marker_len] == "/users/" && !drive {
            out.push_str(&rest[..at + marker_len]);
            rest = &rest[at + marker_len..];
            continue;
        }
        let (head, tail) = rest.split_at(at + marker_len);
        out.push_str(head);
        // A path inside a JSON string doubles its backslashes: the separator is more than one.
        let tail = if sep == '\\' {
            let escapes = tail.len() - tail.trim_start_matches('\\').len();
            out.push_str(&tail[..escapes]);
            &tail[escapes..]
        } else {
            tail
        };
        out.push_str("<user>");
        // A profile folder the machine told us about is masked whole, whatever it holds.
        let known_len = known
            .iter()
            .copied()
            .filter(|k| !k.is_empty())
            .filter(|k| tail.is_char_boundary(k.len()) && tail.len() >= k.len())
            .filter(|k| tail[..k.len()].eq_ignore_ascii_case(k))
            .filter(|k| ends_a_word(tail[k.len()..].chars().next(), sep))
            .map(|k| k.len())
            .max();
        // A Windows user name may contain spaces; a Unix one never does. On a Windows drive
        // written with forward slashes (`C:/Users/..`, `/mnt/c/Users/..`, `/c/Users/..`) the
        // name ends at the next slash, or at whitespace when no slash follows it.
        let end = known_len.unwrap_or_else(|| {
            if sep == '\\' {
                name_stop(tail, &['\\']).unwrap_or(tail.len())
            } else if drive {
                forward_slash_name_end(tail)
            } else {
                [name_stop(tail, &[sep]), tail.find(char::is_whitespace)]
                    .into_iter()
                    .flatten()
                    .min()
                    .unwrap_or(tail.len())
            }
        });
        rest = &tail[end..];
    }
}

/// Longest command line written to the database (bytes).
pub const MAX_PERSISTED_CMDLINE: usize = 4096;

/// Appended to a command line cut at [`MAX_PERSISTED_CMDLINE`].
const TRUNCATION_MARK: &str = "…[truncated]";

/// Splits a flat command line into arguments. Single and double quotes group words that contain
/// spaces and are removed; a backslash only escapes a double quote inside double quotes (it is a
/// path separator on Windows). An unterminated quote runs to the end of the line, so that a
/// secret is masked whole rather than leaking its tail.
///
/// `\"` is ambiguous: an escaped quote on Unix, but the end of `"C:\dir\"` on Windows. The line
/// is first read with the escape; if that leaves a quote open, it is read again with the
/// backslash as a plain character.
fn split_command_line(cmd: &str) -> Vec<String> {
    split_command_line_checked(cmd).0
}

/// [`split_command_line`], also telling whether a quote was left open.
fn split_command_line_checked(cmd: &str) -> (Vec<String>, bool) {
    let (args, open) = parse_command_line(cmd, true);
    if open {
        return parse_command_line(cmd, false);
    }
    (args, false)
}

fn parse_command_line(cmd: &str, backslash_escapes_quote: bool) -> (Vec<String>, bool) {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if backslash_escapes_quote
                    && c == '\\'
                    && q == '"'
                    && chars.peek() == Some(&'"')
                {
                    cur.push('"');
                    chars.next();
                } else {
                    cur.push(c);
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_arg = true;
            }
            None if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut cur));
                    in_arg = false;
                }
            }
            None => {
                cur.push(c);
                in_arg = true;
            }
        }
    }
    if in_arg {
        args.push(cur);
    }
    (args, quote.is_some())
}

/// Puts an argument back on a command line, quoting it if it contains a space or a quote.
fn quote_if_needed(arg: &str) -> String {
    if arg.is_empty() || arg.contains(char::is_whitespace) || arg.contains(['"', '\'']) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// Command line as it may be written to the database: split into arguments (quotes respected,
/// so `--password "a b"` is one value), secrets masked, arguments reassembled, then cut to
/// [`MAX_PERSISTED_CMDLINE`] bytes on a character boundary with a truncation mark.
pub fn redact_for_storage(cmd: &str) -> String {
    let (args, open_quote) = split_command_line_checked(cmd);
    let mut args = redact_args(&args);
    if open_quote && let Some(last) = args.last_mut() {
        // Fail closed: nobody knows where the unterminated quote was meant to end.
        *last = MASK.to_string();
    }
    let masked = args
        .iter()
        .map(|a| quote_if_needed(a))
        .collect::<Vec<_>>()
        .join(" ");
    if masked.len() <= MAX_PERSISTED_CMDLINE {
        return masked;
    }
    let mut end = MAX_PERSISTED_CMDLINE - TRUNCATION_MARK.len();
    while !masked.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{TRUNCATION_MARK}", &masked[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_quotes_and_keeps_spaces_inside() {
        let args = split_command_line(r#"prog --name "a b" 'c d' e"f g"h plain"#);
        assert_eq!(args, v(&["prog", "--name", "a b", "c d", "ef gh", "plain"]));
        // Unterminated quote: runs to the end of the line.
        assert_eq!(
            split_command_line(r#"x --password "a b"#),
            v(&["x", "--password", "a b"])
        );
        assert!(split_command_line("  ").is_empty());
        assert_eq!(split_command_line(r#""" x"#), v(&["", "x"]));
    }

    #[test]
    fn reassembled_command_line_quotes_arguments_with_spaces() {
        assert_eq!(
            redact_for_storage(r#"prog "my file.txt" --port 80"#),
            r#"prog "my file.txt" --port 80"#
        );
        assert_eq!(
            redact_for_storage(r#"prog --password "a b""#),
            "prog --password <masked>"
        );
    }

    #[test]
    fn the_mask_is_english() {
        // CR59: the marker is written to the database and sent to AI providers.
        assert_eq!(MASK, "<masked>");
    }

    #[test]
    fn masks_flag_values() {
        let r = redact_args(&v(&[
            "app",
            "--password",
            "hunter2",
            "--port",
            "8080",
            "--api-key=abc",
        ]));
        assert_eq!(
            r,
            v(&[
                "app",
                "--password",
                MASK,
                "--port",
                "8080",
                "--api-key=<masked>"
            ])
        );
    }

    #[test]
    fn masks_env_style_and_java_props() {
        let r = redact_args(&v(&["DB_PASSWORD=x", "-Dservice.token=y", "MODE=prod"]));
        assert_eq!(
            r,
            v(&[
                "DB_PASSWORD=<masked>",
                "-Dservice.token=<masked>",
                "MODE=prod"
            ])
        );
    }

    #[test]
    fn masks_url_credentials_and_tokens() {
        let r = redact_args(&v(&[
            "postgres://bob:s3cret@db:5432/app",
            "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7",
        ]));
        assert_eq!(r[0], "postgres://<masked>@db:5432/app");
        assert_eq!(r[1], MASK);
    }

    #[test]
    fn keeps_ordinary_paths() {
        let r = redact_args(&v(&[
            "/usr/lib/firefox/firefox",
            "-contentproc",
            "--childID",
            "3",
        ]));
        assert_eq!(
            r,
            v(&["/usr/lib/firefox/firefox", "-contentproc", "--childID", "3"])
        );
    }

    #[test]
    fn home_paths() {
        assert_eq!(redact_home("/home/alice/bin/x"), "/home/<user>/bin/x");
        assert_eq!(
            redact_home("C:\\Users\\Bob\\app.exe"),
            "C:\\Users\\<user>\\app.exe"
        );
        assert_eq!(redact_home("/usr/bin/x"), "/usr/bin/x");
    }

    #[test]
    fn home_paths_inside_an_argument() {
        // CR47: the user name is masked wherever the home directory appears in the text.
        assert_eq!(
            redact_home("--config=/home/alice/app.toml"),
            "--config=/home/<user>/app.toml"
        );
        assert_eq!(redact_home("file:///home/alice/x"), "file:///home/<user>/x");
        assert_eq!(redact_home("D:\\Users\\alice\\x"), "D:\\Users\\<user>\\x");
        assert_eq!(redact_home("C:\\USERS\\alice\\x"), "C:\\USERS\\<user>\\x");
        assert_eq!(
            redact_home("-Dpath=C:\\Users\\alice"),
            "-Dpath=C:\\Users\\<user>"
        );
        assert_eq!(
            redact_home("/home/alice/x:/Users/bob/y"),
            "/home/<user>/x:/Users/<user>/y"
        );
        assert_eq!(
            redact_home("C:\\Users\\John Doe\\a.exe"),
            "C:\\Users\\<user>\\a.exe"
        );
        // Not a home directory.
        assert_eq!(redact_home("/homework/x"), "/homework/x");
        // Forward slashes on a Windows drive: the name may hold spaces and ends at the slash.
        assert_eq!(
            redact_home("C:/Users/Alice Martin/work/app.js"),
            "C:/Users/<user>/work/app.js"
        );
        assert_eq!(
            redact_home("/mnt/c/Users/Alice Martin/work"),
            "/mnt/c/Users/<user>/work"
        );
        assert_eq!(redact_home("/Users/alice bob"), "/Users/<user> bob");
        assert_eq!(redact_home("/opt/users/x"), "/opt/users/x");
    }

    #[test]
    fn a_forward_slash_windows_path_ends_the_name_where_the_name_ends() {
        // No known profile: the name stops at whitespace when no slash follows it.
        assert_eq!(
            redact_home_for("git -C C:/Users/alice status", &[]),
            "git -C C:/Users/<user> status"
        );
        assert_eq!(
            redact_home_for("git -C c:/users/alice status", &[]),
            "git -C c:/users/<user> status"
        );
        assert_eq!(
            redact_home_for("cd C:/Users/alice/src && ls", &[]),
            "cd C:/Users/<user>/src && ls"
        );
        // A name with a space followed by a slash is one name.
        assert_eq!(
            redact_home_for("\"C:/Users/Alice Martin/x\"", &[]),
            "\"C:/Users/<user>/x\""
        );
        // A lowercase folder of that name that is not on a Windows drive is not a profile.
        assert_eq!(redact_home_for("/opt/users/alice", &[]), "/opt/users/alice");
    }

    #[test]
    fn git_bash_and_cygwin_drives_are_masked_like_backslash_paths() {
        for (text, masked) in [
            ("/c/Users/alice/x", "/c/Users/<user>/x"),
            ("/d/Users/alice", "/d/Users/<user>"),
            ("ls /c/Users/alice status", "ls /c/Users/<user> status"),
            ("/c/Users/Alice Martin/work", "/c/Users/<user>/work"),
            ("/cygdrive/c/Users/alice/x", "/cygdrive/c/Users/<user>/x"),
            (
                "/cygdrive/c/Users/Alice Martin/work",
                "/cygdrive/c/Users/<user>/work",
            ),
            ("--f=/c/users/alice/x", "--f=/c/users/<user>/x"),
        ] {
            assert_eq!(redact_home_for(text, &[]), masked, "{text}");
        }
        // `/c` inside a longer path is a folder, not a drive: the name stops at whitespace.
        assert_eq!(
            redact_home_for("/x/c/Users/alice bob", &[]),
            "/x/c/Users/<user> bob"
        );
    }

    #[test]
    fn a_known_profile_folder_is_masked_whole_even_with_a_space() {
        // The profile folder differs from USERNAME and holds a space.
        let known = ["Jean Dupont"];
        for (text, masked) in [
            (
                "git -C C:/Users/Jean Dupont status",
                "git -C C:/Users/<user> status",
            ),
            ("/c/Users/jean dupont", "/c/Users/<user>"),
            ("C:\\Users\\Jean Dupont\\x", "C:\\Users\\<user>\\x"),
            ("'C:/Users/Jean Dupont'", "'C:/Users/<user>'"),
            (
                "/cygdrive/c/Users/Jean Dupont/x",
                "/cygdrive/c/Users/<user>/x",
            ),
        ] {
            assert_eq!(redact_home_for(text, &known), masked, "{text}");
        }
        // A longer name that merely starts like it is not cut short.
        assert_eq!(
            redact_home_for("C:/Users/Jean Dupontel/x", &known),
            "C:/Users/<user>/x"
        );
        // Masking twice changes nothing.
        let once = redact_home_for("git -C C:/Users/Jean Dupont status", &known);
        assert_eq!(redact_home_for(&once, &known), once);
    }

    #[test]
    fn a_json_escaped_windows_path_hides_the_name() {
        assert_eq!(
            redact_home_for(r"C:\\Users\\bob\\x", &[]),
            r"C:\\Users\\<user>\\x"
        );
        // Escaped twice, as a path inside a JSON string inside a JSON string.
        assert_eq!(
            redact_home_for(r"C:\\\\Users\\\\bob\\\\x", &[]),
            r"C:\\\\Users\\\\<user>\\\\x"
        );
        // In a document: the name ends at the closing quote too.
        assert_eq!(
            redact_home_for(r#"{"exe":"C:\\Users\\bob","pid":4}"#, &[]),
            r#"{"exe":"C:\\Users\\<user>","pid":4}"#
        );
        // A known profile folder is hidden whole in the escaped form as well.
        assert_eq!(
            redact_home_for(r"C:\\Users\\Zoe Durand\\x", &["Zoe Durand"]),
            r"C:\\Users\\<user>\\x"
        );
        // And again is the same.
        let once = redact_home_for(r"C:\\Users\\bob\\x", &[]);
        assert_eq!(redact_home_for(&once, &[]), once);
    }

    #[test]
    fn an_apostrophe_is_part_of_a_windows_profile_name() {
        assert_eq!(
            redact_home_for(r"C:\Users\O'Brien\x", &[]),
            r"C:\Users\<user>\x"
        );
        assert_eq!(
            redact_home_for(r#"node "C:\Users\O'Brien\x.js""#, &[]),
            r#"node "C:\Users\<user>\x.js""#
        );
        assert_eq!(
            redact_home_for("C:/Users/O'Brien/x", &[]),
            "C:/Users/<user>/x"
        );
        assert_eq!(redact_home_for("/home/o'brien/x", &[]), "/home/<user>/x");
        // A quote around a path still ends the name.
        assert_eq!(
            redact_home_for(r"'C:\Users\alice' 'D:\x'", &[]),
            r"'C:\Users\<user>' 'D:\x'"
        );
        assert_eq!(
            redact_home_for("--p='/home/alice' --q=1", &[]),
            "--p='/home/<user>' --q=1"
        );
    }

    #[test]
    fn home_redaction_is_idempotent() {
        for s in ["/home/alice/x", "--a=/home/alice", "C:\\Users\\Bob\\x"] {
            let once = redact_home(s);
            assert_eq!(redact_home(&once), once);
        }
    }

    #[test]
    fn redacts_non_ascii_home() {
        assert_eq!(redact_home("/home/élodie/x"), "/home/<user>/x");
        assert_eq!(
            redact_home("C:\\Users\\Zoë\\a.exe"),
            "C:\\Users\\<user>\\a.exe"
        );
        assert_eq!(redact_home("/home/élodie"), "/home/<user>");
    }

    // ---- F06: multi-word arguments, headers, credentials, glued -p, Windows paths

    fn assert_no_leak(input: &str, needles: &[&str]) {
        let out = redact_for_storage(input);
        for n in needles {
            assert!(!out.contains(n), "{n:?} leaked: {input} -> {out}");
        }
        // The redaction must be stable when applied to its own output (migration re-runs it).
        assert_eq!(redact_for_storage(&out), out, "not idempotent: {input}");
    }

    #[test]
    fn masks_secret_inside_a_shell_c_argument() {
        assert_no_leak(r#"sh -c "mysql --password hunter2""#, &["hunter2"]);
        assert_no_leak(r#"bash -c 'curl --token=abc123 http://x'"#, &["abc123"]);
        let args = v(&["sh", "-c", "mysql --password hunter2 -e 'select 1'"]);
        let out = redact_args(&args).join(" ");
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("mysql"), "{out}");
    }

    #[test]
    fn keeps_a_multiword_argument_without_secret() {
        let args = v(&["app", "--title", "hello big world", "C:\\Program Files\\x"]);
        assert_eq!(redact_args(&args), args);
    }

    #[test]
    fn masks_authorization_and_cookie_headers() {
        assert_no_leak(
            r#"curl -H "Authorization: Bearer abc123" https://x/y"#,
            &["abc123"],
        );
        assert_no_leak(
            r#"curl --header "Cookie: sid=abc123" https://x"#,
            &["abc123"],
        );
        assert_no_leak(
            r#"curl --header="X-Api-Token: abc123" https://x"#,
            &["abc123"],
        );
        assert_no_leak(
            r#"curl -H"Authorization: Bearer abc123" https://x"#,
            &["abc123"],
        );
        let out = redact_args(&v(&["curl", "-H", "Accept: application/json"]));
        assert_eq!(out, v(&["curl", "-H", "Accept: application/json"]));
        let out = redact_args(&v(&["curl", "-H", "Authorization: Bearer abc123"]));
        assert_eq!(out[2], format!("Authorization: {MASK}"));
    }

    #[test]
    fn masks_the_password_of_user_colon_password() {
        assert_no_leak("curl -u alice:s3cretpw https://x", &["s3cretpw"]);
        assert_no_leak("curl --user alice:s3cretpw https://x", &["s3cretpw"]);
        assert_no_leak("curl --user=alice:s3cretpw https://x", &["s3cretpw"]);
        assert_no_leak("curl -ualice:s3cretpw https://x", &["s3cretpw"]);
        let out = redact_args(&v(&["curl", "-u", "alice:s3cretpw"]));
        assert_eq!(out[2], format!("<user>:{MASK}"));
    }

    #[test]
    fn hides_the_account_of_any_user_option() {
        for args in [
            &["app", "--user=bob"][..],
            &["app", "--username=bob"],
            &["app", "--username", "bob"],
            &["app", "--user", "bob"],
            &["ps", "-u", "bob"],
            &["runas", "/user:CORP\\bob", "x.exe"],
            &["runas", "/USERNAME:bob", "x.exe"],
            &["curl", "--proxy-user=bob:pw", "x"],
        ] {
            let out = redact_args(&v(args));
            assert!(!out.join(" ").contains("bob"), "{args:?} -> {out:?}");
            assert_eq!(redact_args(&out), out, "not idempotent: {args:?}");
        }
        // A flag without a value does not eat the next option.
        let keep = v(&["systemd", "--user", "--foo"]);
        assert_eq!(redact_args(&keep), keep);
    }

    #[test]
    fn masks_a_glued_dash_p_value() {
        assert_no_leak("mysql -pS3cretPw -e 'select 1'", &["S3cretPw"]);
        assert_no_leak("mysql -pPassword1 db", &["Password1"]);
        assert_eq!(
            redact_args(&v(&["mysql", "-pS3cretPw"])),
            v(&["mysql", &format!("-p{MASK}")])
        );
        // Ports and well-known flags are not passwords.
        let keep = v(&["nc", "-p8080", "-profile", "-print0", "-p"]);
        assert_eq!(redact_args(&keep), keep);
    }

    #[test]
    fn windows_path_ending_in_a_backslash_does_not_swallow_the_rest() {
        let out = redact_for_storage(r#"app --dir "C:\foo\" --password hunter2"#);
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("--dir"), "{out}");
        let args = split_command_line(r#"app --dir "C:\foo\" --password hunter2"#);
        assert_eq!(
            args,
            v(&["app", "--dir", "C:\\foo\\", "--password", "hunter2"])
        );
        // A genuinely escaped quote still works.
        assert_eq!(
            split_command_line(r#"say "he said \"hi\" ok" x"#),
            v(&["say", "he said \"hi\" ok", "x"])
        );
    }

    #[test]
    fn open_quote_fails_closed() {
        assert_no_leak(r#"app "notes: my secret value"#, &["my secret value"]);
        assert_no_leak(r#"app --user O'Brien --password hunter2"#, &["hunter2"]);
        assert_no_leak(r#"mysql -p"S3cretPw"#, &["S3cretPw"]);
        // The tail of an unterminated quote is masked as a whole.
        let out = redact_for_storage(r#"app --name "unterminated tail"#);
        assert!(!out.contains("unterminated"), "{out}");
        assert!(out.starts_with("app --name"), "{out}");
    }

    #[test]
    fn whitespace_plus_sensitive_word_masks_the_whole_argument() {
        let out = redact_args(&v(&["echo", "the password is hunter2"]));
        assert_eq!(out, v(&["echo", MASK]));
        // The program path (argument 0) may contain such words.
        let exe = v(&["C:\\Program Files\\Key Manager\\km.exe", "--help"]);
        assert_eq!(redact_args(&exe), exe);
    }
}
