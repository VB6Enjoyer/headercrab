//! "Open with HeaderCrab" in Explorer's right-click menu, for folders, the
//! empty space inside a folder, and JPG and MP4 files. The installer adds
//! it for everyone; the portable app can add it for the current user, which
//! needs no admin rights. Written with Windows' own `reg` tool.

/// Where each menu entry goes (under `Software\Classes`), and what Explorer
/// passes for the clicked item.
#[cfg(windows)]
const ENTRIES: &[(&str, &str)] = &[
    (r"Directory\shell\HeaderCrab", "%1"),
    (r"Directory\Background\shell\HeaderCrab", "%V"),
    (r"SystemFileAssociations\.jpg\shell\HeaderCrab", "%1"),
    (r"SystemFileAssociations\.jpeg\shell\HeaderCrab", "%1"),
    (r"SystemFileAssociations\.jfif\shell\HeaderCrab", "%1"),
    (r"SystemFileAssociations\.mp4\shell\HeaderCrab", "%1"),
    (r"SystemFileAssociations\.m4v\shell\HeaderCrab", "%1"),
];

/// The menu entry's text.
pub const LABEL: &str = "Open with HeaderCrab";

#[derive(Debug, Clone, Copy, Default)]
pub struct Status {
    /// Added by the installer, for every account.
    pub for_everyone: bool,
    /// Added from the app's settings, for this account.
    pub for_you: bool,
}

#[cfg(windows)]
fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

/// Whether the menu entry is there, for everyone and for this account.
pub fn status() -> Status {
    #[cfg(windows)]
    {
        let present = |root: &str| {
            let key = format!(r"{root}\Software\Classes\{}\command", ENTRIES[0].0);
            reg(&["query", &key, "/ve"]).is_ok_and(|o| o.status.success())
        };
        Status {
            for_everyone: present("HKLM"),
            for_you: present("HKCU"),
        }
    }
    #[cfg(not(windows))]
    {
        Status::default()
    }
}

/// Adds the menu entry for this account (pointing at this copy of the
/// app), or takes it away.
pub fn set_for_you(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let run = |args: &[&str]| -> Result<(), String> {
            let output = reg(args).map_err(|e| format!("couldn't run reg: {e}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        };
        for (key, argument) in ENTRIES {
            let key = format!(r"HKCU\Software\Classes\{key}");
            if on {
                let command = format!("\"{}\" \"{argument}\"", exe.display());
                run(&["add", &key, "/ve", "/d", LABEL, "/f"])?;
                // One item at a time: several selected files would each
                // start their own window.
                run(&["add", &key, "/v", "MultiSelectModel", "/d", "Single", "/f"])?;
                run(&[
                    "add",
                    &format!(r"{key}\command"),
                    "/ve",
                    "/d",
                    &command,
                    "/f",
                ])?;
            } else {
                // Already gone is fine.
                let _ = run(&["delete", &key, "/f"]);
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("the Explorer menu is only on Windows".into())
    }
}
