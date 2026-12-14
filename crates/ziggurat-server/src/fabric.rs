//! Host-only managed coordinator. The private directory is the local
//! administrator's trust boundary. Publish aps.txt by atomic rename.
use crate::{ApiMode, Args, Eui64, Nwk, Phy, SpinelPhy, ZloeConfig, ZloePhy};
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::{SocketAddr, SocketAddrV4};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use ziggurat_phy_zloe::Zls2Peer;

#[derive(Clone)]
pub struct Fabric {
    pub ieee: Eui64,
    dir: PathBuf,
}

/// Type=notify. The coordinator holds its locks and has bound the local API.
/// APs may still be booting after a shared power loss.
#[cfg(target_os = "linux")]
pub fn notify_ready(socket: &std::ffi::OsStr) -> io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let addr = match socket.as_bytes() {
        [b'@', name @ ..] if !name.is_empty() => SocketAddr::from_abstract_name(name)?,
        [b'/', ..] => SocketAddr::from_pathname(socket)?,
        _ => return Err(io::Error::other("invalid NOTIFY_SOCKET")),
    };
    UnixDatagram::unbound()?.send_to_addr(b"READY=1", &addr)?;
    Ok(())
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn manager_receives_readiness() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let name = format!("ziggurat-test-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(&name).unwrap();
    let manager = UnixDatagram::bind_addr(&address).unwrap();
    manager.set_nonblocking(true).unwrap();
    notify_ready(format!("@{name}").as_ref()).unwrap();
    let mut buf = [0; 64];
    let len = manager.recv(&mut buf).unwrap();
    assert_eq!(&buf[..len], b"READY=1");
    drop(manager);
    assert!(notify_ready(format!("@{name}").as_ref()).is_err());
    for invalid in ["", "@", "relative.sock"] {
        assert!(notify_ready(invalid.as_ref()).is_err());
    }
}

fn private(path: &Path, directory: bool) -> io::Result<()> {
    let m = fs::symlink_metadata(path)?;
    let right_type = if directory {
        m.is_dir()
    } else {
        m.is_file() && m.nlink() == 1
    };
    if !right_type || m.mode() & 0o077 != 0 {
        return Err(io::Error::other(
            "expected private Fabric directory or regular file",
        ));
    }
    Ok(())
}

impl Fabric {
    pub fn from_args(args: &mut Args) -> io::Result<Option<Self>> {
        let Some(dir) = args.fabric.as_ref() else {
            return Ok(None);
        };
        let ieee = args
            .coordinator_eui
            .ok_or_else(|| io::Error::other("missing coordinator EUI"))?;
        if ieee.0 == [0; 8]
            || ieee.0 == [255; 8]
            || args.api != ApiMode::Ws
            || !args
                .listen
                .parse::<SocketAddr>()
                .is_ok_and(|a| a.ip().is_loopback())
            || args.zloe_security != "psk"
            || args.zloe_port != 19790
            || args.zloe_psk_state.is_some()
            || !args.zloe_peer.is_empty()
            || args.zloe_satellite
            || args.zloe_satellite_of.is_some()
            || args.zloe_enroll.is_some()
            || args.zloe_enroll_code_file.is_some()
            || args.test_network.is_some()
            || args.zloe_state.is_some()
            || args.test_channel != 25
            || args.test_permit_joins.is_some()
            || !args.deny.is_empty()
        {
            return Err(io::Error::other(
                "Fabric needs a pinned EUI, loopback WebSocket, ZLS2 psk on UDP 19790 and exclusive managed state",
            ));
        }
        private(dir, true)?;
        let dir = dir.canonicalize()?;
        args.test_network = Some(
            dir.join("coordinator.conf")
                .into_os_string()
                .into_string()
                .map_err(|_| io::Error::other("invalid Fabric directory name"))?,
        );
        args.zloe_state = Some(dir.join("coordinator.snapshot"));
        for name in [
            "coordinator.conf",
            "coordinator.snapshot",
            "coordinator.floor",
        ] {
            private(&dir.join(name), false)?;
        }
        Ok(Some(Self { dir, ieee }))
    }

    fn pin(&self) -> String {
        format!("{:016x}", u64::from_be_bytes(self.ieee.to_be_bytes()))
    }

    pub fn validate(
        &self,
        config: &str,
        state: &ziggurat_protocol::NetworkState,
    ) -> io::Result<()> {
        let pin = self.pin();
        let mut ids = config
            .lines()
            .filter_map(|s| s.strip_prefix("coordinator_eui="));
        if ids.next() != Some(pin.as_str()) || ids.next().is_some() {
            return Err(io::Error::other("coordinator identity mismatch"));
        }
        self.floor_current(state)?;
        Ok(())
    }

