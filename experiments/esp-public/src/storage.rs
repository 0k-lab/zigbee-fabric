//! Single enrolled router. NVS owns the CRC and alternating generations.
//! Keep the sender directory in the snapshot, and each advancing NWK
//! receive counter in a scalar so each packet costs one NVS entry.
use crate::{guard, ingress, platform, recovery, router_rows::Restored, row_codec};
use alloc::{collections::BTreeMap, vec, vec::Vec};
use fabric_wire::MAX_SNAPSHOT;
use ziggurat_driver::sync::Mutex;
use ziggurat_driver::zigbee_stack::{
    Nvram, NwkDeviceType, Persisted as Row, PersistedKey, WELL_KNOWN_LINK_KEY,
};
use ziggurat_ieee_802154::types::Eui64;

const MAGIC: &[u8] = b"FAP\x01";
const INVALID: &str = "invalid_snapshot";
const FAILED: &str = "reservation_failed";
type Result<T> = core::result::Result<T, &'static str>;

// OT serializes stack callbacks and datagrams. No critical section or
// interrupt masking may span a flash operation.
static ACTIVE: Mutex<Option<Restored>> = Mutex::new(None);
pub(crate) struct Storage(());

unsafe extern "C" {
    fn fabric_replay_read(sender: *const u8, value: *mut u32, found: *mut bool) -> bool;
    fn fabric_replay_write(sender: *const u8, value: u32) -> bool;
}

fn floor(id: Eui64) -> Result<Option<u32>> {
    let (mut n, mut present) = (0, false);
    // SAFETY: C synchronously reads the eight bytes and sets both outputs.
    if !unsafe { fabric_replay_read(id.0.as_ptr(), &mut n, &mut present) } {
        return Err(FAILED);
    }
    Ok(present.then_some(n))
}

fn advance(id: Eui64, n: u32) -> Result<()> {
    if n == u32::MAX || !unsafe { fabric_replay_write(id.0.as_ptr(), n) } {
        return Err(FAILED);
    }
    Ok(())
}

fn limits(rows: &[Row]) -> Result<(u32, u32)> {
    let (mut nwk, mut aps) = (None, None);
    for row in rows {
        match row {
            Row::NwkFrameCounter(n) => nwk = Some(*n),
            Row::ApsFrameCounter(n) => aps = Some(*n),
            _ => {}
        }
    }
    Ok((nwk.ok_or(INVALID)?, aps.ok_or(INVALID)?))
}

fn validate(rows: &[Row], radio: Eui64, tc: Eui64, epan: Eui64) -> Result<()> {
    let valid = |id: Eui64| id.0 != [0; 8] && id.0 != [255; 8];
    if !valid(radio) || !valid(tc) || !valid(epan) || radio == tc || !Row::hold_network(rows) {
        return Err(INVALID);
    }
    for row in rows {
        let ok = match row {
            Row::DeviceType(t) => *t == NwkDeviceType::Router,
            Row::Depth(n) => *n == 1,
            Row::PanId(p) => p.0 != 0xffff,
            Row::IeeeAddress(id) => *id == radio,
            Row::TrustCenterAddress(id) => *id == tc,
            Row::ExtendedPanId(id) => *id == epan,
            Row::NwkAddress(n) => (1..0xfff8).contains(&n.0),
            Row::NetworkKey { key, .. } => key.0 != [0; 16] && *key != WELL_KNOWN_LINK_KEY,
            Row::TcLinkKey(k) => k.0 != [0; 16],
            Row::Channel(ch) => (11..=26).contains(ch),
            Row::TxPower(dbm) => *dbm == -10,
            Row::Concentrator(on) => !on,
            Row::TclkSeed(_) => false,
            Row::LinkKey {
                ieee,
                key,
                rx_counter,
            } => valid(*ieee) && *ieee != radio && key.0 != [0; 16] && *rx_counter != u32::MAX,
            _ => true,
        };
        if !ok {
            return Err(INVALID);
        }
    }
    let (nwk, aps) = limits(rows)?;
    recovery::check(nwk, aps, 4096).map_err(|e| e.to_str().unwrap_or(INVALID))
}

fn encode(state: &Restored) -> Result<Vec<u8>> {
    let mut bytes = MAGIC.to_vec();
    let count = u16::try_from(state.replay.len()).map_err(|_| INVALID)?;
    bytes.extend(count.to_le_bytes());
    for (id, n) in &state.replay {
        bytes.extend(id.0);
        bytes.extend(n.to_le_bytes());
    }
    row_codec::append(&mut bytes, &state.rows).ok_or(INVALID)?;
    if bytes.len() > MAX_SNAPSHOT {
        return Err(INVALID);
    }
    Ok(bytes)
}

