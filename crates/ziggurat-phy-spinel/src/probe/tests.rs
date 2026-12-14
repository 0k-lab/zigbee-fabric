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
    NoBuffers,
    WrongMatchFlag,
    MissingEntry,
    IdempotentRemove,
    IgnoredInsert,
    ClearFailure,
}

// Decode the actual HDLC stream. Only the commands below are legal.
async fn exercise(fault: Fault, source_match: bool) {
    let phy = SpinelPhy::<TokioRuntime>::new();
    let pins = ApIdentity::new(Eui64::from_be_bytes(FACTORY), Eui64::from_be_bytes(AP)).unwrap();
    let (host, mut peer) = tokio::io::duplex(1024);
    let (rd, wr) = tokio::io::split(host);
    let mut enabled = false;
    let mut mac = [0; 8];
    let mut matching = false;
    let mut present = [false; 2];
    let mut inserts = [0; 2];
    let mut ignored_clear = false;
    let (mut writes, mut resets) = (0, 0);
    let rcp = async {
        let mut parser = SpinelProtocol::new();
        let mut buf = [0; 256];
        loop {
            let n = peer.read(&mut buf).await.unwrap();
            assert_ne!(n, 0);
            for mut frame in parser.parse_frames_from_bytes(&buf[..n]) {
                let payload = &mut frame.payload;
                let mut reply = PropValueIs;
                match (frame.command_id, payload.as_slice()) {
                    (PropValueGet, [32]) => payload.push(enabled as u8),
                    (PropValueGet, [55]) => payload.push((fault == Fault::ActiveRx) as u8),
                    (PropValueGet, [8]) => payload.extend(if fault == Fault::OtherRadio {
                        AP
                    } else {
                        FACTORY
                    }),
                    (PropValueGet, [52]) => payload.extend(mac),
                    (PropValueGet, [0x83, 0x26]) if source_match => {
                        payload.push((matching && fault != Fault::WrongMatchFlag) as u8);
                    }
                    (PropValueSet, [0x83, 0x26, value @ 0..=1]) if source_match => {
                        assert!(enabled);
                        matching = *value != 0;
                    }
                    (command, [id @ 0x84..=0x85, 0x26, item @ ..]) if source_match => {
                        assert!(enabled && matching);
                        let index = usize::from(id - 0x84);
                        if !item.is_empty() {
                            let wanted: &[u8] = if index == 0 {
                                &[0x5a, 0x31]
                            } else {
                                &[2, 0x13, 0x7e, 0x7d, 4, 5, 6, 0x8b]
                            };
                            assert_eq!(item, wanted);
                        }
                        match command {
                            PropValueSet => {
                                if item.is_empty() && fault == Fault::ClearFailure && !ignored_clear
                                {
                                    ignored_clear = true;
                                } else {
                                    present[index] =
                                        !item.is_empty() && fault != Fault::MissingEntry;
                                }
                                *payload = if index == 1
                                    && fault == Fault::NoBuffers
                                    && !item.is_empty()
                                {
                                    vec![0, 11]
                                } else {
                                    vec![0, 0]
                                };
                            }
                            PropValueInsert => {
                                assert!(!item.is_empty() && !present[index]);
                                inserts[index] += 1;
                                present[index] = fault != Fault::IgnoredInsert;
                                reply = PropValueInserted;
                            }
                            PropValueRemove => {
                                assert!(!item.is_empty());
                                if present[index] || fault == Fault::IdempotentRemove {
                                    reply = PropValueRemoved;
                                    present[index] = false;
                                } else {
                                    *payload = if index == 0 {
                                        vec![0, 0x8a, 0x80, 1]
                                    } else {
                                        vec![0, 20]
                                    };
                                }
                            }
                            _ => panic!("unexpected source match command {command:?}"),
                        }
                    }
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
                        assert!(!matching && !present.contains(&true));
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
                frame.command_id = reply;
                let data = HdlcLiteFrame {
                    data: frame.to_bytes(),
                }
                .to_bytes_with_flags();
                peer.write_all(&data).await.unwrap();
            }
        }
    };
    let check = async {
        if source_match {
            phy.probe_source_match(pins).await
        } else {
            phy.probe_ap_address(pins).await
        }
    };
    tokio::select! {
        _ = rcp => panic!("RCP closed"),
        e = phy.run(FromTokio::new(rd), FromTokio::new(wr)) => panic!("{e}"),
        result = check => {
            assert_eq!(result.is_ok(), fault == Fault::None, "{fault:?} {result:?}");
            if fault == Fault::IdempotentRemove {
                assert!(result.unwrap_err().to_string().contains("membership inconclusive"));
            }
        },
    }
    let cycles = match fault {
        Fault::None | Fault::SecondCycle => 2,
        Fault::ActiveRx | Fault::OtherRadio => 0,
        _ => 1,
    };
    assert!(!enabled);
    if source_match && fault == Fault::None {
        assert_eq!(inserts, [4, 4]);
    }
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
        tokio::time::timeout(Duration::from_secs(2), exercise(fault, false))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn both_source_match_lists_require_membership_evidence_and_cleanup() {
    for fault in [
        Fault::None,
        Fault::NoBuffers,
        Fault::WrongMatchFlag,
        Fault::MissingEntry,
        Fault::IdempotentRemove,
        Fault::IgnoredInsert,
        Fault::ClearFailure,
    ] {
        tokio::time::timeout(Duration::from_secs(2), exercise(fault, true))
            .await
            .unwrap();
    }
}
