//! ZLS2, one independent session per pre-provisioned UDP peer. The master key is independent
//! of the Zigbee network key. The private state file must never be rolled back.
use super::{Eui64, Mutex, Nwk, Peer, PeerSource, Shared};
use ring::{aead, digest, hmac};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
#[cfg(public_phy)]
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PREFIX: &[u8; 5] = b"ZLS2\x02";
const HEADER: usize = 23;
const TAG: usize = 16;
const MAX: usize = 512;
const LEASE: u64 = 4096;

/// A provisioned peer, never learned from the network. The 64-byte ZLS2
/// state file for each AP lives in its own private, exclusively locked directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zls2Peer {
    pub eui64: Eui64,
    pub nwk: Nwk,
    pub addr: SocketAddr,
    pub state: PathBuf,
}

impl Zls2Peer {
    /// Read-only check before retiring an AP. Never initialize or repair a
    /// checkpoint here. The existing owner must resolve interrupted writes.
    #[cfg(public_phy)]
    pub fn check_router(&self) -> io::Result<()> {
        let mut session = Session::load_locked(&self.state, self.addr)?;
        session.pin_sender(self)?;
        if self.nwk != Nwk(0) || session.sent.checked_add(LEASE).is_none() {
            return Err(invalid());
        }
        let floor = session.floor_path();
        match fs::symlink_metadata(&floor) {
            Ok(m)
                if m.is_file()
                    && m.nlink() == 1
                    && m.mode() & 0o077 == 0
                    && m.len() == 32
                    && fs::read(floor)? == floor_tag(&session.state, self.eui64).as_ref() =>
            {
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && session.state[40..] == [0; 24] => {
                Ok(())
            }
            _ => Err(invalid()),
        }
    }

    /// Check a stopped peer's committed checkpoint without claiming or
    /// repairing the session. Recovery of a pending write needs its owner.
    #[cfg(public_phy)]
    pub fn verify_floor(
        eui: Eui64,
        state: &[u8; 64],
        floor: &[u8; 32],
        active: bool,
    ) -> io::Result<()> {
        Self::transfer_state(state, active)?;
        if floor_tag(state, eui).as_ref() != floor {
            return Err(invalid());
        }
        Ok(())
    }

    fn transfer_state(state: &[u8; 64], active: bool) -> io::Result<()> {
        Session::validate_state(state)?;
        let reserved = number(&state[40..48]);
        let high = number(&state[56..]);
        if state[32] & 0x80 != 0
            || (high != 0 && state[48] & 0x80 == 0)
            || (active && (reserved == 0 || high == 0))
            || reserved.checked_add(LEASE).is_none()
            || high.checked_add(LEASE).is_none()
        {
            return Err(invalid());
        }
        Ok(())
    }

    /// Validate the LAN binding before inspecting or locking any PSK files.
    #[cfg(public_phy)]
    pub fn check_lan(local: Ipv4Addr, coordinator: Eui64, peers: &[Self]) -> io::Result<()> {
        let private = |ip: Ipv4Addr| ip.is_private() && !matches!(ip.octets()[3], 0 | 255);
        if !private(local) || coordinator.0 == [0; 8] || coordinator.0 == [255; 8] {
            return Err(io::Error::other("invalid LAN coordinator identity or IPv4"));
        }
        for peer in peers {
            if peer.eui64 == coordinator
                || !matches!(peer.addr, SocketAddr::V4(addr)
                if addr.port() == 19790 && private(*addr.ip()) && *addr.ip() != local)
            {
                return Err(io::Error::other("AP outside managed ZLS2 binding"));
            }
        }
        Ok(())
    }

    /// Bind a spent mixed session to its original AP. Call only after
    /// verifying the final stop seal. The independent provisioning pin
    /// binds the AP's wire addresses, PSK and Linux sender, not freshness.
    pub fn handover_floor(
        eui: Eui64,
        nwk: Nwk,
        state: &[u8; 64],
        ap_pin: &[u8; 32],
    ) -> io::Result<[u8; 32]> {
        Self::transfer_state(state, true)?;
        let mut pin = digest::Context::new(&digest::SHA256);
        pin.update(&eui.to_bytes());
        pin.update(&nwk.to_bytes());
        pin.update(&state[..40]);
        if pin.finish().as_ref() != ap_pin
            || eui.0 == [0; 8]
            || eui.0 == [255; 8]
            || !(1..0xfff8).contains(&nwk.0)
        {
            return Err(invalid());
        }
        Ok(floor_tag(state, eui).as_ref().try_into().unwrap())
    }
}

pub(super) struct Entry {
    pub peer: Zls2Peer,
    pub session: Arc<Mutex<Session>>,
    // A fresh local binding for each enrollment or address change. Never sent
    // over the wire. An old retry/ACK must never match a replacement at this IP.
    pub binding: u64,
    pub inbox: Arc<std::sync::OnceLock<tokio::sync::mpsc::Sender<Vec<u8>>>>,
}

#[derive(Default)]
pub(super) struct Registry {
    pub entries: HashMap<SocketAddr, Entry>,
    next: u64,
    #[cfg(public_phy)]
    lan: Option<(Ipv4Addr, Eui64)>,
}

impl Registry {
    #[cfg(public_phy)]
    pub(super) fn lan(local: Ipv4Addr, coordinator: Eui64) -> io::Result<Self> {
        Zls2Peer::check_lan(local, coordinator, &[])?;
        Ok(Self {
            lan: Some((local, coordinator)),
            ..Self::default()
        })
    }

    /// The router has exactly one immutable peer, at address zero.
    pub(super) fn pin_coordinator(
        &mut self,
        peer: Zls2Peer,
        shared: &Mutex<Shared>,
    ) -> io::Result<()> {
        if peer.nwk != Nwk(0) || !self.entries.is_empty() {
            return Err(io::Error::other("expected one coordinator at zero"));
        }
        self.install(vec![peer], shared)
    }

    /// Caller holds the registry write lock. Validate and acquire *all* new
    /// states before publishing any change to routing, dedup or live sessions.
    pub fn replace(&mut self, peers: Vec<Zls2Peer>, shared: &Mutex<Shared>) -> io::Result<()> {
        #[cfg(public_phy)]
        if let Some((local, coordinator)) = self.lan {
            Zls2Peer::check_lan(local, coordinator, &peers)?;
        } else if peers.iter().any(|p| !p.addr.ip().is_loopback()) {
            return Err(io::Error::other("expected loopback ZLS2 APs"));
        }
        if peers.iter().any(|peer| !(1..0xfff8).contains(&peer.nwk.0))
            || self.entries.values().any(|e| e.peer.nwk == Nwk(0))
        {
            return Err(io::Error::other("cannot replace a coordinator"));
        }
        self.install(peers, shared)
    }

