//! Experimental host storage for one simulated PAN. A private directory holds
//! keys in cleartext. SHA-256 detects corruption. Replacement and rollback
//! require a trust anchor outside this directory.
mod codec;

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use ziggurat_driver::zigbee_stack::{Nvram, Persisted, PersistedKey};

const STATE: &str = "pan.state";
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct Store {
    path: PathBuf,
    directory: File,
    entries: Vec<Persisted>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid coordinator state")
}

// Check the path and the file descriptor. Never follow a final symlink or
// accept a second hard link to the file containing the network key.
fn check_path(path: &Path, file: &File) -> io::Result<()> {
    let expected = fs::symlink_metadata(path)?;
    let actual = file.metadata()?;
    if actual.mode() & 0o077 != 0
        || (actual.dev(), actual.ino()) != (expected.dev(), expected.ino())
    {
        return Err(invalid());
    }
    Ok(())
}

fn private(path: &Path, directory: bool) -> io::Result<File> {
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
        })
    }

    pub(crate) fn create(dir: &Path, initial: Vec<Persisted>) -> io::Result<Self> {
        for (index, entry) in initial.iter().enumerate() {
            if initial[..index].iter().any(|old| old.key() == entry.key()) {
                return Err(invalid());
            }
        }
        DirBuilder::new().mode(0o700).create(dir)?;
        let mut store = Self::lock(dir)?;
        store.entries = initial;
        store.save()?;
        File::open(store.path.parent().ok_or_else(invalid)?)?.sync_all()?;
        Ok(store)
    }

    pub(crate) fn open(dir: &Path) -> io::Result<Self> {
        let mut store = Self::lock(dir)?;
        let file = private(&store.path.join(STATE), false)?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        store.entries = codec::decode(&bytes).ok_or_else(invalid)?;
        Ok(store)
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
        let bytes = codec::encode(&self.entries).ok_or_else(invalid)?;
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
fn require_durable(result: io::Result<()>) {
    if let Err(err) = result {
        let _ = writeln!(io::stderr(), "Coordinator state commit failed: {err}");
        std::process::exit(1);
    }
}

impl Nvram for Store {
    async fn commit(&mut self, row: Persisted) {
        require_durable(self.upsert(row));
    }

    async fn write(&mut self, row: Persisted) {
        self.commit(row).await;
    }

    async fn load(&mut self) -> Vec<Persisted> {
        // Only the first restart uses the host's route hints. The driver
        // manages its own SourceRoute rows separately.
        let entries = self.entries.clone();
        require_durable(self.filter_routes(|_| false));
        entries
    }

    async fn erase(&mut self, key: PersistedKey) {
        self.entries.retain(|row| row.key() != key);
        require_durable(self.save());
    }

    async fn erase_network(&mut self) {
        self.entries
            .retain(|row| row.key() == PersistedKey::NwkFrameCounter);
        require_durable(self.save());
    }

    async fn erase_all(&mut self) {
        self.entries.clear();
        require_durable(self.save());
    }
}

#[cfg(test)]
mod tests;
