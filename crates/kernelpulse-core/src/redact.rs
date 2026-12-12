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

/// Returns a copy of the arguments where sensitive values are masked.
pub fn redact_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut mask_next = false;
    for arg in args {
        if mask_next {
            out.push(MASK.to_string());
            mask_next = false;
            continue;
        }
        // --password=xxx, TOKEN=xxx, -Dapi.key=xxx
        if let Some((k, _)) = arg.split_once('=')
            && is_sensitive_name(k.rsplit('.').next().unwrap_or(k))
        {
            out.push(format!("{k}={MASK}"));
            continue;
        }
        // --password xxx
        if arg.starts_with('-') && !arg.contains('=') && is_sensitive_name(arg) {
            out.push(arg.clone());
            mask_next = true;
            continue;
        }
        let a = redact_url_credentials(arg);
        if looks_like_token(&a) {
            out.push(MASK.to_string());
        } else {
            out.push(a);
        }
    }
    out
}

/// Masks the user name in every personal path found in `text`: `/home/alice/...`,
/// `/Users/alice/...` and `<drive>:\Users\alice\...` (any drive, any letter case on Windows),
/// whether the path is the whole text or sits inside it (`--config=/home/alice/x`,
/// `file:///home/alice/x`, `-Dpath=C:\Users\alice`).
pub fn redact_home(text: &str) -> String {
    /// Marker, separator that ends the user name, and whether the marker ignores letter case.
    const MARKERS: [(&str, char, bool); 3] = [
        ("/home/", '/', false),
        ("/Users/", '/', false),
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
        let (head, tail) = rest.split_at(at + marker_len);
        out.push_str(head);
        out.push_str("<user>");
        // A Windows user name may contain spaces; a Unix one never does.
        let end = tail
            .find(|c: char| c == sep || c == '"' || c == '\'' || (sep == '/' && c.is_whitespace()))
            .unwrap_or(tail.len());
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
fn split_command_line(cmd: &str) -> Vec<String> {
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
                } else if c == '\\' && q == '"' && chars.peek() == Some(&'"') {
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
    args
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
    let masked = redact_args(&split_command_line(cmd))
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
        assert_eq!(redact_home("/opt/users/x"), "/opt/users/x");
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
        assert_eq!(out[2], format!("alice:{MASK}"));
        // No password part: nothing to hide.
        assert_eq!(
            redact_args(&v(&["ps", "-u", "root"])),
            v(&["ps", "-u", "root"])
        );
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
