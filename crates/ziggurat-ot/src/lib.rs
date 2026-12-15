// Modified for Zigbee Fabric by kricha in 2026.
//! Original Zigbee stack for the ESP-IDF host. A separate RCP handles radio I/O.
//!
//! The ESP-IDF glue implements the platform callbacks in `include/ziggurat.h`.
//! It calls `ziggurat_start` once and polls the Embassy executor from an
//! OpenThread tasklet. The management task exchanges control frames through
//! `ziggurat-ncp-api`. The radio backend uses OpenThread's raw link API.

#![no_std]

extern crate alloc;

#[cfg(not(feature = "esp-idf"))]
compile_error!("ziggurat-ot requires the esp-idf feature");

mod crypto;
mod link_ops;
mod platform;
pub use platform::{ziggurat_radio_energy_scan_done, ziggurat_radio_tx_done};
mod recovery;
mod time_driver;
#[cfg(feature = "zloe")]
mod zloe;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use embassy_futures::select::{select, Either};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

use ziggurat_driver::runtime::{install_random_source, EmbassySpawner};
use ziggurat_ieee_802154::types::Eui64;
use ziggurat_ncp_api::{self as api, App, Platform, OUTBOUND};
use ziggurat_phy_otlink::OtLinkPhy;
use ziggurat_protocol as protocol;

use link_ops::LINK_OPS;

/// Complete inbound control frames from the management task.
const INBOUND_DEPTH: usize = 16;
static INBOUND: Channel<CriticalSectionRawMutex, Vec<u8>, INBOUND_DEPTH> = Channel::new();

/// The management queue has space to retry a failed `ziggurat_platform_host_send`.
static HOST_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

mod runtime;
use runtime::{executor, heap};

struct OtPlatform;

// A durable network may only be resumed through its saved counter lease.
// Replaying a first-boot Configure after Shutdown must not roll it back.
#[cfg(feature = "zloe")]
static PROVISIONED: AtomicBool = AtomicBool::new(false);

impl Platform for OtPlatform {
    fn hw_eui64(&self) -> Eui64 {
        let mut bytes = [0u8; 8];
        unsafe { platform::ziggurat_platform_hw_eui64(bytes.as_mut_ptr()) };
        Eui64::from_be_bytes(bytes)
    }

    fn platform_info(&self) -> &'static str {
        "ESP-IDF"
    }

    fn hard_reset(&self) -> ! {
        unsafe { platform::ziggurat_platform_hard_reset() };
        loop {
            core::hint::spin_loop();
        }
    }

    fn rx_counters(&self) -> (usize, usize) {
        (
            ziggurat_phy_otlink::rx_total(),
            ziggurat_phy_otlink::rx_dropped(),
        )
    }

    fn durable_state_changed(&self) {
        STATE_DIRTY.signal(());
    }

    #[cfg(feature = "zloe")]
    fn accepts_configuration(&self, request: &protocol::ConfigurePayload) -> bool {
        let state = &request.state;
        !PROVISIONED.load(Ordering::Acquire)
            && (11..=26).contains(&state.channel)
            && state.tx_power == -10
            && state.pan_id.0 != 0xffff
            && state.ieee_address.0 != [0; 8]
            && state.ieee_address.0 != [0xff; 8]
            && state.ieee_address == self.hw_eui64()
            && state.network_key.0 != [0; 16]
            && zloe::matches_peer(request)
    }

    fn persist_router_snapshot(&self, snapshot: &protocol::RouterSnapshot) -> bool {
        #[cfg(feature = "zloe")]
        if !self.accepts_configuration(&snapshot.config) {
            return false;
        }
        if !write_durable_state(snapshot) {
            return false;
        }
        #[cfg(feature = "zloe")]
        {
            PROVISIONED.store(true, Ordering::Release);
            zloe::set_network(snapshot.config.state.extended_pan_id);
        }
        true
    }
}

static STATE_DIRTY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

