//! Provision an isolated mixed bench or a new AP on a software coordinator.
//! Never replay configure.bin after first start. Restart from each node's
//! durable state or create a fresh PAN.

use clap::Parser;
use std::fs::{self, DirBuilder, File};
use std::io::Read;
use std::net::Ipv4Addr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Key, Nwk, PanId};
use ziggurat_protocol as proto;

#[path = "../provision.rs"]
mod format;
#[path = "../hub_ap.rs"]
mod hub_ap;
use format::{config, hex, write_new};

type Error = Box<dyn std::error::Error>;

#[derive(Parser)]
#[command(about = "Provision one private lab AP offline")]
struct Args {
    /// Create a software coordinator here or add a fresh AP to that PAN.
    /// This writes no live AP registry entries. Preserve issued-* permanently.
    #[arg(long)]
    fabric: Option<PathBuf>,
    /// Trusted fabric-coordinator executable for a stopped, transferred PAN.
    #[arg(long, requires = "fabric")]
    importer: Option<PathBuf>,
    /// Initialize a never-started PAN for the standalone host before issuing its first AP.
    #[arg(long, requires = "importer")]
    new_standalone: bool,
    /// Slot 2 factory EUI, independent of the Trust Center except on legacy handovers.
    #[arg(long, requires = "fabric", value_parser = Eui64::try_from_hex)]
    hub_radio_eui: Option<Eui64>,
    /// For a private LAN, repeat the logical EUI verified by the radio probe.
    #[arg(long, requires = "hub_radio_eui", value_parser = Eui64::try_from_hex)]
    probed_ap_eui: Option<Eui64>,
    /// New private directory. With --fabric use FABRIC/<lowercase router EUI>.
    #[arg(long)]
    output: PathBuf,
    /// Coordinator EUI in display order, 16 hex digits.
    #[arg(long, value_parser = Eui64::try_from_hex)]
    coordinator_eui: Eui64,
    /// Router EUI in display order, 16 hex digits.
    #[arg(long, value_parser = Eui64::try_from_hex)]
    router_eui: Eui64,
    #[arg(long)]
    coordinator_ip: Ipv4Addr,
    #[arg(long, value_parser = Nwk::try_from_hex)]
    router_nwk: Nwk,
    #[arg(long, value_parser = clap::value_parser!(u8).range(25..=25))]
    channel: u8,
}

// Packed peer_record_t in management.c. Its nested ziggurat_zloe_addr_t
// retains two alignment bytes before scope on the ESP32-S3.
fn peer_record(state: &proto::NetworkState, ip: Ipv4Addr) -> [u8; 43] {
    let mut record = [0; 43];
    record[..8].copy_from_slice(&state.ieee_address.to_bytes());
    record[8..16].copy_from_slice(&state.extended_pan_id.to_bytes());
    record[16..18].copy_from_slice(&state.nwk_address.to_bytes());
    record[18] = 1;
    record[19..35].copy_from_slice(&ip.to_ipv6_mapped().octets());
    record[35..37].copy_from_slice(&19790u16.to_le_bytes());
    record
}

// A dangling marker is still a fence. Never fall back to the old snapshot
// during a partially published transfer.
fn present(path: &Path) -> std::io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn private_metadata(path: &Path, directory: bool) -> Result<fs::Metadata, Error> {
    let m = path.symlink_metadata()?;
    let valid = if directory {
        m.is_dir()
    } else {
        m.is_file() && m.nlink() == 1
    };
    if !valid || m.mode() & 0o077 != 0 {
        return Err("expected a private fabric directory or regular file".into());
    }
    Ok(m)
}

fn lock_file(path: &Path, directory: bool) -> Result<File, Error> {
    private_metadata(path, directory)?;
    let file = File::open(path)?;
    file.try_lock()?;
    let fd = file.metadata()?;
    let current = private_metadata(path, directory)?;
    if (fd.dev(), fd.ino()) != (current.dev(), current.ino()) {
        return Err("fabric file changed while locking".into());
    }
    Ok(file)
}

