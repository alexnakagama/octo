//! The phones paired with the phone view: a short-lived single-use pairing
//! code, and one token per device kept in a file only the owner can read.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use octo_protocol::WebDevice;
use serde::{Deserialize, Serialize};

use super::token_ok;

/// How long a pairing code works.
const CODE_TTL_MS: u64 = 2 * 60 * 1000;
/// A device unseen for this long is dropped.
const DEVICE_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// `last_seen` reaches the disk at most this often.
const SAVE_EVERY_MS: u64 = 60 * 60 * 1000;

/// `bytes` random bytes as lowercase hex.
pub(super) fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buf = vec![0; bytes];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Device {
    id: String,
    name: String,
    token: String,
    created_ms: u64,
    last_seen_ms: u64,
    reply: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    devices: Vec<Device>,
}

#[derive(Debug)]
struct Code {
    code: String,
    reply: bool,
    expires_ms: u64,
}

/// The paired devices and the code waiting to pair one more.
#[derive(Debug)]
pub(super) struct Devices {
    path: PathBuf,
    devices: Vec<Device>,
    code: Option<Code>,
    /// When the file was last written.
    saved_ms: u64,
}

impl Devices {
    /// The devices saved at `path` (none if it is missing), without those
    /// unseen for 30 days.
    pub(super) fn load(path: &Path, now_ms: u64) -> io::Result<Devices> {
        let file: File = match std::fs::read(path) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(io::Error::other)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e),
        };
        let mut devices = Devices {
            path: path.to_owned(),
            devices: file.devices,
            code: None,
            saved_ms: now_ms,
        };
        if devices.prune(now_ms) {
            devices.save(now_ms)?;
        }
        Ok(devices)
    }

    /// Drops devices unseen for too long; whether any went.
    fn prune(&mut self, now_ms: u64) -> bool {
        let before = self.devices.len();
        self.devices
            .retain(|d| now_ms.saturating_sub(d.last_seen_ms) < DEVICE_TTL_MS);
        self.devices.len() != before
    }

    fn save(&mut self, now_ms: u64) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let raw = serde_json::to_vec(&File {
            devices: self.devices.clone(),
        })
        .map_err(io::Error::other)?;
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        // The mode above applies only to a file that did not exist.
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(&raw)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &self.path)?;
        self.saved_ms = now_ms;
        Ok(())
    }

    /// Mints a code valid for two minutes, replacing any earlier one.
    pub(super) fn new_code(&mut self, reply: bool, now_ms: u64) -> io::Result<String> {
        let code = random_hex(16)?;
        self.code = Some(Code {
            code: code.clone(),
            reply,
            expires_ms: now_ms.saturating_add(CODE_TTL_MS),
        });
        Ok(code)
    }

    pub(super) fn cancel_code(&mut self) {
        self.code = None;
    }

    /// The live code, whether it grants reply, and when it expires.
    pub(super) fn pending(&self, now_ms: u64) -> Option<(&str, bool, u64)> {
        self.code
            .as_ref()
            .filter(|c| now_ms < c.expires_ms)
            .map(|c| (c.code.as_str(), c.reply, c.expires_ms))
    }

    /// Trades a live code for a new device's token. The code works once.
    pub(super) fn redeem(
        &mut self,
        code: &str,
        user_agent: &str,
        now_ms: u64,
    ) -> io::Result<Option<String>> {
        let Some(live) = self.code.as_ref() else {
            return Ok(None);
        };
        if now_ms >= live.expires_ms {
            self.code = None;
            return Ok(None);
        }
        if !token_ok(code, &live.code) {
            return Ok(None);
        }
        let reply = live.reply;
        self.code = None;
        let token = random_hex(16)?;
        self.devices.push(Device {
            id: random_hex(4)?,
            name: device_name(user_agent),
            token: token.clone(),
            created_ms: now_ms,
            last_seen_ms: now_ms,
            reply,
        });
        if let Err(e) = self.save(now_ms) {
            self.devices.pop();
            return Err(e);
        }
        Ok(Some(token))
    }

    /// Whether `token` belongs to a paired device, and if so whether it may
    /// reply. Notes the visit; the file is rewritten at most once an hour.
    pub(super) fn check(&mut self, token: &str, now_ms: u64) -> Option<bool> {
        let dropped = self.prune(now_ms);
        let mut found = None;
        for d in &mut self.devices {
            if token_ok(token, &d.token) {
                d.last_seen_ms = now_ms;
                found = Some(d.reply);
            }
        }
        if (dropped || found.is_some()) && now_ms.saturating_sub(self.saved_ms) > SAVE_EVERY_MS
            || dropped
        {
            // A failed write loses only a timestamp; the next check retries.
            let _ = self.save(now_ms);
        }
        found
    }

    /// Revokes one device, or all when `id` is `None`; whether any went.
    pub(super) fn revoke(&mut self, id: Option<&str>) -> io::Result<bool> {
        let before = self.devices.len();
        match id {
            Some(id) => self.devices.retain(|d| d.id != id),
            None => self.devices.clear(),
        }
        if self.devices.len() == before {
            return Ok(false);
        }
        self.save(self.saved_ms)?;
        Ok(true)
    }

    /// The devices as the protocol shows them (no tokens).
    pub(super) fn listed(&self) -> Vec<WebDevice> {
        self.devices
            .iter()
            .map(|d| WebDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                created_ms: d.created_ms,
                last_seen_ms: d.last_seen_ms,
                reply: d.reply,
            })
            .collect()
    }
}

