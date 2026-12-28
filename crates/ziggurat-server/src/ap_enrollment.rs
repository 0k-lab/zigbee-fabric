//! Shared by the pilot and upstream Linux AP binaries. Hold the radio
//! lock from enrollment verification through the last use of the UART.
use super::{ApIdentity, Error, proto};
use clap::Parser;
use ring::digest::{Context, SHA256, digest};
use std::fs::{self, File};
use std::net::Ipv4Addr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Nwk};

#[derive(Parser)]
pub(super) struct Args {
    #[arg(long)]
    pub(super) dir: PathBuf,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    pub(super) factory_eui: Eui64,
    /// Trust Center EUI. Omit only for a handover that kept the radio's EUI.
    #[arg(long, value_parser = Eui64::try_from_hex)]
    pub(super) coordinator_eui: Option<Eui64>,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    pub(super) ap_eui: Eui64,
    #[arg(long, value_parser = Nwk::try_from_hex)]
    pub(super) nwk: Nwk,
    #[arg(long)]
    pub(super) coordinator_ip: Ipv4Addr,
    /// SHA-256 pin derived independently during enrollment.
    #[arg(long)]
    pub(super) binding: String,
    /// Validate the enrollment without touching the radio, network or files.
    #[arg(long)]
    pub(super) check: bool,
}

impl Args {
    pub(super) fn coordinator(&self) -> Eui64 {
        self.coordinator_eui.unwrap_or(self.factory_eui)
    }
}

// Cover the immutable network settings and both ends of the transport.
// The two evolving counters are covered by the checkpoint instead.
pub(super) fn binding(radio: &[u8], peer: &[u8], transport: &[u8], snapshot: &[u8]) -> String {
    let mut hash = Context::new(&SHA256);
    for part in [
        radio,
        peer,
        &transport[..40],
        &snapshot[..42],
        &snapshot[46..81],
    ] {
        hash.update(part);
    }
    hash.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn read(dir: &Path, name: &str) -> Result<Vec<u8>, Error> {
    let path = dir.join(name);
    let m = path.symlink_metadata()?;
    if !m.is_file()
        || m.mode() & 0o7777 != 0o600
        || m.nlink() != 1
        || m.uid() != dir.metadata()?.uid()
        || m.len() > 16384
    {
        return Err("expected a private AP record".into());
    }
    Ok(fs::read(path)?)
}

pub(super) fn limits(s: &proto::RouterSnapshot) -> (u32, u32) {
    let n = &s.config.state;
    (n.network_key_tx_counter, n.aps_frame_counter)
}

pub(super) fn open(
    a: &Args,
    retired: bool,
) -> Result<(File, proto::RouterSnapshot, Vec<u8>), Error> {
    let d = &a.dir;
    let m = d.symlink_metadata()?;
    if !m.is_dir()
        || m.mode() & 0o7777 != 0o700
        || d.canonicalize()? != *d
        || !matches!(d.join("stop").symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Err("invalid AP directory or stop requested".into());
    }
    let radio = read(d, "radio.bin")?;
    let lock = File::open(d.join("radio.bin"))?;
    lock.try_lock()?;
    let peer = read(d, "peer.bin")?;
    let state = read(d, "router.state")?;
    let (source, excluded) = if retired {
        ("router.retired", "router.snapshot")
    } else {
        ("router.snapshot", "router.retired")
    };
    if !matches!(d.join(excluded).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Err("ambiguous AP ownership".into());
    }
    let last = read(d, source)?;
    let saved: proto::RouterSnapshot = proto::parse(&last).ok_or("invalid snapshot")?;
    let s = &saved.config.state;
    let pins = ApIdentity::new(a.factory_eui, a.ap_eui)?;
    pins.check(
        Eui64::from_be_bytes(radio.as_slice().try_into()?),
        s.ieee_address,
    )?;
    let mut expected = [0u8; 43];
    expected[..8].copy_from_slice(&a.coordinator().to_bytes());
    expected[8..16].copy_from_slice(&s.extended_pan_id.to_bytes());
    expected[18] = 1;
    expected[19..35].copy_from_slice(&a.coordinator_ip.to_ipv6_mapped().octets());
    expected[35..37].copy_from_slice(&19790u16.to_le_bytes());
    if state.len() != 64
        || state[32] & 128 == 0
        || a.coordinator() == a.ap_eui
        || [[0; 8], [255; 8]].contains(&a.coordinator().0)
        || peer != expected
        || !a.coordinator_ip.is_private()
        || !saved.supported()
        || proto::encode_router_snapshot(&saved).as_ref() != Some(&last)
        || saved.config.role != proto::NodeRole::Router
        || saved.config.source_routing
        || saved.config.depth != 1
        || s.nwk_address != a.nwk
        || !(1..0xfff8).contains(&a.nwk.0)
        || s.channel != 25
        || s.tx_power != -10
        || binding(&radio, &peer, &state, &last) != a.binding
    {
        return Err("AP enrollment mismatch".into());
    }
    let limits = limits(&saved);
    // The provisioning host seals the first snapshot. An interrupted update
    // requires review. Never silently repair a mismatch from an old copy.
    if read(d, "router.seal")? != digest(&SHA256, &last).as_ref()
        || ["router.snapshot.pending", "router.seal.pending"]
            .iter()
            .any(|x| d.join(x).symlink_metadata().is_ok())
        || (limits != (0, 0) && !d.join("router.state.floor").is_file())
    {
        return Err("unsealed AP or interrupted checkpoint".into());
    }
    Ok((lock, saved, last))
}
