// Modified for Zigbee Fabric by kricha in 2026.
//! SPIKE (throwaway): bring a Ziggurat node up as a satellite router, configured
//! out-of-band from the coordinator's own Ziggurat API instead of joining over the air.

use futures_util::{SinkExt, StreamExt};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tokio_tungstenite::tungstenite::Message;
use ziggurat_driver::ziggurat_ieee_802154::types::{Eui64, Nwk};
use ziggurat_protocol::{self as proto, COORDINATOR_COUNTER_RESERVATION as COORDINATOR_LEASE};
use ziggurat_zigbee::zcl::application::{Application, Endpoint};
use ziggurat_zigbee::zcl::clusters::basic::Basic;

use crate::ZigguratServer;

const REQUEST_ID: proto::RequestId = 1;
const PHYSICAL_RCP_LATENCY_SAMPLES: usize = 100;
const PHYSICAL_TEST_TX_POWER_DBM: i8 = -10;
type BenchError = Box<dyn std::error::Error + Send + Sync>;

async fn checked_rcp(
    server: &std::sync::Arc<ZigguratServer>,
) -> Result<std::sync::Arc<crate::Phy>, Box<dyn std::error::Error + Send + Sync>> {
    let phy = server.phy().await?;
    let diagnostics = phy.inner().diagnostics().await?;
    tracing::info!(
        "RCP Spinel {}.{}, NCP {:?}, caps={:?}, radio_caps={:#x}",
        diagnostics.protocol_version.0,
        diagnostics.protocol_version.1,
        diagnostics.ncp_version,
        diagnostics.capabilities,
        diagnostics.radio_capabilities,
    );
    let latency = phy
        .inner()
        .command_latency(PHYSICAL_RCP_LATENCY_SAMPLES)
        .await?;
    tracing::info!(
        "RCP command latency: samples={} min={}us p50={}us p95={}us p99={}us max={}us",
        latency.samples,
        latency.min_us,
        latency.p50_us,
        latency.p95_us,
        latency.p99_us,
        latency.max_us,
    );
    Ok(phy)
}

pub async fn bootstrap(
    server: &std::sync::Arc<ZigguratServer>,
    coordinator: &str,
    nwk: Option<Nwk>,
    state_path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if restore_router(server, state_path.as_deref(), None).await? {
        return Ok(());
    }
    tracing::info!("Satellite: fetching network settings from {coordinator}");
    let info = fetch_network_info(coordinator).await?;
    start_router(server, &info, nwk, state_path.as_deref()).await
}

/// Find the coordinator on the (trusted) ZLOE backbone and fetch the settings from it.
pub async fn bootstrap_zloe(
    server: &std::sync::Arc<ZigguratServer>,
    epan: Option<Eui64>,
    nwk: Option<Nwk>,
    state_path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if restore_router(server, state_path.as_deref(), epan).await? {
        return Ok(());
    }
    tracing::info!("Satellite: looking for a coordinator on the ZLOE backbone");
    let phy = server.phy().await?;
    let bytes = phy
        .fetch_network(epan, std::time::Duration::from_secs(60))
        .await?;
    let info: proto::NetworkInfoPayload =
        proto::parse(&bytes).ok_or("malformed network settings from coordinator")?;
    start_router(server, &info, nwk, state_path.as_deref()).await
}

/// Secure mode: enroll with the coordinator over QUIC (with a code, or `auto` while the
/// network is in pairing mode) and start with the settings it sends.
pub async fn bootstrap_enroll(
    server: &std::sync::Arc<ZigguratServer>,
    epan: Option<Eui64>,
    nwk: Option<Nwk>,
    code: &str,
    state_path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if restore_router(server, state_path.as_deref(), epan).await? {
        return Ok(());
    }
    let code = if code == "auto" {
        ziggurat_phy_zloe::quic::AUTO_CODE
    } else {
        code
    };
    tracing::info!(
        "Satellite: enrolling over ZLOE/QUIC ({})",
        if code.is_empty() {
            "pairing mode"
        } else {
            "code"
        }
    );
    let phy = server.phy().await?;
    let bytes = phy
        .enroll(epan, code, std::time::Duration::from_secs(60))
        .await?;
    let info: proto::NetworkInfoPayload =
        proto::parse(&bytes).ok_or("malformed network settings from coordinator")?;
    start_router(server, &info, nwk, state_path.as_deref()).await
}

