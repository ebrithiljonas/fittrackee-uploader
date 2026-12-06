//! Where a remembered password lives: the system keyring, or, only if the user opts in, a
//! file readable by the user alone.

use std::{
    collections::HashMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};

use crate::config::write_atomically;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(
        "no system keyring is available ({0}). Start a Secret Service provider such as GNOME \
         Keyring or KWallet, or allow storing the password in a private file"
    )]
    NoKeyring(String),
    #[error("the system keyring failed: {0}")]
    Keyring(String),
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("the stored credentials are damaged: {0}")]
    Corrupt(String),
}

/// Everything secret belonging to one account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secrets {
    pub password: String,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secrets(..)")
    }
}

/// Calls block; run them off the UI thread and off async workers.
pub trait SecretStore: Send + Sync + fmt::Debug {
    fn load(&self, account: &str) -> Result<Option<Secrets>, StoreError>;
    fn save(&self, account: &str, secrets: &Secrets) -> Result<(), StoreError>;
    /// Deleting something that does not exist succeeds.
    fn delete(&self, account: &str) -> Result<(), StoreError>;
    fn description(&self) -> String;
}

fn encode(secrets: &Secrets) -> Result<String, StoreError> {
    serde_json::to_string(secrets).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn decode(bytes: &[u8]) -> Result<Secrets, StoreError> {
    serde_json::from_slice(bytes).map_err(|e| StoreError::Corrupt(e.to_string()))
}

/// Opens the system keyring, falling back to `secrets_file` only if `allow_file` is set.
pub fn open_store(
    secrets_file: &Path,
    allow_file: bool,
) -> Result<Arc<dyn SecretStore>, StoreError> {
    match KeyringStore::open() {
        Ok(store) => Ok(Arc::new(store)),
        Err(error) if allow_file => {
            tracing::warn!(%error, "keyring unavailable, using the password file");
            Ok(Arc::new(FileStore::new(secrets_file.to_owned())))
        }
        Err(error) => Err(error),
    }
}

/// Secret Service on Linux, Credential Manager on Windows.
pub struct KeyringStore {
    store: Arc<keyring_core::api::CredentialStore>,
}

impl fmt::Debug for KeyringStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyringStore")
    }
}

const SERVICE: &str = "fittrackee-uploader";

impl KeyringStore {
    pub fn open() -> Result<Self, StoreError> {
        #[cfg(target_os = "linux")]
        let store: Arc<keyring_core::api::CredentialStore> =
            zbus_secret_service_keyring_store::Store::new()
                .map_err(|e| StoreError::NoKeyring(e.to_string()))?;
        #[cfg(windows)]
        let store: Arc<keyring_core::api::CredentialStore> =
            windows_native_keyring_store::Store::new()
                .map_err(|e| StoreError::NoKeyring(e.to_string()))?;
        #[cfg(any(target_os = "linux", windows))]
        return Ok(Self { store });
        #[cfg(not(any(target_os = "linux", windows)))]
        Err(StoreError::NoKeyring(
            "this platform is not supported".into(),
        ))
    }

    fn entry(&self, account: &str) -> Result<keyring_core::Entry, StoreError> {
        self.store
            .build(SERVICE, account, None)
            .map_err(keyring_error)
    }
}

fn keyring_error(error: keyring_core::Error) -> StoreError {
    StoreError::Keyring(error.to_string())
}

impl SecretStore for KeyringStore {
    fn load(&self, account: &str) -> Result<Option<Secrets>, StoreError> {
        match self.entry(account)?.get_secret() {
            Ok(bytes) => decode(&bytes).map(Some),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn save(&self, account: &str, secrets: &Secrets) -> Result<(), StoreError> {
        self.entry(account)?
            .set_secret(encode(secrets)?.as_bytes())
            .map_err(keyring_error)
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn description(&self) -> String {
        "system keyring".into()
    }
}

/// Plain JSON, protected only by file permissions. Not encrypted: a key stored next to the data
/// would add nothing.
#[derive(Debug)]
pub struct FileStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<HashMap<String, Secrets>, StoreError> {
        match fs::read(&self.path) {
            Ok(bytes) => {
                let all: HashMap<String, serde_json::Value> = serde_json::from_slice(&bytes)
                    .map_err(|e| StoreError::Corrupt(e.to_string()))?;
                // Entries this version cannot use, such as old tokens, go with the next write.
                Ok(all
                    .into_iter()
                    .filter_map(|(key, value)| Some((key, serde_json::from_value(value).ok()?)))
                    .collect())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(e) => Err(self.io(e)),
        }
    }

    fn write(&self, all: &HashMap<String, Secrets>) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(all).map_err(|e| StoreError::Corrupt(e.to_string()))?;
        write_atomically(&self.path, &bytes).map_err(|e| self.io(e))
    }

    fn io(&self, source: io::Error) -> StoreError {
        StoreError::File {
            path: self.path.clone(),
            source,
        }
    }
}

impl SecretStore for FileStore {
    fn load(&self, account: &str) -> Result<Option<Secrets>, StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self.read()?.remove(account))
    }

    fn save(&self, account: &str, secrets: &Secrets) -> Result<(), StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        all.insert(account.to_owned(), secrets.clone());
        self.write(&all)
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        if all.remove(account).is_some() {
            self.write(&all)?;
        }
        Ok(())
    }

    fn description(&self) -> String {
        format!("private file {}", self.path.display())
    }
}

/// Keeps secrets in memory only.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<String, Secrets>>);

impl SecretStore for MemoryStore {
    fn load(&self, account: &str) -> Result<Option<Secrets>, StoreError> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(all.get(account).cloned())
    }

    fn save(&self, account: &str, secrets: &Secrets) -> Result<(), StoreError> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(account.to_owned(), secrets.clone());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(account);
        Ok(())
    }

    fn description(&self) -> String {
        "memory".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> Secrets {
        Secrets {
            password: "very-secret".into(),
        }
    }

    #[test]
    fn file_store_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("credentials.json"));
        assert_eq!(store.load("a").unwrap(), None);
        store.save("a", &secrets()).unwrap();
        store.save("b", &secrets()).unwrap();
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.load("a").unwrap(), None);
        assert_eq!(store.load("b").unwrap(), Some(secrets()));
    }

    #[test]
    fn debug_output_contains_no_secrets() {
        let text = format!("{:?}", secrets());
        assert!(
            !text.contains("secret-") && !text.contains("-secret"),
            "{text}"
        );
    }

    #[test]
    fn entries_of_other_versions_do_not_break_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        fs::write(&path, r#"{"id@x":{"client_secret":"old"}}"#).unwrap();
        let store = FileStore::new(path.clone());
        store.save("a", &secrets()).unwrap();
        assert_eq!(store.load("a").unwrap(), Some(secrets()));
        assert!(!fs::read_to_string(path).unwrap().contains("client_secret"));
    }

    /// Writes to the real keyring of whoever runs it.
    #[test]
    #[ignore = "needs a system keyring"]
    fn system_keyring_round_trips() {
        let store = KeyringStore::open().unwrap();
        let account = "ftu-self-test";
        store.save(account, &secrets()).unwrap();
        assert_eq!(store.load(account).unwrap(), Some(secrets()));
        store.delete(account).unwrap();
        assert_eq!(store.load(account).unwrap(), None);
    }
}
