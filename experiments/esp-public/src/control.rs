//! The authenticated HTTP endpoint uses the pilot shutdown handshake for
//! signed maintenance. No NCP provisioning, radio commands or key export.
use crate::platform;
use core::sync::atomic::{AtomicBool, Ordering};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use fabric_wire::{Error, FrameType, Header, RequestCommand, RequestId, Response, Status};

pub(super) static SHUTDOWN: Channel<CriticalSectionRawMutex, RequestId, 1> = Channel::new();
static RUNNING: AtomicBool = AtomicBool::new(false);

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
    let command = RequestCommand::Shutdown as u8;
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
    if header.frame_type != FrameType::Request
        || header.command != RequestCommand::Shutdown as u8
        || used != len
    {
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
fn only_empty_shutdown_request_queues_work() {
    use std::sync::Mutex;
    static RESPONSE: Mutex<Option<[u8; 4]>> = Mutex::new(None);
    #[unsafe(no_mangle)]
    unsafe extern "C" fn ziggurat_platform_host_send(data: *const u8, len: usize) -> bool {
        assert_eq!(len, 4);
        *RESPONSE.lock().unwrap() = Some(unsafe { *data.cast::<[u8; 4]>() });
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
    let request = [3, 0x04, 0xff];
    assert_eq!(status(), (u8::MAX, false));
    assert_eq!(call(&request), Some([3, 5, 0xff, Status::NotStarted as u8]));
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
            Some([frame[0], 5, 0xff, Status::InvalidRequest as u8])
        );
    }
    assert!(SHUTDOWN.try_receive().is_err());
    assert!(call(&request).is_none());
    assert_eq!(
        call(&request),
        Some([3, 5, 0xff, Status::InvalidRequest as u8])
    );
    let id = SHUTDOWN.try_receive().unwrap();
    assert_eq!(id, 0x3fc1);
    running(false);
    assert_eq!(status(), (u8::MAX, false));
    reply(id, Status::Ok);
    assert_eq!(RESPONSE.lock().unwrap().take(), Some([3, 5, 0xff, 0]));
}
