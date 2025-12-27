use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    crypto::{read_protected_bytes, write_protected_bytes},
    error::CoreError,
    sanitize::sanitize_inline_text,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub reader_mode: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionSnapshot {
    pub tabs: Vec<SavedTab>,
    pub active_tab: usize,
    pub outline_open: bool,
}

impl SessionSnapshot {
    /// Saves the open-tabs snapshot as pretty JSON with `0600` Unix permissions,
    /// optionally encrypted with `passphrase`.
    pub fn save_to_file_encrypted(
        &self,
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<(), CoreError> {
        let encoded = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        write_protected_bytes(path, encoded.as_bytes(), passphrase)
    }

    /// Loads a previously saved session snapshot, transparently decrypting if encrypted.
    pub fn load_from_file_encrypted(
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = read_protected_bytes(path, passphrase)?;
        let raw = String::from_utf8_lossy(&bytes);
        let parsed: Self = serde_json::from_str(&raw)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        Ok(parsed)
    }

    /// Saves the open-tabs snapshot as pretty JSON with `0600` Unix permissions.
    pub fn save_to_file(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }

        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }

        let encoded = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        file.write_all(encoded.as_bytes())?;
        Ok(())
    }

    /// Loads a saved session snapshot, sanitizing titles/URLs and dropping invalid entries.
    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let mut snap: Self = serde_json::from_str(&raw)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;

        snap.tabs.retain_mut(|t| {
            t.url = sanitize_inline_text(&t.url).trim().to_string();
            t.title = sanitize_inline_text(&t.title).trim().to_string();
            !t.url.is_empty()
        });
        if snap.tabs.len() > 32 {
            snap.tabs.truncate(32);
        }
        if snap.active_tab >= snap.tabs.len() {
            snap.active_tab = snap.tabs.len().saturating_sub(1);
        }
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_snapshot_roundtrips_with_0600_and_clamps_active_index() {
        let snap = SessionSnapshot {
            tabs: vec![
                SavedTab {
                    url: "https://example.com/".to_string(),
                    title: "Example".to_string(),
                    scroll_y: 12,
                    scroll_x: 4,
                    reader_mode: true,
                },
                SavedTab {
                    url: "https://rust-lang.org/".to_string(),
                    title: "Rust".to_string(),
                    scroll_y: 0,
                    scroll_x: 0,
                    reader_mode: false,
                },
            ],
            active_tab: 99,
            outline_open: true,
        };

        let path = std::env::temp_dir().join(format!(
            "tui-browser-test-session-{}.json",
            std::process::id()
        ));
        snap.save_to_file(&path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = SessionSnapshot::load_from_file(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.tabs.len(), 2);
        assert_eq!(loaded.active_tab, 1);
        assert!(loaded.outline_open);
        assert!(loaded.tabs[0].reader_mode);
        assert_eq!(loaded.tabs[0].scroll_y, 12);
    }
}