async fn start_router(
    server: &std::sync::Arc<ZigguratServer>,
    info: &proto::NetworkInfoPayload,
    nwk: Option<Nwk>,
    state_path: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let coord = &info.state;

    let phy = checked_rcp(server).await?;
    let ieee = phy.inner().hw_address().await?;
    let nwk = nwk.unwrap_or_else(|| derive_nwk(ieee));

    tracing::info!(
        "Satellite: joining PAN {:?} (ext {:?}) on channel {} as router {nwk:?} / {ieee:?}",
        coord.pan_id,
        coord.extended_pan_id,
        coord.channel
    );

    let payload = proto::ConfigurePayload {
        role: proto::NodeRole::Router,
        source_routing: false,
        // One backbone hop from the coordinator
        depth: 1,
        state: proto::NetworkState {
            nwk_address: nwk,
            ieee_address: ieee,
            // Stateless, but restarts must not reuse counters (neighbours would drop
            // our frames as replays): seed from the wall clock, 10 frames/s of headroom
            network_key_tx_counter: clock_counter(),
            aps_frame_counter: clock_counter(),
            has_tclk_seed: false,
            ..coord.clone()
        },
    };

    // The stack answers the interview zigpy starts after the Device_annce it sends
    server
        .handle_configure_with(payload, application("Satellite router"))
        .await
        .map_err(|_| "configure failed")?;

    if let Some(path) = state_path {
        persist_router(
            &server.current_stack().ok_or("configured stack missing")?,
            path,
            None,
        )?;
    }
    server
        .handle_start_network()
        .await
        .map_err(|_| "start_network failed")?;

    tracing::info!("Satellite: router is up");
    if let Some(path) = state_path {
        spawn_persistence(server.clone(), path.to_path_buf(), None);
    }
    Ok(())
}

/// Resume without contacting the coordinator: the durable state is already scoped to
/// one authenticated network. Before the first transmit, advance and atomically commit
/// the saved counter reservations, then run from the previous high-water marks.
async fn restore_router(
    server: &std::sync::Arc<ZigguratServer>,
    path: Option<&Path>,
    expected_epan: Option<Eui64>,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let Some(path) = path else {
        return Ok(false);
    };
    let Some(snapshot) = read_snapshot(path)? else {
        return Ok(false);
    };
    if snapshot.config.role != proto::NodeRole::Router {
        return Err("expected a satellite snapshot".into());
    }
    if expected_epan.is_some_and(|epan| epan != snapshot.config.state.extended_pan_id) {
        return Err("saved satellite state belongs to another extended PAN".into());
    }

    let phy = checked_rcp(server).await?;
    let hardware_ieee = phy.inner().hw_address().await?;
    if hardware_ieee != snapshot.config.state.ieee_address {
        return Err("saved satellite identity does not match this radio".into());
    }

    resume(server, path, snapshot, "Satellite router").await?;
    spawn_persistence(server.clone(), path.to_path_buf(), None);
    Ok(true)
}

fn advance_reservation(
    snapshot: &mut proto::RouterSnapshot,
    amount: u32,
) -> Result<(), BenchError> {
    let state = &mut snapshot.config.state;
    let nwk = state
        .network_key_tx_counter
        .checked_add(amount)
        .ok_or("NWK frame counter reservation exhausted")?;
    let aps = state
        .aps_frame_counter
        .checked_add(amount)
        .ok_or("APS frame counter reservation exhausted")?;
    state.network_key_tx_counter = nwk;
    state.aps_frame_counter = aps;
    Ok(())
}

async fn resume(
    server: &std::sync::Arc<ZigguratServer>,
    path: &Path,
    snapshot: proto::RouterSnapshot,
    model: &str,
) -> Result<(), BenchError> {
    let mut next_reservation = snapshot.clone();
    let amount = match snapshot.config.role {
        proto::NodeRole::Coordinator => COORDINATOR_LEASE,
        proto::NodeRole::Router => proto::ROUTER_COUNTER_RESERVATION,
    };
    advance_reservation(&mut next_reservation, amount)?;
    // An immediate second crash must also skip the outgoing APS sequence range.
    next_reservation.reserve_aps_sequence();
    write_snapshot(path, &next_reservation)?;
    if let Some(fabric) = &server.fabric {
        fabric.checkpoint(&next_reservation.config.state)?;
        if let Err(err) = fabric.discard_drafts() {
            tracing::warn!("Could not remove abandoned checkpoint drafts: {err}");
        }
    }

    server
        .handle_configure_with(snapshot.config.clone(), application(model))
        .await
        .map_err(|_| "configure failed")?;
    let stack = server.current_stack().ok_or("configured stack missing")?;
    if !proto::apply_router_snapshot(&*stack, &snapshot) {
        return Err("saved network state failed identity validation".into());
    }
    // No network startup before both allocators enforce the synced limits.
    enforce_reservation(&stack, &next_reservation.config.state)?;
    server
        .handle_start_network()
        .await
        .map_err(|_| "start_network failed")?;
    tracing::info!("{model}: restored state from {}", path.display());
    Ok(())
}

