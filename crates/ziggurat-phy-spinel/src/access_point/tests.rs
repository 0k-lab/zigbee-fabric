use super::*;
use alloc::{collections::BTreeMap, vec};
use embedded_io_adapters::tokio_1::FromTokio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use ziggurat_ieee_802154::types::PanId;
use ziggurat_runtime::runtime::TokioRuntime;
use ziggurat_spinel::{HdlcLiteFrame, SpinelCommandId::*, SpinelProtocol};

const FACTORY: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const AP: [u8; 8] = [2, 0x7e, 0x7d, 4, 5, 6, 7, 8];

#[derive(Debug, PartialEq, Clone, Copy)]
enum Fault {
    None,
    Power(i8),
    InconsistentPower,
    ChangedRadio,
    WrongMac,
    WrongReadback(SpinelPropertyId),
    Rejected(SpinelPropertyId),
    FailedUpdate,
    FailedClear,
    FailedReset,
    ResetOnEnable,
}

fn frame(channel: Option<u8>) -> TxFrame {
    TxFrame {
        psdu: Default::default(),
        channel,
        csma_ca: true,
        max_frame_retries: 0,
        max_csma_backoffs: 0,
        security_processed: false,
        tx_at: None,
    }
}

async fn exercise(fault: Fault) {
    let factory = Eui64::from_be_bytes(FACTORY);
    let local = Eui64::from_be_bytes(AP);
    let pins = ApIdentity::new(factory, local).unwrap();
    #[cfg(public_phy)]
    let phy = SpinelPhy::<TokioRuntime>::access_point(pins, -10);
    #[cfg(not(public_phy))]
    let phy = SpinelPhy::<TokioRuntime>::access_point(pins);
    let config = RadioConfig {
        channel: 25,
        #[cfg(not(public_phy))]
        tx_power: -10,
        short_address: Nwk(0x1234),
        extended_address: if fault == Fault::WrongMac {
            factory
        } else {
            local
        },
        pan_id: PanId(0x4567),
        promiscuous: false,
        rx_on_when_idle: true,
        frame_pending_short: vec![Nwk(0x3456)],
        frame_pending_extended: vec![factory],
    };
    let (host, mut peer) = tokio::io::duplex(1024);
    let (rd, wr) = tokio::io::split(host);
    let (mut resets, mut enables, mut tx, mut writes) = (0, 0, 0, 0);
    let rcp = async {
        let mut parser = SpinelProtocol::new();
        let mut buf = [0; 256];
        let initial = || {
            BTreeMap::from([
                (PhyEnabled as u32, vec![0]),
                (MacRawStreamEnabled as u32, vec![0]),
                (Mac154Laddr as u32, vec![0; 8]),
                (Hwaddr as u32, FACTORY.to_vec()),
                (MacSrcMatchEnabled as u32, vec![0]),
            ])
        };
        let mut state = initial();
        let mut verified = BTreeMap::new();
        let mut pending = None;
        let mut injected = false;
        loop {
            let n = peer.read(&mut buf).await.unwrap();
            assert_ne!(n, 0);
            for mut f in parser.parse_frames_from_bytes(&buf[..n]) {
                let (id, item) = packed_uint21_deserialize(&f.payload).unwrap();
                let prop = SpinelPropertyId::try_from(id).unwrap();
                match f.command_id {
                    Reset => {
                        assert_eq!(f.payload, [2]);
                        // One extra reset simulates loss of state while running.
                        let active = u8::from(resets == 1 && fault == Fault::None);
                        assert_eq!(state[&(PhyEnabled as u32)], [active]);
                        assert_eq!(state[&(MacRawStreamEnabled as u32)], [active]);
                        assert_eq!(state[&(MacSrcMatchEnabled as u32)], [active]);
                        resets += 1;
                        state = initial();
                        if resets == 1 && fault == Fault::ChangedRadio {
                            state.insert(Hwaddr as u32, AP.to_vec());
                        }
                        if resets == 2 && fault == Fault::FailedReset {
                            state.insert(Mac154Laddr as u32, AP.to_vec());
                        }
                        verified.clear();
                        f.payload = vec![0, 112];
                    }
                    PropValueGet => {
                        assert!(item.is_empty());
                        let mut value = state[&id].clone();
                        if pending.take() == Some(prop)
                            && !injected
                            && fault == Fault::WrongReadback(prop)
                        {
                            injected = true;
                            value[0] ^= 1;
                        }
                        verified.insert(id, value.clone());
                        f.payload.extend(value);
                    }
                    PropValueSet if prop == StreamRaw => {
                        assert_eq!(verified[&(MacRawStreamEnabled as u32)], [1]);
                        tx += 1;
                        f.payload = vec![0, 0];
                    }
                    PropValueSet => {
                        writes += 1;
                        if prop == MacRawStreamEnabled && item == [1] {
                            enables += 1;
                            for (p, v) in [
                                (Hwaddr, FACTORY.as_slice()),
                                (PhyEnabled, &[1]),
                                (PhyChan, &[25]),
                                (
                                    PhyTxPower,
                                    if fault == Fault::Power(-11) {
                                        &[245]
                                    } else {
                                        &[246]
                                    },
                                ),
                                (MacPromiscuousMode, &[0]),
                                (Mac154Laddr, &AP),
                                (Mac154Saddr, &[0x34, 0x12]),
                                (Mac154Panid, &[0x67, 0x45]),
                                (MacRxOnWhenIdleMode, &[1]),
                                (MacSrcMatchEnabled, &[1]),
                                (MacSrcMatchShortAddresses, &[0x56, 0x34]),
                                (MacSrcMatchExtendedAddresses, &FACTORY),
                                (MacRawStreamEnabled, &[0]),
                            ] {
                                assert_eq!(verified[&(p as u32)], v, "{p:?}");
                            }
                        }
                        verified.remove(&id);
                        if prop == MacRawStreamEnabled
                            && item == [1]
                            && fault == Fault::ResetOnEnable
                        {
                            state = initial();
                            f.header.transaction_id = 0;
                            f.payload = vec![0, 112];
                        } else if !injected
                            && (fault == Fault::Rejected(prop)
                                || (fault == Fault::FailedClear
                                    && state[&(MacRawStreamEnabled as u32)] == [0]
                                    && tx == 1
                                    && prop == MacSrcMatchShortAddresses)
                                || (fault == Fault::FailedUpdate
                                    && tx == 1
                                    && prop == MacSrcMatchExtendedAddresses))
                        {
                            injected = true;
                            f.payload = vec![0, 11];
                        } else if matches!(
                            prop,
                            MacSrcMatchShortAddresses
                                | MacSrcMatchExtendedAddresses
                                | MacRxOnWhenIdleMode
                        ) {
                            verified.insert(id, item.to_vec());
                            f.payload = vec![0, 0];
                        } else if prop == PhyTxPower
                            && matches!(fault, Fault::Power(_) | Fault::InconsistentPower)
                        {
                            assert_eq!(item, [246]);
                            let power = if let Fault::Power(dbm) = fault {
                                dbm as u8
                            } else {
                                245
                            };
                            state.insert(
                                id,
                                vec![if fault == Fault::InconsistentPower {
                                    246
                                } else {
                                    power
                                }],
                            );
                            *f.payload.last_mut().unwrap() = power;
                            pending = Some(prop);
                        } else {
                            state.insert(id, item.to_vec());
                            pending = Some(prop);
                        }
                    }
                    _ => panic!("unexpected frame {f:?}"),
                }
                f.command_id = PropValueIs;
                peer.write_all(&HdlcLiteFrame { data: f.to_bytes() }.to_bytes_with_flags())
                    .await
                    .unwrap();
            }
        }
    };
    let success = matches!(
        fault,
        Fault::None
            | Fault::FailedReset
            | Fault::FailedUpdate
            | Fault::FailedClear
            | Fault::Power(-11)
    );
    let driver = async {
        let mut resets = phy.subscribe_reset();
        assert!(phy.transmit(frame(None)).await.is_err());
        phy.reset().await.unwrap();
        resets.recv().await.unwrap();
        #[cfg(public_phy)]
        if fault == Fault::ChangedRadio {
            assert!(phy.hw_eui64().await.is_err());
        } else {
            assert_eq!(phy.hw_eui64().await.unwrap(), factory);
        }
        let started = phy.reconfigure(&config).await;
        if success {
            started.unwrap();
            if fault == Fault::None {
                phy.client.send_reset(SpinelResetReason::Stack);
                resets.recv().await.unwrap();
                assert!(phy.transmit(frame(None)).await.is_err());
                phy.reconfigure(&config).await.unwrap();
            }
            #[cfg(public_phy)]
            {
                phy.set_tx_power(-10).await.unwrap();
                assert!(phy.set_tx_power(0).await.is_err());
            }
            assert!(phy.lock().await.set_channel(13).await.is_err());
            assert!(
                phy.energy_detect(13, Duration::from_millis(1))
                    .await
                    .is_err()
            );
            assert!(phy.transmit(frame(Some(13))).await.is_err());
            assert_eq!(phy.transmit(frame(None)).await.unwrap(), TxResult::Acked);
            assert_eq!(
                phy.set_frame_pending_table(&[], &[]).await.is_err(),
                fault == Fault::FailedUpdate
            );
        } else {
            assert!(started.is_err(), "{fault:?}");
            if fault == Fault::ResetOnEnable {
                resets.recv().await.unwrap();
            }
        }
        if !success || fault == Fault::FailedUpdate {
            assert!(phy.access_point_failed());
            assert!(phy.transmit(frame(None)).await.is_err());
            assert!(phy.reconfigure(&config).await.is_err());
            phy.verify_idle().await.unwrap();
        }
        assert_eq!(
            phy.stop_access_point().await.is_err(),
            matches!(
                fault,
                Fault::FailedReset | Fault::FailedClear | Fault::ChangedRadio
            ),
            "{fault:?}"
        );
        assert!(phy.transmit(frame(None)).await.is_err());
        assert!(phy.reconfigure(&config).await.is_err());
        let q = resets.0.state.lock();
        assert!(!q.closed && q.items.is_empty());
    };
    tokio::select! {
        _ = rcp => panic!("RCP closed"),
        e = phy.run(FromTokio::new(rd),FromTokio::new(wr)) => panic!("{e}"),
        _ = driver => {}
    }
    assert_eq!(tx, usize::from(success));
    assert_eq!(
        enables,
        usize::from(
            success
                || matches!(
                    fault,
                    Fault::WrongReadback(MacRawStreamEnabled) | Fault::ResetOnEnable
                )
        ) + usize::from(fault == Fault::None)
    );
    assert_eq!(
        resets,
        match fault {
            Fault::ChangedRadio => 1,
            Fault::None => 3,
            _ => 2,
        }
    );
    if matches!(fault, Fault::ChangedRadio | Fault::WrongMac) {
        assert_eq!(writes, 0);
    }
}

#[tokio::test]
async fn gate_raw_until_verified_and_preserve_driver_reset_subscription() {
    for fault in [
        Fault::None,
        Fault::Power(-11),
        Fault::Power(-9),
        Fault::Power(-12),
        Fault::InconsistentPower,
        Fault::ChangedRadio,
        Fault::WrongMac,
        Fault::FailedUpdate,
        Fault::FailedClear,
        Fault::FailedReset,
        Fault::ResetOnEnable,
        Fault::Rejected(MacRxOnWhenIdleMode),
        Fault::Rejected(MacSrcMatchShortAddresses),
        Fault::Rejected(MacSrcMatchExtendedAddresses),
    ]
    .into_iter()
    .chain(
        [
            PhyEnabled,
            PhyChan,
            PhyTxPower,
            MacPromiscuousMode,
            Mac154Laddr,
            Mac154Saddr,
            Mac154Panid,
            MacSrcMatchEnabled,
            MacRawStreamEnabled,
        ]
        .map(Fault::WrongReadback),
    ) {
        tokio::time::timeout(Duration::from_secs(2), exercise(fault))
            .await
            .unwrap();
    }
}
