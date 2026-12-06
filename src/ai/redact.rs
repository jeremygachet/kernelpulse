//! Masquage des secrets dans les lignes de commande avant tout envoi à un service externe.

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

const MASK: &str = "<masqué>";

fn is_sensitive_name(name: &str) -> bool {
    let n = name.trim_start_matches('-').to_ascii_lowercase();
    SENSITIVE.iter().any(|s| n == *s || n.contains(s))
}

/// Chaîne longue ressemblant à un jeton (base64 / hex / jwt).
fn looks_like_token(s: &str) -> bool {
    s.len() >= 32
        && !s.contains('/')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+'))
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars().any(|c| c.is_ascii_alphabetic())
}

/// Masque `user:motdepasse@` dans les URL.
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

/// Renvoie une copie des arguments où les valeurs sensibles sont masquées.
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

/// Masque le nom d'utilisateur dans un chemin personnel (`/home/alice/…`, `C:\Users\alice\…`).
pub fn redact_home(path: &str) -> String {
    for prefix in ["/home/", "/Users/", "C:\\Users\\", "c:\\users\\"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let sep = if prefix.contains('\\') { '\\' } else { '/' };
            return match rest.split_once(sep) {
                Some((_, tail)) => format!("{prefix}<utilisateur>{sep}{tail}"),
                None => format!("{prefix}<utilisateur>"),
            };
        }
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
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
                "--api-key=<masqué>"
            ])
        );
    }

    #[test]
    fn masks_env_style_and_java_props() {
        let r = redact_args(&v(&["DB_PASSWORD=x", "-Dservice.token=y", "MODE=prod"]));
        assert_eq!(
            r,
            v(&[
                "DB_PASSWORD=<masqué>",
                "-Dservice.token=<masqué>",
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
        assert_eq!(r[0], "postgres://<masqué>@db:5432/app");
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
        assert_eq!(
            redact_home("/home/alice/bin/x"),
            "/home/<utilisateur>/bin/x"
        );
        assert_eq!(
            redact_home("C:\\Users\\Bob\\app.exe"),
            "C:\\Users\\<utilisateur>\\app.exe"
        );
        assert_eq!(redact_home("/usr/bin/x"), "/usr/bin/x");
    }
}
