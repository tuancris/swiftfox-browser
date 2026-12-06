//! Saved passwords. The vault never leaves this PC: the file is encrypted by the
//! caller (DPAPI, bound to the signed-in Windows user) and nothing is uploaded.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

const MAGIC: &[u8] = b"SFPV1\n";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub id: Uuid,
    /// `scheme://host[:port]`, see `swiftfox_core::origin::password_origin`.
    pub origin: String,
    pub username: String,
    pub password: String,
    pub created: DateTime<Utc>,
    pub last_used: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    #[serde(default)]
    pub credentials: Vec<Credential>,
    /// Origins where the user chose "Never save".
    #[serde(default)]
    pub never: Vec<String>,
}

/// What submitting a login form would change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    New,
    Update(Uuid),
    Unchanged(Uuid),
    Blocked,
}

impl Vault {
    pub fn classify(&self, origin: &str, username: &str, password: &str) -> SaveOutcome {
        if password.is_empty() || self.never.iter().any(|o| o == origin) {
            return SaveOutcome::Blocked;
        }
        match self
            .credentials
            .iter()
            .find(|c| c.origin == origin && c.username == username)
        {
            Some(c) if c.password == password => SaveOutcome::Unchanged(c.id),
            Some(c) => SaveOutcome::Update(c.id),
            None => SaveOutcome::New,
        }
    }

    /// Insert or replace the password for `username` on `origin`.
    pub fn upsert(&mut self, origin: &str, username: &str, password: &str) -> Uuid {
        let now = Utc::now();
        if let Some(c) = self
            .credentials
            .iter_mut()
            .find(|c| c.origin == origin && c.username == username)
        {
            c.password = password.to_owned();
            c.last_used = now;
            return c.id;
        }
        let id = Uuid::new_v4();
        self.credentials.push(Credential {
            id,
            origin: origin.to_owned(),
            username: username.to_owned(),
            password: password.to_owned(),
            created: now,
            last_used: now,
        });
        id
    }

    /// Credentials for an origin, most recently used first.
    pub fn for_origin(&self, origin: &str) -> Vec<&Credential> {
        let mut found: Vec<_> = self
            .credentials
            .iter()
            .filter(|c| c.origin == origin)
            .collect();
        found.sort_by_key(|credential| std::cmp::Reverse(credential.last_used));
        found
    }

    pub fn get(&self, id: Uuid) -> Option<&Credential> {
        self.credentials.iter().find(|c| c.id == id)
    }

    pub fn touch(&mut self, id: Uuid) {
        if let Some(c) = self.credentials.iter_mut().find(|c| c.id == id) {
            c.last_used = Utc::now();
        }
    }

    pub fn remove(&mut self, id: Uuid) -> bool {
        let before = self.credentials.len();
        self.credentials.retain(|c| c.id != id);
        before != self.credentials.len()
    }

    pub fn block(&mut self, origin: &str) {
        if !self.never.iter().any(|o| o == origin) {
            self.never.push(origin.to_owned());
        }
    }

    pub fn unblock(&mut self, origin: &str) -> bool {
        let before = self.never.len();
        self.never.retain(|o| o != origin);
        before != self.never.len()
    }

