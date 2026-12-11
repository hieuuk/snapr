//! "Start at login". Windows: a value under HKCU\...\Run (`autostart_windows.rs`).
//! Linux: an XDG autostart entry, `~/.config/autostart/snapr.desktop`. Real OS state is the
//! source of truth, not the config file.

#[cfg(windows)]
#[path = "autostart_windows.rs"]
mod imp;

#[cfg(target_os = "linux")]
mod imp {
    use std::path::{Path, PathBuf};

    fn entry() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|d| d.config_dir().join("autostart").join("snapr.desktop"))
    }

    /// Desktop-entry Exec quoting: the path in double quotes, with `"`, `` ` ``, `$`, `\` escaped.
    pub fn exec_value(exe: &Path) -> String {
        let mut s = String::from("\"");
        for c in exe.to_string_lossy().chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s
    }

    pub fn desktop_entry(exe: &Path) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=Snapr\nComment=Screenshot tool\nExec={}\nIcon=snapr\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-phase=2\n",
            exec_value(exe)
        )
    }

    /// On if the entry exists and is not switched off with `Hidden=true`.
    pub fn is_enabled() -> bool {
        entry().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| !t.lines().any(|l| l.trim() == "Hidden=true"))
    }

    pub fn set(enabled: bool) -> Result<(), String> {
        let path = entry().ok_or("no home directory")?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
            std::fs::write(&path, desktop_entry(&exe)).map_err(|e| e.to_string())
        } else {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn exec_is_quoted_and_escaped() {
            assert_eq!(exec_value(Path::new("/home/a b/.local/bin/snapr")), r#""/home/a b/.local/bin/snapr""#);
            assert_eq!(exec_value(Path::new("/x/$y")), r#""/x/\$y""#);
            assert!(desktop_entry(Path::new("/usr/bin/snapr")).contains("Exec=\"/usr/bin/snapr\"\n"));
        }
    }
}

pub use imp::{is_enabled, set};

/// What the toggle is called on this OS.
pub const LABEL: &str = if cfg!(windows) { "Start with Windows" } else { "Start at login" };
pub const HINT: &str = if cfg!(windows) { "Automatically start Snapr when Windows starts." } else { "Automatically start Snapr when you log in." };