    // A crash between atomic renames may leave a newer snapshot. Neither
    // startup nor a live refresh may overwrite a higher or malformed floor.
    fn floor_current(&self, state: &ziggurat_protocol::NetworkState) -> io::Result<bool> {
        let path = self.dir.join("coordinator.floor");
        private(&path, false)?;
        let text = fs::read_to_string(path)?;
        let mut fields = text.split_whitespace();
        let bad = || io::Error::other("coordinator identity mismatch or stale counter lease");
        let pin = self.pin();
        if fields.next() != Some(pin.as_str()) {
            return Err(bad());
        }
        let mut counter = || {
            fields
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or_else(bad)
        };
        let nwk = counter()?;
        let aps = counter()?;
        if text != format!("{pin} {nwk} {aps}\n")
            || nwk > state.network_key_tx_counter
            || aps > state.aps_frame_counter
        {
            return Err(bad());
        }
        Ok(nwk == state.network_key_tx_counter && aps == state.aps_frame_counter)
    }

    /// Persist a second high-water mark after the snapshot is durable and
    /// before transmitting. A full directory rollback still needs an external anchor.
    pub fn checkpoint(
        &self,
        state: &ziggurat_protocol::NetworkState,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.floor_current(state)? {
            return Ok(());
        }
        let path = self.dir.join("coordinator.floor");
        let next = format!(
            "{} {} {}\n",
            self.pin(),
            state.network_key_tx_counter,
            state.aps_frame_counter
        );
        crate::satellite::replace_snapshot(&path, next.as_bytes())
    }

    // Called once under the coordinator.conf lock after the new snapshot and
    // floor are durable. Only replace_snapshot's unpublished drafts qualify.
    // In particular, transport .next files may represent committed state.
    pub fn discard_drafts(&self) -> io::Result<()> {
        let owner = fs::metadata(self.dir.join("coordinator.conf"))?.uid();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((pid, stamp)) = name.to_str().and_then(|name| {
                name.strip_prefix("coordinator.snapshot.tmp.")
                    .or_else(|| name.strip_prefix("coordinator.floor.tmp."))?
                    .split_once('.')
            }) else {
                continue;
            };
            if !pid
                .parse::<u32>()
                .is_ok_and(|n| n > 0 && n.to_string() == pid)
                || !stamp
                    .parse::<u128>()
                    .is_ok_and(|n| n > 0 && n.to_string() == stamp)
            {
                continue;
            }
            let meta = entry.metadata()?;
            if meta.is_file()
                && meta.uid() == owner
                && meta.nlink() == 1
                && meta.mode() & 0o7777 == 0o600
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn peers(&self, mut file: &File) -> io::Result<Vec<Zls2Peer>> {
        let bad = || io::Error::other("invalid Fabric AP inventory or issuance record");
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let mut lines = text.lines();
        if lines.next() != Some("v1") || !text.ends_with('\n') {
            return Err(bad());
        }
        let mut peers = Vec::new();
        for line in lines {
            let (id, endpoint) = line.split_once(' ').ok_or_else(bad)?;
            let eui64 = Eui64::try_from_hex(id).map_err(|_| bad())?;
            let addr: SocketAddrV4 = endpoint.parse().map_err(|_| bad())?;
            if id.len() != 16
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || eui64 == self.ieee
                || !(addr.ip().is_private() || addr.ip().is_loopback())
            {
                return Err(bad());
            }
            let issued = self.dir.join(format!("issued-{id}"));
            private(&issued, false)?;
            let record = fs::read_to_string(issued)?;
            let (nwk, sender) = record.trim_end().split_once(' ').ok_or_else(bad)?;
            let nwk = Nwk::try_from_hex(nwk).map_err(|_| bad())?;
            let bundle = self.dir.join(id);
            private(&bundle, true)?;
            let state = bundle.join("linux.state");
            private(&state, false)?;
            let mut prefix = [0; 40];
            File::open(&state)?.read_exact(&mut prefix)?;
            if sender
                != format!(
                    "{:016x}",
                    u64::from_be_bytes(prefix[32..].try_into().unwrap())
                )
            {
                return Err(bad());
            }
            peers.push(Zls2Peer {
                eui64,
                nwk,
                addr: addr.into(),
                state,
            });
        }
        Ok(peers)
    }

    fn inventory(&self) -> io::Result<File> {
        let path = self.dir.join("aps.txt");
        private(&path, false)?;
        File::open(path)
    }

    pub async fn start(&self, config: ZloeConfig) -> io::Result<Arc<Phy>> {
        let mut current = self.inventory()?;
        let peers = self.peers(&current)?;
        // No serial transport or Spinel task. Only the type's lock/reset
        // subscription is used by the Ethernet-only stack.
        let phy =
            Arc::new(ZloePhy::new_managed(SpinelPhy::diagnostics_only(), config, peers).await?);
        let weak = Arc::downgrade(&phy);
        let fabric = self.clone();
        tokio::spawn(async move {
            let mut failed = false;
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Some(link) = weak.upgrade() else { break };
                let result = fabric.inventory().and_then(|next| {
                    // Keep the old inode open. Ignore partial in-place writes.
                    if next.metadata()?.ino() != current.metadata()?.ino() {
                        let peers = fabric.peers(&next)?;
                        let count = peers.len();
                        link.replace_peers(peers)?;
                        current = next;
                        tracing::info!("Applied Fabric inventory ({count} APs)");
                    }
                    Ok(())
                });
                if let Err(e) = &result
                    && !failed
                {
                    tracing::error!("AP reload rejected, keeping previous inventory: {e}");
                }
                failed = result.is_err();
            }
        });
        Ok(phy)
    }
}
