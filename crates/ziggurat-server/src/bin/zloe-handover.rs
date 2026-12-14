//! Offline staging only. The operator must fence the previous owner and
//! authenticate the transfer. Local locks cannot prove remote retirement.
use clap::Parser;
use ring::digest::{self, SHA256};
use std::fs::{self, DirBuilder, File};
use std::net::Ipv4Addr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Key, Nwk};
use ziggurat_phy_zloe::Zls2Peer;
use ziggurat_protocol as proto;

#[path = "../provision.rs"]
mod format;
use format::{config, hex, write_new};

type Error = Box<dyn std::error::Error>;

#[derive(Parser)]
#[command(
    about = "Consume one fenced mixed export into new private staging. Never starts a coordinator."
)]
struct Args {
    /// Exclusive export directory. Requires matching stop and retirement seals.
    #[arg(long)]
    retired: PathBuf,
    /// Independently authenticated final digest, lowercase hex.
    #[arg(long)]
    seal_sha256: String,
    /// SHA256 of AP EUI and NWK in wire order followed by original linux.state[:40].
    #[arg(long)]
    ap_pin: String,
    /// New private directory on the export filesystem. Keep it outside service paths.
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    coordinator_eui: Eui64,
    #[arg(long)]
    coordinator_ip: Ipv4Addr,
    #[arg(long, value_parser = Eui64::try_from_hex)]
    router_eui: Eui64,
    #[arg(long, value_parser = Nwk::try_from_hex)]
    router_nwk: Nwk,
    #[arg(long)]
    router_ip: Ipv4Addr,
}

fn private_dir(path: &Path) -> Result<File, Error> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.mode() & 0o7777 != 0o700 {
        return Err("expected an owner-only directory".into());
    }
    Ok(File::open(path)?)
}

fn pin(text: &str) -> Result<[u8; 32], Error> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err("need 64 lowercase hex digits".into());
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)?;
    }
    Ok(bytes)
}

