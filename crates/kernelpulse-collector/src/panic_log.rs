//! Panics in the collector's log: the collector has no console, so without a hook a panic would
//! leave no trace at all.

use std::any::Any;
use std::panic::PanicHookInfo;

/// Replaces the panic hook: the message and the place of a panic go to the log. The default
/// hook is not called, since it would print the whole message (see [`panic_text`]).
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info: &PanicHookInfo<'_>| {
        let place = info
            .location()
            .map_or_else(|| "unknown place".to_string(), ToString::to_string);
        let thread = std::thread::current();
        log::error!(
            "internal error in thread {}: {} ({place})",
            thread.name().unwrap_or("unnamed"),
            panic_text(info.payload())
        );
    }));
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
