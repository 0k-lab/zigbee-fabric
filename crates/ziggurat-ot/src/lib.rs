// Modified for Zigbee Fabric by kricha in 2026.
//! Ziggurat as a C staticlib embedded inside OpenThread RCP firmware.
//!
//! The firmware glue (see `include/ziggurat.h`) implements the `ziggurat_platform_*`
//! functions, calls `ziggurat_start` once, then `ziggurat_process` from the OpenThread
//! superloop whenever `ziggurat_platform_wake` requested it. Radio completions, timer
//! expiry, and host tunnel frames enter through the other `ziggurat_*` exports — all
//! from OpenThread's main-loop context, never an ISR.
//!
//! Everything above the FFI boundary is the same machinery as the standalone ESP
//! firmware: `ziggurat-driver` on the embassy runtime, the `ziggurat-ncp-api`
//! protocol, and a `RadioPhy` (here `ziggurat-phy-otlink` over `otLinkRaw*`).

#![no_std]

extern crate alloc;

#[cfg(all(
    target_os = "none",
    not(any(feature = "efr32", feature = "esp-idf", feature = "nrf52"))
))]
compile_error!("ziggurat-ot needs a platform feature: `efr32`, `esp-idf` or `nrf52`");

#[cfg(any(
    all(feature = "efr32", feature = "esp-idf"),
    all(feature = "efr32", feature = "nrf52"),
    all(feature = "esp-idf", feature = "nrf52")
))]
compile_error!("the `efr32`, `esp-idf` and `nrf52` features are mutually exclusive");

#[cfg(feature = "efr32")]
mod target {
    // Provides the critical-section implementation (PRIMASK, single-core).
    use cortex_m as _;

    pub const PLATFORM_INFO: &str = "EFR32";
}

#[cfg(feature = "nrf52")]
mod target {
    // Provides the critical-section implementation (PRIMASK, single-core).
    use cortex_m as _;

    pub const PLATFORM_INFO: &str = "nRF52";
}

#[cfg(feature = "esp-idf")]
mod target {
    struct EspIdfCriticalSection;

    critical_section::set_impl!(EspIdfCriticalSection);

    unsafe impl critical_section::Impl for EspIdfCriticalSection {
        unsafe fn acquire() -> critical_section::RawRestoreState {
            unsafe { crate::platform::ziggurat_platform_critical_enter() };
        }

        unsafe fn release(_: critical_section::RawRestoreState) {
            unsafe { crate::platform::ziggurat_platform_critical_exit() };
        }
    }

    pub const PLATFORM_INFO: &str = "ESP-IDF";
}

use target::PLATFORM_INFO;

mod crypto;
mod link_ops;
mod platform;
#[cfg(feature = "esp-idf")]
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
use ziggurat_phy::TxResult;
use ziggurat_phy_otlink::OtLinkPhy;
#[cfg(feature = "esp-idf")]
use ziggurat_protocol as protocol;

use link_ops::LINK_OPS;

/// Complete inbound request lines from the host tunnel.
const INBOUND_DEPTH: usize = 16;
static INBOUND: Channel<CriticalSectionRawMutex, Vec<u8>, INBOUND_DEPTH> = Channel::new();

/// NCP buffer space became available; retry a failed `ziggurat_platform_host_send`.
static HOST_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

// Silabs: the SDK memory manager owns all RAM left after .bss and the stack, and
// `sl_main_init` sets it up before the application runs. Allocating from it instead
// of a fixed arena lets the stack use whatever the firmware does not.
//
/// cbindgen:ignore
#[cfg(feature = "efr32")]
mod heap {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;
    use core::ptr;

    const BLOCK_TYPE_LONG_TERM: u8 = 0;
    const SL_STATUS_OK: u32 = 0;
    // `SLI_BLOCK_ALLOC_MIN_ALIGN`: what a block gets when it is moved by realloc.
    const DEFAULT_ALIGN: usize = 8;

    unsafe extern "C" {
        fn sl_memory_alloc_advanced(
            size: usize,
            align: usize,
            block_type: u8,
            block: *mut *mut c_void,
        ) -> u32;
        fn sl_memory_realloc(ptr: *mut c_void, size: usize, block: *mut *mut c_void) -> u32;
        fn sl_memory_free(block: *mut c_void) -> u32;
    }

    struct SilabsHeap;

    unsafe impl GlobalAlloc for SilabsHeap {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let mut block: *mut c_void = ptr::null_mut();
            let status = unsafe {
                sl_memory_alloc_advanced(
                    layout.size(),
                    layout.align(),
                    BLOCK_TYPE_LONG_TERM,
                    &mut block,
                )
            };
            if status != SL_STATUS_OK {
                return ptr::null_mut();
            }
            block.cast()
        }

        unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
            unsafe { sl_memory_free(ptr.cast()) };
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // The SDK grows a block in place when its neighbour is free, but a moved
            // block only gets the default alignment, so over-aligned layouts copy.
            if layout.align() > DEFAULT_ALIGN {
                let new_layout =
                    unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
                let out = unsafe { self.alloc(new_layout) };
                if !out.is_null() {
                    unsafe {
                        ptr::copy_nonoverlapping(ptr, out, layout.size().min(new_size));
                        self.dealloc(ptr, layout);
                    }
                }
                return out;
            }
            let mut block: *mut c_void = ptr::null_mut();
            let status = unsafe { sl_memory_realloc(ptr.cast(), new_size, &mut block) };
            if status != SL_STATUS_OK {
                return ptr::null_mut();
            }
            block.cast()
        }
    }

    #[global_allocator]
    static HEAP: SilabsHeap = SilabsHeap;

    pub fn init() {}
}

// ESP-IDF: the staticlib links into the IDF app, so allocate from its capability-aware
// heap instead of a fixed arena. Pinned to internal RAM; PSRAM (MALLOC_CAP_SPIRAM) is
// reserved for an explicitly tagged slow heap.
//
/// cbindgen:ignore
#[cfg(feature = "esp-idf")]
mod heap {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;
    use core::ptr;

    const MALLOC_CAP_8BIT: u32 = 1 << 2;
    const MALLOC_CAP_INTERNAL: u32 = 1 << 11;
    const CAPS: u32 = MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT;

    unsafe extern "C" {
        fn heap_caps_aligned_alloc(alignment: usize, size: usize, caps: u32) -> *mut c_void;
        fn heap_caps_realloc(ptr: *mut c_void, size: usize, caps: u32) -> *mut c_void;
        fn heap_caps_free(ptr: *mut c_void);
    }

    struct IdfHeap;

    unsafe impl GlobalAlloc for IdfHeap {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe { heap_caps_aligned_alloc(layout.align(), layout.size(), CAPS).cast() }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
            unsafe { heap_caps_free(ptr.cast()) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // TLSF can grow a block in place, but a moved block only gets the heap's
            // default (word) alignment, so over-aligned layouts take the copying path.
            if layout.align() > core::mem::align_of::<usize>() {
                let new_layout =
                    unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
                let out = unsafe { self.alloc(new_layout) };
                if !out.is_null() {
                    unsafe {
                        ptr::copy_nonoverlapping(ptr, out, layout.size().min(new_size));
                        self.dealloc(ptr, layout);
                    }
                }
                return out;
            }
            unsafe { heap_caps_realloc(ptr.cast(), new_size, CAPS).cast() }
        }
    }

    #[global_allocator]
    static HEAP: IdfHeap = IdfHeap;

    pub fn init() {}
}

// nRF52: ot-nrf528xx has no SDK heap. Its linker script places newlib's `.heap` after
// `.bss` and the main stack at the top of RAM. The RAM between them is otherwise unused,
// so the arena takes all of it.
//
/// cbindgen:ignore
#[cfg(feature = "nrf52")]
mod heap {
    use embedded_alloc::TlsfHeap;

    unsafe extern "C" {
        static __HeapLimit: u8;
        static __StackLimit: u8;
    }

    #[global_allocator]
    static HEAP: TlsfHeap = TlsfHeap::empty();

    pub fn init() {
        let start = core::ptr::addr_of!(__HeapLimit) as usize;
        let end = core::ptr::addr_of!(__StackLimit) as usize;
        unsafe { HEAP.init(start, end - start) };
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::fmt::Write;

    struct Buf {
        bytes: [u8; 256],
        len: usize,
    }
    impl Write for Buf {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let n = s.len().min(self.bytes.len() - self.len);
            self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
            self.len += n;
            Ok(())
        }
    }

    let mut buf = Buf {
        bytes: [0; 256],
        len: 0,
    };
    let _ = write!(buf, "{info}");
    unsafe { platform::ziggurat_platform_panic(buf.bytes.as_ptr(), buf.len) };
    loop {}
}

mod executor {
    use core::mem::MaybeUninit;
    use core::sync::atomic::{AtomicBool, Ordering};

    static mut EXECUTOR: MaybeUninit<embassy_executor::raw::Executor> = MaybeUninit::uninit();
    static PENDING: AtomicBool = AtomicBool::new(false);

    /// The custom pender embassy-executor requires when no arch feature is selected.
    /// Runs whenever a task is readied — possibly from within `poll` itself.
    #[unsafe(export_name = "__pender")]
    fn pender(_context: *mut ()) {
        PENDING.store(true, Ordering::Release);
        unsafe { crate::platform::ziggurat_platform_wake() };
    }

    pub fn init() -> embassy_executor::Spawner {
        unsafe {
            (*core::ptr::addr_of_mut!(EXECUTOR))
                .write(embassy_executor::raw::Executor::new(core::ptr::null_mut()));
            (*core::ptr::addr_of!(EXECUTOR)).assume_init_ref().spawner()
        }
    }

