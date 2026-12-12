//! Installs a downloaded ChessPilot update the same way the user first installed it.
//!
//! The app downloads the release file; this module refuses it unless its SHA-256 matches
//! the digest GitHub published for that asset, then hands it to the right installer.
//! Files are swapped only after ChessPilot has exited, by a small helper that waits for
//! this process, and the app is reopened afterwards.
use std::path::{Path, PathBuf};

/// How this copy of ChessPilot was installed; decides which release file fits.
pub fn install_kind() -> &'static str {
    let exe = std::env::current_exe().ok();
    kind_for(exe.as_deref(), std::env::var_os("APPIMAGE").is_some())
}

fn kind_for(exe: Option<&Path>, appimage: bool) -> &'static str {
    if cfg!(target_os = "android") {
        return "android";
    }
    let Some(exe) = exe else { return "unsupported" };
    if cfg!(windows) {
        let folder = exe.parent();
        return if folder.is_some_and(|f| f.join("unins000.exe").is_file()) {
            "windows-setup"
        } else {
            "windows-portable"
        };
    }
    if cfg!(target_os = "macos") {
        return if macos_bundle(exe).is_some() {
            "macos"
        } else {
            "unsupported"
        };
    }
    if cfg!(target_os = "linux") {
        if appimage {
            return "linux-appimage";
        }
        if exe.starts_with("/usr") || exe.starts_with("/opt") {
            return "linux-deb";
        }
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
        // current_exe() is fully resolved; resolve the data folder too (it may be a link).
        let data = data.map(|d| d.canonicalize().unwrap_or(d));
        if data.is_some_and(|d| exe.starts_with(d.join("chesspilot"))) {
            return "linux-run";
        }
        // The one-file portable app runs from a temporary folder and cannot find itself.
        return "linux-portable";
    }
    "unsupported"
}

/// `.../ChessPilot.app/Contents/MacOS/ChessPilot` to `.../ChessPilot.app`.
fn macos_bundle(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// Another account must not be able to swap the file between the checksum and the
/// install, so it has to sit in a folder only this user can change. Windows and macOS
/// temporary folders are per-user already; Linux downloads go to ~/.cache.
#[cfg(target_os = "linux")]
fn private_folder(folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(folder).map_err(|e| e.to_string())?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::getuid() } || meta.mode() & 0o022 != 0 {
        return Err(
            "The update folder is not private to this user; download the update instead".into(),
        );
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn private_folder(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Checks the download, then starts installing it. On success the caller must quit
/// ChessPilot promptly: the helper waits for this process to end before replacing it.
pub fn apply(path: &Path, sha256: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid update file")?;
    let plain_file = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file());
    if !name.starts_with("ChessPilot-") || !plain_file {
        return Err("Invalid update file".into());
    }
    private_folder(path.parent().ok_or("Invalid update file")?)?;
    let expected = sha256.strip_prefix("sha256:").unwrap_or(sha256);
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("The release did not publish a checksum for this file".into());
    }
    let actual = crate::maia::sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        let _ = std::fs::remove_file(path);
        return Err("The download did not match its published checksum and was deleted".into());
    }
    let kind = install_kind();
    let suffix = match kind {
        "windows-setup" => "-Windows-Setup.exe",
        "windows-portable" => "-Windows-Portable.zip",
        "macos" => "-macOS.dmg",
        "linux-appimage" => ".AppImage",
        "linux-deb" => ".deb",
        "linux-run" => "-Linux-Setup.run",
        _ => return Err("This copy of ChessPilot cannot update itself".into()),
    };
    if !name.ends_with(suffix) {
        return Err("This update file does not match how ChessPilot is installed".into());
    }
    log::info!(target:"update", "Installing {name} ({kind})");
    platform::apply(kind, path)
}