// The standalone host owns the pan.state codec. It validates the active
// PAN and checks the new identity against current device and route tables.
// No key material is returned by this command.
fn check_issue(args: &Args, dir: &Path, importer: &Path) -> Result<(u8, i8), Error> {
    let reply = std::process::Command::new(importer.canonicalize()?)
        .arg("check-issue")
        .arg(dir)
        .arg(hex(&args.coordinator_eui.to_be_bytes()))
        .arg(args.coordinator_ip.to_string())
        .arg(hex(&args.router_eui.to_be_bytes()))
        .arg(format!("{:04x}", args.router_nwk.0))
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !reply.status.success() {
        return Err("standalone PAN refused AP issuance".into());
    }
    issue_settings(&reply.stdout)
}

fn issue_settings(reply: &[u8]) -> Result<(u8, i8), Error> {
    let invalid = "invalid standalone issuance response";
    let (update, power) = std::str::from_utf8(reply)?
        .strip_prefix("issue-v1 ")
        .and_then(|s| s.strip_suffix('\n'))
        .and_then(|s| s.split_once(' '))
        .ok_or(invalid)?;
    let pair: (u8, i8) = (update.parse()?, power.parse()?);
    if reply != format!("issue-v1 {} {}\n", pair.0, pair.1).as_bytes() {
        return Err(invalid.into());
    }
    Ok(pair)
}

fn existing_network(args: &Args, dir: &Path, sender: u64) -> Result<proto::NetworkState, Error> {
    let source = if args.importer.is_some() {
        if present(&dir.join("coordinator.snapshot"))?
            || present(&dir.join("coordinator.final"))?
            || !present(&dir.join("coordinator.transferred"))?
            || !present(&dir.join("pan.state"))?
            || present(&dir.join("pan.state.next"))?
        {
            return Err("expected an exclusively transferred PAN".into());
        }
        "coordinator.retired"
    } else {
        for name in [
            "coordinator.retired",
            "coordinator.transferred",
            "pan.state",
            "pan.state.next",
        ] {
            if present(&dir.join(name))? {
                return Err("transferred PAN requires --importer and a complete transfer".into());
            }
        }
        "coordinator.snapshot"
    };
    for name in ["coordinator.conf", source, "coordinator.floor", "aps.txt"] {
        let meta = private_metadata(&dir.join(name), false)?;
        if name == source && meta.len() > proto::MAX_SNAPSHOT as u64 {
            return Err("oversized coordinator snapshot".into());
        }
    }
    // For a transferred network this sealed source supplies the original
    // PAN settings and historical address exclusions, never live counters.
    let bytes = fs::read(dir.join(source))?;
    let mut snapshot: proto::RouterSnapshot = proto::parse(&bytes).ok_or("invalid snapshot")?;
    if !snapshot.supported()
        || proto::encode_router_snapshot(&snapshot).as_deref() != Some(&bytes[..])
        || snapshot.config.role != proto::NodeRole::Coordinator
        || snapshot.config.depth != 0
        || !snapshot.config.source_routing
    {
        return Err("invalid fabric coordinator snapshot".into());
    }
    let state = &snapshot.config.state;
    if state.ieee_address != args.coordinator_eui
        || state.nwk_address != Nwk(0)
        || state.channel != args.channel
        || state.has_tclk_seed
        || state.network_key_seq != 0
        || state.tc_link_key != Key(*b"ZigBeeAlliance09")
        || fs::read_to_string(dir.join("coordinator.conf"))?
            != config(state, Some(args.coordinator_ip))
    {
        return Err("coordinator identity, IP or network mismatch".into());
    }
    if let Some(importer) = &args.importer {
        let (update, power) = check_issue(args, dir, importer)?;
        snapshot.config.state.nwk_update_id = update;
        snapshot.config.state.tx_power = power;
    }
    hub_ap::check_addresses(args, dir, &snapshot, sender)?;
    Ok(snapshot.config.state)
}