static PLATFORM: OtPlatform = OtPlatform;

#[embassy_executor::task]
async fn ziggurat_main(spawner: embassy_executor::SendSpawner) {
    #[cfg(not(feature = "zloe"))]
    let phy = Arc::new(OtLinkPhy::new(&LINK_OPS));
    #[cfg(feature = "zloe")]
    let phy = Arc::new(zloe::ZloePhy::new(OtLinkPhy::new(&LINK_OPS)));

    let mut app = App {
        phy,
        spawner: EmbassySpawner::new(spawner),
        platform: &PLATFORM,
        stack: None,
        started: false,
        capture_stop: None,
        sends: api::new_send_tracker(),
    };

    let restore = restore_durable_state(&mut app).await;

    update_runtime_status(&app);
    recovery::finish(restore.err());
    api::emit_hello(restore.unwrap_or(false)).await;

    let mut reset_info = [0u8; 512];
    let len = unsafe {
        platform::ziggurat_platform_last_reset(reset_info.as_mut_ptr(), reset_info.len())
    };
    if let Ok(message) = core::str::from_utf8(&reset_info[..len]) {
        if !message.is_empty() {
            api::emit_last_reset(message).await;
        }
    }

    loop {
        match select(INBOUND.receive(), STATE_DIRTY.wait()).await {
            Either::First(frame) => {
                api::handle_frame(&mut app, &frame).await;
                update_runtime_status(&app);
                persist_durable_state(&app);
            }
            Either::Second(()) => persist_durable_state(&app),
        }
    }
}

fn update_runtime_status<P: ziggurat_phy::RadioPhy>(app: &App<P>) {
    let role = app
        .stack
        .as_ref()
        .map_or(u8::MAX, |stack| match stack.state.role {
            ziggurat_driver::zigbee_stack::NwkDeviceType::Coordinator => 0,
            ziggurat_driver::zigbee_stack::NwkDeviceType::Router => 1,
            ziggurat_driver::zigbee_stack::NwkDeviceType::EndDevice => 2,
        });
    STACK_ROLE.store(role, Ordering::Release);
    STACK_STARTED.store(app.started, Ordering::Release);
}

/// Minimal lock-free diagnostics for the ESP-IDF management surface.
/// Role is 0 coordinator, 1 router, 2 end device, or 255 unconfigured.
///
/// # Safety
/// Both output pointers must be writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_runtime_status(role: *mut u8, started: *mut bool) {
    if let Some(role) = unsafe { role.as_mut() } {
        *role = STACK_ROLE.load(Ordering::Acquire);
    }
    if let Some(started) = unsafe { started.as_mut() } {
        *started = STACK_STARTED.load(Ordering::Acquire);
    }
}

fn read_durable_state(len: usize) -> Option<protocol::RouterSnapshot> {
    if len > 16 * 1024 {
        return None;
    }
    let mut bytes = alloc::vec![0u8; len];
    let read = unsafe { platform::ziggurat_platform_state_read(bytes.as_mut_ptr(), bytes.len()) };
    (read == len).then(|| protocol::parse(&bytes)).flatten()
}

fn write_durable_state(snapshot: &protocol::RouterSnapshot) -> bool {
    let saved = protocol::encode_router_snapshot(snapshot).is_some_and(|bytes| unsafe {
        platform::ziggurat_platform_state_write(bytes.as_ptr(), bytes.len())
    });
    if saved {
        let state = &snapshot.config.state;
        recovery::record(state.network_key_tx_counter, state.aps_frame_counter);
    }
    saved
}