    /// Sorted for display: by site, then username.
    pub fn sorted(&self) -> Vec<&Credential> {
        let mut all: Vec<_> = self.credentials.iter().collect();
        all.sort_by(|a, b| (&a.origin, &a.username).cmp(&(&b.origin, &b.username)));
        all
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("vault serializes")
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

/// Encrypts or decrypts the whole vault. `None` means the operation failed.
pub type Cipher = fn(&[u8]) -> Option<Vec<u8>>;

/// The encrypted vault file. Every change re-reads the file under a lock so two
/// SwiftFox windows (separate processes) never overwrite each other.
pub struct VaultFile {
    path: PathBuf,
    protect: Cipher,
    unprotect: Cipher,
}

impl VaultFile {
    pub fn open(protect: Cipher, unprotect: Cipher) -> Self {
        Self::open_at(
            crate::data_dir().join("passwords.vault"),
            protect,
            unprotect,
        )
    }

    pub fn open_at(path: PathBuf, protect: Cipher, unprotect: Cipher) -> Self {
        Self {
            path,
            protect,
            unprotect,
        }
    }

    /// A missing file is an empty vault. A file that cannot be decrypted is an
    /// error, so callers never replace it with an empty one.
    pub fn read(&self) -> io::Result<Vault> {
        let data = match fs::read(&self.path) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vault::default()),
            Err(error) => return Err(error),
        };
        let sealed = data
            .strip_prefix(MAGIC)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a SwiftFox vault"))?;
        let plain = (self.unprotect)(sealed).ok_or_else(|| {
            io::Error::new(io::ErrorKind::PermissionDenied, "vault cannot be decrypted")
        })?;
        Vault::from_bytes(&plain)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "vault is damaged"))
    }

    pub fn update<R>(&self, change: impl FnOnce(&mut Vault) -> R) -> io::Result<R> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let _lock = crate::lock_for(&self.path)?;
        let mut vault = self.read()?;
        let result = change(&mut vault);
        let sealed = (self.protect)(&vault.to_bytes())
            .ok_or_else(|| io::Error::other("vault cannot be encrypted"))?;
        let temporary = self.path.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&sealed);
        let written =
            fs::write(&temporary, &bytes).and_then(|_| fs::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map(|_| result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A reversible stand-in for DPAPI so the file format can be tested anywhere.
    fn seal(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.iter().map(|b| b ^ 0x5a).collect())
    }
    fn broken(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn temp_path() -> PathBuf {
        std::env::temp_dir()
            .join(format!("swiftfox-vault-{}", Uuid::new_v4()))
            .join("passwords.vault")
    }

    #[test]
    fn classify_new_update_unchanged_and_blocked() {
        let mut vault = Vault::default();
        let origin = "https://example.com";
        assert_eq!(vault.classify(origin, "ann", "pw1"), SaveOutcome::New);
        let id = vault.upsert(origin, "ann", "pw1");
        assert_eq!(
            vault.classify(origin, "ann", "pw1"),
            SaveOutcome::Unchanged(id)
        );
        assert_eq!(
            vault.classify(origin, "ann", "pw2"),
            SaveOutcome::Update(id)
        );
        assert_eq!(vault.classify(origin, "bob", "pw1"), SaveOutcome::New);
        assert_eq!(vault.classify(origin, "ann", ""), SaveOutcome::Blocked);
        vault.block(origin);
        assert_eq!(vault.classify(origin, "bob", "x"), SaveOutcome::Blocked);
        assert!(vault.unblock(origin));
        assert_eq!(vault.upsert(origin, "ann", "pw2"), id);
        assert_eq!(vault.get(id).unwrap().password, "pw2");
        assert_eq!(vault.credentials.len(), 1);
    }

    #[test]
    fn credentials_are_scoped_to_their_origin_and_ordered_by_use() {
        let mut vault = Vault::default();
        let a = vault.upsert("https://a.com", "first", "1");
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = vault.upsert("https://a.com", "second", "2");
        vault.upsert("https://evil.com", "x", "3");
        let ids: Vec<_> = vault
            .for_origin("https://a.com")
            .iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, vec![b, a]);
        std::thread::sleep(std::time::Duration::from_millis(5));
        vault.touch(a);
        assert_eq!(vault.for_origin("https://a.com")[0].id, a);
        assert!(vault.for_origin("https://a.com.evil.com").is_empty());
        assert!(vault.remove(a));
        assert!(!vault.remove(a));
    }

    #[test]
    fn vault_round_trips_and_is_not_plain_text() {
        let path = temp_path();
        let file = VaultFile::open_at(path.clone(), seal, seal);
        assert_eq!(file.read().unwrap(), Vault::default());
        file.update(|v| v.upsert("https://a.com", "ann", "hunter2"))
            .unwrap();
        let raw = fs::read(&path).unwrap();
        assert!(raw.starts_with(MAGIC));
        assert!(!String::from_utf8_lossy(&raw).contains("hunter2"));
        let again = VaultFile::open_at(path.clone(), seal, seal).read().unwrap();
        assert_eq!(again.credentials[0].password, "hunter2");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn undecryptable_vault_is_never_overwritten() {
        let path = temp_path();
        VaultFile::open_at(path.clone(), seal, seal)
            .update(|v| v.upsert("https://a.com", "ann", "pw"))
            .unwrap();
        let before = fs::read(&path).unwrap();
        let locked = VaultFile::open_at(path.clone(), seal, broken);
        assert!(locked.read().is_err());
        assert!(locked.update(|v| v.credentials.clear()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
