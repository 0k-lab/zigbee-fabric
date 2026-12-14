//! ESP diagnostic state. Only the OT worker publishes checkpoint limits.
use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

// The HTTP server can accept requests before the OT task gets its first poll.
static BLOCKED: AtomicPtr<c_char> = AtomicPtr::new(c"restoring".as_ptr().cast_mut());
static NWK: AtomicU32 = AtomicU32::new(0);
static APS: AtomicU32 = AtomicU32::new(0);

pub fn record(nwk: u32, aps: u32) {
    NWK.store(nwk, Ordering::Release);
    APS.store(aps, Ordering::Release);
}

pub fn check(nwk: u32, aps: u32, reservation: u32) -> Result<(), &'static CStr> {
    match (nwk.checked_add(reservation), aps.checked_add(reservation)) {
        (None, None) => Err(c"nwk_aps_exhausted"),
        (None, _) => Err(c"nwk_exhausted"),
        (_, None) => Err(c"aps_exhausted"),
        _ => Ok(()),
    }
}

pub fn finish(blocked: Option<&'static CStr>) {
    let ptr = blocked.map_or(core::ptr::null_mut(), |s| s.as_ptr().cast_mut());
    BLOCKED.store(ptr, Ordering::Release);
}

/// Return the static startup blocker or NULL. The HTTP task may check the
/// blocker without the OT lock. Hold the lock when requesting both limits.
///
/// # Safety
/// Non-null outputs must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ziggurat_restore_status(nwk: *mut u32, aps: *mut u32) -> *const c_char {
    let reason = BLOCKED.load(Ordering::Acquire);
    if let Some(nwk) = unsafe { nwk.as_mut() } {
        *nwk = NWK.load(Ordering::Acquire);
    }
    if let Some(aps) = unsafe { aps.as_mut() } {
        *aps = APS.load(Ordering::Acquire);
    }
    reason
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_blocks_writes_and_reports_saved_limits() {
        let mut nwk = 0;
        let mut aps = 0;
        let status =
            || unsafe { ziggurat_restore_status(core::ptr::null_mut(), core::ptr::null_mut()) };
        assert_eq!(unsafe { CStr::from_ptr(status()) }, c"restoring");
        let last = u32::MAX - 1024;
        assert_eq!(check(last, last, 1024), Ok(()));
        assert_eq!(check(last + 1, last, 1024), Err(c"nwk_exhausted"));
        assert_eq!(check(last, last + 1, 1024), Err(c"aps_exhausted"));
        record(last + 1, u32::MAX);
        finish(check(last + 1, u32::MAX, 1024).err());
        let reason = unsafe { ziggurat_restore_status(&mut nwk, &mut aps) };
        assert_eq!(unsafe { CStr::from_ptr(reason) }, c"nwk_aps_exhausted");
        assert_eq!((nwk, aps), (last + 1, u32::MAX));
        finish(None);
        assert!(status().is_null());
    }
}