async fn restore_durable_state<P: ziggurat_phy::RadioPhy>(
    app: &mut App<P>,
) -> Result<bool, &'static core::ffi::CStr> {
    let len = unsafe { platform::ziggurat_platform_state_read(core::ptr::null_mut(), 0) };
    if len == 0 {
        return Ok(false);
    }
    let restored = match read_durable_state(len) {
        Some(snapshot) if snapshot.supported() => {
            let state = &snapshot.config.state;
            let nwk = state.network_key_tx_counter;
            let aps = state.aps_frame_counter;
            recovery::record(nwk, aps);
            match recovery::check(nwk, aps, protocol::ROUTER_COUNTER_RESERVATION) {
                Err(reason) => Err(reason),
                Ok(()) => match api::protocol::restore_router(app, &snapshot).await {
                    Ok(()) => Ok(true),
                    Err(protocol::Error::Status(protocol::Status::SecurityUnavailable)) => {
                        Err(c"reservation_failed")
                    }
                    Err(_) => Err(c"restore_failed"),
                },
            }
        }
        _ => Err(c"invalid_snapshot"),
    };
    if restored.is_err() {
        // Do not leave key tables accessible through a partial configuration.
        app.stack = None;
    }
    // Invalid or unreadable state is not an empty node.
    #[cfg(feature = "zloe")]
    PROVISIONED.store(true, Ordering::Release);
    restored
}

fn persist_durable_state<P: ziggurat_phy::RadioPhy>(app: &App<P>) {
    if !app.started {
        return;
    }
    if let Some(stack) = app.stack.as_ref() {
        // Exhaustion and a failed write both leave the previous lease in
        // effect. Stop before transmitting beyond it. Boot requires a new
        // durable reservation before the Zigbee stack can start again.
        if !protocol::router_snapshot(stack)
            .as_ref()
            .is_some_and(write_durable_state)
        {
            PLATFORM.hard_reset();
        }
    }
}

/// Forward outbound control frames when the management queue has space.
#[embassy_executor::task]
async fn host_pump() {
    loop {
        let frame = OUTBOUND.receive().await;
        loop {
            HOST_READY.reset();
            if unsafe { platform::ziggurat_platform_host_send(frame.as_ptr(), frame.len()) } {
                break;
            }
            HOST_READY.wait().await;
        }
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);
static STACK_STARTED: AtomicBool = AtomicBool::new(false);
static STACK_ROLE: AtomicU8 = AtomicU8::new(u8::MAX);

/// Start the embedded stack once OpenThread and the control queue are ready.
/// The first executor poll attempts to restore the saved router state.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_start() {
    assert!(!STARTED.swap(true, Ordering::AcqRel));

    #[cfg(target_os = "none")]
    heap::init();

    install_random_source(Box::new(|buf: &mut [u8]| unsafe {
        platform::ziggurat_platform_entropy(buf.as_mut_ptr(), buf.len());
    }));
    crypto::init();
    #[cfg(feature = "zloe")]
    zloe::init();

    let spawner = executor::init();
    let send_spawner = spawner.make_send();
    spawner.spawn(ziggurat_main(send_spawner).unwrap());
    spawner.spawn(host_pump().unwrap());
}

/// Poll the executor from the OpenThread tasklet after `ziggurat_platform_wake`.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_process() {
    executor::process();
}

/// One inbound control frame from the management task.
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_host_frame(data: *const u8, len: usize) {
    let frame = unsafe { core::slice::from_raw_parts(data, len) }.to_vec();
    let _ = INBOUND.try_send(frame);
}

/// The management task freed a slot in the control queue.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_host_send_ready() {
    HOST_READY.signal(());
}

/// The one-shot timer armed via `ziggurat_platform_timer_arm` fired.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_timer_fired() {
    time_driver::timer_fired();
}

/// A frame was received on Ziggurat's instance (PSDU without FCS).
///
/// # Safety
/// `psdu` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_radio_rx(
    psdu: *const u8,
    len: usize,
    channel: u8,
    rssi: i8,
    lqi: u8,
    timestamp_us: u64,
) {
    let psdu = unsafe { core::slice::from_raw_parts(psdu, len) };
    ziggurat_phy_otlink::deliver_rx(psdu, channel, rssi, lqi, timestamp_us);
}