    /// Poll the executor if any task was readied since the last poll.
    pub fn process() {
        if PENDING.swap(false, Ordering::AcqRel) {
            unsafe { (*core::ptr::addr_of!(EXECUTOR)).assume_init_ref().poll() }
        }
    }
}

struct OtPlatform;

// A durable network may only be resumed through its saved counter lease.
// Replaying a first-boot Configure after Shutdown must not roll it back.
#[cfg(all(feature = "esp-idf", feature = "zloe"))]
static PROVISIONED: AtomicBool = AtomicBool::new(false);

impl Platform for OtPlatform {
    fn hw_eui64(&self) -> Eui64 {
        let mut bytes = [0u8; 8];
        unsafe { platform::ziggurat_platform_hw_eui64(bytes.as_mut_ptr()) };
        Eui64::from_be_bytes(bytes)
    }

    fn platform_info(&self) -> &'static str {
        PLATFORM_INFO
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

    #[cfg(feature = "esp-idf")]
    fn durable_state_changed(&self) {
        STATE_DIRTY.signal(());
    }

    #[cfg(all(feature = "esp-idf", feature = "zloe"))]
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

    #[cfg(feature = "esp-idf")]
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

#[cfg(feature = "esp-idf")]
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

    #[cfg(feature = "esp-idf")]
    let restore = restore_durable_state(&mut app).await;
    #[cfg(not(feature = "esp-idf"))]
    let restored = false;

    update_runtime_status(&app);
    #[cfg(feature = "esp-idf")]
    let restored = {
        recovery::finish(restore.err());
        restore.unwrap_or(false)
    };

    api::emit_hello(restored).await;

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
        #[cfg(feature = "esp-idf")]
        match select(INBOUND.receive(), STATE_DIRTY.wait()).await {
            Either::First(frame) => {
                api::handle_frame(&mut app, &frame).await;
                update_runtime_status(&app);
                persist_durable_state(&app);
            }
            Either::Second(()) => persist_durable_state(&app),
        }
        #[cfg(not(feature = "esp-idf"))]
        {
            let frame = INBOUND.receive().await;
            api::handle_frame(&mut app, &frame).await;
            update_runtime_status(&app);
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

#[cfg(feature = "esp-idf")]
fn read_durable_state(len: usize) -> Option<protocol::RouterSnapshot> {
    if len > 16 * 1024 {
        return None;
    }
    let mut bytes = alloc::vec![0u8; len];
    let read = unsafe { platform::ziggurat_platform_state_read(bytes.as_mut_ptr(), bytes.len()) };
    (read == len).then(|| protocol::parse(&bytes)).flatten()
}

#[cfg(feature = "esp-idf")]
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

#[cfg(feature = "esp-idf")]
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

#[cfg(feature = "esp-idf")]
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

/// Drain outbound JSON lines into the host tunnel, honoring NCP-buffer backpressure.
#[embassy_executor::task]
async fn host_pump() {
    loop {
        let line = OUTBOUND.receive().await;
        loop {
            HOST_READY.reset();
            if unsafe { platform::ziggurat_platform_host_send(line.as_ptr(), line.len()) } {
                break;
            }
            HOST_READY.wait().await;
        }
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);
static STACK_STARTED: AtomicBool = AtomicBool::new(false);
static STACK_ROLE: AtomicU8 = AtomicU8::new(u8::MAX);

/// Initialize and start the embedded stack. Called once, after OpenThread's instance
/// and the NCP exist — there is no stop; switching the firmware back to plain-RCP use
/// is an MCU reset. Idle until the first host frame arrives.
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

/// Poll the executor. Call from the superloop whenever `ziggurat_platform_wake` was
/// requested (extra calls are harmless).
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_process() {
    executor::process();
}

/// One inbound control-protocol frame from the host tunnel.
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_host_frame(data: *const u8, len: usize) {
    let line = unsafe { core::slice::from_raw_parts(data, len) }.to_vec();
    let _ = INBOUND.try_send(line);
}

/// NCP buffer space became available (VendorHandleFrameRemovedFromNcpBuffer).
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

/// The in-flight transmit finished.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_radio_tx_done(status: platform::ZigguratTxStatus) {
    let result = match status {
        platform::ZigguratTxStatus::Acked => TxResult::Acked,
        platform::ZigguratTxStatus::NoAck => TxResult::NoAck,
        platform::ZigguratTxStatus::ChannelAccessFailure => TxResult::ChannelAccessFailure,
        platform::ZigguratTxStatus::Aborted => TxResult::Aborted,
        platform::ZigguratTxStatus::Failed => TxResult::Failed,
    };
    ziggurat_phy_otlink::deliver_tx_result(result);
}

/// The energy scan finished with this peak RSSI.
#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_radio_energy_scan_done(max_rssi_dbm: i8) {
    ziggurat_phy_otlink::deliver_energy_result(max_rssi_dbm);
}
