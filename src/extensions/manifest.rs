use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub(super) const API_VERSION: u32 = 1;
const MAX_MANIFEST: usize = 8 * 1024;
const MAX_ENTRIES: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    api: u32,
    id: String,
    name: String,
    name_tr: Option<String>,
    executable: String,
    interval_seconds: Option<u64>,
    dock_action: Option<String>,
    dock_action_tr: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Extension {
    pub id: String,
    pub name: String,
    pub settings: PathBuf,
    pub compatible: bool,
    pub(super) command: Option<PathBuf>,
    pub(super) example_arg: Option<&'static str>,
    pub(super) interval_seconds: u64,
    pub(super) dock_action: Option<String>,
}

impl Extension {
    pub(crate) fn unavailable(id: &str) -> Self {
        Self {
            id: id.into(),
            name: id.into(),
            settings: PathBuf::new(),
            compatible: false,
            command: None,
            example_arg: None,
            interval_seconds: 10,
            dock_action: None,
        }
    }

    pub(crate) fn open_settings(&self) -> io::Result<()> {
        use std::fs::OpenOptions;
        let directory = self
            .settings
            .parent()
            .expect("extension settings directory");
        fs::create_dir_all(directory)?;
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.settings)
        {
            Ok(mut file) => {
                use std::io::Write;
                if self.example_arg == Some("disk") {
                    writeln!(file, "drive = \"C:\"")?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        use std::os::windows::ffi::OsStringExt;
        let mut buffer = [0; 260];
        let length = unsafe {
            windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buffer))
        } as usize;
        if length == 0 || length >= buffer.len() {
            return Err(io::Error::last_os_error());
        }
        let system = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length]));
        std::process::Command::new(system.join("notepad.exe"))
            .arg(&self.settings)
            .spawn()?;
        Ok(())
    }
}

pub(crate) fn discover(root: &Path, turkish: bool) -> Vec<Extension> {
    let mut results: Vec<_> = [
        (include_str!("../../extensions/network.toml"), "network"),
        (include_str!("../../extensions/disk.toml"), "disk"),
    ]
    .into_iter()
    .filter_map(|(content, sample)| {
        let manifest: Manifest = toml::from_str(content).ok()?;
        let command = std::env::current_exe().ok()?;
        let mut extension = entry(root, manifest, Some(command), turkish);
        extension.example_arg = Some(sample);
        Some(extension)
    })
    .collect();
    let directory = root.join("extensions");
    if let Ok(entries) = fs::read_dir(directory) {
        for item in entries.take(MAX_ENTRIES).flatten() {
            let is_directory = item.file_type().is_ok_and(|kind| kind.is_dir());
            let name = item.file_name();
            let Some(id) = name
                .to_str()
                .filter(|id| valid_id(id) && !id.starts_with("styled-dock."))
            else {
                continue;
            };
            if !is_directory {
                continue;
            }
            let base = item.path();
            let manifest = read_text(&base.join("manifest.toml"), MAX_MANIFEST)
                .ok()
                .and_then(|input| toml::from_str::<Manifest>(&input).ok())
                .filter(|manifest| manifest.id == id);
            let extension = if let Some(manifest) = manifest {
                let command = executable_name(&manifest.executable)
                    .then(|| base.join(&manifest.executable))
                    .filter(|path| path.is_file());
                entry(root, manifest, command, turkish)
            } else {
                Extension {
                    id: id.into(),
                    name: id.into(),
                    settings: root.join("extension-settings").join(format!("{id}.toml")),
                    compatible: false,
                    command: None,
                    example_arg: None,
                    interval_seconds: 10,
                    dock_action: None,
                }
            };
            results.push(extension);
        }
    }
    results.sort_by(|a, b| a.id.cmp(&b.id));
    results
}

fn entry(root: &Path, manifest: Manifest, command: Option<PathBuf>, turkish: bool) -> Extension {
    let name = localized(manifest.name, manifest.name_tr, turkish);
    let dock_action = manifest
        .dock_action
        .map(|label| localized(label, manifest.dock_action_tr, turkish));
    let compatible = manifest.api == API_VERSION
        && command.is_some()
        && valid_label(&name)
        && dock_action.as_deref().is_none_or(valid_label);
    Extension {
        settings: root
            .join("extension-settings")
            .join(format!("{}.toml", manifest.id)),
        name: if valid_label(&name) {
            name
        } else {
            manifest.id.clone()
        },
        id: manifest.id,
        command: command.filter(|_| compatible),
        compatible,
        example_arg: None,
        interval_seconds: manifest.interval_seconds.unwrap_or(10).clamp(5, 300),
        dock_action,
    }
}

fn localized(default: String, translation: Option<String>, turkish: bool) -> String {
    if turkish {
        translation.unwrap_or(default)
    } else {
        default
    }
}

pub(super) fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 100 && !value.chars().any(char::is_control)
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-')
        })
}

fn executable_name(value: &str) -> bool {
    let Some((name, extension)) = value.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && extension.eq_ignore_ascii_case("exe")
        && name
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"-_.".contains(&ch))
        && !name.starts_with('.')
}

pub(super) fn read_text(path: &Path, limit: usize) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_manifest_ids_and_executables() {
        assert!(valid_id("user.example-1"));
        for invalid in ["", "..", "x.", "foo/bar", "foo\\bar", "X", "foo:bar"] {
            assert!(!valid_id(invalid));
        }
        assert!(executable_name("my-sampler.exe"));
        for invalid in [
            "../worker.exe",
            "c:worker.exe",
            "worker.exe ",
            "worker.cmd",
            ".exe",
            "worker.exe:any",
        ] {
            assert!(!executable_name(invalid));
        }
    }
}
