use std::panic;

/// Install a process panic hook that records a concise diagnostic locally and
/// then invokes Rust's original hook so standard crash output is retained.
pub fn install_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("non-string panic payload");
        if let Some(location) = info.location() {
            tracing::error!(file = location.file(), line = location.line(), column = location.column(), %payload, "application panic");
        } else {
            tracing::error!(%payload, "application panic without source location");
        }
        previous(info);
    }));
}