fn save(state: &Restored) -> Result<()> {
    let bytes = encode(state)?;
    if !unsafe { platform::ziggurat_platform_state_write(bytes.as_ptr(), bytes.len()) } {
        return Err(FAILED);
    }
    Ok(())
}

fn restore(bytes: &[u8], radio: Eui64, tc: Eui64, epan: Eui64) -> Result<Restored> {
    if bytes.len() > MAX_SNAPSHOT {
        return Err(INVALID);
    }
    if bytes.first() == Some(&fabric_wire::ROUTER_SNAPSHOT_VERSION) {
        let mut state = crate::import_v1(bytes, radio, tc).map_err(|_| INVALID)?;
        validate(&state.rows, radio, tc, epan)?;
        // Interrupted imports may leave ahead-of-snapshot counters. No
        // packet may leave until the new format is durably published.
        encode(&state)?;
        for (&sender, n) in &mut state.replay {
            match floor(sender)? {
                Some(u32::MAX) => return Err(INVALID),
                Some(saved) if saved >= *n => *n = saved,
                _ => advance(sender, *n)?,
            }
        }
        save(&state)?;
        return Ok(state);
    }
    let (count, mut body) = bytes
        .strip_prefix(MAGIC)
        .and_then(|s| s.split_first_chunk::<2>())
        .ok_or(INVALID)?;
    let mut replay = BTreeMap::new();
    for _ in 0..u16::from_le_bytes(*count) {
        let (id, rest) = body.split_first_chunk::<8>().ok_or(INVALID)?;
        let (min, rest) = rest.split_first_chunk::<4>().ok_or(INVALID)?;
        body = rest;
        let id = Eui64(*id);
        let n = floor(id)?.ok_or(INVALID)?;
        if id == radio
            || n == u32::MAX
            || n < u32::from_le_bytes(*min)
            || replay.insert(id, n).is_some()
        {
            return Err(INVALID);
        }
    }
    let rows = row_codec::decode(body).ok_or(INVALID)?;
    validate(&rows, radio, tc, epan)?;
    Ok(Restored { rows, replay })
}

// The standard provisioner sends a Configure payload, never a saved
// snapshot. Accept only a canonical, unused router for this radio and peer.
pub(crate) fn prepare(payload: &[u8], radio: Eui64, tc: Eui64, epan: Eui64) -> Result<Restored> {
    let config: fabric_wire::ConfigurePayload = fabric_wire::parse(payload).ok_or(INVALID)?;
    let s = &config.state;
    let mut canonical = Vec::new();
    if !fabric_wire::append(&mut canonical, &config)
        || canonical != payload
        || s.channel != 25
        || !(1..=0xfff0).contains(&s.pan_id.0)
        || s.network_key_tx_counter != 0
        || s.aps_frame_counter != 0
        || s.network_key_seq != 0
        || s.tc_link_key != WELL_KNOWN_LINK_KEY
        || s.tclk_flavor != fabric_wire::TclkFlavorId::ZStack
    {
        return Err(INVALID);
    }
    let snapshot = fabric_wire::RouterSnapshot {
        version: fabric_wire::ROUTER_SNAPSHOT_VERSION,
        config,
        keys: vec![],
        children: vec![],
        addresses: vec![],
        routes: vec![],
        replay: vec![],
        aps_seq: None,
    };
    let state = crate::router_rows::restore(&snapshot, tc).map_err(|_| INVALID)?;
    validate(&state.rows, radio, tc, epan)?;
    Ok(state)
}

pub(crate) fn initialize(state: &Restored) -> Result<()> {
    unsafe extern "C" {
        fn fabric_setup_consume() -> bool;
    }
    if !unsafe { fabric_setup_consume() } {
        return Err(FAILED);
    }
    save(state)
}

#[cfg(target_os = "none")]
pub(crate) fn open() -> Result<Storage> {
    use crate::{link_ops::LINK_OPS, zloe};
    use ziggurat_phy_otlink::LinkOps;
    let mut active = ACTIVE.lock();
    if active.is_some() {
        return Err(INVALID);
    }
    let (tc, epan) = zloe::coordinator().ok_or(INVALID)?;
    let len = unsafe { platform::ziggurat_platform_state_read(core::ptr::null_mut(), 0) };
    if !(1..=MAX_SNAPSHOT).contains(&len) {
        return Err(INVALID);
    }
    let mut bytes = vec![0u8; len];
    if unsafe { platform::ziggurat_platform_state_read(bytes.as_mut_ptr(), len) } != len {
        return Err(INVALID);
    }
    let state = restore(&bytes, LINK_OPS.hw_eui64(), tc, epan)?;
    let (nwk, aps) = limits(&state.rows)?;
    guard::install(&state.rows)?;
    recovery::record(nwk, aps);
    zloe::set_network(epan);
    *active = Some(state);
    Ok(Storage(()))
}

