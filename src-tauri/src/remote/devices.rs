//! The phones paired with the runner. Each has its own token, so one can be turned away without
//! the others pairing again. Tokens are kept in a file only the user can read, in the app's data
//! folder; the webview and the snapshot only ever see a device's id and name.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;

const MAX_NAME: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    id: String,
    name: String,
    token: String,
    paired_at: i64,
}

/// A paired phone, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Unix milliseconds.
    pub paired_at: i64,
    /// When it last asked for anything, since the app started.
    pub last_seen_at: Option<i64>,
}

/// What a phone is handed once, when it pairs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    pub device_id: String,
    pub token: String,
}

pub struct Devices {
    /// `None` keeps them in memory only, for tests.
    path: Option<PathBuf>,
    stored: Mutex<Vec<Stored>>,
    last_seen: Mutex<HashMap<String, i64>>,
}

fn read(path: &Path) -> Vec<Stored> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            log::warn!("reading paired devices: {error}");
            Vec::new()
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            log::warn!("reading paired devices: {error}");
            Vec::new()
        }
    }
}

fn write(path: &Path, devices: &[Stored]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Owner-only from the start, so a token is never readable while being written.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    io::Write::write_all(&mut file, serde_json::to_string_pretty(devices)?.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// 244 random bits, from the two v4 UUIDs' random parts.
pub fn secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Compares every byte whatever the first difference, so timing says nothing about a token.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn tidy_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "Phone".into()
    } else {
        name.into()
    }
}

impl Devices {
    pub fn open(path: PathBuf) -> Self {
        Self {
            stored: Mutex::new(read(&path)),
            path: Some(path),
            last_seen: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            stored: Mutex::default(),
            last_seen: Mutex::default(),
        }
    }

    fn stored(&self) -> std::sync::MutexGuard<'_, Vec<Stored>> {
        self.stored
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn save(&self, devices: &[Stored]) -> io::Result<()> {
        match &self.path {
            Some(path) => write(path, devices),
            None => Ok(()),
        }
    }

    pub fn list(&self) -> Vec<Device> {
        let seen = self
            .last_seen
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stored()
            .iter()
            .map(|device| Device {
                id: device.id.clone(),
                name: device.name.clone(),
                paired_at: device.paired_at,
                last_seen_at: seen.get(&device.id).copied(),
            })
            .collect()
    }

    /// Nothing is paired unless it could be saved: a device that works until the next launch
    /// and then silently doesn't is worse than a pairing that fails.
    pub fn pair(&self, name: &str, now: i64) -> io::Result<Paired> {
        let device = Stored {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: tidy_name(name),
            token: secret(),
            paired_at: now,
        };
        let mut stored = self.stored();
        let mut next = stored.clone();
        next.push(device.clone());
        self.save(&next)?;
        *stored = next;
        Ok(Paired {
            device_id: device.id,
            token: device.token,
        })
    }

    /// Whether there was such a device.
    pub fn revoke(&self, id: &str) -> io::Result<bool> {
        let mut stored = self.stored();
        let next: Vec<Stored> = stored
            .iter()
            .filter(|device| device.id != id)
            .cloned()
            .collect();
        if next.len() == stored.len() {
            return Ok(false);
        }
        self.save(&next)?;
        *stored = next;
        Ok(true)
    }

    /// The device `token` belongs to, noting that it was just here.
    pub fn authenticate(&self, token: &str, now: i64) -> Option<String> {
        let id = self
            .stored()
            .iter()
            // Every device is compared, so how long this takes doesn't say which one matched.
            .fold(None, |found, device| {
                if same(&device.token, token) {
                    Some(device.id.clone())
                } else {
                    found
                }
            })?;
        self.last_seen
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id.clone(), now);
        Some(id)
    }

    pub fn is_paired(&self, id: &str) -> bool {
        self.stored().iter().any(|device| device.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paired_device_gets_in_with_its_token_and_nothing_else_does() {
        let devices = Devices::in_memory();
        let phone = devices.pair("  Cormac's iPhone ", 10).unwrap();

        assert_eq!(
            devices.authenticate(&phone.token, 20),
            Some(phone.device_id)
        );
        assert_eq!(devices.authenticate("", 20), None);
        assert_eq!(devices.authenticate(&secret(), 20), None);
        let listed = devices.list();
        assert_eq!(listed[0].name, "Cormac's iPhone");
        assert_eq!(listed[0].last_seen_at, Some(20));
    }

    #[test]
    fn revoking_one_device_leaves_the_others_paired() {
        let devices = Devices::in_memory();
        let phone = devices.pair("Phone", 1).unwrap();
        let tablet = devices.pair("Tablet", 2).unwrap();

        assert!(devices.revoke(&phone.device_id).unwrap());
        assert!(!devices.revoke(&phone.device_id).unwrap());

        assert_eq!(devices.authenticate(&phone.token, 3), None);
        assert!(devices.authenticate(&tablet.token, 3).is_some());
    }

    #[test]
    fn devices_are_still_paired_after_a_restart_and_the_file_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-devices.json");
        let phone = Devices::open(path.clone()).pair("Phone", 1).unwrap();

        let reopened = Devices::open(path.clone());
        assert!(reopened.authenticate(&phone.token, 2).is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_blank_or_absurd_name_is_tidied() {
        assert_eq!(tidy_name(" \n "), "Phone");
        assert_eq!(tidy_name(&"x".repeat(200)).len(), MAX_NAME);
    }
}
