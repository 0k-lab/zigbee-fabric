// Modified for Zigbee Fabric by kricha in 2026.
//! Embassy executor polled by OpenThread and ESP-IDF memory services.
#[cfg(feature = "esp-idf")]
mod critical {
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
}

// ESP-IDF: the staticlib links into the IDF app, so allocate from its capability-aware
// heap instead of a fixed arena. Pinned to internal RAM; PSRAM (MALLOC_CAP_SPIRAM) is
// reserved for an explicitly tagged slow heap.
//
/// cbindgen:ignore
#[cfg(feature = "esp-idf")]
pub(crate) mod heap {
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
    #[cfg(not(public_phy))]
    let _ = write!(buf, "{info}");
    // Public Zigbee key types can include raw bytes in debug output.
    #[cfg(public_phy)]
    let _ = write!(buf, "Zigbee panic at {:?}", info.location());
    unsafe { crate::platform::ziggurat_platform_panic(buf.bytes.as_ptr(), buf.len) };
    loop {}
}

pub(crate) mod executor {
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