fn stage(args: Args) -> Result<(), Error> {
    let source = &args.retired;
    let dir = &args.output;
    let retired = private_dir(source)?;
    retired.try_lock()?;
    let parent = private_dir(dir.parent().ok_or("need output parent")?)?;
    let from = retired.metadata()?;
    let to = parent.metadata()?;
    if from.dev() != to.dev() || from.ino() == to.ino() || from.uid() != to.uid() {
        return Err("need separate private directories on one filesystem under one owner".into());
    }
    let expected = pin(&args.seal_sha256)?;
    let ap_pin = pin(&args.ap_pin)?;
    if [args.coordinator_ip, args.router_ip]
        .iter()
        .any(|ip| !ip.is_private() || matches!(ip.octets()[3], 0 | 255))
        || args.router_ip == args.coordinator_ip
        || args.coordinator_eui == args.router_eui
        || args.coordinator_eui.0 == [0; 8]
        || args.coordinator_eui.0 == [255; 8]
    {
        return Err("need distinct private IPv4 hosts and distinct identities".into());
    }

    // Accept exactly the four sealed files and two stop markers. In
    // particular, reject active, faulted, consumed and pending exports.
    if fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?.len() != 6 {
        return Err("unexpected files in retired export".into());
    }
    let checked = |name: &str| -> Result<PathBuf, Error> {
        let path = source.join(name);
        let m = fs::symlink_metadata(&path)?;
        if !m.is_file()
            || m.uid() != from.uid()
            || m.nlink() != 1
            || m.mode() & 0o7777 != 0o600
            || m.len() > 16 * 1024
        {
            return Err("invalid private export file".into());
        }
        Ok(path)
    };
    let guard = File::open(checked("coord.eui")?)?;
    let owner = File::open(checked("coordinator.conf")?)?;
    guard.try_lock()?;
    owner.try_lock()?;
    let read = |name: &str| -> Result<Vec<u8>, Error> { Ok(fs::read(checked(name)?)?) };
    let link = read("linux.state")?;
    let conf = read("coordinator.conf")?;
    let raw = read("coordinator.snapshot")?;
    let ieee = read("coord.eui")?;
    let mut seal = digest::Context::new(&SHA256);
    for data in [&link, &conf, &raw, &ieee] {
        seal.update(digest::digest(&SHA256, data).as_ref());
    }
    if seal.finish().as_ref() != expected
        || read("pilot.stopped")? != expected
        || read("pilot.retired")? != expected
        || ieee != args.coordinator_eui.to_bytes()
    {
        return Err("retirement seal or coordinator mismatch".into());
    }

    let snapshot: proto::RouterSnapshot = proto::parse(&raw).ok_or("invalid network state")?;
    let cfg = &snapshot.config;
    let state = &cfg.state;
    let nwk = state.network_key_tx_counter;
    let aps = state.aps_frame_counter;
    // Must be able to reserve the next pair of satellite::COORDINATOR_LEASE ranges.
    let lease = 1u32 << 24;
    if !snapshot.supported()
        || snapshot.aps_seq.is_none()
        || proto::encode_router_snapshot(&snapshot).as_deref() != Some(&raw[..])
        || cfg.role != proto::NodeRole::Coordinator
        || cfg.depth != 0
        || !cfg.source_routing
        || state.ieee_address != args.coordinator_eui
        || state.nwk_address != Nwk(0)
        || state.channel != 25
        || state.nwk_update_id != 0
        || state.tx_power != -10
        || !(1..=0xfff0).contains(&state.pan_id.0)
        || state.extended_pan_id.0 == [0; 8]
        || state.extended_pan_id.0 == [255; 8]
        || state.network_key.0 == [0; 16]
        || state.has_tclk_seed
        || state.tclk_seed.0 != [0; 16]
        || state.network_key_seq != 0
        || state.tc_link_key != Key(*b"ZigBeeAlliance09")
        || conf != config(state, None).as_bytes()
        || [nwk, aps]
            .iter()
            .any(|&n| n < lease || n.checked_add(lease).is_none())
        || snapshot
            .addresses
            .iter()
            .any(|a| (a.ieee == args.router_eui) != (a.nwk == args.router_nwk))
    {
        return Err("inconsistent, unspent or exhausted coordinator snapshot".into());
    }
    let link: &[u8; 64] = link.as_slice().try_into()?;
    let floor = Zls2Peer::handover_floor(args.router_eui, args.router_nwk, link, &ap_pin)?;
    let id = hex(&args.router_eui.to_be_bytes());
    let coordinator = hex(&args.coordinator_eui.to_be_bytes());
    let bundle = dir.join(&id);

    // Reserve a new staging directory before consuming the export.
    // Never overwrite it, even after a partial or interrupted operation.
    DirBuilder::new().mode(0o700).create(dir)?;
    let output = private_dir(dir)?;
    if output.metadata()?.uid() != from.uid() {
        return Err("stage as the export owner".into());
    }
    parent.sync_all()?;
    DirBuilder::new().mode(0o700).create(&bundle)?;
    let ap = private_dir(&bundle)?;
    write_new(&bundle, "linux.state.floor", &floor)?;
    write_new(
        dir,
        "coordinator.floor",
        format!("{coordinator} {nwk} {aps}\n").as_bytes(),
    )?;
    let issued = format!("{:04x} {}\n", args.router_nwk.0, hex(&link[32..40]));
    write_new(dir, &format!("issued-{id}"), issued.as_bytes())?;
    write_new(
        dir,
        "aps.txt",
        format!("v1\n{id} {}:19790\n", args.router_ip).as_bytes(),
    )?;
    ap.sync_all()?;
    output.sync_all()?;

    // Claim the one-use export first. A failure past this point requires
    // inspection, never a second import from an archived copy.
    fs::rename(source.join("pilot.retired"), source.join("pilot.consumed"))?;
    retired.sync_all()?;
    fs::rename(source.join("linux.state"), bundle.join("linux.state"))?;
    ap.sync_all()?;
    fs::rename(
        source.join("coordinator.snapshot"),
        dir.join("coordinator.snapshot"),
    )?;
    output.sync_all()?;
    retired.sync_all()?;
    if fs::read(bundle.join("linux.state"))? != link[..]
        || fs::read(dir.join("coordinator.snapshot"))? != raw
    {
        return Err("export changed during staging".into());
    }
    // The last file makes the staged set complete. No service activation.
    write_new(
        dir,
        "coordinator.conf",
        config(state, Some(args.coordinator_ip)).as_bytes(),
    )?;
    output.sync_all()?;
    Ok(())
}

fn main() -> Result<(), Error> {
    stage(Args::parse())?;
    println!("Retired export consumed. Staged one AP with both floors. No service started.");
    Ok(())
}