fn create_network(args: &Args, dir: &Path, rng: &mut File) -> Result<proto::NetworkState, Error> {
    // A deleted AP directory remains reserved. Neither standalone mixed
    // provisioning nor a nested fabric may recreate it as a fresh PAN.
    if let Some(parent) = dir.parent()
        && parent.join("aps.txt").try_exists()?
    {
        return Err("cannot create a network inside an existing fabric".into());
    }
    let mut network = [0u8; 26];
    rng.read_exact(&mut network)?;
    let pan = u16::from_le_bytes([network[0], network[1]]) % 0xfff0 + 1;
    let epid = Eui64(network[2..10].try_into()?);
    let key = Key::from_bytes(&network[10..])?;
    if epid.0 == [0; 8] || epid.0 == [0xff; 8] || key.0 == [0; 16] {
        return Err("invalid random material".into());
    }
    // A fresh standalone PAN uses the same sealed v2 origin as a handover.
    // Reserve counter zero permanently. No legacy owner ever starts.
    let floor = u32::from(args.new_standalone);
    let state = proto::NetworkState {
        channel: args.channel,
        nwk_update_id: 0,
        pan_id: PanId(pan),
        extended_pan_id: epid,
        nwk_address: Nwk(0),
        ieee_address: args.coordinator_eui,
        network_key: key,
        network_key_seq: 0,
        network_key_tx_counter: floor,
        tc_link_key: Key(*b"ZigBeeAlliance09"),
        has_tclk_seed: false,
        tclk_seed: Key([0; 16]),
        tclk_flavor: proto::TclkFlavorId::ZStack,
        tx_power: -10,
        aps_frame_counter: floor,
    };
    let snapshot = proto::RouterSnapshot {
        version: if args.new_standalone {
            proto::COORDINATOR_SNAPSHOT_VERSION
        } else {
            proto::ROUTER_SNAPSHOT_VERSION
        },
        config: proto::ConfigurePayload {
            role: proto::NodeRole::Coordinator,
            source_routing: true,
            depth: 0,
            state: state.clone(),
        },
        keys: vec![],
        children: vec![],
        addresses: vec![],
        routes: vec![],
        replay: vec![],
        aps_seq: args.new_standalone.then_some(0),
    };
    let encoded = proto::encode_router_snapshot(&snapshot).ok_or("cannot encode snapshot")?;
    DirBuilder::new().mode(0o700).create(dir)?;
    write_new(
        dir,
        "coordinator.conf",
        config(&state, args.fabric.as_ref().map(|_| args.coordinator_ip)).as_bytes(),
    )?;
    write_new(dir, "coordinator.snapshot", &encoded)?;
    if args.fabric.is_some() {
        let floor = format!(
            "{} {floor} {floor}\n",
            hex(&args.coordinator_eui.to_be_bytes())
        );
        write_new(dir, "coordinator.floor", floor.as_bytes())?;
        write_new(dir, "aps.txt", b"v1\n")?;
    }
    if args.new_standalone {
        // Seal only bytes just generated in this exclusively created directory.
        // Never accept a checkpoint, key or floor from the caller.
        let seal = ring::digest::digest(&ring::digest::SHA256, &encoded);
        write_new(dir, "coordinator.final", seal.as_ref())?;
    }
    File::open(dir)?.sync_all()?;
    Ok(state)
}

