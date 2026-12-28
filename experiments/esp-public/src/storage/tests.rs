//! Emulate the synchronous C persistence boundary, including lost commits.
use super::*;
use core::cell::RefCell;
use ziggurat_driver::ziggurat_zigbee::nwk::frame::{EncryptedNwkFrame, Nsdu, NwkFrame, NwkPayload};
use ziggurat_ieee_802154::types::{Key, Nwk};

const TC: Eui64 = Eui64([1; 8]);
const RADIO: Eui64 = Eui64([2; 8]);
const EPAN: Eui64 = Eui64([0xaa; 8]);

#[derive(Default)]
struct Flash {
    blob: Vec<u8>,
    writes: usize,
    replay: BTreeMap<Eui64, u32>,
    fail_blob: bool,
    consumed: bool,
    fail_read: bool,
    fail_write: bool,
}

std::thread_local! { static NVS: RefCell<Flash> = RefCell::default(); }

#[unsafe(no_mangle)]
unsafe extern "C" fn fabric_replay_read(id: *const u8, out: *mut u32, found: *mut bool) -> bool {
    NVS.with_borrow(|s| {
        let n = s.replay.get(&Eui64(unsafe { *id.cast() }));
        unsafe {
            *found = n.is_some();
            *out = n.copied().unwrap_or(0);
        }
        !s.fail_read
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn fabric_replay_write(id: *const u8, n: u32) -> bool {
    NVS.with_borrow_mut(|s| {
        if s.fail_write {
            return false;
        }
        s.replay.insert(Eui64(unsafe { *id.cast() }), n);
        true
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ziggurat_platform_state_write(bytes: *const u8, len: usize) -> bool {
    NVS.with_borrow_mut(|s| {
        if s.fail_blob {
            return false;
        }
        s.blob = unsafe { core::slice::from_raw_parts(bytes, len) }.to_vec();
        s.writes += 1;
        true
    })
}

#[unsafe(no_mangle)]
extern "C" fn fabric_setup_consume() -> bool {
    NVS.with_borrow_mut(|s| !core::mem::replace(&mut s.consumed, true))
}

fn fresh(config: &fabric_wire::ConfigurePayload) -> Result<Restored> {
    let mut payload = Vec::new();
    assert!(fabric_wire::append(&mut payload, config));
    prepare(&payload, RADIO, TC, EPAN)
}

#[test]
fn first_boot_rejects_wrong_radio_network_and_counter_history() {
    let original = crate::router_rows::fixture().config;
    let bad: &[fn(&mut fabric_wire::ConfigurePayload)] = &[
        |c| c.role = fabric_wire::NodeRole::Coordinator,
        |c| c.state.ieee_address = TC,
        |c| c.state.extended_pan_id = TC,
        |c| c.state.nwk_address = Nwk(0),
        |c| c.state.channel = 20,
        |c| c.state.network_key_seq = 1,
        |c| c.state.network_key_tx_counter = 1,
        |c| c.state.aps_frame_counter = 1,
        |c| c.state.tc_link_key = Key([3; 16]),
        |c| c.state.network_key = Key([0; 16]),
        |c| c.state.tx_power = 0,
    ];
    for change in bad {
        let mut config = original.clone();
        change(&mut config);
        assert!(fresh(&config).is_err());
    }
    let state = fresh(&original).unwrap();
    assert!(blob().is_empty());
    initialize(&state).unwrap();
    assert!(blob().starts_with(MAGIC));
    assert_eq!(limits(&reload().unwrap().rows), Ok((0, 0)));
    assert!(initialize(&state).is_err());
    assert_eq!(NVS.with_borrow(|s| s.writes), 1);
}

#[test]
fn uncertain_first_commit_cannot_be_retried() {
    let state = fresh(&crate::router_rows::fixture().config).unwrap();
    NVS.with_borrow_mut(|s| s.fail_blob = true);
    assert!(initialize(&state).is_err());
    NVS.with_borrow_mut(|s| s.fail_blob = false);
    assert!(initialize(&state).is_err());
    assert!(blob().is_empty());
}

fn pilot() -> Vec<u8> {
    let mut s = crate::router_rows::fixture();
    s.config.state.network_key_tx_counter = 8000;
    s.config.state.aps_frame_counter = 5000;
    s.replay.push(fabric_wire::NwkReplayEntry {
        sender: TC,
        frame_counter: 41,
    });
    fabric_wire::encode_router_snapshot(&s).unwrap()
}

fn blob() -> Vec<u8> {
    NVS.with_borrow(|s| s.blob.clone())
}

fn reload() -> Result<Restored> {
    restore(&blob(), RADIO, TC, EPAN)
}

fn secured(sender: u8, counter: u32) -> Vec<u8> {
    let mut mac = vec![0x41, 0x88, 1, 0x34, 0x12, 2, 0, sender, 0];
    let mut nwk = vec![8, 2, 0, 0, sender, 0, 15, 4, 0x28];
    nwk.extend(counter.to_le_bytes());
    nwk.extend([sender; 8]);
    nwk.push(0);
    let header = EncryptedNwkFrame::from_bytes(&nwk).unwrap();
    let data = NwkFrame {
        nwk_header: header.nwk_header,
        aux_header: header.aux_header,
        payload: NwkPayload::Opaque(Nsdu::from_slice(&[1, 2, 3]).unwrap()),
    };
    mac.extend_from_slice(&data.encrypt(&Key([0x55; 16])));
    mac
}

#[test]
fn transfer_only_after_binding_and_durable_journal() {
    let bytes = pilot();
    for (radio, tc, epan) in [(TC, TC, EPAN), (RADIO, RADIO, EPAN), (RADIO, TC, TC)] {
        assert!(restore(&bytes, radio, tc, epan).is_err());
    }
    NVS.with_borrow_mut(|s| {
        assert!(s.replay.is_empty());
        s.fail_write = true;
    });
    assert!(restore(&bytes, RADIO, TC, EPAN).is_err());
    assert!(blob().is_empty());
    NVS.with_borrow_mut(|s| {
        s.fail_write = false;
        s.fail_blob = true;
    });
    assert!(restore(&bytes, RADIO, TC, EPAN).is_err());
    assert!(blob().is_empty());
    assert_eq!(floor(TC), Ok(Some(41)));
    NVS.with_borrow_mut(|s| {
        s.fail_blob = false;
        s.replay.insert(TC, 47);
    });
    let mut state = restore(&bytes, RADIO, TC, EPAN).unwrap();
    assert_eq!(state.replay[&TC], 47);
    assert!(blob().starts_with(MAGIC));
    assert!(
        !fabric_wire::parse::<fabric_wire::RouterSnapshot>(&blob()).is_some_and(|s| s.supported())
    );
    assert!(restore(&blob(), RADIO, Eui64([3; 8]), EPAN).is_err());
    assert!(restore(&blob(), TC, RADIO, EPAN).is_err());
    assert!(restore(&blob(), RADIO, TC, TC).is_err());
    assert!(update(
        &mut state,
        Row::NetworkKey {
            key: Key([1; 16]),
            seq: 1
        }
    )
    .is_err());
    assert!(update(&mut state, Row::NwkFrameCounter(7999)).is_err());
    assert!(update(&mut state, Row::ApsFrameCounter(4999)).is_err());
    update(&mut state, Row::NwkFrameCounter(12096)).unwrap();
    update(&mut state, Row::ApsFrameCounter(9096)).unwrap();
    update(
        &mut state,
        Row::Child {
            ieee: Eui64([5; 8]),
            nwk: Nwk(5),
            device_type: NwkDeviceType::EndDevice,
            rx_on_when_idle: false,
            timeout: Some(core::time::Duration::from_secs(600)),
        },
    )
    .unwrap();
    let saved = reload().unwrap();
    assert_eq!(limits(&saved.rows), Ok((12096, 9096)));
    assert!(saved.rows.iter().any(
        |r| matches!(r,Row::Child {timeout:Some(t),rx_on_when_idle:false,..} if t.as_secs()==600)
    ));
    NVS.with_borrow_mut(|s| s.fail_blob = true);
    assert!(update(&mut state, Row::NwkFrameCounter(16192)).is_err());
    assert_eq!(limits(&reload().unwrap().rows), Ok((12096, 9096)));
}

#[test]
fn secured_ingress_commits_once_before_delivery() {
    let mut state = restore(&pilot(), RADIO, TC, EPAN).unwrap();
    assert_eq!(accept(&mut state, &secured(1, 41)), Ok(false));
    let mut bad = secured(1, 50);
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(accept(&mut state, &bad), Ok(false));
    assert_eq!(accept(&mut state, &secured(1, 42)), Ok(true));
    let mut state = reload().unwrap();
    assert_eq!(accept(&mut state, &secured(1, 42)), Ok(false));
    assert_eq!(accept(&mut state, &secured(1, 43)), Ok(true));
    NVS.with_borrow(|s| assert_eq!(s.writes, 1));
    NVS.with_borrow_mut(|s| s.fail_write = true);
    assert_eq!(accept(&mut state, &secured(1, 44)), Err(FAILED));
    assert_eq!(reload().unwrap().replay[&TC], 43);
    NVS.with_borrow_mut(|s| {
        s.fail_write = false;
        s.fail_blob = true;
    });
    assert_eq!(accept(&mut state, &secured(3, 11)), Err(FAILED));
    NVS.with_borrow_mut(|s| s.fail_blob = false);
    let mut state = reload().unwrap();
    assert_eq!(accept(&mut state, &secured(3, 11)), Ok(false));
    assert_eq!(accept(&mut state, &secured(3, 12)), Ok(true));
    assert_eq!(reload().unwrap().replay[&Eui64([3; 8])], 12);
    NVS.with_borrow_mut(|s| s.fail_read = true);
    assert!(reload().is_err());
    NVS.with_borrow_mut(|s| {
        s.fail_read = false;
        s.replay.insert(TC, 41);
    });
    assert!(reload().is_err());
    NVS.with_borrow_mut(|s| {
        s.replay.remove(&TC);
    });
    assert!(reload().is_err());
}

#[test]
fn reject_invalid_or_exhausted_boot_state() {
    let mut state = restore(&pilot(), RADIO, TC, EPAN).unwrap();
    let bytes = blob();
    for len in 0..bytes.len() {
        assert!(restore(&bytes[..len], RADIO, TC, EPAN).is_err());
    }
    state.rows.push(Row::NwkAddress(Nwk(6)));
    assert!(restore(&encode(&state).unwrap(), RADIO, TC, EPAN).is_err());
    state.rows.pop();
    update(&mut state, Row::ApsFrameCounter(u32::MAX - 1)).unwrap();
    assert_eq!(reload().err(), Some("aps_exhausted"));
}

#[test]
fn nvram_commits_before_return_and_leave_blocks_reboot() {
    // Isolate the global crypto and storage owners from other tests.
    const MODE: &str = "FABRIC_NVRAM_TEST";
    if std::env::var_os(MODE).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "storage::tests::nvram_commits_before_return_and_leave_blocks_reboot",
            ])
            .env(MODE, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && std::string::String::from_utf8_lossy(&output.stdout).contains("1 passed")
        );
        return;
    }
    use embassy_futures::block_on;
    let mut state = restore(&pilot(), RADIO, TC, EPAN).unwrap();
    state.rows.push(Row::Route {
        destination: Nwk(0),
        next_hop: Nwk(0),
        path_cost: 1,
    });
    guard::install(&state.rows).unwrap();
    *ACTIVE.lock() = Some(state);
    let mut store = Storage(());
    let first = block_on(store.load());
    assert!(first.iter().any(|r| matches!(r, Row::Route { .. })));
    assert!(!reload()
        .unwrap()
        .rows
        .iter()
        .any(|r| matches!(r, Row::Route { .. })));
    block_on(store.commit(Row::NwkFrameCounter(12096)));
    block_on(store.commit(Row::ApsFrameCounter(9096)));
    assert_eq!(limits(&reload().unwrap().rows), Ok((12096, 9096)));
    block_on(store.erase_network());
    assert!(reload().is_err());
    assert!(matches!(
        row_codec::decode(&blob()[6..]).unwrap().as_slice(),
        [Row::NwkFrameCounter(12096)]
    ));
    assert!(!receive(&[0x02, 0, 1]));
}
