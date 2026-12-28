//! One-time setup and signed maintenance share the authenticated HTTP
//! handler. Only the OT task may validate and commit a new router.
use crate::platform;
use crate::{router_rows::Restored, storage};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use fabric_wire::{Error, FrameType, Header, RequestCommand, RequestId, Response, Status};
use ziggurat_ieee_802154::types::Eui64;

pub(super) static SHUTDOWN: Channel<CriticalSectionRawMutex, RequestId, 1> = Channel::new();
static RUNNING: AtomicBool = AtomicBool::new(false);

static SETTING_UP: AtomicBool = AtomicBool::new(false);
static SETUP: Channel<CriticalSectionRawMutex, (Header, Vec<u8>), 1> = Channel::new();

#[unsafe(no_mangle)]
pub extern "C" fn fabric_setup_active() -> bool {
    SETTING_UP.load(Ordering::Acquire)
}

pub(super) async fn setup(
    radio: Eui64,
    peer: impl Fn() -> Option<(Eui64, Eui64)>,
) -> (RequestId, Restored) {
    SETTING_UP.store(true, Ordering::Release);
    let mut pending = None;
    loop {
        let (header, payload) = SETUP.receive().await;
        let id = header.request_id;
        let cmd = header.command;
        let status = match RequestCommand::try_from(cmd) {
            Ok(RequestCommand::GetHwAddress) if payload.is_empty() => {
                send(
                    &Response::HwAddress(fabric_wire::HwAddressPayload { ieee: radio })
                        .frame(cmd, id),
                );
                continue;
            }
            Ok(RequestCommand::Configure) if pending.is_none() => {
                if let Some((tc, epan)) = peer() {
                    match storage::prepare(&payload, radio, tc, epan) {
                        Ok(state) => {
                            pending = Some(state);
                            Status::Ok
                        }
                        Err(_) => Status::InvalidRequest,
                    }
                } else {
                    Status::NotConfigured
                }
            }
            Ok(RequestCommand::StartNetwork) if payload.is_empty() => {
                if let Some(state) = pending.take() {
                    SETTING_UP.store(false, Ordering::Release);
                    return (id, state);
                }
                Status::NotConfigured
            }
            _ => Status::InvalidRequest,
        };
        respond(cmd, id, status);
    }
}

pub(super) fn running(active: bool) {
    RUNNING.store(active, Ordering::Release);
}

/// # Safety
/// Non-null outputs must point to writable memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_runtime_status(role: *mut u8, started: *mut bool) {
    let active = RUNNING.load(Ordering::Acquire);
    if let Some(role) = unsafe { role.as_mut() } {
        *role = if active { 1 } else { u8::MAX };
    }
    if let Some(started) = unsafe { started.as_mut() } {
        *started = active;
    }
}

// Each HTTP handler sends a single request under the control lock. A
// dropped response must never turn into a delayed maintenance approval.
fn send(frame: &[u8]) {
    unsafe { platform::ziggurat_platform_host_send(frame.as_ptr(), frame.len()) };
}

pub(super) fn reply(id: RequestId, status: Status) {
    respond(RequestCommand::Shutdown as u8, id, status);
}

pub(super) fn start_reply(id: Option<RequestId>, status: Status) {
    if let Some(id) = id {
        respond(RequestCommand::StartNetwork as u8, id, status);
    }
}

fn respond(command: u8, id: RequestId, status: Status) {
    match status {
        Status::Ok => send(&Response::Empty.frame(command, id)),
        other => send(&Error::Status(other).frame(command, id)),
    }
}

/// # Safety
/// The authenticated caller provides a readable frame of `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_host_frame(data: *const u8, len: usize) {
    if data.is_null() || !(3..=fabric_wire::MAX_FRAME).contains(&len) {
        return;
    }
    let bytes = unsafe { core::slice::from_raw_parts(data, len) };
    let Some((header, used)) = Header::parse(bytes) else {
        return;
    };
    let id = header.request_id;
    if header.frame_type != FrameType::Request {
        respond(header.command, id, Status::InvalidRequest);
    } else if fabric_setup_active() {
        let command = header.command;
        if SETUP.try_send((header, bytes[used..].to_vec())).is_err() {
            respond(command, id, Status::InvalidRequest);
        }
    } else if header.command != RequestCommand::Shutdown as u8 || used != len {
        send(&Error::Status(Status::InvalidRequest).frame(header.command, id));
    } else if !RUNNING.load(Ordering::Acquire) {
        reply(id, Status::NotStarted);
    } else if SHUTDOWN.try_send(id).is_err() {
        reply(id, Status::InvalidRequest);
    }
}

// Retained for the shared C HTTP handler. There is no NCP output pump.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_host_send_ready() {}