fn provision(args: Args) -> Result<(), Error> {
    let local_test = args.fabric.is_some() && args.coordinator_ip == Ipv4Addr::LOCALHOST;
    if let Some(radio) = args.hub_radio_eui {
        ziggurat_phy_spinel::ApIdentity::new(radio, args.router_eui)?;
        if args.fabric.is_none()
            || (args.new_standalone && radio == args.coordinator_eui)
            || args.probed_ap_eui != (!local_test).then_some(args.router_eui)
            || matches!(args.coordinator_ip.octets()[3], 0 | 255)
        {
            return Err("Slot 2 needs a matching probed AP EUI on a private LAN and a separate coordinator for a fresh PAN".into());
        }
    } else if args.probed_ap_eui.is_some() {
        return Err("a probed AP EUI requires a Slot 2 factory EUI".into());
    }
    if args.coordinator_eui == args.router_eui
        || [args.coordinator_eui, args.router_eui]
            .iter()
            .any(|e| e.0 == [0; 8] || e.0 == [0xff; 8])
        || !(1..=0xfff7).contains(&args.router_nwk.0)
        || !(args.coordinator_ip.is_private() || local_test)
    {
        return Err(
            "need distinct valid EUIs, unicast router NWK and private coordinator IPv4".into(),
        );
    }
    let mut rng = File::open("/dev/urandom")?;
    let mut linux = [0u8; 64];
    rng.read_exact(&mut linux[..40])?;
    linux[32] &= 0x7f;
    if linux[32..40] == [0; 8] || linux[..32] == [0; 32] {
        return Err("invalid random material".into());
    }
    // Keep offline backups and other provisioners out until the entire
    // bundle and its directory entry are durable, including on first setup.
    let guard;
    let _files;
    let state = if let Some(dir) = &args.fabric {
        let eui = hex(&args.router_eui.to_be_bytes());
        if args.output != dir.join(&eui) || present(&args.output)? {
            return Err("need a new --output FABRIC/<lowercase router EUI>".into());
        }
        if args.new_standalone {
            let host = args
                .importer
                .as_ref()
                .ok_or("missing standalone host")?
                .canonicalize()?;
            if !args.coordinator_ip.is_private()
                || matches!(args.coordinator_ip.octets()[3], 0 | 255)
            {
                return Err("expected a private LAN host address".into());
            }
            create_network(&args, dir, &mut rng)?;
            // Transfer with an empty inventory. Existing APs must always have
            // their original authenticated floors. First issuance follows below.
            if !std::process::Command::new(host)
                .arg("transfer")
                .arg(dir)
                .arg(hex(&args.coordinator_eui.to_be_bytes()))
                .arg(args.coordinator_ip.to_string())
                .status()?
                .success()
            {
                return Err("standalone initialization failed".into());
            }
        } else if !dir.try_exists()? {
            if args.hub_radio_eui.is_some() || args.importer.is_some() {
                return Err("Slot 2 and --importer require an existing fabric".into());
            }
            create_network(&args, dir, &mut rng)?;
        }
        // Serialize the address check and reservation across provisioners.
        // A standalone coordinator holds the directory lock for its
        // lifetime. Also exclude inventory edits until the kit is durable.
        guard = lock_file(dir, true)?;
        if args.importer.is_some() {
            _files = [
                lock_file(&dir.join("coordinator.conf"), false)?,
                lock_file(&dir.join("aps.txt"), false)?,
            ];
        }
        let state = existing_network(&args, dir, u64::from_be_bytes(linux[32..40].try_into()?))?;
        if let Some(radio) = args.hub_radio_eui {
            // Reserve this physical radio once even if the operator later
            // supplies another logical EUI. Never recreate a lost AP kit.
            let factory = hex(&radio.to_be_bytes());
            write_new(dir, &format!("hub-radio-{factory}"), eui.as_bytes())?;
        }
        // This EUI starts at counter zero exactly once under this PAN key.
        // Permanently reserve it before publishing any first-boot material.
        let issued = format!("{:04x} {}\n", args.router_nwk.0, hex(&linux[32..40]));
        write_new(dir, &format!("issued-{eui}"), issued.as_bytes())?;
        guard.sync_all()?;
        DirBuilder::new().mode(0o700).create(&args.output)?;
        state
    } else {
        create_network(&args, &args.output, &mut rng)?
    };
    let peer = peer_record(&state, args.coordinator_ip);
    let router = proto::ConfigurePayload {
        role: proto::NodeRole::Router,
        source_routing: false,
        depth: 1,
        state: proto::NetworkState {
            ieee_address: args.router_eui,
            nwk_address: args.router_nwk,
            network_key_tx_counter: 0,
            aps_frame_counter: 0,
            ..state
        },
    };
    write_new(&args.output, "linux.state", &linux)?;
    if let Some(radio) = args.hub_radio_eui {
        hub_ap::write_kit(
            &args.output,
            radio,
            args.coordinator_eui,
            args.coordinator_ip,
            router,
            &linux,
            &peer,
        )?;
    } else {
        write_esp(&args.output, &router, &linux, &peer)?;
    }
    File::open(&args.output)?.sync_all()?;
    if let Some(dir) = &args.fabric {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn write_esp(
    output: &Path,
    router: &proto::ConfigurePayload,
    linux: &[u8; 64],
    peer: &[u8; 43],
) -> Result<(), Error> {
    let mut configure = proto::envelope(
        proto::FrameType::Request,
        proto::RequestCommand::Configure as u8,
        1,
    );
    if !proto::append(&mut configure, router) {
        return Err("cannot encode router configuration".into());
    }
    let start = proto::envelope(
        proto::FrameType::Request,
        proto::RequestCommand::StartNetwork as u8,
        2,
    );

    write_new(output, "backbone.key", &linux[..32])?;
    write_new(output, "peer.bin", peer)?;
    write_new(output, "start.bin", &start)?;
    write_new(output, "configure.bin", &configure)?;
    Ok(())
}

fn main() -> Result<(), Error> {
    provision(Args::parse())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn incremental_provisioning_preserves_network_and_reserves_each_eui_once() {
        let dir = std::env::temp_dir().join(format!("zloe-fabric-{}", std::process::id()));
        let args = |eui: &str, nwk: u16| Args {
            fabric: Some(dir.clone()),
            importer: None,
            new_standalone: false,
            hub_radio_eui: None,
            probed_ap_eui: None,
            output: dir.join(eui),
            coordinator_eui: Eui64::from_hex("0011223344556677"),
            router_eui: Eui64::from_hex(eui),
            coordinator_ip: Ipv4Addr::LOCALHOST,
            router_nwk: Nwk(nwk),
            channel: 25,
        };
        let first = "0011223344556688";
        let next = "00112233445566aa";
        let mut fresh = args(first, 0x1234);
        fresh.new_standalone = true;
        fresh.importer = Some(std::env::current_exe().unwrap());
        fresh.coordinator_ip = Ipv4Addr::new(10, 2, 3, 4);
        DirBuilder::new().mode(0o700).create(&dir).unwrap();
        assert!(provision(fresh).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(&dir).unwrap();
        let mut bad = args(first, 0x1234);
        bad.output = dir.join("ap");
        assert!(provision(bad).is_err());
        assert!(!dir.exists());
        // Explicit transfer mode never creates a PAN, even on a bad path.
        let mut stopped = args(first, 0x1234);
        stopped.importer = Some(dir.join("missing-checker"));
        assert!(provision(stopped).is_err());
        assert!(!dir.exists());
        provision(args(first, 0x1234)).unwrap();
        let read = |name: &str| fs::read(dir.join(name)).unwrap();
        assert!(read("coordinator.floor") == b"0011223344556677 0 0\n");
        assert!(read("aps.txt") == b"v1\n");
        let mut snapshot: proto::RouterSnapshot =
            proto::parse(&read("coordinator.snapshot")).unwrap();
        let state = &mut snapshot.config.state;
        state.network_key_tx_counter = 50_000;
        state.aps_frame_counter = 40_000;
        let encoded = proto::encode_router_snapshot(&snapshot).unwrap();
        fs::write(dir.join("coordinator.snapshot"), &encoded).unwrap();
        let conf = read("coordinator.conf");
        let mut bad = args(next, 0x4321);
        bad.coordinator_ip = Ipv4Addr::new(10, 0, 0, 1);
        assert!(provision(bad).is_err());
        let mut bad = args(next, 0x4321);
        bad.coordinator_eui = Eui64::from_hex("001122334455aaaa");
        assert!(provision(bad).is_err());
        // A stray legacy snapshot cannot authorize a kit during transfer.
        for name in [
            "coordinator.retired",
            "coordinator.transferred",
            "pan.state",
            "pan.state.next",
        ] {
            let marker = dir.join(name);
            std::os::unix::fs::symlink("missing", &marker).unwrap();
            assert!(provision(args(next, 0x4321)).is_err());
            fs::remove_file(marker).unwrap();
        }
        provision(args(next, 0x4321)).unwrap();
        assert!(read("coordinator.snapshot") == encoded);
        assert!(read("coordinator.conf") == conf);
        assert!(read("aps.txt") == b"v1\n");
        let ap = |eui: &str, name: &str| fs::read(dir.join(eui).join(name)).unwrap();
        assert!(ap(first, "backbone.key") != ap(next, "backbone.key"));
        assert!(ap(first, "peer.bin") == ap(next, "peer.bin"));
        for (eui, nwk) in [(first, 0x1234), (next, 0x4321)] {
            let linux = ap(eui, "linux.state");
            assert!(ap(eui, "backbone.key") == linux[..32]);
            let marker = format!("{nwk:04x} {}\n", hex(&linux[32..40]));
            assert!(read(&format!("issued-{eui}")) == marker.as_bytes());
            let cfg: proto::ConfigurePayload =
                proto::parse(&ap(eui, "configure.bin")[3..]).unwrap();
            assert_eq!(cfg.state.ieee_address, Eui64::from_hex(eui));
            assert_eq!(cfg.state.nwk_address, Nwk(nwk));
            assert_eq!(cfg.state.network_key_tx_counter, 0);
            assert_eq!(cfg.state.aps_frame_counter, 0);
            assert!(cfg.state.network_key == snapshot.config.state.network_key);
            assert!(!dir.join(eui).join("coordinator.snapshot").exists());
        }
        // Model interruption after reservation but before the kit is durable.
        // Neither a changed address nor a replacement EUI may reuse it.
        let reserved = read(&format!("issued-{first}"));
        fs::remove_dir_all(dir.join(first)).unwrap();
        assert!(provision(args(first, 0x5678)).is_err());
        assert!(!dir.join(first).exists());
        let replacement = "00112233445566bb";
        assert!(provision(args(replacement, 0x1234)).is_err());
        assert!(!dir.join(format!("issued-{replacement}")).exists());
        provision(args(replacement, 0x5678)).unwrap();
        assert!(read(&format!("issued-{first}")) == reserved);
        assert!(read("coordinator.snapshot") == encoded);
        assert!(read("aps.txt") == b"v1\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn issuance_requires_exact_settings() {
        assert_eq!(issue_settings(b"issue-v1 7 -3\n").unwrap(), (7, -3));
        for invalid in [
            "issue-v2 0 -10\n",
            "issue-v1 7 -3\nextra\n",
            "issue-v1 256 -3\n",
            "issue-v1 0 -129\n",
            "issue-v1 01 -10\n",
        ] {
            assert!(issue_settings(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn private_single_use_bundle_matches_esp_and_linux() {
        let dir = std::env::temp_dir().join(format!("zloe-bundle-{}", std::process::id()));
        let args = || Args {
            fabric: None,
            importer: None,
            new_standalone: false,
            hub_radio_eui: None,
            probed_ap_eui: None,
            output: dir.clone(),
            coordinator_eui: Eui64::from_hex("0011223344556677"),
            router_eui: Eui64::from_hex("0011223344556688"),
            coordinator_ip: Ipv4Addr::new(10, 10, 50, 133),
            router_nwk: Nwk(0x1234),
            channel: 25,
        };
        let mut bad = args();
        bad.router_eui = bad.coordinator_eui;
        assert!(provision(bad).is_err());
        assert!(!dir.exists());
        provision(args()).unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for entry in fs::read_dir(&dir).unwrap() {
            assert_eq!(
                entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let read = |name: &str| fs::read(dir.join(name)).unwrap();
        let linux = read("linux.state");
        assert_eq!(linux.len(), 64);
        assert!(read("backbone.key") == linux[..32]);
        assert_ne!(&linux[32..40], &[0; 8]);
        assert_eq!(linux[32] & 0x80, 0);
        assert_eq!(&linux[40..], &[0; 24]);
        let snapshot: proto::RouterSnapshot = proto::parse(&read("coordinator.snapshot")).unwrap();
        let state = snapshot.config.state;
        assert_eq!(snapshot.config.role, proto::NodeRole::Coordinator);
        assert_eq!(state.ieee_address, args().coordinator_eui);
        let peer = read("peer.bin");
        assert_eq!(peer.len(), 43);
        assert_eq!(
            &peer[..8],
            &[0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x00]
        );
        assert_eq!(&peer[8..16], &state.extended_pan_id.0);
        assert_eq!(&peer[16..19], &[0, 0, 1]);
        assert_eq!(&peer[19..29], &[0; 10]);
        assert_eq!(&peer[29..37], &[0xff, 0xff, 10, 10, 50, 133, 0x4e, 0x4d]);
        assert_eq!(&peer[37..], &[0; 6]);
        let configure = read("configure.bin");
        assert_eq!(&configure[..3], &[0x10, 4, 0]);
        let router: proto::ConfigurePayload = proto::parse(&configure[3..]).unwrap();
        assert_eq!(router.role, proto::NodeRole::Router);
        assert_eq!(router.state.ieee_address, args().router_eui);
        assert_eq!(router.state.nwk_address, args().router_nwk);
        assert_eq!(router.state.tx_power, -10);
        assert_eq!(router.state.extended_pan_id, state.extended_pan_id);
        assert!(router.state.network_key == state.network_key);
        assert_eq!(read("start.bin"), [0x16, 8, 0]);
        assert!(provision(args()).is_err());
        assert!(read("linux.state") == linux);
        fs::remove_dir_all(dir).unwrap();
    }
}
