use super::*;
use alloc::vec;
use embedded_io_adapters::tokio_1::FromTokio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use ziggurat_runtime::runtime::TokioRuntime;
use ziggurat_spinel::{HdlcLiteFrame, SpinelCommandId::*, SpinelProtocol};

const FACTORY: [u8; 8] = [0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77];
const AP: [u8; 8] = [2, 0x7e, 0x7d, 4, 5, 6, 7, 8];

#[test]
fn reject_shared_or_unpinned_identities() {
    let radio = Eui64::from_be_bytes(FACTORY);
    let router = Eui64::from_be_bytes(AP);
    for invalid in [radio, Eui64([4; 8]), Eui64([3; 8]), Eui64(AP)] {
        assert!(ApIdentity::new(radio, invalid).is_err());
    }
    assert!(ApIdentity::new(router, router).is_err());
    let pins = ApIdentity::new(radio, router).unwrap();
    pins.check(radio, router).unwrap();
    assert!(pins.check(router, router).is_err());
    assert!(pins.check(radio, Eui64([2; 8])).is_err());
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Fault {
    None,
    OtherRadio,
    ActiveRx,
    Rejected,
    Ignored,
    Reversed,
    ResetWatchdog,
    NotCleared,
    SecondCycle,
}

// Decode the actual HDLC stream. Only the commands below are legal.
async fn exercise(fault: Fault) {
    let phy = SpinelPhy::<TokioRuntime>::new();
    let pins = ApIdentity::new(Eui64::from_be_bytes(FACTORY), Eui64::from_be_bytes(AP)).unwrap();
    let (host, mut peer) = tokio::io::duplex(1024);
    let (rd, wr) = tokio::io::split(host);
    let mut enabled = false;
    let mut mac = [0; 8];
    let (mut writes, mut resets) = (0, 0);
    let rcp = async {
        let mut parser = SpinelProtocol::new();
        let mut buf = [0; 256];
        loop {
            let n = peer.read(&mut buf).await.unwrap();
            assert_ne!(n, 0);
            for mut frame in parser.parse_frames_from_bytes(&buf[..n]) {
                let payload = &mut frame.payload;
                match (frame.command_id, payload.as_slice()) {
                    (PropValueGet, [32]) => payload.push(enabled as u8),
                    (PropValueGet, [55]) => payload.push((fault == Fault::ActiveRx) as u8),
                    (PropValueGet, [8]) => payload.extend(if fault == Fault::OtherRadio {
                        AP
                    } else {
                        FACTORY
                    }),
                    (PropValueGet, [52]) => payload.extend(mac),
                    (PropValueSet, [32, v @ 0..=1]) => {
                        assert_ne!(enabled, *v != 0);
                        enabled = *v != 0;
                    }
                    (PropValueSet, [52, addr @ ..]) => {
                        assert!(enabled);
                        assert_eq!(addr, AP);
                        writes += 1;
                        match fault {
                            Fault::Rejected => *payload = vec![0, 4],
                            Fault::Ignored => {}
                            Fault::SecondCycle if resets == 1 => {}
                            Fault::Reversed => mac = Eui64::from_be_bytes(AP).to_bytes(),
                            _ => mac = AP,
                        }
                    }
                    (Reset, [2]) => {
                        assert!(!enabled);
                        assert_eq!(frame.header.transaction_id, 0);
                        resets += 1;
                        if fault != Fault::NotCleared {
                            mac = [0; 8];
                        }
                        *payload = vec![
                            0,
                            if fault == Fault::ResetWatchdog {
                                120
                            } else {
                                112
                            },
                        ];
                    }
                    _ => panic!("unexpected RCP operation {frame:?}"),
                }
                frame.command_id = PropValueIs;
                let data = HdlcLiteFrame {
                    data: frame.to_bytes(),
                }
                .to_bytes_with_flags();
                peer.write_all(&data).await.unwrap();
            }
        }
    };
    tokio::select! {
        _ = rcp => panic!("RCP closed"),
        e = phy.run(FromTokio::new(rd), FromTokio::new(wr)) => panic!("{e}"),
        result = phy.probe_ap_address(pins) => assert_eq!(result.is_ok(), fault == Fault::None, "{fault:?} {result:?}"),
    }
    let cycles = match fault {
        Fault::None | Fault::SecondCycle => 2,
        Fault::ActiveRx | Fault::OtherRadio => 0,
        _ => 1,
    };
    assert!(!enabled);
    assert_eq!((writes, resets), (cycles, cycles), "{fault:?}");
}

#[tokio::test]
async fn verify_two_sleeping_cycles_and_reject_faults() {
    for fault in [
        Fault::None,
        Fault::OtherRadio,
        Fault::ActiveRx,
        Fault::Rejected,
        Fault::Ignored,
        Fault::Reversed,
        Fault::ResetWatchdog,
        Fault::NotCleared,
        Fault::SecondCycle,
    ] {
        tokio::time::timeout(Duration::from_secs(2), exercise(fault))
            .await
            .unwrap();
    }
}
