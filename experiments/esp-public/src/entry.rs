//! Commission or resume one router from the OpenThread worker. The C host starts
//! authenticated transport and loads the pinned peer before the first poll.
#[path = "control.rs"]
mod control;
#[path = "../../../crates/ziggurat-ot/src/runtime.rs"]
mod runtime;
#[path = "../../../crates/ziggurat-ot/src/time_driver.rs"]
mod time_driver;
#[path = "../../../coordinator/src/uplink.rs"]
mod uplink;

use crate::{platform, recovery, storage, zloe};
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use embassy_time::{with_timeout, Duration};
use fabric_wire::Status;
use ziggurat_driver::runtime::{
    install_random_source, EmbassyRuntime, EmbassySpawner, Runtime, Spawn,
};
use ziggurat_driver::zigbee_stack::Tunables;

static STARTED: AtomicBool = AtomicBool::new(false);

#[embassy_executor::task]
async fn main_task(spawner: embassy_executor::SendSpawner) {
    use ziggurat_phy_otlink::LinkOps;
    unsafe extern "C" {
        fn fabric_setup_allowed() -> bool;
    }
    let mut start = None;
    let result = if unsafe { fabric_setup_allowed() } {
        let radio = crate::link_ops::LINK_OPS.hw_eui64();
        recovery::finish(None);
        let (id, state) = control::setup(radio, zloe::coordinator).await;
        recovery::finish(Some(c"restoring"));
        start = Some(id);
        // Load the committed FAP through the same path as a subsequent boot.
        storage::initialize(&state).and_then(|()| storage::open())
    } else {
        storage::open()
    };
    let storage = match result {
        Ok(storage) => storage,
        Err(reason) => {
            storage::close();
            // Only defined diagnostic names can enter the HTTP status JSON.
            let blocked = match reason {
                "invalid_snapshot" => c"invalid_snapshot",
                "reservation_failed" => c"reservation_failed",
                "nwk_exhausted" => c"nwk_exhausted",
                "aps_exhausted" => c"aps_exhausted",
                "nwk_aps_exhausted" => c"nwk_aps_exhausted",
                _ => c"restore_failed",
            };
            recovery::finish(Some(blocked));
            control::start_reply(start, Status::NetworkStartFailed);
            return;
        }
    };

    // A remote duplicate cache can outlive the previous process.
    if start.is_none() {
        EmbassyRuntime::sleep(Tunables::default().aps_duplicate_rejection_timeout()).await;
    }
    let spawner = EmbassySpawner::new(spawner);
    let router = Arc::new(crate::router(spawner, storage));
    let driver = router.clone();
    spawner.spawn(Box::pin(async move { driver.run().await }));
    if router.start().await.is_err() {
        storage::close();
        recovery::finish(Some(c"network_start_failed"));
        control::start_reply(start, Status::NetworkStartFailed);
        return;
    }
    control::running(true);
    recovery::finish(None);
    control::start_reply(start, Status::Ok);

    let mut uplink = uplink::Uplink::default();
    // The driver handles remote leave requests independently of HTTP.
    loop {
        let request = with_timeout(Duration::from_secs(1), control::SHUTDOWN.receive()).await;
        let Some(stack) = router.stack() else {
            storage::close();
            control::running(false);
            recovery::finish(Some(c"network_stopped"));
            return;
        };
        if request.is_err() && stack.radio.take_uplink_failure() {
            uplink.failed(&stack);
        }
        drop(stack);
        if let Ok(id) = request {
            // Stop all tracked tasks, flush the NVRAM outbox and clear the
            // frame-pending table before opening the owner's OTA window.
            let stopped = router.shutdown().await;
            storage::close();
            control::running(false);
            if stopped.is_ok() {
                control::reply(id, Status::Ok);
            } else {
                recovery::finish(Some(c"shutdown_failed"));
                control::reply(id, Status::RadioError);
            }
            return;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_start() {
    assert!(!STARTED.swap(true, Ordering::AcqRel));
    runtime::heap::init();
    install_random_source(Box::new(|buf: &mut [u8]| unsafe {
        platform::ziggurat_platform_entropy(buf.as_mut_ptr(), buf.len());
    }));
    zloe::init();
    let spawner = runtime::executor::init();
    spawner.spawn(main_task(spawner.make_send()).unwrap());
}

#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_process() {
    runtime::executor::process();
}

#[unsafe(no_mangle)]
pub extern "C" fn ziggurat_timer_fired() {
    time_driver::timer_fired();
}
