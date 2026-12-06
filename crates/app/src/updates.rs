//! Checking for a newer version: asks GitHub for the latest release, in the
//! background, using the `curl` program that comes with Windows 10 and 11
//! and almost every Linux. It only tells; it never downloads anything.

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

use eframe::egui;

/// Where people download new versions.
pub const RELEASES_PAGE: &str = "https://github.com/VB6Enjoyer/headercrab/releases";
const LATEST: &str = "https://api.github.com/repos/VB6Enjoyer/headercrab/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub enum Outcome {
    UpToDate,
    Newer { version: String, url: String },
    Failed(String),
}

/// Starts a check in the background; the answer arrives on the receiver.
pub fn start(ctx: egui::Context) -> Receiver<Outcome> {
    let (send, receive) = mpsc::channel();
    // If the thread can't start, the receiver just never hears back.
    let _ = std::thread::Builder::new()
        .name("update check".into())
        .spawn(move || {
            let _ = send.send(check());
            ctx.request_repaint();
        });
    receive
}

fn check() -> Outcome {
    let mut command = Command::new("curl");
    command
        .args(["--silent", "--show-error", "--location", "--max-time", "15"])
        .args(["--header", "Accept: application/vnd.github+json"])
        .args(["--header", &format!("User-Agent: HeaderCrab/{VERSION}")])
        .args(["--write-out", "\n%{http_code}", LATEST])
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = match command.output() {
        Ok(output) => output,
        Err(_) => return Outcome::Failed("curl isn't installed".into()),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    match status.trim() {
        "200" => {}
        // No release published yet.
        "404" => return Outcome::UpToDate,
        "000" | "" => {
            let error = String::from_utf8_lossy(&output.stderr);
            let error = error.trim().trim_start_matches("curl: ");
            return Outcome::Failed(if error.is_empty() {
                "no connection".into()
            } else {
                error.to_string()
            });
        }
        other => return Outcome::Failed(format!("GitHub answered {other}")),
    }
    let Some(tag) = json_string(body, "tag_name") else {
        return Outcome::Failed("couldn't read GitHub's answer".into());
    };
    let url = json_string(body, "html_url").unwrap_or_else(|| RELEASES_PAGE.into());
    match (parse_version(&tag), parse_version(VERSION)) {
        (Some(latest), Some(ours)) if latest > ours => Outcome::Newer {
            version: tag.trim_start_matches('v').to_string(),
            url,
        },
        (Some(_), Some(_)) => Outcome::UpToDate,
        _ => Outcome::Failed(format!("couldn't understand the version \"{tag}\"")),
    }
}

/// "v1.2.3" or "1.2.3-beta" as numbers to compare.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim().trim_start_matches('v');
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

/// The first string value for `key` in a JSON text, enough for the two
/// plain fields read here.
fn json_string(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = json[start..].trim_start().strip_prefix(':')?.trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut value = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                c => value.push(c),
            },
            c => value.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_githubs_answer() {
        let body = r#"{"url": "x", "html_url" : "https://github.com/a/b/releases/tag/v0.2.0",
            "tag_name": "v0.2.0", "name": "say \"hi\""}"#;
        assert_eq!(json_string(body, "tag_name").as_deref(), Some("v0.2.0"));
        assert_eq!(
            json_string(body, "html_url").as_deref(),
            Some("https://github.com/a/b/releases/tag/v0.2.0")
        );
        assert_eq!(json_string(body, "name").as_deref(), Some("say \"hi\""));
        assert_eq!(json_string(body, "missing"), None);
    }

    #[test]
    fn compares_versions_by_number() {
        assert_eq!(parse_version("v0.10.0"), Some((0, 10, 0)));
        assert!(parse_version("v0.10.0") > parse_version("0.9.3"));
        assert_eq!(parse_version("1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("2"), Some((2, 0, 0)));
        assert_eq!(parse_version("latest"), None);
    }
}