// Nvram and RX have no recoverable error channel. Never acknowledge an
// ambiguous commit. Release the crypto guard before the platform panic.
fn durable<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|_| {
        guard::close();
        panic!("AP persistence failed")
    })
}

fn accept(state: &mut Restored, psdu: &[u8]) -> Result<bool> {
    use ingress::Frame;
    let (sender, counter) = match ingress::check(psdu, &state.rows, |_| {}).ok_or(INVALID)? {
        Frame::Pass => return Ok(true),
        Frame::Drop => return Ok(false),
        Frame::Authenticated {
            sender,
            counter,
            // This AP cannot change its network key in place.
            key: _key,
        } => (sender, counter),
    };
    let known = state.replay.get(&sender).copied();
    let prev = match known {
        Some(n) => Some(n),
        None => floor(sender)?,
    };
    if prev.is_some_and(|n| counter <= n) {
        return Ok(false);
    }
    advance(sender, counter)?;
    state.replay.insert(sender, counter);
    if known.is_none() {
        save(state)?;
    }
    Ok(true)
}

#[cfg(target_os = "none")]
pub(crate) fn close() {
    guard::close();
    *ACTIVE.lock() = None;
}

pub(crate) fn receive(psdu: &[u8]) -> bool {
    let mut active = ACTIVE.lock();
    active
        .as_mut()
        .is_some_and(|state| durable(accept(state, psdu)))
}

fn update(state: &mut Restored, row: Row) -> Result<()> {
    let current = state.rows.iter_mut().find(|r| r.key() == row.key());
    match (&row, current.as_deref()) {
        (Row::NwkFrameCounter(n), Some(Row::NwkFrameCounter(old)))
        | (Row::ApsFrameCounter(n), Some(Row::ApsFrameCounter(old)))
            if n >= old => {}
        (
            Row::LinkKey {
                key, rx_counter, ..
            },
            Some(Row::LinkKey {
                key: old,
                rx_counter: prev,
                ..
            }),
        ) if key == old && rx_counter < prev => return Err(INVALID),
        (
            Row::LinkKey { .. }
            | Row::Child { .. }
            | Row::Address { .. }
            | Row::Route { .. }
            | Row::SourceRoute { .. }
            | Row::NetworkManager(_)
            | Row::ChannelMask(_)
            | Row::UpdateId(_),
            _,
        ) => {}
        // Fixed PAN and key. No provisioning, role switch or rotation here.
        _ => return Err(INVALID),
    }
    if let Some(old) = current {
        *old = row;
    } else {
        state.rows.push(row);
    }
    save(state)
}

impl Nvram for Storage {
    async fn commit(&mut self, row: Row) {
        let mut owner = ACTIVE.lock();
        let state = owner.as_mut().expect("AP unavailable");
        durable(update(state, row.clone()));
        guard::committed(&row);
        let (nwk, aps) = durable(limits(&state.rows));
        recovery::record(nwk, aps);
    }

    async fn write(&mut self, row: Row) {
        self.commit(row).await;
    }

    async fn load(&mut self) -> Vec<Row> {
        let mut owner = ACTIVE.lock();
        let state = owner.as_mut().expect("AP unavailable");
        let rows = state.rows.clone();
        state.rows.retain(|r| !matches!(r, Row::Route { .. }));
        if state.rows.len() != rows.len() {
            durable(save(state));
        }
        rows
    }

    async fn erase(&mut self, key: PersistedKey) {
        let mut owner = ACTIVE.lock();
        let state = owner.as_mut().expect("AP unavailable");
        let count = state.rows.len();
        state.rows.retain(|r| r.key() != key);
        if count != state.rows.len() {
            if !Row::hold_network(&state.rows) {
                durable::<()>(Err(INVALID));
            }
            durable(save(state));
        }
    }

    async fn erase_network(&mut self) {
        // A remote leave must survive reset. Keep only the NWK floor.
        // A record without an enrolled network cannot authorize startup.
        retire(false);
    }

    async fn erase_all(&mut self) {
        retire(true);
    }
}

fn retire(all: bool) {
    guard::close();
    let mut active = ACTIVE.lock();
    let mut state = active.take().expect("AP unavailable");
    state
        .rows
        .retain(|r| !all && matches!(r, Row::NwkFrameCounter(_)));
    state.replay.clear();
    durable(save(&state));
}

#[cfg(test)]
mod tests;