    fn install(&mut self, peers: Vec<Zls2Peer>, shared: &Mutex<Shared>) -> io::Result<()> {
        let mut staged = HashMap::new();
        let mut euis = HashSet::new();
        let mut nwks = HashSet::new();
        let mut keys = HashSet::new();
        let old: HashMap<_, _> = self
            .entries
            .values()
            .map(|entry| (&entry.peer.state, entry))
            .collect();
        let old_keys: HashSet<_> = old
            .values()
            .map(|e| e.session.lock().fingerprint())
            .collect();
        let mut next = self.next;
        for peer in peers {
            if !matches!(peer.addr, SocketAddr::V4(a) if a.port() != 0
                && !a.ip().is_unspecified() && !a.ip().is_multicast() && !a.ip().is_broadcast())
                || peer.eui64.0 == [0; 8]
                || peer.eui64.0 == [255; 8]
                || !euis.insert(peer.eui64)
                || !nwks.insert(peer.nwk)
                || staged.contains_key(&peer.addr)
            {
                return Err(io::Error::other("invalid or duplicate ZLS2 peer"));
            }
            let existing = old.get(&peer.state);
            let session = match existing {
                Some(entry) if entry.peer.eui64 == peer.eui64 => Arc::clone(&entry.session),
                Some(_) => return Err(io::Error::other("cannot reassign ZLS2 state")),
                None => Arc::new(Mutex::new(Session::load_managed(&peer)?)),
            };
            let key = session.lock().fingerprint();
            if !keys.insert(key) || (existing.is_none() && old_keys.contains(&key)) {
                return Err(io::Error::other("duplicate ZLS2 key"));
            }
            let binding = match existing {
                Some(entry) if entry.peer == peer => entry.binding,
                _ => {
                    next = next.checked_add(1).ok_or_else(invalid)?;
                    next
                }
            };
            let inbox = existing
                .filter(|e| e.binding == binding)
                .map(|e| e.inbox.clone())
                .unwrap_or_default();
            staged.insert(
                peer.addr,
                Entry {
                    peer,
                    session,
                    binding,
                    inbox,
                },
            );
        }
        let mut shared = shared.lock();
        if shared.radio.is_some_and(|(eui, _, _)| euis.contains(&eui)) {
            return Err(io::Error::other("ZLS2 peer conflicts with coordinator"));
        }
        shared.peers.retain(|eui, _| euis.contains(eui));
        shared.seen.retain(|eui, _| euis.contains(eui));
        for entry in staged.values() {
            let peer = &entry.peer;
            entry.session.lock().peer = peer.addr;
            if shared
                .peers
                .get(&peer.eui64)
                .is_none_or(|p| p.binding != Some(entry.binding))
            {
                shared.seen.remove(&peer.eui64);
                let mut route = Peer::new(peer.addr, Some(peer.nwk), PeerSource::Learned);
                route.binding = Some(entry.binding);
                shared.peers.insert(peer.eui64, route);
            }
        }
        self.entries = staged;
        self.next = next;
        Ok(())
    }
}

pub(super) struct Session {
    peer: SocketAddr,
    directory: File,
    path: PathBuf,
    // PSK, sender, reserved through, remote sender, remote high. Integers BE.
    state: [u8; 64],
    sent: u64,
    binding: Option<Eui64>,
    pinned_sender: Option<u64>,
    failed: bool,
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_be_bytes(bytes.try_into().unwrap())
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid ZLS2 state or datagram")
}

fn floor_tag(state: &[u8; 64], eui: Eui64) -> hmac::Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &state[..32]);
    let mut ctx = hmac::Context::with_key(&key);
    ctx.update(b"ZLS2 floor v1");
    ctx.update(&eui.0);
    ctx.update(&state[32..]);
    ctx.sign()
}

fn aead_key(key: &[u8], prefix: &[u8]) -> io::Result<aead::LessSafeKey> {
    let secret = hmac::Key::new(hmac::HMAC_SHA256, key);
    let derived = hmac::sign(&secret, prefix);
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, derived.as_ref()).map_err(|_| invalid())?;
    Ok(aead::LessSafeKey::new(key))
}

fn nonce(counter: u64) -> aead::Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&counter.to_be_bytes());
    aead::Nonce::assume_unique_for_key(bytes)
}

impl Session {
    fn fingerprint(&self) -> [u8; 32] {
        digest::digest(&digest::SHA256, &self.state[..32])
            .as_ref()
            .try_into()
            .unwrap()
    }