fn enforce_reservation(
    stack: &crate::Stack,
    state: &proto::NetworkState,
) -> Result<(), BenchError> {
    if !stack.commit_frame_counter_lease(state.network_key_tx_counter, state.aps_frame_counter) {
        return Err("security counter reservation regressed".into());
    }
    Ok(())
}

fn persist_router(
    stack: &std::sync::Arc<crate::Stack>,
    path: &Path,
    fabric: Option<&crate::fabric::Fabric>,
) -> Result<Option<Vec<u8>>, BenchError> {
    let mut snapshot =
        proto::router_snapshot(&**stack).ok_or("frame counter reservation exhausted")?;
    let bytes = if snapshot.config.role == proto::NodeRole::Coordinator {
        advance_reservation(
            &mut snapshot,
            COORDINATOR_LEASE - proto::ROUTER_COUNTER_RESERVATION,
        )?;
        let bytes = refresh_coordinator(path, &snapshot)?;
        if let Some(fabric) = fabric {
            fabric.checkpoint(&snapshot.config.state)?;
        }
        Some(bytes)
    } else {
        write_snapshot(path, &snapshot)?;
        None
    };
    enforce_reservation(stack, &snapshot.config.state)?;
    Ok(bytes)
}

// Only the live coordinator uses this path. The pre-transmit lease in
// resume() is always written and synced. Never mask a changing field.
fn refresh_coordinator(
    path: &Path,
    snapshot: &proto::RouterSnapshot,
) -> Result<Vec<u8>, BenchError> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
        return Err("coordinator snapshot must remain a private regular file".into());
    }
    let bytes = proto::encode_router_snapshot(snapshot).ok_or("network state too large")?;
    if metadata.len() != bytes.len() as u64 || std::fs::read(path)? != bytes {
        replace_snapshot(path, &bytes)?;
    }
    Ok(bytes)
}

/// Serialize the timer and final writer in the task that owns the PAN lock.
/// Installing both handlers before resume also covers a stop during startup.
pub async fn serve_fabric(
    server: std::sync::Arc<ZigguratServer>,
    config: &str,
    path: PathBuf,
    listen: &str,
) -> Result<(), BenchError> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let _owner = test_coordinator(&server, config, 25, None, Some(path.clone()))
        .await?
        .ok_or("missing Fabric owner")?;
    let stack = server.current_stack().ok_or("missing Fabric stack")?;
    let fabric = server.fabric.as_ref().ok_or("missing Fabric")?;
    let checkpoint = || -> Result<Vec<u8>, BenchError> {
        if !server
            .current_stack()
            .is_some_and(|s| std::sync::Arc::ptr_eq(&s, &stack))
        {
            return Err("managed stack replaced".into());
        }
        persist_router(&stack, &path, Some(fabric))?.ok_or("missing coordinator snapshot".into())
    };
    tracing::info!("Test network: coordinator is up");
    let result: Result<(), BenchError> = {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
        let listener = server.clone().run(listen);
        tokio::pin!(listener);
        loop {
            tokio::select! {
                Some(()) = terminate.recv() => break Ok(()),
                Some(()) = interrupt.recv() => break Ok(()),
                api = &mut listener => break api.map_err(Into::into),
                _ = tick.tick() => if let Err(err) = checkpoint() { break Err(err); },
            }
        }
    };
    // The listener is gone. Drain commands and inventory reloads from
    // detached tasks before stopping tracked Zigbee and ZLS2 writers.
    fabric.close_admission();
    stack.shutdown().await;
    stack.radio.replace_peers(Vec::new())?;
    result?;
    fabric.publish_final(&checkpoint()?)?;
    tracing::info!("Fabric final checkpoint durable");
    Ok(())
}

fn spawn_persistence(server: std::sync::Arc<ZigguratServer>, path: PathBuf, lock: Option<File>) {
    assert!(server.fabric.is_none());
    let expected = server.current_stack().expect("started stack");
    tokio::spawn(async move {
        let _lock = lock;
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            tick.tick().await;
            if !server
                .current_stack()
                .is_some_and(|s| std::sync::Arc::ptr_eq(&s, &expected))
            {
                tracing::error!("Managed stack was replaced, refusing to overwrite state");
                std::process::exit(1);
            }
            if let Err(err) = persist_router(&expected, &path, server.fabric.as_ref()) {
                tracing::error!("Network state persistence failed: {err}");
                std::process::exit(1);
            }
        }
    });
}

fn read_snapshot(
    path: &Path,
) -> Result<Option<proto::RouterSnapshot>, Box<dyn std::error::Error + Send + Sync>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let snapshot: proto::RouterSnapshot =
        proto::parse(&bytes).ok_or("malformed network state file")?;
    if !snapshot.supported()
        || proto::encode_router_snapshot(&snapshot).as_deref() != Some(bytes.as_slice())
    {
        return Err("unsupported or non-canonical network snapshot".into());
    }
    Ok(Some(snapshot))
}

