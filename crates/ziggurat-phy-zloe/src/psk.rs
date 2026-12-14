//! ZLS2, one independent session per pre-provisioned UDP peer. The master key is independent
//! of the Zigbee network key. The private state file must never be rolled back.
use super::{Eui64, Mutex, Nwk, Peer, PeerSource, Shared};
use ring::{aead, digest, hmac};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PREFIX: &[u8; 5] = b"ZLS2\x02";
const HEADER: usize = 23;
const TAG: usize = 16;
const MAX: usize = 512;
const LEASE: u64 = 4096;

/// A provisioned router, never learned from the network. The 64-byte ZLS2
/// state file for each AP lives in its own private, exclusively locked directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zls2Peer {
    pub eui64: Eui64,
    pub nwk: Nwk,
    pub addr: SocketAddr,
    pub state: PathBuf,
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
}

impl Registry {
    /// Caller holds the registry write lock. Validate and acquire *all* new
    /// states before publishing any change to routing, dedup or live sessions.
    pub fn replace(&mut self, peers: Vec<Zls2Peer>, shared: &Mutex<Shared>) -> io::Result<()> {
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
                || !(1..0xfff8).contains(&peer.nwk.0)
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
    failed: bool,
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_be_bytes(bytes.try_into().unwrap())
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid ZLS2 state or datagram")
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

    pub(super) fn load(path: &Path, peer: SocketAddr) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let directory = File::open(path.parent().ok_or_else(invalid)?)?;
        directory.try_lock()?;
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.mode() & 0o077 != 0
            || directory.metadata()?.mode() & 0o077 != 0
            || meta.len() != 64
        {
            return Err(invalid());
        }
        let mut state = [0; 64];
        File::open(&path)?.read_exact(&mut state)?;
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
        Ok(Self {
            peer,
            directory,
            path,
            state,
            sent,
            binding: None,
            failed: false,
        })
    }

    // A separate authenticated checkpoint detects partial state restores,
    // including a restored zero lease. Neither file can detect rollback of
    // the entire directory without an independent durable trust anchor.
    fn floor_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".floor");
        PathBuf::from(name)
    }

    fn floor_tag(&self, eui: Eui64) -> hmac::Tag {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.state[..32]);
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(b"ZLS2 floor v1");
        ctx.update(&eui.0);
        ctx.update(&self.state[32..]);
        ctx.sign()
    }

    fn load_managed(peer: &Zls2Peer) -> io::Result<Self> {
        let mut s = Self::load(&peer.state, peer.addr)?;
        s.binding = Some(peer.eui64);
        let floor = s.floor_path();
        let tag = s.floor_tag(peer.eui64);
        match fs::symlink_metadata(&floor) {
            Ok(meta)
                if meta.is_file()
                    && meta.nlink() == 1
                    && meta.mode() & 0o077 == 0
                    && meta.len() == 32 =>
            {
                if fs::read(&floor)? != tag.as_ref() {
                    return Err(invalid());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && s.state[40..] == [0; 24] => {
                s.store(&floor, tag.as_ref())?;
            }
            _ => return Err(invalid()),
        }
        Ok(s)
    }

    fn store(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        let mut name = path.as_os_str().to_owned();
        name.push(".next");
        let tmp = PathBuf::from(name);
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
        fs::rename(tmp, path)?;
        self.directory.sync_all()
    }

    // Never release plaintext or spend a nonce until both writes are durable.
    // An ambiguous commit or a crash between writes fails closed.
    fn commit(&mut self) -> io::Result<()> {
        self.failed = true;
        self.store(&self.path, &self.state)?;
        if let Some(eui) = self.binding {
            self.store(&self.floor_path(), self.floor_tag(eui).as_ref())?;
        }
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
        if let Err(err) = self.commit() {
            tracing::error!("ZLS2 replay commit failed: {err}");
            return None;
        }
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

    #[test]
    fn managed_rejects_reassigned_state_rollback_and_torn_checkpoint() {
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
        fs::create_dir(checkpoint.with_extension("floor.next")).unwrap();
        let mut torn = Session::load_managed(&p).unwrap();
        assert!(torn.seal(p.addr, b"torn").is_err());
        assert!(torn.failed);
        drop(torn);
        assert!(Session::load_managed(&p).is_err());
        fs::remove_file(checkpoint).unwrap();
        assert!(Session::load_managed(&p).is_err());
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

        // B cannot acknowledge A's request as itself or by impersonating A.
        for claim in [&pb, &pa] {
            let mut wire = sender_b.seal(addr(), &ack(claim)).unwrap();
            socket.receive(&shared, &pending, &mut wire, pb.addr, Some(binding_b));
            assert!(result.try_recv().is_err());
        }
        let mut wire = sender_a.seal(addr(), &ack(&pa)).unwrap();
        socket.receive(&shared, &pending, &mut wire, pa.addr, Some(binding));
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
        let mut wrong_mac = sender_a.seal(addr(), &data).unwrap();
        assert!(
            socket
                .receive(&shared, &pending, &mut wrong_mac, pa.addr, Some(binding))
                .is_none()
        );
        assert!(rx.try_recv().is_err());
        data[crate::HEADER_LEN + 7] = 2;
        let frame = sender_a.seal(addr(), &data).unwrap();
        assert!(
            socket
                .receive(
                    &shared,
                    &pending,
                    &mut frame.clone(),
                    pb.addr,
                    Some(binding_b)
                )
                .is_none()
        );
        assert!(
            socket
                .receive(
                    &shared,
                    &pending,
                    &mut frame.clone(),
                    pa.addr,
                    Some(binding)
                )
                .is_some()
        );
        rx.try_recv().unwrap();
        assert!(
            socket
                .receive(
                    &shared,
                    &pending,
                    &mut frame.clone(),
                    pa.addr,
                    Some(binding)
                )
                .is_none()
        );
        let mut retry = sender_a.seal(addr(), &data).unwrap();
        assert!(
            socket
                .receive(&shared, &pending, &mut retry, pa.addr, Some(binding))
                .is_some()
        );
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
        socket.receive(
            &shared,
            &pending,
            &mut next.clone(),
            moved.addr,
            Some(binding),
        );
        assert!(peers.read().entries[&moved.addr].session.lock().state == before);
        let mut revoked = sender_b.seal(addr(), &ack(&pb)).unwrap();
        assert!(
            socket
                .receive(&shared, &pending, &mut revoked, pb.addr, Some(binding_b))
                .is_none()
        );
        assert!(
            socket
                .receive(
                    &shared,
                    &pending,
                    &mut frame.clone(),
                    moved.addr,
                    Some(moved_binding)
                )
                .is_none()
        );
        peers.write().replace(vec![], &shared).unwrap();
        assert!(shared.lock().peers.is_empty());
        peers.write().replace(vec![moved.clone()], &shared).unwrap();
        let moved_binding = peers.read().entries[&moved.addr].binding;
        assert!(
            socket
                .receive(
                    &shared,
                    &pending,
                    &mut frame.clone(),
                    moved.addr,
                    Some(moved_binding)
                )
                .is_none()
        );
    }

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