#[cfg(test)]
#[test]
fn first_boot_then_only_shutdown() {
    use core::{cell::Cell, pin::pin, task::Poll};
    use embassy_futures::poll_once;
    use std::sync::Mutex;
    static RESPONSE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    #[unsafe(no_mangle)]
    unsafe extern "C" fn ziggurat_platform_host_send(data: *const u8, len: usize) -> bool {
        *RESPONSE.lock().unwrap() =
            Some(unsafe { core::slice::from_raw_parts(data, len) }.to_vec());
        true
    }
    let call = |data: &[u8]| {
        unsafe { ziggurat_host_frame(data.as_ptr(), data.len()) };
        RESPONSE.lock().unwrap().take()
    };
    let status = || {
        let mut role = 0;
        let mut active = false;
        unsafe { ziggurat_runtime_status(&mut role, &mut active) };
        (role, active)
    };
    let enabled = Cell::new(None);
    let radio = Eui64::from_hex("02000000000000ab");
    let mut task = pin!(setup(radio, || enabled.get()));
    assert!(poll_once(task.as_mut()).is_pending());
    assert!(fabric_setup_active());
    let (configure, start, tc, epan) = if let Some(dir) = std::env::var_os("FABRIC_TEST_KIT") {
        let read = |name| std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
        let peer = read("peer.bin");
        assert_eq!(peer.len(), 43);
        assert_eq!(read("backbone.key").len(), 32);
        (
            read("configure.bin"),
            read("start.bin"),
            Eui64(peer[..8].try_into().unwrap()),
            Eui64(peer[8..16].try_into().unwrap()),
        )
    } else {
        let mut config = crate::router_rows::fixture().config;
        config.state.ieee_address = radio;
        let mut bytes = alloc::vec![0x10, 4, 0];
        assert!(fabric_wire::append(&mut bytes, &config));
        (
            bytes,
            alloc::vec![0x16, 8, 0],
            Eui64([1; 8]),
            config.state.extended_pan_id,
        )
    };
    let mut request = |bytes: &[u8], expected: &[u8]| {
        assert!(call(bytes).is_none());
        assert!(poll_once(task.as_mut()).is_pending());
        assert_eq!(RESPONSE.lock().unwrap().take().as_deref(), Some(expected));
    };
    request(&[2, 12, 0], &[2, 13, 0, 0, 0xab, 0, 0, 0, 0, 0, 0, 2]);
    request(&start, &[0x16, 9, 0, Status::NotConfigured as u8]);
    request(&configure, &[0x10, 5, 0, Status::NotConfigured as u8]);
    enabled.set(Some((tc, epan)));
    let mut bad = configure.clone();
    bad.push(0);
    request(&bad, &[0x10, 5, 0, Status::InvalidRequest as u8]);
    request(&configure, &[0x10, 5, 0, 0]);
    request(&configure, &[0x10, 5, 0, Status::InvalidRequest as u8]);
    request(
        &[0x16, 8, 0, 1],
        &[0x16, 9, 0, Status::InvalidRequest as u8],
    );
    assert!(call(&start).is_none());
    let Poll::Ready((id, state)) = poll_once(task.as_mut()) else {
        panic!()
    };
    assert!(!fabric_setup_active());
    assert!(RESPONSE.lock().unwrap().is_none());
    storage::initialize(&state).unwrap();
    start_reply(Some(id), Status::Ok);
    assert_eq!(
        RESPONSE.lock().unwrap().take().as_deref(),
        Some([0x16, 9, 0, 0].as_slice())
    );
    assert_eq!(
        call(&start).unwrap(),
        [0x16, 9, 0, Status::InvalidRequest as u8]
    );
    let request = [3, 0x04, 0xff];
    assert_eq!(status(), (u8::MAX, false));
    assert_eq!(
        call(&request),
        Some(alloc::vec![3, 5, 0xff, Status::NotStarted as u8])
    );
    running(true);
    assert_eq!(status(), (1, true));
    for frame in [
        &[3, 4, 0xff, 0][..],
        &[3, 5, 0xff],
        &[0x10, 4, 0xff],
        &[0, 4, 0xff],
    ] {
        assert_eq!(
            call(frame),
            Some(alloc::vec![frame[0], 5, 0xff, Status::InvalidRequest as u8])
        );
    }
    assert!(SHUTDOWN.try_receive().is_err());
    assert!(call(&request).is_none());
    assert_eq!(
        call(&request),
        Some(alloc::vec![3, 5, 0xff, Status::InvalidRequest as u8])
    );
    let id = SHUTDOWN.try_receive().unwrap();
    assert_eq!(id, 0x3fc1);
    running(false);
    assert_eq!(status(), (u8::MAX, false));
    reply(id, Status::Ok);
    assert_eq!(
        RESPONSE.lock().unwrap().take(),
        Some(alloc::vec![3, 5, 0xff, 0])
    );
}