fn write_snapshot(
    path: &Path,
    snapshot: &proto::RouterSnapshot,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let bytes = proto::encode_router_snapshot(snapshot).ok_or("network state too large")?;
    replace_snapshot(path, &bytes)
}

pub(crate) fn replace_snapshot(path: &Path, bytes: &[u8]) -> Result<(), BenchError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    // A restarted container can reuse the same PID while a previous
    // interrupted write is still present. Never consume or truncate it.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temp = path.with_added_extension(format!("tmp.{}.{stamp}", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temp, path)?;
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

async fn fetch_network_info(
    url: &str,
) -> Result<proto::NetworkInfoPayload, Box<dyn std::error::Error + Send + Sync>> {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await?;

    let command = proto::RequestCommand::GetNetworkInfo as u8;
    let request = proto::envelope(proto::FrameType::Request, command, REQUEST_ID);
    ws.send(Message::Binary(request.into())).await?;

    while let Some(message) = ws.next().await {
        let Message::Binary(data) = message? else {
            continue;
        };
        let Some((header, consumed)) = proto::Header::parse(&data) else {
            continue;
        };
        if header.frame_type != proto::FrameType::Response || header.command != command {
            continue; // the hello notification, other clients' traffic
        }
        let body = &data[consumed..];
        if body.first() != Some(&(proto::Status::Ok as u8)) {
            return Err(format!("coordinator refused get_network_info: {body:02X?}").into());
        }
        let info: proto::NetworkInfoPayload =
            proto::parse(&body[1..]).ok_or("malformed network info")?;
        if !info.started {
            return Err("coordinator network is not started".into());
        }
        let _ = ws.close(None).await;
        return Ok(info);
    }
    Err("coordinator closed the connection".into())
}

/// A stable address from the EUI64, outside the reserved 0x0000 and 0xFFF8.. ranges.
/// No conflict check: the stack's address conflict detection will report one.
fn derive_nwk(ieee: Eui64) -> Nwk {
    let mut hash: u32 = 2_166_136_261;
    for byte in ieee.0 {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    let nwk = ((hash ^ (hash >> 16)) as u16) % 0xFFF7 + 1;
    Nwk(nwk)
}

fn clock_counter() -> u32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Seconds since 2026-01-01, times 10: fits u32 for ~13 years
    (secs.saturating_sub(1_767_225_600) * 10) as u32
}

fn validate_coordinator(
    snapshot: &proto::RouterSnapshot,
    expected: &proto::NetworkState,
) -> Result<(), BenchError> {
    let config = &snapshot.config;
    let state = &config.state;
    if config.role != proto::NodeRole::Coordinator
        || config.depth != 0
        || !config.source_routing
        || state.nwk_address != Nwk(0)
        || state.ieee_address != expected.ieee_address
        || state.extended_pan_id != expected.extended_pan_id
        || state.pan_id != expected.pan_id
        || state.channel != expected.channel
        || state.tx_power != PHYSICAL_TEST_TX_POWER_DBM
        || state.network_key != expected.network_key
        || state.network_key_seq != expected.network_key_seq
        || state.tc_link_key != expected.tc_link_key
        || state.has_tclk_seed
    {
        return Err("coordinator snapshot mismatches the selected radio or private network".into());
    }
    Ok(())
}

fn coordinator_config(
    text: &str,
    ieee: Eui64,
    durable: bool,
) -> Result<proto::ConfigurePayload, BenchError> {
    use ziggurat_driver::ziggurat_ieee_802154::types::{Key, PanId};

    let get = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .ok_or_else(|| format!("test network missing {k}"))
    };
    if !durable && get("durable").is_ok() {
        return Err("provisioned test networks require --zloe-state".into());
    }
    let key = Key::try_from_hex(get("key")?).map_err(|_| "invalid private test network key")?;
    let configured_channel: u8 = get("channel")?.parse()?;
    if !(11..=26).contains(&configured_channel) || (durable && configured_channel != 25) {
        return Err("invalid test network channel".into());
    }
    Ok(proto::ConfigurePayload {
        role: proto::NodeRole::Coordinator,
        source_routing: true,
        depth: 0,
        state: proto::NetworkState {
            channel: configured_channel,
            nwk_update_id: 0,
            pan_id: PanId::try_from_hex(get("pan")?)?,
            extended_pan_id: Eui64::try_from_hex(get("epid")?)?,
            nwk_address: Nwk(0x0000),
            ieee_address: ieee,
            network_key: key,
            network_key_seq: 0,
            network_key_tx_counter: clock_counter(),
            tc_link_key: Key(*b"ZigBeeAlliance09"),
            has_tclk_seed: false,
            tclk_seed: Key([0; 16]),
            tclk_flavor: proto::TclkFlavorId::ZStack,
            tx_power: PHYSICAL_TEST_TX_POWER_DBM,
            aps_frame_counter: clock_counter(),
        },
    })
}