#[cfg(windows)]
mod platform {
    use std::{os::windows::process::CommandExt, path::Path, process::Command};
    /// CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: no console flashes (robocopy is a
    /// console program) and the helper is not tied to ChessPilot's console group.
    const HIDDEN: u32 = 0x0800_0000 | 0x0000_0200;
    /// Waits for ChessPilot to exit, copies the new files over the old ones and reopens
    /// the app. If ChessPilot never exits it changes nothing, so no second copy starts.
    ///
    /// The new copy is built next to the old one and swapped in with two renames, so a
    /// failure at any point leaves the old copy whole.
    const PORTABLE: &str = r#"$ErrorActionPreference = 'Stop'
Wait-Process -Id $ProcessId -Timeout 120 -ErrorAction SilentlyContinue
if (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue) { exit 1 }
$parent = [IO.Path]::GetDirectoryName($Dir)
# Windows can't rename a folder that a process is working in, this one included.
# Set-Location alone doesn't move the process's own working folder.
Set-Location -LiteralPath $parent
[Environment]::CurrentDirectory = $parent
$id = [guid]::NewGuid()
$stage = Join-Path $parent ".chesspilot-new-$id"
$backup = ".chesspilot-old-$id"
# Antivirus or search indexing can hold a fresh file for a moment: try again for ~5 s.
function Retry([scriptblock]$Step) {
  for ($i = 1; ; $i++) {
    try { & $Step; return } catch { if ($i -ge 10) { throw }; Start-Sleep -Milliseconds 500 }
  }
}
try {
  Unblock-File -LiteralPath $Zip -ErrorAction SilentlyContinue
  Expand-Archive -LiteralPath $Zip -DestinationPath $stage
  $source = $stage
  $inner = @(Get-ChildItem -LiteralPath $stage)
  if ($inner.Count -eq 1 -and $inner[0].PSIsContainer) { $source = $inner[0].FullName }
  if (-not (Test-Path -LiteralPath (Join-Path $source 'chesspilot.exe'))) { throw 'The update has no chesspilot.exe' }
  # Bring along files the old copy keeps beside itself, such as the downloaded engine.
  robocopy $Dir $source /E /XC /XN /XO /R:2 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
  if ($LASTEXITCODE -ge 8) { throw "Copy failed ($LASTEXITCODE)" }
  Retry { Rename-Item -LiteralPath $Dir -NewName $backup }
  try { Retry { Move-Item -LiteralPath $source -Destination $Dir } }
  catch { Retry { Rename-Item -LiteralPath (Join-Path $parent $backup) -NewName ([IO.Path]::GetFileName($Dir)) }; throw }
  Remove-Item -LiteralPath (Join-Path $parent $backup) -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $Zip -Force -ErrorAction SilentlyContinue
} catch {
  # Never fail silently: the reopened app reads this and tells the user.
  $_.Exception.Message | Set-Content -LiteralPath (Join-Path ([IO.Path]::GetDirectoryName($Zip)) 'update-failed.txt')
} finally {
  Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
  Start-Process -FilePath $Exe -WorkingDirectory $Dir
}
"#;
    /// A PowerShell string literal: single quotes, with embedded quotes doubled.
    fn literal(value: &std::ffi::OsStr) -> Result<String, String> {
        let text = value.to_str().ok_or("Unsupported characters in a path")?;
        Ok(format!("'{}'", text.replace('\'', "''")))
    }
    /// -EncodedCommand takes Base64 of UTF-16LE text. Unlike -File, it is not blocked by
    /// an execution policy, so the update cannot silently fail to start.
    fn encoded(script: &str) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let n = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
                out.push(if i <= chunk.len() {
                    TABLE[(n >> shift) as usize & 63] as char
                } else {
                    '='
                });
            }
        }
        out
    }
    pub fn apply(kind: &str, file: &Path) -> Result<(), String> {
        if kind == "windows-setup" {
            // The setup closes ChessPilot, updates it in place and starts it again.
            Command::new(file)
                .args([
                    "/SILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/CLOSEAPPLICATIONS",
                    "/relaunch=1",
                ])
                .creation_flags(HIDDEN)
                .spawn()
                .map_err(|e| format!("Could not start the installer: {e}"))?;
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = exe.parent().ok_or("Unknown app folder")?;
        // Find out now, while ChessPilot is still open, whether the update can be
        // built next to the app folder.
        let parent = dir.parent().ok_or("Unknown app folder")?;
        for folder in [dir, parent] {
            let probe = folder.join(".chesspilot-update-check");
            std::fs::write(&probe, b"").map_err(|_| {
                format!(
                    "{} is not writable; download the update instead",
                    folder.display()
                )
            })?;
            let _ = std::fs::remove_file(probe);
        }
        let script = format!(
            "$ProcessId = {}\n$Zip = {}\n$Dir = {}\n$Exe = {}\n{PORTABLE}",
            std::process::id(),
            literal(file.as_os_str())?,
            literal(dir.as_os_str())?,
            literal(exe.as_os_str())?,
        );
        Command::new("powershell.exe")
            // Not inside the app folder, which the helper renames.
            .current_dir(parent)
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden"])
            .args(["-EncodedCommand", &encoded(&script)])
            .creation_flags(HIDDEN)
            .spawn()
            .map_err(|e| format!("Could not start the updater: {e}"))?;
        Ok(())
    }
    #[cfg(test)]
    #[test]
    fn encoded_commands_are_base64_of_utf16() {
        // "ab" in UTF-16LE is 61 00 62 00.
        assert_eq!(encoded("ab"), "YQBiAA==");
        assert_eq!(encoded("abc"), "YQBiAGMA");
        assert_eq!(
            literal(std::ffi::OsStr::new("C:\\it's")).unwrap(),
            "'C:\\it''s'"
        );
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod platform {
    use std::{
        os::unix::process::CommandExt,
        path::Path,
        process::{Command, Stdio},
    };
    /// Runs `script` in its own process group so it outlives ChessPilot.
    fn detached(script: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
        Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .arg("chesspilot-update")
            .arg(std::process::id().to_string())
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not start the updater: {e}"))
    }
    const WAIT: &str = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; "#;
    #[cfg(target_os = "macos")]
    pub fn apply(_: &str, file: &Path) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let app = super::macos_bundle(&exe).ok_or("ChessPilot is not running from an app")?;
        let parent = app.parent().ok_or("Unknown app folder")?;
        let probe = parent.join(".chesspilot-update-check");
        std::fs::write(&probe, b"").map_err(|_| {
            format!(
                "{} is not writable; download the update instead",
                parent.display()
            )
        })?;
        let _ = std::fs::remove_file(probe);
        let script = String::from(WAIT)
            + r#"dmg=$2; app=$3; new="$app.new.$$"; old="$app.old.$$"
# Never fail silently: the reopened app reads this and tells the user.
fail() { printf '%s\n' "$1" > "$(dirname "$dmg")/update-failed.txt"; }
mnt=$(mktemp -d /tmp/chesspilot-update.XXXXXX) || { fail "Could not make a temporary folder"; open "$app"; exit 1; }
if hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mnt" "$dmg" >/dev/null; then
  rm -rf "$new" "$old"
  ditto "$mnt/ChessPilot.app" "$new"; copied=$?
  hdiutil detach "$mnt" -quiet
  if [ $copied -eq 0 ] && codesign --verify --deep "$new" 2>/dev/null; then
    if mv "$app" "$old"; then
      if mv "$new" "$app"; then rm -rf "$old"; else mv "$old" "$app"; fail "Could not put the new app in place"; fi
    else
      fail "Could not move the old app aside; check that its folder is writable"
    fi
    xattr -dr com.apple.quarantine "$app" 2>/dev/null
    rm -f "$dmg"
  else
    fail "The new app could not be copied or failed its signature check"
  fi
  rm -rf "$new"
else
  fail "Could not open the downloaded disk image"
fi
rmdir "$mnt" 2>/dev/null
open "$app""#;
        detached(&script, &[file.as_os_str(), app.as_os_str()])
    }
    #[cfg(target_os = "linux")]
    pub fn apply(kind: &str, file: &Path) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        match kind {
            "linux-appimage" => {
                let target = std::env::var_os("APPIMAGE").ok_or("Unknown AppImage path")?;
                let target = Path::new(&target);
                let staged = target.with_extension("AppImage.update");
                let placed = std::fs::copy(file, &staged)
                    .and_then(|_| {
                        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
                    })
                    // Renaming over a running AppImage is safe: the old file stays open.
                    .and_then(|_| std::fs::rename(&staged, target));
                if let Err(error) = placed {
                    let _ = std::fs::remove_file(&staged);
                    return Err(error.to_string());
                }
                let _ = std::fs::remove_file(file);
                // The update is in place; failing to reopen only means opening it by hand.
                if let Err(error) = detached(
                    &(String::from(WAIT) + r#"exec "$2""#),
                    &[target.as_os_str()],
                ) {
                    log::warn!(target:"update", "Updated, but could not reopen: {error}");
                }
                Ok(())
            }
            "linux-deb" => {
                let status = Command::new("pkexec")
                    .args(["apt-get", "install", "-y", "--allow-downgrades"])
                    .arg(file)
                    .status()
                    .map_err(|e| format!("Could not ask for permission to install: {e}"))?;
                if !status.success() {
                    return Err("The package was not installed".into());
                }
                let _ = std::fs::remove_file(file);
                detached(&(String::from(WAIT) + r#"exec "$2""#), &[exe.as_os_str()])
            }
            _ => {
                let status = Command::new("/bin/sh")
                    .arg(file)
                    .args(["--quiet", "--nox11"])
                    .status()
                    .map_err(|e| format!("Could not run the installer: {e}"))?;
                if !status.success() {
                    return Err("The installer did not finish".into());
                }
                let _ = std::fs::remove_file(file);
                detached(&(String::from(WAIT) + r#"exec "$2""#), &[exe.as_os_str()])
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod platform {
    pub fn apply(_: &str, _: &std::path::Path) -> Result<(), String> {
        Err("Updates on this device are installed by the system".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_file_that_does_not_match_its_checksum_is_refused_and_deleted() {
        let dir =
            std::env::temp_dir().join(format!("chesspilot-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ChessPilot-9.9.9-Windows-Setup.exe");
        std::fs::write(&file, b"not the real installer").unwrap();
        let wrong = format!("sha256:{}", "0".repeat(64));
        assert!(apply(&file, &wrong).unwrap_err().contains("checksum"));
        assert!(!file.exists());
        std::fs::write(&file, b"x").unwrap();
        assert!(apply(&file, "").unwrap_err().contains("checksum"));
        assert!(apply(&dir.join("other.exe"), &wrong).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn the_install_kind_follows_where_chesspilot_runs_from() {
        if cfg!(windows) {
            assert_eq!(
                kind_for(Some(Path::new(r"C:\nowhere\chesspilot.exe")), false),
                "windows-portable"
            );
        }
        if cfg!(target_os = "linux") {
            assert_eq!(kind_for(Some(Path::new("/x/y")), true), "linux-appimage");
            assert_eq!(
                kind_for(Some(Path::new("/usr/lib/chesspilot/chesspilot")), false),
                "linux-deb"
            );
            assert_eq!(
                kind_for(Some(Path::new("/tmp/selfgz1/chesspilot")), false),
                "linux-portable"
            );
        }
        if cfg!(target_os = "macos") {
            assert_eq!(
                kind_for(
                    Some(Path::new(
                        "/Applications/ChessPilot.app/Contents/MacOS/ChessPilot"
                    )),
                    false
                ),
                "macos"
            );
        }
        assert_eq!(
            kind_for(None, false),
            if cfg!(target_os = "android") {
                "android"
            } else {
                "unsupported"
            }
        );
    }
}
