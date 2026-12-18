//! Panics in the collector's log: the collector has no console, so without a hook a panic would
//! leave no trace at all.

use std::any::Any;
use std::panic::PanicHookInfo;

/// Replaces the panic hook: the message and the place of a panic go to the log. The default
/// hook is not called, since it would print the whole message (see [`panic_text`]).
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info: &PanicHookInfo<'_>| {
        let place = info.location().map_or_else(
            || "unknown place".to_string(),
            |at| format!("{}:{}:{}", short_file(at.file()), at.line(), at.column()),
        );
        let thread = std::thread::current();
        log::error!(
            "internal error in thread {}: {} ({place})",
            thread.name().unwrap_or("unnamed"),
            panic_text(info.payload())
        );
    }));
}

/// The source file of a panic, without the folders of the build machine, which carry a user name:
/// a dependency is compiled from an absolute path. What follows the index of the registry is
/// kept (`crate-version/src/file.rs`), or else the last two components. A relative path, such as
/// those of this workspace, is kept whole.
pub fn short_file(file: &str) -> String {
    let absolute = file.starts_with(['/', '\\']) || file.as_bytes().get(1) == Some(&b':');
    if !absolute {
        return file.to_string();
    }
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let after_index = parts
        .windows(2)
        .position(|pair| pair == ["registry", "src"])
        .map(|at| at + 3)
        .filter(|&start| start < parts.len());
    let start = after_index.unwrap_or(parts.len().saturating_sub(2));
    parts[start..].join("/")
}

/// The message of a panic, without process data. A literal message is kept whole. One built at
/// run time may quote a value (a process name, a path, a command line): it is cut at the first
/// quotation mark or line break, after the fixed words of the standard library.
pub fn panic_text(payload: &(dyn Any + Send)) -> String {
    const UNWRAP: &str = "called `Result::unwrap()` on an `Err` value";
    if let Some(literal) = payload.downcast_ref::<&'static str>() {
        return (*literal).to_string();
    }
    let Some(built) = payload.downcast_ref::<String>() else {
        return "no message".to_string();
    };
    if built.starts_with(UNWRAP) {
        return UNWRAP.to_string();
    }
    match built.find(['"', '\'', '`', '\n', '\r']) {
        Some(end) => format!("{}…", built[..end].trim_end()),
        None => built.clone(),
    }
}