/// A durable coordinator requires both files from zloe-provision. Losing the
/// snapshot must never silently reset counters under the same network key.
pub async fn test_coordinator(
    server: &std::sync::Arc<ZigguratServer>,
    path: &str,
    channel: u8,
    permit_joins: Option<u8>,
    state_path: Option<PathBuf>,
) -> Result<Option<File>, BenchError> {
    if state_path.is_none() && !Path::new(path).try_exists()? {
        let mut random = [0u8; 26];
        File::open("/dev/urandom")?.read_exact(&mut random)?;
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let pan = u16::from_le_bytes([random[0], random[1]]) % 0xFFF0 + 1;
        let mut new = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        write!(
            new,
            "channel={channel}\npan={pan:04x}\nepid={}\nkey={}\n",
            hex(&random[2..10]),
            hex(&random[10..26])
        )?;
        new.sync_all()?;
        tracing::info!("Test network: created {path}");
    }

    let mut config_file = File::open(path)?;
    let saved = if let Some(snapshot_path) = state_path.as_deref() {
        config_file.try_lock()?;
        if let Some(fabric) = &server.fabric {
            fabric.invalidate_final()?;
        }
        for file in [Path::new(path), snapshot_path] {
            let metadata = std::fs::symlink_metadata(file)?;
            if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
                return Err("coordinator files must be private regular files".into());
            }
        }
        Some(read_snapshot(snapshot_path)?.ok_or("coordinator snapshot missing")?)
    } else {
        None
    };
    let mut text = String::new();
    config_file.read_to_string(&mut text)?;
    let mut payload = coordinator_config(&text, Eui64([0; 8]), saved.is_some())?;
    let ieee = if let Some(fabric) = &server.fabric {
        let snapshot = saved.as_ref().ok_or("missing Fabric snapshot")?;
        fabric.validate(&text, &snapshot.config.state)?;
        fabric.ieee
    } else {
        if text
            .lines()
            .any(|line| line.starts_with("coordinator_eui="))
        {
            return Err("software coordinator requires --fabric".into());
        }
        checked_rcp(server).await?.inner().hw_address().await?
    };
    payload.state.ieee_address = ieee;
    tracing::info!(
        "Test network: coordinator {ieee:?} channel {} tx_power={}dBm from {path}",
        payload.state.channel,
        payload.state.tx_power,
    );
    // No client answers ZDP here: ZBOSS joiners leave when the coordinator's
    // Node_Desc_req goes unanswered, so the stack serves an endpoint and answers
    if let (Some(snapshot), Some(state)) = (saved, state_path.as_deref()) {
        validate_coordinator(&snapshot, &payload.state)?;
        // Acquire all peer locks before spending a coordinator lease.
        if server.fabric.is_some() {
            server.phy().await?;
        }
        resume(server, state, snapshot, "Test coordinator").await?;
        if server.fabric.is_some() {
            return Ok(Some(config_file));
        }
        spawn_persistence(server.clone(), state.to_path_buf(), Some(config_file));
    } else {
        server
            .handle_configure_with(payload, application("Test coordinator"))
            .await
            .map_err(|_| "configure failed")?;
        server
            .handle_start_network()
            .await
            .map_err(|_| "start_network failed")?;
    }
    tracing::info!("Test network: coordinator is up");
    if let Some(duration) = permit_joins {
        let direct = state_path.is_none();
        server
            .current_stack()
            .ok_or("started test stack missing")?
            .permit_joins(u64::from(duration), direct);
        tracing::info!("Test network: permitting joins for {duration} seconds, direct={direct}");
    }
    Ok(None)
}

