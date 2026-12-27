//! Experimental host storage for one PAN. A private directory holds
//! keys in cleartext. SHA-256 detects corruption. Replacement and rollback
//! require a trust anchor outside this directory.
mod codec;
mod observation;
pub(crate) mod pilot;
mod replay;
#[cfg(feature = "linux-ap")]
pub(crate) mod router;
pub(crate) mod transfer;

use crate::guard::Limits;
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use ziggurat_driver::zigbee_stack::{Nvram, Persisted, PersistedKey};

use std::sync::{Arc, Mutex};

// Scope a sender to the actual network key. Its 8-bit sequence can wrap.
type Replay = BTreeMap<([u8; 32], [u8; 8]), u32>;

const STATE: &str = "pan.state";
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct Store {
    path: PathBuf,
    directory: File,
    entries: Vec<Persisted>,
    replay: Replay,
}

impl Drop for Store {
    fn drop(&mut self) {
        // The lock belongs to this owner. Closing the file alone can leave
        // it held by a transient duplicate across a concurrent fork/exec.
        if let Err(error) = self.directory.unlock() {
            let _ = writeln!(io::stderr(), "Coordinator directory unlock failed: {error}");
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid coordinator state")
}

// Check the path and the file descriptor. Never follow a final symlink or
// accept a second hard link to the file containing the network key.
fn check_path(path: &Path, file: &File) -> io::Result<()> {
    let expected = fs::symlink_metadata(path)?;
    let actual = file.metadata()?;
    // SAFETY: geteuid has no arguments or preconditions.
    if actual.uid() != unsafe { libc::geteuid() }
        || actual.mode() & 0o077 != 0
        || (actual.dev(), actual.ino()) != (expected.dev(), expected.ino())
    {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn present(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn private(path: &Path, directory: bool) -> io::Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    let valid = if directory {
        metadata.is_dir()
    } else {
        metadata.is_file() && metadata.nlink() == 1
    };
    if !valid {
        return Err(invalid());
    }
    let file = File::open(path)?;
    check_path(path, &file)?;
    Ok(file)
}

impl Store {
    fn lock(dir: &Path) -> io::Result<Self> {
        let path = std::path::absolute(dir)?;
        let directory = private(&path, true)?;
        directory.try_lock()?;
        Ok(Self {
            path,
            directory,
            entries: Vec::new(),
            replay: Replay::new(),
        })
    }

    pub(crate) fn create(dir: &Path, initial: Vec<Persisted>) -> io::Result<Self> {
        Self::create_with_replay(dir, initial, Replay::new())
    }

    pub(crate) fn create_with_replay(
        dir: &Path,
        initial: Vec<Persisted>,
        replay: Replay,
    ) -> io::Result<Self> {
        for (index, entry) in initial.iter().enumerate() {
            if initial[..index].iter().any(|old| old.key() == entry.key()) {
                return Err(invalid());
            }
        }
        DirBuilder::new().mode(0o700).create(dir)?;
        let mut store = Self::lock(dir)?;
        store.entries = initial;
        store.replay = replay;
        store.save()?;
        File::open(store.path.parent().ok_or_else(invalid)?)?.sync_all()?;
        Ok(store)
    }

    pub(crate) fn open(dir: &Path) -> io::Result<Self> {
        let mut store = Self::lock(dir)?;
        if present(&dir.join("coordinator.conf"))?
            || present(&dir.join("coordinator.retired"))?
            || present(&dir.join("coordinator.transferred"))?
        {
            return Err(io::Error::other("use serve-lan for a transferred PAN"));
        }
        store.load_state()?;
        Ok(store)
    }

    fn load_state(&mut self) -> io::Result<()> {
        let file = private(&self.path.join(STATE), false)?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        if bytes.starts_with(b"FABN\x01") {
            return Err(io::Error::other(
                "legacy test PAN lacks replay state, use a fresh test directory",
            ));
        }
        (self.entries, self.replay) = codec::decode(&bytes).ok_or_else(invalid)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn saw_relayer(&self, sender: [u8; 8]) -> bool {
        self.replay.keys().any(|(_, eui)| *eui == sender)
    }

    pub(crate) fn entries(&self) -> &[Persisted] {
        &self.entries
    }

    pub(crate) fn filter_routes(
        &mut self,
        registered: impl Fn(ziggurat_ieee_802154::types::Nwk) -> bool,
    ) -> io::Result<()> {
        let count = self.entries.len();
        self.entries.retain(
            |row| !matches!(row, Persisted::Route { next_hop, .. } if !registered(*next_hop)),
        );
        if self.entries.len() != count {
            self.save()?;
        }
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let bytes = codec::encode(&self.entries, &self.replay).ok_or_else(invalid)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        // A replacement at this path would not be covered by our lock.
        check_path(&self.path, &self.directory)?;
        let next = self.path.join("pan.state.next");
        // Only the published file was acknowledged. Discard abandoned staging.
        if let Err(e) = fs::remove_file(&next)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&next)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(next, self.path.join(STATE))?;
        self.directory.sync_all()
    }

    fn upsert(&mut self, row: Persisted) -> io::Result<()> {
        if let Some(old) = self.entries.iter_mut().find(|old| old.key() == row.key()) {
            match (&*old, &row) {
                (Persisted::NwkFrameCounter(a), Persisted::NwkFrameCounter(b))
                | (Persisted::ApsFrameCounter(a), Persisted::ApsFrameCounter(b))
                    if b < a =>
                {
                    return Err(invalid());
                }
                // LinkKey rows are indexed by peer. Only a replacement key
                // may start a new receive counter for that peer.
                (
                    Persisted::LinkKey {
                        key: old_key,
                        rx_counter: a,
                        ..
                    },
                    Persisted::LinkKey {
                        key, rx_counter: b, ..
                    },
                ) if key == old_key && b < a => return Err(invalid()),
                _ => {}
            }
            *old = row;
        } else {
            self.entries.push(row);
        }
        self.save()
    }
}

// Nvram::commit has no error return. A detached Tokio task panic can leave
// the transmitter alive. Exit without acknowledging an uncommitted write.
fn require_durable<T>(result: io::Result<T>) -> T {
    result.unwrap_or_else(|err| {
        let _ = writeln!(io::stderr(), "Coordinator state commit failed: {err}");
        std::process::exit(1);
    })
}

// The driver and authenticated ingress update the same atomic snapshot.
// Keep the store lock through sync and limit publication.
pub(crate) struct Storage {
    inner: Arc<Mutex<Store>>,
    limits: Arc<Limits>,
}

impl Storage {
    pub(crate) fn arm(store: Store) -> Result<Self, crate::Error> {
        let limits = Limits::install(store.entries())?;
        Ok(Self {
            inner: Arc::new(Mutex::new(store)),
            limits,
        })
    }
}

impl Nvram for Storage {
    async fn commit(&mut self, row: Persisted) {
        let mut store = self.inner.lock().unwrap();
        require_durable(store.upsert(row.clone()));
        self.limits.committed(&row);
    }

    async fn write(&mut self, row: Persisted) {
        self.commit(row).await;
    }

    async fn load(&mut self) -> Vec<Persisted> {
        let mut store = self.inner.lock().unwrap();
        let entries = store.entries.clone();
        require_durable(store.filter_routes(|_| false));
        #[cfg(feature = "linux-ap")]
        let entries = router::with_backbone_route(entries);
        entries
    }

    async fn erase(&mut self, key: PersistedKey) {
        let mut store = self.inner.lock().unwrap();
        if matches!(
            key,
            PersistedKey::ApsFrameCounter
                | PersistedKey::NwkFrameCounter
                | PersistedKey::NetworkKey
                | PersistedKey::IeeeAddress
        ) {
            self.limits.close();
        }
        store.entries.retain(|row| row.key() != key);
        require_durable(store.save());
    }

    async fn erase_network(&mut self) {
        self.limits.close();
        let mut store = self.inner.lock().unwrap();
        store
            .entries
            .retain(|row| row.key() == PersistedKey::NwkFrameCounter);
        require_durable(store.save());
    }

    async fn erase_all(&mut self) {
        self.limits.close();
        let mut store = self.inner.lock().unwrap();
        store.entries.clear();
        store.replay.clear();
        require_durable(store.save());
    }
}

#[cfg(test)]
mod tests;
