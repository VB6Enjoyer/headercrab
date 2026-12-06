//! Build steps for the desktop app: the build date for the About box, and on
//! Windows the crab icon and version details inside `headercrab-gui.exe`
//! (shown by Explorer and the taskbar). The icon is compiled with Windows'
//! own resource compiler, `rc.exe`, from the Windows SDK; without it the
//! app still builds, just without an icon in the file.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const ICON: &str = "../../packaging/windows/headercrab.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rustc-env=HEADERCRAB_BUILD_DATE={}", build_date());

    let windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows && msvc {
        if let Err(problem) = embed_resources() {
            println!("cargo:warning=headercrab-gui.exe will have no icon: {problem}");
        }
    }
}

/// Today's date (UTC), or `SOURCE_DATE_EPOCH`'s for reproducible builds.
fn build_date() -> String {
    let secs = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        });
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
    format!("{year:04}-{month:02}-{day:02}")
}

fn embed_resources() -> Result<(), String> {
    let rc = find_rc().ok_or("rc.exe (from the Windows SDK) wasn't found")?;
    let out = PathBuf::from(env::var("OUT_DIR").map_err(|e| e.to_string())?);
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?);
    // Forward slashes: in a .rc file a backslash starts an escape.
    let icon = manifest.join(ICON).to_string_lossy().replace('\\', "/");

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let part = |name: &str| env::var(name).unwrap_or_else(|_| "0".into());
    let numbers = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "VB6Enjoyer"
      VALUE "FileDescription", "HeaderCrab"
      VALUE "FileVersion", "{version}"
      VALUE "LegalCopyright", "Public domain (The Unlicense)"
      VALUE "OriginalFilename", "headercrab-gui.exe"
      VALUE "ProductName", "HeaderCrab"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let rc_file = out.join("headercrab.rc");
    let res_file = out.join("headercrab.res");
    fs::write(&rc_file, script).map_err(|e| e.to_string())?;
    let output = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", rc.display()))?;
    if !output.status.success() {
        return Err(format!(
            "rc.exe failed: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    // The linker takes a compiled resource file as it is.
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
    Ok(())
}

/// rc.exe on PATH (as in a developer prompt), or else from the newest
/// Windows SDK installed.
fn find_rc() -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    let program_files =
        env::var_os("ProgramFiles(x86)").unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let kits = Path::new(&program_files).join(r"Windows Kits\10\bin");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let mut found: Vec<PathBuf> = fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(arch).join("rc.exe"))
        .filter(|rc| rc.is_file())
        .collect();
    found.sort();
    found.pop()
}
