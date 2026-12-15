//! Public RadioPhy delivers each received frame to every open stream.
//! The OpenThread task alone creates streams and feeds the Ethernet queue.
use super::{CriticalSectionRawMutex, RxFrame, BACKBONE_RX_DEPTH};
use core::sync::atomic::{AtomicUsize, Ordering};
use embassy_sync::pubsub::{PubSubChannel, Subscriber};

// Match the public OtLinkPhy's four radio subscribers.
const LIMIT: usize = 4;
static RX: PubSubChannel<CriticalSectionRawMutex, RxFrame, BACKBONE_RX_DEPTH, LIMIT, 0> =
    PubSubChannel::new();
static READERS: AtomicUsize = AtomicUsize::new(0);

pub struct Reader(
    Subscriber<'static, CriticalSectionRawMutex, RxFrame, BACKBONE_RX_DEPTH, LIMIT, 0>,
);

impl Reader {
    pub async fn receive(&mut self) -> RxFrame {
        self.0.next_message_pure().await
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        READERS.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn subscribe() -> Reader {
    let reader = RX.subscriber().expect("too many ZLOE streams");
    READERS.fetch_add(1, Ordering::Relaxed);
    Reader(reader)
}

// Embassy accepts and discards a publish without readers. Reject it before
// recording a sequence number or sending an ACK. Never evict unread frames.
pub fn ready() -> bool {
    READERS.load(Ordering::Relaxed) != 0 && !RX.is_full()
}

pub fn enqueue(frame: RxFrame) -> bool {
    ready() && RX.immediate_publisher().try_publish(frame).is_ok()
}

#[test]
fn ethernet_requires_space_for_every_reader() {
    let frame = |timestamp_us| RxFrame {
        psdu: Default::default(),
        channel: 20,
        rssi: -20,
        lqi: 255,
        timestamp_us,
        acked_frame_pending: false,
    };
    assert!(!enqueue(frame(0)));
    let mut fast = subscribe();
    let mut slow = subscribe();
    for n in 1..=BACKBONE_RX_DEPTH as u64 {
        assert!(enqueue(frame(n)));
        assert_eq!(fast.0.try_next_message_pure().unwrap().timestamp_us, n);
    }
    assert!(!ready());
    assert!(!enqueue(frame(99)));
    assert_eq!(slow.0.try_next_message_pure().unwrap().timestamp_us, 1);
    assert!(enqueue(frame(99)));
    drop(slow);
    assert_eq!(fast.0.try_next_message_pure().unwrap().timestamp_us, 99);
    drop(fast);
    assert!(!ready());
}