/// A short label for a device, such as `Android · Chrome`.
pub(super) fn device_name(user_agent: &str) -> String {
    let ua = user_agent;
    let os = if ua.contains("Android") {
        "Android"
    } else if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Macintosh") {
        "Mac"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        ""
    };
    // Order matters: Chrome and Edge also say "Safari", Edge also "Chrome".
    let browser = if ua.contains("Firefox") || ua.contains("FxiOS") {
        "Firefox"
    } else if ua.contains("Edg") {
        "Edge"
    } else if ua.contains("Chrome") || ua.contains("CriOS") {
        "Chrome"
    } else if ua.contains("Safari") {
        "Safari"
    } else {
        ""
    };
    match (os, browser) {
        ("", "") => "Unknown device".to_owned(),
        ("", b) => b.to_owned(),
        (o, "") => o.to_owned(),
        (o, b) => format!("{o} · {b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_000_000_000_000;

    fn store() -> (tempfile::TempDir, Devices) {
        let dir = tempfile::tempdir().unwrap();
        let d = Devices::load(&dir.path().join("s.web-devices"), T0).unwrap();
        (dir, d)
    }

    #[test]
    fn code_expires() {
        let (_dir, mut d) = store();
        let code = d.new_code(false, T0).unwrap();
        assert_eq!(code.len(), 32);
        assert!(d.pending(T0 + 1000).is_some());
        assert!(d.pending(T0 + CODE_TTL_MS).is_none());
        assert_eq!(d.redeem(&code, "", T0 + CODE_TTL_MS).unwrap(), None);
    }

    #[test]
    fn code_is_single_use() {
        let (_dir, mut d) = store();
        let code = d.new_code(true, T0).unwrap();
        assert_eq!(d.redeem("nope", "", T0).unwrap(), None);
        let token = d.redeem(&code, "", T0).unwrap().unwrap();
        assert_eq!(d.redeem(&code, "", T0).unwrap(), None);
        assert_eq!(d.check(&token, T0), Some(true));
        assert_eq!(d.check("other", T0), None);
        assert_eq!(d.listed().len(), 1);
    }

    #[test]
    fn code_is_replaced() {
        let (_dir, mut d) = store();
        let first = d.new_code(false, T0).unwrap();
        let second = d.new_code(true, T0).unwrap();
        assert_eq!(d.redeem(&first, "", T0).unwrap(), None);
        let token = d.redeem(&second, "", T0).unwrap().unwrap();
        assert_eq!(d.check(&token, T0), Some(true));
        d.new_code(false, T0).unwrap();
        d.cancel_code();
        assert!(d.pending(T0).is_none());
    }

    #[test]
    fn read_only_device_cannot_reply() {
        let (_dir, mut d) = store();
        let code = d.new_code(false, T0).unwrap();
        let token = d.redeem(&code, "", T0).unwrap().unwrap();
        assert_eq!(d.check(&token, T0), Some(false));
    }

    #[test]
    fn unseen_for_30_days_is_dropped() {
        let (dir, mut d) = store();
        let code = d.new_code(false, T0).unwrap();
        let token = d.redeem(&code, "", T0).unwrap().unwrap();
        let path = dir.path().join("s.web-devices");
        let later = T0 + DEVICE_TTL_MS - 1;
        assert_eq!(Devices::load(&path, later).unwrap().listed().len(), 1);
        let gone = T0 + DEVICE_TTL_MS;
        assert!(Devices::load(&path, gone).unwrap().listed().is_empty());
        assert_eq!(d.check(&token, gone), None);
        assert!(d.listed().is_empty());
    }

    #[test]
    fn seen_device_survives_and_persists() {
        let (dir, mut d) = store();
        let code = d.new_code(true, T0).unwrap();
        let token = d.redeem(&code, "", T0).unwrap().unwrap();
        let mid = T0 + DEVICE_TTL_MS - 1;
        assert_eq!(d.check(&token, mid), Some(true));
        let path = dir.path().join("s.web-devices");
        let mut again = Devices::load(&path, mid + 1000).unwrap();
        assert_eq!(again.check(&token, mid + 1000), Some(true));
    }

    #[test]
    fn revoke_one_and_all() {
        let (dir, mut d) = store();
        let mut tokens = vec![];
        for _ in 0..3 {
            let code = d.new_code(false, T0).unwrap();
            tokens.push(d.redeem(&code, "", T0).unwrap().unwrap());
        }
        let id = d.listed()[1].id.clone();
        assert!(d.revoke(Some(&id)).unwrap());
        assert!(!d.revoke(Some(&id)).unwrap());
        assert_eq!(d.check(&tokens[1], T0), None);
        assert_eq!(d.check(&tokens[0], T0), Some(false));
        let path = dir.path().join("s.web-devices");
        assert_eq!(Devices::load(&path, T0).unwrap().listed().len(), 2);
        assert!(d.revoke(None).unwrap());
        assert!(d.listed().is_empty());
        assert_eq!(d.check(&tokens[0], T0), None);
        assert!(Devices::load(&path, T0).unwrap().listed().is_empty());
    }

    #[test]
    fn file_is_private() {
        let (dir, mut d) = store();
        let code = d.new_code(false, T0).unwrap();
        d.redeem(&code, "", T0).unwrap().unwrap();
        let path = dir.path().join("s.web-devices");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!dir.path().join("s.web-devices.tmp").exists());
    }

    #[test]
    fn last_seen_is_saved_at_most_hourly() {
        let (dir, mut d) = store();
        let code = d.new_code(false, T0).unwrap();
        let token = d.redeem(&code, "", T0).unwrap().unwrap();
        let path = dir.path().join("s.web-devices");
        d.check(&token, T0 + 1000);
        assert_eq!(
            Devices::load(&path, T0 + 1000).unwrap().listed()[0].last_seen_ms,
            T0
        );
        let later = T0 + SAVE_EVERY_MS + 1;
        d.check(&token, later);
        assert_eq!(
            Devices::load(&path, later).unwrap().listed()[0].last_seen_ms,
            later
        );
    }

    #[test]
    fn names_from_user_agents() {
        let android = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 \
            (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) \
            AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:127.0) Gecko/20100101 Firefox/127.0";
        assert_eq!(device_name(android), "Android · Chrome");
        assert_eq!(device_name(iphone), "iPhone · Safari");
        assert_eq!(device_name(firefox), "Linux · Firefox");
        assert_eq!(device_name(""), "Unknown device");
    }
}