    fn read_state(path: &Path) -> io::Result<[u8; 64]> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 || meta.len() != 64 {
            return Err(invalid());
        }
        let mut state = [0; 64];
        File::open(path)?.read_exact(&mut state)?;
        Self::validate_state(&state)?;
        Ok(state)
    }

    fn validate_state(state: &[u8; 64]) -> io::Result<()> {
        let local = number(&state[32..40]);
        let remote = number(&state[48..56]);
        let sent = number(&state[40..48]);
        if state[..32] == [0; 32]
            || local == 0
            || remote == local
            || sent % LEASE != 0
            || (remote == 0) != (number(&state[56..]) == 0)
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn load_locked(path: &Path, peer: SocketAddr) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let directory = File::open(path.parent().ok_or_else(invalid)?)?;
        directory.try_lock()?;
        if directory.metadata()?.mode() & 0o077 != 0 {
            return Err(invalid());
        }
        let state = Self::read_state(&path)?;
        Ok(Self {
            peer,
            directory,
            path,
            state,
            sent: number(&state[40..48]),
            binding: None,
            pinned_sender: None,
            failed: false,
        })
    }

    pub(super) fn load(path: &Path, peer: SocketAddr) -> io::Result<Self> {
        let s = Self::load_locked(path, peer)?;
        // A single-peer session cannot validate a managed checkpoint.
        match fs::symlink_metadata(s.floor_path()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(s),
            _ => Err(invalid()),
        }
    }

    // A separate authenticated checkpoint detects partial state restores,
    // including a restored zero lease. Neither file can detect rollback of
    // the entire directory without an independent durable trust anchor.
    fn floor_path(&self) -> PathBuf {
        self.path.with_added_extension("floor")
    }

    fn pin_sender(&mut self, peer: &Zls2Peer) -> io::Result<()> {
        if peer.nwk == Nwk(0) {
            // The Linux AP kit issues two sender domains under one key.
            // Pin the coordinator even before the first replay checkpoint.
            let local = number(&self.state[32..40]);
            let coordinator = local ^ (1 << 63);
            let remote = number(&self.state[48..56]);
            if local >> 63 != 1 || coordinator == 0 || (remote != 0 && remote != coordinator) {
                return Err(invalid());
            }
            self.pinned_sender = Some(coordinator);
        }
        Ok(())
    }

    fn load_managed(peer: &Zls2Peer) -> io::Result<Self> {
        let mut s = Self::load_locked(&peer.state, peer.addr)?;
        s.pin_sender(peer)?;
        s.binding = Some(peer.eui64);
        let floor = s.floor_path();
        let tag = floor_tag(&s.state, peer.eui64);
        match fs::symlink_metadata(&floor) {
            Ok(meta)
                if meta.is_file()
                    && meta.nlink() == 1
                    && meta.mode() & 0o077 == 0
                    && meta.len() == 32 =>
            {
                let committed = fs::read(&floor)?;
                if committed != tag.as_ref() {
                    s.finish_pending(peer.eui64, &committed)?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && s.state[40..] == [0; 24] => {
                s.store(&floor, tag.as_ref())?;
            }
            _ => return Err(invalid()),
        }
        Ok(s)
    }

    // Only the authenticated floor can commit a pending update. It must be
    // exactly one lease reservation or a forward replay-window update.
    fn finish_pending(&mut self, eui: Eui64, committed: &[u8]) -> io::Result<()> {
        let tmp = self.path.with_added_extension("next");
        let next = Self::read_state(&tmp).map_err(|_| invalid())?;
        let sent = number(&next[40..48]);
        let reserve = self.sent.checked_add(LEASE) == Some(sent) && self.state[48..] == next[48..];
        let receive = self.sent == sent
            && self
                .pinned_sender
                .is_none_or(|sender| number(&next[48..56]) == sender)
            && (self.state[48..56] == [0; 8] || self.state[48..56] == next[48..56])
            && number(&self.state[56..]) < number(&next[56..]);
        if self.state[..40] != next[..40] || !(reserve || receive) {
            return Err(invalid());
        }
        self.state = next;
        self.sent = sent;
        if floor_tag(&self.state, eui).as_ref() != committed {
            return Err(invalid());
        }
        self.publish(tmp, &self.path)
    }

    fn stage(path: &Path, data: &[u8]) -> io::Result<PathBuf> {
        let tmp = path.with_added_extension("next");
        if tmp.try_exists()? {
            fs::remove_file(&tmp)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        Ok(tmp)
    }

    fn publish(&self, tmp: PathBuf, path: &Path) -> io::Result<()> {
        fs::rename(tmp, path)?;
        self.directory.sync_all()
    }

    fn store(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        self.publish(Self::stage(path, data)?, path)
    }

    // Make the staged state durable before replacing the floor. If interrupted,
    // the floor authenticates either the original file or its staged successor.
    // Never release plaintext or spend a nonce before the final directory sync.
    fn commit(&mut self) -> io::Result<()> {
        self.failed = true;
        let tmp = Self::stage(&self.path, &self.state)?;
        if let Some(eui) = self.binding {
            self.directory.sync_all()?;
            self.store(&self.floor_path(), floor_tag(&self.state, eui).as_ref())?;
        }
        self.publish(tmp, &self.path)?;
        self.failed = false;
        Ok(())
    }

    pub(super) fn seal(&mut self, to: SocketAddr, data: &[u8]) -> io::Result<Vec<u8>> {
        if self.failed || to != self.peer || data.is_empty() || data.len() > MAX {
            return Err(invalid());
        }
        if self.sent == number(&self.state[40..48]) {
            let limit = self.sent.checked_add(LEASE).ok_or_else(invalid)?;
            self.state[40..48].copy_from_slice(&limit.to_be_bytes());
            self.commit()?;
        }
        self.sent += 1;
        let mut wire = Vec::with_capacity(HEADER + data.len() + TAG);
        wire.extend_from_slice(PREFIX);
        wire.extend_from_slice(&self.state[32..40]);
        let key = aead_key(&self.state[..32], &wire)?;
        wire.extend_from_slice(&self.sent.to_be_bytes());
        wire.extend_from_slice(&(data.len() as u16).to_be_bytes());
        wire.extend_from_slice(data);
        let (header, body) = wire.split_at_mut(HEADER);
        let tag = key
            .seal_in_place_separate_tag(nonce(self.sent), aead::Aad::from(header as &[u8]), body)
            .map_err(|_| invalid())?;
        wire.extend_from_slice(tag.as_ref());
        Ok(wire)
    }

    pub(super) fn open<'a>(&mut self, from: SocketAddr, wire: &'a mut [u8]) -> Option<&'a [u8]> {
        let plain = self.open_pending(from, wire)?;
        self.commit_replay().then_some(plain)
    }

    /// Authenticate in arrival order under the same session lock. Persist the
    /// highest accepted counter before allowing any frame to reach the caller.
    pub(super) fn open_batch<'a>(
        &mut self,
        from: SocketAddr,
        wires: impl IntoIterator<Item = &'a mut [u8]>,
    ) -> Vec<&'a [u8]> {
        let mut accepted: Vec<_> = wires
            .into_iter()
            .filter_map(|wire| self.open_pending(from, wire))
            .collect();
        if !accepted.is_empty() && !self.commit_replay() {
            accepted.clear();
        }
        accepted
    }

    fn commit_replay(&mut self) -> bool {
        if let Err(err) = self.commit() {
            tracing::error!("ZLS2 replay commit failed: {err}");
            return false;
        }
        true
    }

    fn open_pending<'a>(&mut self, from: SocketAddr, wire: &'a mut [u8]) -> Option<&'a [u8]> {
        if self.failed
            || from != self.peer
            || !(HEADER + TAG + 1..=HEADER + TAG + MAX).contains(&wire.len())
            || !wire.starts_with(PREFIX)
            || wire.len() != HEADER + TAG + u16::from_be_bytes([wire[21], wire[22]]) as usize
        {
            return None;
        }
        let sender = number(&wire[5..13]);
        let remote = number(&self.state[48..56]);
        let counter = number(&wire[13..21]);
        if sender == 0
            || self.pinned_sender.is_some_and(|id| sender != id)
            || sender == number(&self.state[32..40])
            || (remote != 0 && sender != remote)
            || counter <= number(&self.state[56..])
        {
            return None;
        }
        let key = aead_key(&self.state[..32], &wire[..13]).ok()?;
        let (header, body) = wire.split_at_mut(HEADER);
        let plain = key
            .open_in_place(nonce(counter), aead::Aad::from(header as &[u8]), body)
            .ok()?;
        self.state[48..56].copy_from_slice(&sender.to_be_bytes());
        self.state[56..].copy_from_slice(&counter.to_be_bytes());
        Some(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "zls2-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            let path = dir.join("linux.state");
            let mut state = [0; 64];
            state[..32].fill(0x42);
            state[39] = 1;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .unwrap()
                .write_all(&state)
                .unwrap();
            Self(path)
        }
        fn session(&self) -> Session {
            Session::load(&self.0, addr()).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
        }
    }

    fn addr() -> SocketAddr {
        ([127, 0, 0, 1], 19790).into()
    }

    #[test]
    fn lease_replay_tamper_and_restart() {
        let a = Fixture::new();
        let b = Fixture::new();
        let mut send = a.session();
        let mut recv = b.session();
        recv.state[39] = 2;
        assert!(Session::load(&a.0, addr()).is_err());
        let wire = send.seal(addr(), b"first").unwrap();
        assert!(send.open(addr(), &mut wire.clone()).is_none());
        let wrong = ([127, 0, 0, 2], 19790).into();
        assert!(recv.open(wrong, &mut wire.clone()).is_none());
        assert!(send.seal(wrong, b"first").is_err());
        assert!(send.seal(addr(), &[1; 513]).is_err());
        assert!(
            recv.open(addr(), &mut wire[..wire.len() - 1].to_vec())
                .is_none()
        );
        for i in 0..wire.len() {
            let mut corrupt = wire.clone();
            corrupt[i] ^= 1;
            assert!(recv.open(addr(), &mut corrupt).is_none());
        }
        recv.state[0] ^= 1;
        assert!(recv.open(addr(), &mut wire.clone()).is_none());
        recv.state[0] ^= 1;
        assert_eq!(recv.open(addr(), &mut wire.clone()).unwrap(), b"first");
        assert!(recv.open(addr(), &mut wire.clone()).is_none());
        drop((send, recv));
        let mut recv = b.session();
        assert!(recv.open(addr(), &mut wire.clone()).is_none());
        let mut next = a.session().seal(addr(), &[7; 512]).unwrap();
        assert_eq!(number(&next[13..21]), LEASE + 1);
        assert_eq!(recv.open(addr(), &mut next).unwrap(), &[7; 512]);
    }

    #[test]
    fn fail_closed_on_invalid_state_and_commit_error() {
        let f = Fixture::new();
        let mut peer = f.session();
        fs::create_dir(f.0.with_extension("state.next")).unwrap();
        assert!(peer.seal(addr(), b"x").is_err());
        assert!(peer.failed);
        assert!(peer.seal(addr(), b"x").is_err());
        drop(peer);
        fs::write(&f.0, [0; 63]).unwrap();
        assert!(Session::load(&f.0, addr()).is_err());
    }

    fn peer(fixture: &Fixture, id: u8) -> Zls2Peer {
        Zls2Peer {
            eui64: Eui64([id; 8]),
            nwk: Nwk(u16::from(id)),
            addr: ([127, 0, 0, id], 19790).into(),
            state: fixture.0.clone(),
        }
    }

    #[cfg(public_phy)]
    #[test]
    fn transfer_rejects_unspent_or_exhausted_ap_even_with_matching_floor() {
        let eui = Eui64([7; 8]);
        let check = |sent: u64, high: u64| {
            let mut state = [42; 64];
            state[40..48].copy_from_slice(&sent.to_be_bytes());
            state[48..56].copy_from_slice(&(if high == 0 { 0u64 } else { 1 << 63 }).to_be_bytes());
            state[56..].copy_from_slice(&high.to_be_bytes());
            let tag = floor_tag(&state, eui);
            Zls2Peer::verify_floor(eui, &state, tag.as_ref().try_into().unwrap(), true)
        };
        assert!(check(LEASE, 1).is_ok());
        assert!(check(0, 1).is_err());
        assert!(check(LEASE, 0).is_err());
        assert!(check(u64::MAX - LEASE + 1, 1).is_err());
        assert!(check(LEASE, u64::MAX - LEASE + 1).is_err());
    }

    #[cfg(public_phy)]
    #[tokio::test]
    async fn lan_is_the_only_opt_in_to_private_ipv4() {
        use crate::{Enrollment, bind_socket, public_bind};
        let normal = Enrollment::AccessPoints(vec![]);
        let local = Ipv4Addr::new(10, 1, 2, 3);
        let lan = Enrollment::Lan(vec![], local, Eui64([1; 8]));
        assert_eq!(public_bind(None), Ipv4Addr::LOCALHOST);
        assert_eq!(public_bind(Some(&normal)), Ipv4Addr::LOCALHOST);
        assert_eq!(public_bind(Some(&lan)), local);
        // Test the socket path entirely on loopback.
        let (sock, dual) = bind_socket(0, false, Some(public_bind(Some(&normal)))).unwrap();
        assert!(!dual);
        assert_eq!(sock.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
    }

    #[cfg(public_phy)]
    #[test]
    fn lan_replacement_keeps_the_original_binding_on_rejection() {
        let coordinator = Eui64([1; 8]);
        let local = Ipv4Addr::new(10, 1, 2, 3);
        let f = Fixture::new();
        let shared = Mutex::new(Shared::default());
        let mut ap = peer(&f, 2);
        ap.addr = "192.168.1.2:19790".parse().unwrap();
        let replace = |reg: &mut Registry, ap| reg.replace(vec![ap], &shared);
        assert!(replace(&mut Registry::default(), ap.clone()).is_err());
        for ip in [
            "127.0.0.1",
            "0.0.0.0",
            "10.1.2.0",
            "10.1.2.255",
            "192.0.2.1",
        ] {
            assert!(Registry::lan(ip.parse().unwrap(), coordinator).is_err());
        }
        let mut reg = Registry::lan(local, coordinator).unwrap();
        replace(&mut reg, ap.clone()).unwrap();
        let binding = reg.entries[&ap.addr].binding;
        for addr in [
            "127.0.0.1:19790",
            "192.0.2.1:19790",
            "10.1.2.3:19790",
            "192.168.1.2:1",
            "10.1.2.255:19790",
            "[::1]:19790",
        ] {
            let mut wrong = ap.clone();
            wrong.addr = addr.parse().unwrap();
            assert!(replace(&mut reg, wrong).is_err());
        }
        let mut wrong = ap.clone();
        wrong.eui64 = coordinator;
        assert!(replace(&mut reg, wrong).is_err());
        assert_eq!(reg.entries[&ap.addr].binding, binding);
        assert_eq!(reg.entries[&ap.addr].session.lock().peer, ap.addr);
        let mut moved = ap.clone();
        moved.addr = "172.16.2.10:19790".parse().unwrap();
        replace(&mut reg, moved.clone()).unwrap();
        assert!(!reg.entries.contains_key(&ap.addr));
        assert_ne!(reg.entries[&moved.addr].binding, binding);
        reg.replace(vec![], &shared).unwrap();
        assert!(reg.entries.is_empty());
        assert!(replace(&mut reg, peer(&f, 2)).is_err());
    }

    #[test]
    fn handover_requires_spent_counters_and_original_peer_binding() {
        let f = Fixture::new();
        let p = peer(&f, 2);
        let mut state = Session::read_state(&p.state).unwrap();
        let pin = |s: &[u8; 64]| -> [u8; 32] {
            let bytes = [&p.eui64.0[..], &p.nwk.to_bytes(), &s[..40]].concat();
            digest::digest(&digest::SHA256, &bytes)
                .as_ref()
                .try_into()
                .unwrap()
        };
        let expected = pin(&state);
        let floor = |s: &[u8; 64]| Zls2Peer::handover_floor(p.eui64, p.nwk, s, &expected);
        assert!(floor(&state).is_err());
        state[40..48].copy_from_slice(&LEASE.to_be_bytes());
        assert!(floor(&state).is_err());
        state[48] = 0x80;
        state[63] = 9;
        for offset in [0, 39, 47, 48] {
            let mut wrong = state;
            wrong[offset] ^= if offset == 48 { 0x80 } else { 1 };
            assert!(floor(&wrong).is_err());
        }
        assert!(Zls2Peer::handover_floor(p.eui64, Nwk(3), &state, &expected).is_err());
        assert!(Zls2Peer::handover_floor(Eui64([3; 8]), p.nwk, &state, &expected).is_err());
        fs::write(&p.state, state).unwrap();
        assert!(Session::load_managed(&p).is_err());
        let path = p.state.with_added_extension("floor");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap()
            .write_all(&floor(&state).unwrap())
            .unwrap();
        let mut resumed = Session::load_managed(&p).unwrap();
        assert_eq!(number(&resumed.state[56..]), 9);
        assert_eq!(
            number(&resumed.seal(p.addr, b"after").unwrap()[13..21]),
            LEASE + 1
        );
    }

    #[test]
    fn managed_rejects_reassignment_and_rollback_before_and_after_failed_commit() {
        let f = Fixture::new();
        let p = peer(&f, 2);
        let original = fs::read(&f.0).unwrap();
        let mut session = Session::load_managed(&p).unwrap();
        session.seal(p.addr, b"lease").unwrap();
        let checkpoint = session.floor_path();
        drop(session);
        let issued = fs::read(&f.0).unwrap();
        assert!(Session::load_managed(&peer(&f, 3)).is_err());
        fs::write(&f.0, original).unwrap();
        assert!(Session::load_managed(&p).is_err());
        fs::write(&f.0, issued).unwrap();
        let mut resumed = Session::load_managed(&p).unwrap();
        assert_eq!(
            number(&resumed.seal(p.addr, b"next").unwrap()[13..21]),
            LEASE + 1
        );
        drop(resumed);
        // Failure before publishing the new floor leaves the old pair intact.
        let before = fs::read(&f.0).unwrap();
        fs::create_dir(checkpoint.with_extension("floor.next")).unwrap();
        let mut torn = Session::load_managed(&p).unwrap();
        assert!(torn.seal(p.addr, b"torn").is_err());
        assert!(torn.failed);
        drop(torn);
        assert!(fs::read(&f.0).unwrap() == before);
        assert_eq!(Session::load_managed(&p).unwrap().sent, 2 * LEASE);
        assert!(Session::load(&f.0, p.addr).is_err());
        fs::remove_file(checkpoint).unwrap();
        assert!(Session::load_managed(&p).is_err());
    }

    #[test]
    fn managed_restart_finishes_only_the_committed_lease() {
        let f = Fixture::new();
        let p = peer(&f, 2);
        let mut s = Session::load_managed(&p).unwrap();
        let floor = s.floor_path();
        s.seal(p.addr, b"first").unwrap();
        drop(s);
        let prior = fs::read(&f.0).unwrap();
        let prior_tag = fs::read(&floor).unwrap();
        let mut s = Session::load_managed(&p).unwrap();
        s.seal(p.addr, b"second").unwrap();
        drop(s);
        let committed = fs::read(&f.0).unwrap();
        let tag = fs::read(&floor).unwrap();

        // Even an authentic old candidate and its matching tag cannot lower
        // the reservation of an intact, newer state file.
        Session::stage(&f.0, &prior).unwrap();
        fs::write(&floor, prior_tag).unwrap();
        assert!(Session::load_managed(&p).is_err());
        assert!(fs::read(&f.0).unwrap() == committed);

        // Crash after the new floor is durable but before the state rename.
        fs::write(&floor, &tag).unwrap();
        fs::write(&f.0, &prior).unwrap();
        let pending = Session::stage(&f.0, &committed).unwrap();
        fs::write(&pending, &committed[..63]).unwrap();
        assert!(Session::load_managed(&p).is_err());
        fs::write(&pending, &committed).unwrap();
        assert!(Session::load_managed(&peer(&f, 3)).is_err());
        let mut damaged = tag.clone();
        damaged[1] ^= 1;
        fs::write(&floor, &damaged).unwrap();
        assert!(Session::load_managed(&p).is_err());
        fs::write(&floor, tag).unwrap();
        assert!(fs::read(&f.0).unwrap() == prior);
        let backup = f.0.with_added_extension("backup");
        fs::rename(&f.0, &backup).unwrap();
        assert!(Session::load_managed(&p).is_err());
        fs::rename(backup, &f.0).unwrap();

        let restored = Session::load_managed(&p).unwrap();
        assert_eq!(restored.sent, 2 * LEASE);
        assert!(!pending.exists());
        assert!(fs::read(&f.0).unwrap() == committed);
        drop(restored);
        let next = Session::load_managed(&p)
            .unwrap()
            .seal(p.addr, b"third")
            .unwrap();
        assert_eq!(number(&next[13..21]), 2 * LEASE + 1);
    }

    #[test]
    fn managed_batch_commits_before_delivery_and_recovers_replay_window() {
        let (a, b) = (Fixture::new(), Fixture::new());
        let p = peer(&b, 2);
        let mut tx = a.session();
        tx.state[39] = 3;
        let mut rx = Session::load_managed(&p).unwrap();
        let frame = |tx: &mut Session, n| tx.seal(addr(), &[n]).unwrap();
        let mut initial = frame(&mut tx, 1);
        assert!(rx.open(p.addr, &mut initial).is_some());
        let prior = fs::read(&b.0).unwrap();
        let first = frame(&mut tx, 2);
        let late = frame(&mut tx, 3);
        let last = frame(&mut tx, 4);
        let mut corrupt = late.clone();
        corrupt[HEADER] ^= 1;
        let mut frames = [first.clone(), first, corrupt, last.clone(), late];
        let accepted = rx.open_batch(p.addr, frames.iter_mut().map(Vec::as_mut_slice));
        assert_eq!(accepted, vec![&[2], &[4]]);
        let committed = fs::read(&b.0).unwrap();
        drop(rx);

        // Recreate a crash after the batch checkpoint, before the state rename.
        Session::stage(&b.0, &committed).unwrap();
        let mut wrong_sender = prior.clone();
        wrong_sender[55] ^= 1;
        fs::write(&b.0, wrong_sender).unwrap();
        assert!(Session::load_managed(&p).is_err());
        fs::write(&b.0, prior).unwrap();
        let mut rx = Session::load_managed(&p).unwrap();
        assert!(rx.open(p.addr, &mut last.clone()).is_none());
        assert!(fs::read(&b.0).unwrap() == committed);

        // Failed persistence must suppress every authenticated frame and
        // poison the session. Nothing in this batch was acknowledged.
        let mut batch = [frame(&mut tx, 5), frame(&mut tx, 6)];
        let blocked = rx.floor_path().with_added_extension("next");
        fs::create_dir(&blocked).unwrap();
        assert!(
            rx.open_batch(p.addr, batch.iter_mut().map(Vec::as_mut_slice))
                .is_empty()
        );
        assert!(rx.failed);
        assert!(rx.seal(p.addr, b"ack").is_err());
        drop(rx);
        fs::remove_dir(blocked).unwrap();
        let mut rx = Session::load_managed(&p).unwrap();
        assert!(rx.open(p.addr, &mut last.clone()).is_none());
        assert!(rx.open(p.addr, &mut frame(&mut tx, 7)).is_some());
    }

    #[test]
    fn router_session_pins_both_senders_before_first_frame() {
        let router = Fixture::new();
        let coordinator = Fixture::new();
        let mut p = peer(&router, 2);
        p.nwk = Nwk(0);
        assert!(Session::load_managed(&p).is_err(), "wrong sender direction");
        let mut state = fs::read(&p.state).unwrap();
        state[32] = 0x80;
        fs::write(&p.state, &state).unwrap();
        let mut ap = Session::load_managed(&p).unwrap();
        let mut tx = coordinator.session();
        tx.state[39] = 3;
        let mut wrong = tx.seal(addr(), b"wrong sender").unwrap();
        assert!(ap.open(p.addr, &mut wrong).is_none());
        tx.state[39] = 1;
        let good = tx.seal(addr(), b"right sender").unwrap();
        assert_eq!(ap.open(p.addr, &mut good.clone()).unwrap(), b"right sender");
        let first = ap.seal(p.addr, b"up").unwrap();
        assert_eq!(number(&first[13..21]), 1);
        drop(ap);
        let mut resumed = Session::load_managed(&p).unwrap();
        assert!(resumed.open(p.addr, &mut good.clone()).is_none());
        assert_eq!(
            number(&resumed.seal(p.addr, b"up").unwrap()[13..21]),
            LEASE + 1
        );
        drop(resumed);
        let mut swapped = p.clone();
        swapped.eui64 = Eui64([4; 8]);
        assert!(Session::load_managed(&swapped).is_err());
        fs::write(&p.state, &state).unwrap();
        assert!(
            Session::load_managed(&p).is_err(),
            "restored first-boot state"
        );
    }

    #[cfg(not(public_phy))] // Exercises the pilot RCP and RadioPhy ABI.
    #[tokio::test]
    async fn router_preserves_local_radio_and_pins_the_only_coordinator() {
        use crate::test_radio::{FakeRadio, FakeState, config, data_frame};
        use crate::{Enrollment, ZloePhy};
        use std::net::UdpSocket;
        use std::time::Duration;
        use ziggurat_phy::{RadioPhy, Receiver, RxFrame, TxResult};
        let a = Fixture::new();
        let b = Fixture::new();
        let ap_eui = Eui64([2; 8]);
        let ap_nwk = Nwk(0x3142);
        let mut pin = peer(&a, 1);
        pin.nwk = Nwk(0);
        let mut state = fs::read(&pin.state).unwrap();
        state[32] = 0x80;
        fs::write(&pin.state, state).unwrap();
        let radio = Arc::new(FakeState::default());
        let construct = |peer| ZloePhy::new_router(FakeRadio(radio.clone()), peer, ap_eui, ap_nwk);
        for invalid in [
            "127.0.0.1:19790",
            "10.0.0.1:1234",
            "10.0.0.255:19790",
            "192.0.2.1:19790",
            "[::1]:19790",
        ] {
            pin.addr = invalid.parse().unwrap();
            assert!(construct(pin.clone()).await.is_err());
        }
        pin.addr = "10.0.0.1:19790".parse().unwrap();
        let mut wrong = pin.clone();
        wrong.nwk = Nwk(1);
        assert!(construct(wrong).await.is_err());
        wrong = pin.clone();
        wrong.eui64 = ap_eui;
        assert!(construct(wrong).await.is_err());
        assert!(!pin.state.with_added_extension("floor").exists());

        // Substitute loopback sockets below the public address gate.
        let sockets = [0, 1].map(|_| UdpSocket::bind("127.0.0.1:0").unwrap());
        let [host, router] = sockets.each_ref().map(|s| s.local_addr().unwrap());
        drop(sockets);
        pin.addr = host;
        let mut child = peer(&b, 2);
        child.nwk = ap_nwk;
        child.addr = router;
        let managed = |port| ZloePhy::<FakeRadio>::router_config(port);
        let coord = ZloePhy::new_managed(
            FakeRadio(Arc::default()),
            managed(host.port()),
            vec![child.clone()],
        )
        .await
        .unwrap();
        let ap = ZloePhy::build(
            FakeRadio(radio.clone()),
            managed(router.port()),
            Some(Enrollment::Coordinator(pin.clone(), ap_eui, ap_nwk)),
        )
        .await
        .unwrap();
        assert!(ap.has_local_radio() && !coord.has_local_radio());
        assert!(ap.replace_peers(vec![]).is_err());
        assert!(ap.replace_peers(vec![child]).is_err());
        assert!(coord.replace_peers(vec![pin]).is_err());
        assert!(ap.managed_ap_ids().is_none());
        for bad in [config(1, ap_nwk.0), config(2, 0), config(2, 33)] {
            assert!(ap.reconfigure(&bad).await.is_err());
        }
        assert!(radio.configured.lock().is_none());
        ap.reconfigure(&config(2, ap_nwk.0)).await.unwrap();
        assert_eq!(
            radio.configured.lock().as_ref().unwrap().short_address,
            ap_nwk
        );
        coord.reconfigure(&config(1, 0)).await.unwrap();
        for phy in [&ap, &coord] {
            phy.set_extended_pan_id(Eui64([9; 8]));
        }
        let mut down = ap.subscribe_rx();
        let mut up = coord.subscribe_rx();
        let timeout = Duration::from_secs(2);
        ap.set_frame_pending_table(&[Nwk(21)], &[Eui64([3; 8])])
            .await
            .unwrap();
        {
            let saved = radio.configured.lock();
            let active = saved.as_ref().unwrap();
            assert_eq!(active.frame_pending_short, [Nwk(21)]);
            assert_eq!(active.frame_pending_extended, [Eui64([3; 8])]);
        }
        let rf = radio.rx.lock().clone().unwrap();
        for sender in [0, 21] {
            rf.send(RxFrame {
                psdu: data_frame(ap_nwk.0, sender, true).psdu,
                channel: 15,
                rssi: -65,
                lqi: 100,
                timestamp_us: 1,
            })
            .await
            .unwrap();
        }
        let child_frame = tokio::time::timeout(timeout, down.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            child_frame.psdu.to_vec(),
            data_frame(ap_nwk.0, 21, true).psdu.to_vec()
        );
        assert_eq!(child_frame.lqi, 100);
        let uplink = data_frame(0, ap_nwk.0, true);
        assert_eq!(ap.transmit(uplink.clone()).await.unwrap(), TxResult::Acked);
        assert_eq!(
            tokio::time::timeout(timeout, up.recv())
                .await
                .unwrap()
                .unwrap()
                .psdu
                .to_vec(),
            uplink.psdu.to_vec()
        );
        let downlink = data_frame(ap_nwk.0, 0, true);
        assert_eq!(
            coord.transmit(downlink.clone()).await.unwrap(),
            TxResult::Acked
        );
        assert_eq!(
            tokio::time::timeout(timeout, down.recv())
                .await
                .unwrap()
                .unwrap()
                .psdu
                .to_vec(),
            downlink.psdu.to_vec()
        );
        assert!(radio.sent.lock().is_empty());
        let local = data_frame(0x100, ap_nwk.0, true);
        let broadcast = data_frame(0xffff, ap_nwk.0, false);
        ap.transmit(local.clone()).await.unwrap();
        ap.transmit(broadcast.clone()).await.unwrap();
        assert_eq!(
            tokio::time::timeout(timeout, up.recv())
                .await
                .unwrap()
                .unwrap()
                .psdu
                .to_vec(),
            broadcast.psdu.to_vec()
        );
        assert_eq!(
            *radio.sent.lock(),
            vec![local.psdu.to_vec(), broadcast.psdu.to_vec()]
        );
        coord.replace_peers(vec![]).unwrap();
        assert_eq!(ap.transmit(uplink).await.unwrap(), TxResult::NoAck);
        assert_eq!(
            radio.sent.lock().len(),
            2,
            "no RF fallback to a radio-free coordinator"
        );
        assert!(ap.ethernet_only().is_err());
    }
    #[tokio::test]
    async fn managed_checks_binding_before_ack_and_delivery() {
        use crate::{
            FLAG_ACK_REQUEST, Identity, KIND_ACK, KIND_DATA, LinkSocket, Sessions, WireHeader,
        };
        use tokio::sync::{mpsc, oneshot};

        let a = Fixture::new();
        let b = Fixture::new();
        let pa = peer(&a, 2);
        let pb = peer(&b, 3);
        let epan = Eui64([9; 8]);
        let (tx, mut rx) = mpsc::channel(2);
        let shared = Mutex::new(Shared {
            identity: Some(Identity {
                eui64: Eui64([1; 8]),
                nwk: Nwk(0),
                epan,
                channel: 25,
            }),
            zls2: true,
            rx_tx: Some(tx),
            ..Default::default()
        });
        let mut registry = Registry::default();
        registry.replace(vec![pa.clone()], &shared).unwrap();
        let binding = registry.entries[&pa.addr].binding;
        assert!(
            registry
                .replace(vec![pa.clone(), pb.clone()], &shared)
                .is_err(),
            "same key"
        );
        assert_eq!(registry.entries.len(), 1);
        let mut state_b = fs::read(&b.0).unwrap();
        state_b[0] ^= 1;
        fs::write(&b.0, state_b).unwrap();
        fs::remove_file(b.0.with_extension("state.floor")).unwrap();
        registry
            .replace(vec![pa.clone(), pb.clone()], &shared)
            .unwrap();
        let binding_b = registry.entries[&pb.addr].binding;
        let socket = LinkSocket {
            endpoint: Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap()),
            session: Some(Sessions::Managed(parking_lot::RwLock::new(registry))),
        };
        let wf_a = Fixture::new();
        let wf_b = Fixture::new();
        let mut sender_a = wf_a.session();
        let mut sender_b = wf_b.session();
        sender_a.state[39] = 2;
        sender_b.state[39] = 3;
        sender_b.state[0] ^= 1;
        let pending = crate::Pending::default();
        let (wait, mut result) = oneshot::channel();
        pending.lock().insert((55, Some(binding)), wait);
        let ack = |peer: &Zls2Peer| {
            WireHeader {
                kind: KIND_ACK,
                flags: 0,
                seq: 55,
                eui64: peer.eui64,
                nwk: peer.nwk,
                epan,
            }
            .to_bytes()
        };

        let receive = |from, generation, batch: &mut [Vec<u8>]| {
            socket.receive_managed(&shared, &pending, batch, from, generation)
        };
        // B cannot acknowledge A's request as itself or by impersonating A.
        for claim in [&pb, &pa] {
            let wire = sender_b.seal(addr(), &ack(claim)).unwrap();
            receive(pb.addr, binding_b, &mut [wire]);
            assert!(result.try_recv().is_err());
        }
        let wire = sender_a.seal(addr(), &ack(&pa)).unwrap();
        receive(pa.addr, binding, &mut [wire]);
        result.try_recv().unwrap();

        let mut data = WireHeader {
            kind: KIND_DATA,
            flags: FLAG_ACK_REQUEST,
            seq: 77,
            eui64: pa.eui64,
            nwk: pa.nwk,
            epan,
        }
        .to_bytes();
        data.extend_from_slice(&[0x61, 0x88, 1, 0x34, 0x12, 0, 0, 3, 0, 7, 9]);
        let wrong_mac = sender_a.seal(addr(), &data).unwrap();
        assert!(receive(pa.addr, binding, &mut [wrong_mac]).is_empty());
        assert!(rx.try_recv().is_err());
        data[crate::HEADER_LEN + 7] = 2;
        let frame = sender_a.seal(addr(), &data).unwrap();
        assert!(receive(pb.addr, binding_b, &mut [frame.clone()]).is_empty());
        // A replay gets no ACK, a freshly sealed retry gets an ACK, and only
        // the original payload reaches the stack, even in a shared batch.
        let retry = sender_a.seal(addr(), &data).unwrap();
        let mut batch = [frame.clone(), frame.clone(), retry];
        assert_eq!(receive(pa.addr, binding, &mut batch).len(), 2);
        rx.try_recv().unwrap();
        assert!(receive(pa.addr, binding, &mut [frame.clone()]).is_empty());
        assert!(rx.try_recv().is_err());

        let Some(Sessions::Managed(peers)) = &socket.session else {
            panic!()
        };
        let mut moved = pa.clone();
        moved.addr = pb.addr;
        peers.write().replace(vec![moved.clone()], &shared).unwrap();
        let moved_binding = peers.read().entries[&moved.addr].binding;
        assert!(
            socket
                .send_bound(&data, moved.addr, Some(binding))
                .await
                .is_err()
        );
        // Delayed traffic from the old queue cannot enter the new binding,
        // even if the same AP is reachable at its new endpoint.
        let next = sender_a.seal(addr(), &ack(&pa)).unwrap();
        let before = peers.read().entries[&moved.addr].session.lock().state;
        receive(moved.addr, binding, &mut [next]);
        assert!(peers.read().entries[&moved.addr].session.lock().state == before);
        let revoked = sender_b.seal(addr(), &ack(&pb)).unwrap();
        assert!(receive(pb.addr, binding_b, &mut [revoked]).is_empty());
        assert!(receive(moved.addr, moved_binding, &mut [frame.clone()]).is_empty());
        peers.write().replace(vec![], &shared).unwrap();
        assert!(shared.lock().peers.is_empty());
        peers.write().replace(vec![moved.clone()], &shared).unwrap();
        let moved_binding = peers.read().entries[&moved.addr].binding;
        assert!(receive(moved.addr, moved_binding, &mut [frame]).is_empty());
    }

    #[cfg(not(public_phy))]
    fn esp(input: &[u8], seq: Option<u64>) -> Option<Vec<u8>> {
        use std::process::{Command, Stdio};
        let mut cmd =
            Command::new(std::env::var_os("ZLS2_PEER").expect("set ZLS2_PEER to host fixture"));
        if let Some(seq) = seq {
            cmd.arg(seq.to_string());
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        output.status.success().then_some(output.stdout)
    }

    #[cfg(not(public_phy))]
    #[test]
    #[ignore = "requires the ESP mbedTLS host fixture"]
    fn mixed_c_and_rust() {
        use crate::{FLAG_ACK_REQUEST, KIND_ACK, KIND_DATA, Shared, WireHeader, process_datagram};
        use parking_lot::Mutex;
        use tokio::sync::{mpsc, oneshot};
        use ziggurat_ieee_802154::types::{Eui64, Nwk};
        use ziggurat_zloe_core::{self as core, BackboneTransport, Inbound, ZloeCore, ZloeState};
        struct State(Mutex<ZloeState>);
        impl core::CoreLock for State {
            fn with<R>(&self, f: impl FnOnce(&mut ZloeState) -> R) -> R {
                f(&mut self.0.lock())
            }
        }
        struct Clock;
        impl core::Clock for Clock {
            fn now_ms(&self) -> u64 {
                33
            }
        }
        struct Transport;
        impl BackboneTransport for Transport {
            async fn send(&self, _: SocketAddr, _: &[u8]) -> bool {
                unreachable!()
            }
            async fn send_wait_ack(
                &self,
                _: SocketAddr,
                _: &[u8],
                _: u32,
                _: u64,
            ) -> core::AckOutcome {
                unreachable!()
            }
            fn complete_ack(&self, seq: u32) -> bool {
                assert_eq!(seq, 55);
                true
            }
        }
        let f = Fixture::new();
        let mut session = f.session();
        let epan = Eui64([9; 8]);
        let mut state = ZloeState::new(55);
        state.set_epan(epan);
        state.set_radio(Eui64([2; 8]), Nwk(0x1111), 25);
        let core = ZloeCore::new(State(Mutex::new(state)), Clock, Transport);
        let (tx, mut rx) = mpsc::channel(1);
        let shared = Mutex::new(Shared {
            identity: Some(crate::Identity {
                eui64: Eui64([1; 8]),
                nwk: Nwk(0),
                epan,
                channel: 25,
            }),
            zls2: true,
            rx_tx: Some(tx),
            ..Default::default()
        });
        let pending = Mutex::new(std::collections::HashMap::new());
        let data = [0x61, 0x88, 1, 0x34, 0x12, 0, 0, 0x11, 0x11, 7, 9];
        let (seq, msg) = core
            .state
            .0
            .lock()
            .data_datagram(FLAG_ACK_REQUEST, &data)
            .unwrap();
        assert_eq!(seq, 55);
        let mut from_esp = esp(&msg, Some(1)).unwrap();
        let plain = session.open(addr(), &mut from_esp).unwrap();
        let ack = process_datagram(&shared, &pending, plain, addr(), false).unwrap();
        assert_eq!(&*rx.try_recv().unwrap().psdu, &data);
        let ack = esp(&session.seal(addr(), &ack).unwrap(), None).unwrap();
        assert_eq!(WireHeader::parse(&ack).unwrap().kind, KIND_ACK);
        assert!(matches!(core.on_datagram(&ack, addr()), Inbound::Nothing));
        let mut down = WireHeader {
            kind: KIND_DATA,
            flags: FLAG_ACK_REQUEST,
            seq: 99,
            eui64: Eui64([1; 8]),
            nwk: Nwk(0),
            epan,
        }
        .to_bytes();
        down.extend_from_slice(&[0x61, 0x88, 2, 0x34, 0x12, 0x11, 0x11, 0, 0, 9, 8]);
        let (wait, mut result) = oneshot::channel();
        pending.lock().insert((99, None), wait);
        for (i, expect_frame) in [(2, true), (3, false)] {
            let mut wire = session.seal(addr(), &down).unwrap();
            let plain = esp(&wire, None).unwrap();
            wire[23] ^= 1;
            assert!(esp(&wire, None).is_none());
            let Inbound::Data {
                frame,
                reply: Some(ack),
            } = core.on_datagram(&plain, addr())
            else {
                panic!("missing ACK")
            };
            assert_eq!(frame.is_some(), expect_frame);
            let mut ack = esp(&ack, Some(i)).unwrap();
            let ack = session.open(addr(), &mut ack).unwrap();
            assert!(process_datagram(&shared, &pending, ack, addr(), false).is_none());
        }
        result.try_recv().unwrap();
    }
}
