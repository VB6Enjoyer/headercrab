//! A record of crashes. The desktop app has no console window, so a crash
//! would otherwise vanish without a word: what went wrong is written to
//! `crash.log` in the app's data folder, and the app says so, right away if
//! it's still running or the next time it starts.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static CRASHED: AtomicBool = AtomicBool::new(false);

/// Where the last crash is described.
pub fn log_path() -> Option<PathBuf> {
    eframe::storage_dir("HeaderCrab").map(|dir| dir.join("crash.log"))
}

/// Whether a crash was recorded (by this run or an earlier one) and not
/// yet dismissed.
pub fn logged() -> bool {
    log_path().is_some_and(|path| path.is_file())
}

/// Whether part of the app crashed during this run.
pub fn crashed_now() -> bool {
    CRASHED.load(Ordering::Relaxed)
}

/// Deletes the log once the user has seen the notice.
pub fn forget() {
    CRASHED.store(false, Ordering::Relaxed);
    if let Some(path) = log_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Records every crash from now on, in any thread, then lets Rust report it
/// as usual.
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        CRASHED.store(true, Ordering::Relaxed);
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        let location = info
            .location()
            .map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        write_log(&message, &location);
        default(info);
    }));
}

fn write_log(message: &str, location: &str) {
    let Some(path) = log_path() else {
        return;
    };
    let thread = std::thread::current();
    let mut text = String::new();
    let _ = writeln!(text, "HeaderCrab {} crashed", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(text, "When:   {} (UTC)", now_utc());
    let _ = writeln!(text, "Where:  {location}");
    let _ = writeln!(text, "Thread: {}", thread.name().unwrap_or("(unnamed)"));
    let _ = writeln!(text, "OS:     {}", std::env::consts::OS);
    let _ = writeln!(text, "\n{message}\n");
    let _ = writeln!(text, "{}", std::backtrace::Backtrace::force_capture());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

/// The current date and time, such as "2026-12-06 01:50:08".
fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Days since 1970 to a calendar date (Howard Hinnant's algorithm).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let time = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        time / 3_600,
        time / 60 % 60,
        time % 60
    )
}