/// The endpoint a node without a client serves itself: Basic, for zigpy's interview
/// and ZHA's availability check, on a Home Automation range extender.
fn application(model: &str) -> Application {
    Application::new(vec![Endpoint {
        endpoint: 1,
        profile_id: 0x0104,
        device_id: 0x0008,
        device_version: 0,
        servers: vec![Box::new(Basic::new("Ziggurat", model))],
        client_clusters: Vec::new(),
    }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::Arc;
    use std::time::Duration;

    const NETWORK: &str =
        "channel=25\npan=1234\nepid=0011223344556677\nkey=000102030405060708090a0b0c0d0e0f\n";

    fn snapshot() -> proto::RouterSnapshot {
        proto::RouterSnapshot {
            version: proto::ROUTER_SNAPSHOT_VERSION,
            config: coordinator_config(NETWORK, Eui64([1; 8]), true).unwrap(),
            keys: vec![],
            children: vec![],
            addresses: vec![],
            routes: vec![],
            replay: vec![],
            aps_seq: None,
        }
    }

    #[test]
    fn durable_coordinator_cannot_fall_back_or_cross_networks() {
        let config = format!("durable=1\n{NETWORK}");
        let ieee = Eui64([1; 8]);
        assert!(coordinator_config(&config, ieee, false).is_err());
        assert!(coordinator_config(NETWORK, ieee, false).is_ok());
        assert!(
            coordinator_config(&config.replace("channel=25", "channel=11"), ieee, true).is_err()
        );
        assert!(coordinator_config("key=0", ieee, true).is_err());
        let expected = coordinator_config(&config, ieee, true).unwrap().state;
        let mut saved = snapshot();
        validate_coordinator(&saved, &expected).unwrap();
        saved.config.role = proto::NodeRole::Router;
        assert!(validate_coordinator(&saved, &expected).is_err());
        saved.config.role = proto::NodeRole::Coordinator;
        for change in [
            (|s: &mut proto::NetworkState| s.ieee_address.0[0] ^= 1)
                as fn(&mut proto::NetworkState),
            |s| s.extended_pan_id.0[0] ^= 1,
            |s| s.channel = 11,
            |s| s.network_key.0[0] ^= 1,
            |s| s.tx_power = 0,
        ] {
            let mut wrong = saved.clone();
            change(&mut wrong.config.state);
            assert!(validate_coordinator(&wrong, &expected).is_err());
        }
    }

    #[test]
    fn managed_restart_accepts_only_forward_snapshots_and_complete_floors() {
        use clap::Parser;
        let dir = std::env::temp_dir().join(format!("zloe-floor-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("coordinator.snapshot");
        let floor = dir.join("coordinator.floor");
        let config = format!("durable=1\n{NETWORK}coordinator_eui=0101010101010101\n");
        replace_snapshot(&dir.join("coordinator.conf"), config.as_bytes()).unwrap();
        replace_snapshot(&floor, b"0101010101010101 0 0\n").unwrap();
        let mut saved = snapshot();
        saved.config.state.network_key_tx_counter = 0;
        saved.config.state.aps_frame_counter = 0;
        write_snapshot(&path, &saved).unwrap();
        let start = || {
            let mut args = crate::Args::try_parse_from([
                "ziggurat",
                "--fabric",
                dir.to_str().unwrap(),
                "--coordinator-eui",
                "0101010101010101",
                "--zloe-security",
                "psk",
                "--zloe-port",
                "19790",
                "--listen",
                "127.0.0.1:9999",
            ])
            .unwrap();
            crate::fabric::Fabric::from_args(&mut args)
                .unwrap()
                .unwrap()
        };
        let first = start();
        first.validate(&config, &saved.config.state).unwrap();
        // A partial temp left by an earlier process with the same PID must
        // neither block restart nor replace the authoritative snapshot.
        let tmp = path.with_added_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, [0]).unwrap();
        advance_reservation(&mut saved, COORDINATOR_LEASE).unwrap();
        write_snapshot(&path, &saved).unwrap();
        assert_eq!(fs::read(&tmp).unwrap(), [0]);
        drop(first); // interruption between snapshot and floor
        let restarted = start();
        let mut recovered = read_snapshot(&path).unwrap().unwrap();
        restarted
            .validate(&config, &recovered.config.state)
            .unwrap();
        advance_reservation(&mut recovered, COORDINATOR_LEASE).unwrap();
        write_snapshot(&path, &recovered).unwrap();
        let state = &recovered.config.state;
        restarted.checkpoint(state).unwrap();
        let draft = path.with_added_extension("tmp.42.1797250000000000000");
        replace_snapshot(&draft, &[0]).unwrap();
        let pending = dir.join("linux.state.next");
        replace_snapshot(&pending, &[0]).unwrap();
        let linked = floor.with_added_extension("tmp.43.1797250000000000001");
        std::os::unix::fs::symlink(&pending, &linked).unwrap();
        restarted.discard_drafts().unwrap();
        assert!(!draft.exists());
        assert!(linked.is_symlink() && pending.exists() && tmp.exists());
        let good = fs::read(&floor).unwrap();
        for aps in [true, false] {
            let mut stale = state.clone();
            if aps {
                stale.aps_frame_counter -= 1;
            } else {
                stale.network_key_tx_counter -= 1;
            }
            assert!(restarted.validate(&config, &stale).is_err());
            assert!(restarted.checkpoint(&stale).is_err());
            assert_eq!(fs::read(&floor).unwrap(), good);
        }
        for cut in 0..good.len() {
            fs::write(&floor, &good[..cut]).unwrap();
            assert!(restarted.validate(&config, state).is_err());
            assert!(restarted.checkpoint(state).is_err());
            assert_eq!(fs::read(&floor).unwrap(), &good[..cut]);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn idle_refresh_skips_only_identical_private_snapshots() {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("zloe-idle-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("coordinator.snapshot");
        let mut saved = snapshot();
        saved.replay.push(proto::NwkReplayEntry {
            sender: Eui64([7; 8]),
            frame_counter: 1,
        });
        assert!(refresh_coordinator(&path, &saved).is_err());
        write_snapshot(&path, &saved).unwrap();
        let inode = || fs::metadata(&path).unwrap().ino();
        let original = inode();
        refresh_coordinator(&path, &saved).unwrap();
        assert_eq!(inode(), original);
        for change in [
            (|s: &mut proto::RouterSnapshot| s.config.state.network_key_tx_counter += 1)
                as fn(&mut proto::RouterSnapshot),
            |s| s.config.state.aps_frame_counter += 1,
            |s| s.replay[0].frame_counter += 1,
            |s| s.config.state.network_key.0[0] ^= 1,
        ] {
            let before = inode();
            change(&mut saved);
            refresh_coordinator(&path, &saved).unwrap();
            assert_ne!(inode(), before);
            assert!(fs::read(&path).unwrap() == proto::encode_router_snapshot(&saved).unwrap());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(refresh_coordinator(&path, &saved).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn snapshot_roundtrip_preserves_replay_and_reservations_beyond_one_control_frame() {
        let dir = std::env::temp_dir().join(format!("zloe-resume-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("coordinator.snapshot");
        let mut saved = snapshot();
        saved.config.state.network_key_tx_counter = 42;
        saved.config.state.aps_frame_counter = 100;
        for i in 1..=48u8 {
            saved.replay.push(proto::NwkReplayEntry {
                sender: Eui64([i; 8]),
                frame_counter: i as u32,
            });
        }
        for boot in 1..=2 {
            advance_reservation(&mut saved, COORDINATOR_LEASE).unwrap();
            write_snapshot(&path, &saved).unwrap();
            let metadata = fs::metadata(&path).unwrap();
            assert!(metadata.len() > proto::MAX_FRAME as u64);
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
            saved = read_snapshot(&path).unwrap().unwrap();
            assert_eq!(saved.replay[47].frame_counter, 48);
            assert_eq!(
                saved.config.state.network_key_tx_counter,
                42 + boot * COORDINATOR_LEASE
            );
            assert_eq!(
                saved.config.state.aps_frame_counter,
                100 + boot * COORDINATOR_LEASE
            );
        }
        let prior = saved.config.state.network_key_tx_counter;
        saved.config.state.aps_frame_counter = u32::MAX;
        assert!(advance_reservation(&mut saved, COORDINATOR_LEASE).is_err());
        assert_eq!(saved.config.state.network_key_tx_counter, prior);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[0])
            .unwrap();
        assert!(read_snapshot(&path).is_err());
        fs::write(&path, [0]).unwrap();
        assert!(read_snapshot(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    async fn managed_fixture() -> ZigguratServer {
        use crate::{
            DenyList, FlowControlMode, SerialConfig, SpinelPhy, Stack, TokioSpawner, Tunables,
            ZloeConfig, ZloePhy,
        };
        use std::sync::atomic::Ordering;

        // No radio, state file or network startup. Local ZDO requests are
        // handled by the stack's normal self-delivery path.
        let radio = ZloeConfig {
            port: 0,
            static_peers: vec![],
            mdns: false,
            interface: None,
            prefer_ipv4: true,
            mcast_port: 0,
            mcast_block_file: None,
            ipv4_only: true,
            quic: None,
            psk_state: None,
            deny: DenyList::default(),
            backbone_link_cost: 1,
        };
        let phy = ZloePhy::new(SpinelPhy::diagnostics_only(), radio.clone())
            .await
            .unwrap();
        let serial = SerialConfig {
            device: String::new(),
            baudrate: 115200,
            flow_control: FlowControlMode::Hardware,
            reconnect_timeout: Duration::ZERO,
            reconnect_on_unresponsive: false,
        };
        let mut server = ZigguratServer::new(serial, radio);
        assert!(matches!(
            server.handle_managed_info(),
            Err(proto::Error::Status(proto::Status::InvalidRequest))
        ));
        server.trel.psk_state = Some("unused".into());
        assert!(matches!(
            server.handle_managed_info(),
            Err(proto::Error::Status(proto::Status::NotConfigured))
        ));
        let config =
            coordinator_config(NETWORK, Eui64::from_hex("1020304050607080"), true).unwrap();
        let stack = Stack::new(
            Arc::new(phy),
            proto::network_config(&config),
            application("Test coordinator"),
            Tunables::default(),
            TokioSpawner::default(),
        );
        *server.stack.lock().unwrap() = Some(stack.clone());
        assert!(matches!(
            server.handle_managed_info(),
            Err(proto::Error::Status(proto::Status::NotStarted))
        ));
        stack.set_nwk_update_id(0x42);
        server.forward_stack_notifications(stack);
        server.started.store(true, Ordering::SeqCst);
        server
    }

    #[tokio::test]
    async fn only_synced_coordinator_reservations_extend_both_allocators() {
        let server = managed_fixture().await;
        let stack = server.current_stack().unwrap();
        let dir = std::env::temp_dir().join(format!("zloe-sync-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("coordinator.snapshot");
        write_snapshot(&path, &proto::router_snapshot(&*stack).unwrap()).unwrap();
        persist_router(&stack, &path, None).unwrap();
        let synced = read_snapshot(&path).unwrap().unwrap().config.state;
        let nwk = synced.network_key_tx_counter;
        let aps = synced.aps_frame_counter;
        assert!(!stack.commit_frame_counter_lease(nwk - 1, aps));
        assert!(!stack.commit_frame_counter_lease(nwk, aps - 1));

        stack.next_nwk_frame_counter();
        // A failed write must leave the previous pair armed.
        assert!(persist_router(&stack, &dir.join("missing"), None).is_err());
        assert!(stack.commit_frame_counter_lease(nwk, aps));
        persist_router(&stack, &path, None).unwrap();
        assert!(!stack.commit_frame_counter_lease(nwk, aps));
        assert!(stack.commit_frame_counter_lease(nwk + 1, aps));
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn managed_attach_exposes_only_live_public_state() {
        use crate::{WebSocketStream, ZigbeeNotification};
        use tokio_tungstenite::tungstenite::protocol::Role;
        let server = Arc::new(managed_fixture().await);
        let stack = server.current_stack().unwrap();
        let (a, b) = tokio::io::duplex(4096);
        let stream = WebSocketStream::from_raw_socket(a, Role::Server, None).await;
        let mut client = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
        let worker = server.clone();
        let task = tokio::spawn(async move {
            worker.handle_connection(stream, "memory").await.unwrap();
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            assert_eq!(
                client.next().await.unwrap().unwrap().into_data()[..],
                [0, 3, 0, 2, 1]
            );
            for (request, expected) in [
                (
                    &[0x7e, 0xfc, 0xff][..],
                    &[
                        0x7e, 0xfd, 0xff, 0, 1, 25, 0x34, 0x12, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22,
                        0x11, 0, 0x42, 0x80, 0x70, 0x60, 0x50, 0x40, 0x30, 0x20, 0x10,
                    ][..],
                ),
                (&[0x7e, 4, 0, 0], &[0x7e, 5, 0, 1]),
                (&[0x20, 4, 0], &[0x20, 5, 0, 3]),
                (&[0x21, 4, 0], &[0x21, 5, 0, 3]),
                (&[0x03, 4, 0], &[0x03, 5, 0, 3]),
                (&[0x34, 4, 0, 60, 0, 1], &[0x34, 5, 0, 3]),
            ] {
                client
                    .send(Message::Binary(request.to_vec().into()))
                    .await
                    .unwrap();
                let reply = client.next().await.unwrap().unwrap().into_data();
                assert_eq!(reply.as_ref(), expected);
            }

            // The following non-secret event establishes a positive boundary.
            server
                .notification_tx
                .send(ZigbeeNotification::LinkKeyUpdate {
                    ieee: stack.state.ieee_address,
                    key: stack.config.tc_link_key.clone(),
                })
                .unwrap();
            server
                .notification_tx
                .send(ZigbeeNotification::FrameCounterUpdate { frame_counter: 50 })
                .unwrap();
            let event = client.next().await.unwrap().unwrap().into_data();
            assert_eq!(event[..], [0x30, 3, 0, 50, 0, 0, 0]);
            client.close(None).await.unwrap();
            task.await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires PHASE3_NODE and PHASE3_CLIENT"]
    async fn managed_node_client() {
        use std::process::Command;
        use std::time::Instant;

        let mut child = Command::new(std::env::var_os("PHASE3_NODE").expect("PHASE3_NODE"));
        child.arg(std::env::var_os("PHASE3_CLIENT").expect("PHASE3_CLIENT"));

        let server = Arc::new(managed_fixture().await);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut child = child
            .env("ZIGGURAT_EXPECTED_IEEE", "0x1020304050607080")
            .env("ZIGGURAT_URL", format!("ws://{addr}"))
            .env("ZIGGURAT_PAN_ID", "4660")
            .env("ZIGGURAT_EXT_PAN_ID", "7766554433221100")
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(40);
        let mut connected = false;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(connected && status.success(), "client failed: {status}");
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("client timed out");
            }
            if let Ok(Ok((stream, peer))) =
                tokio::time::timeout(Duration::from_millis(50), listener.accept()).await
            {
                connected = true;
                server.spawn_connection(stream, peer.to_string());
            }
        }
        server.teardown_stack().await;
    }
}
