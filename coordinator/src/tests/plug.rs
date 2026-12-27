//! One isolated RF hop, managed Ethernet and the actual staged MQTT client.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use ziggurat_driver::ziggurat_zigbee::{
    Instant,
    zcl::{
        application::{Application, Endpoint},
        cluster::{Access, Attribute, Cluster, Outcome},
        clusters::basic::Basic,
        foundation::Status,
        frame::ZclHeader,
        types::{AttributeValue, DataType},
    },
};

#[derive(Debug)]
struct Relay;
// This trial runs alone in its own test process. The upstream stack
// accepts a function pointer for the application factory.
static RELAY: AtomicBool = AtomicBool::new(false);

impl Cluster for Relay {
    fn id(&self) -> u16 {
        6
    }
    fn attributes(&self) -> &[Attribute] {
        &[Attribute {
            id: 0,
            data_type: DataType::Bool,
            access: Access::Read,
        }]
    }
    fn read(&self, id: u16, _: Instant) -> AttributeValue {
        assert_eq!(id, 0);
        AttributeValue::Bool(RELAY.load(Ordering::SeqCst))
    }
    fn command(&mut self, header: &ZclHeader, payload: &[u8], _: Instant) -> Outcome {
        assert!(payload.is_empty() && header.command_id <= 1);
        RELAY.store(header.command_id == 1, Ordering::SeqCst);
        Outcome::Status(Status::Success)
    }
}

#[test]
#[ignore = "run with tools/test-compat.sh"]
fn mqtt_plug_recovery() {
    run_trial(90, trial);
}

async fn trial(f: &Fixture) {
    let [host, hub] = ports();
    let mut cfg = config(hub);
    let id = Eui64([2; 8]);
    let peer = Zls2Peer {
        addr: ([127, 0, 0, 1], cfg.port).into(),
        eui64: id,
        nwk: Nwk(2),
        state: state(&f.0, 2, 1),
    };
    let pan = Pan {
        eui: TC,
        id: CREDENTIALS.pan_id,
        extended: CREDENTIALS.extended_pan_id,
        channel: 25,
    };
    pan.create(&f.path(), CREDENTIALS.network_key, 0).unwrap();
    let host_node = Coordinator::start(&f.path(), host, vec![peer.clone()])
        .await
        .unwrap();
    let medium = SimMedium::default();
    let radio = medium.radio();
    let child_radio = medium.radio();
    medium.connect(&radio, &child_radio);
    cfg.static_peers.push(([127, 0, 0, 1], host).into());
    cfg.psk_state = Some(state(&f.0, 2, (1u64 << 63) | 2));
    let ap = provision(
        Arc::new(ZloePhy::new(radio, cfg).await.unwrap()),
        id,
        peer.nwk,
        25,
    )
    .await;
    wait_for_links(&host_node, &[peer]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let stack = host_node.driver.stack().unwrap();
    let server = tokio::spawn(crate::client::serve(
        listener,
        stack.clone(),
        host_node.driver.notifications(),
        host_node.ingress.clone(),
        false,
    ));
    let mut client = Peer(
        Command::new("node")
            .arg(std::env::var_os("FABRIC_MQTT").unwrap())
            .arg("--standalone-plug")
            .current_dir(&f.0)
            .env("ZIGGURAT_URL", url)
            .env("ZIGGURAT_EXPECTED_IEEE", "0x0101010101010101")
            .env("ZIGGURAT_PAN_ID", pan.id.0.to_string())
            .env(
                "ZIGGURAT_EXT_PAN_ID",
                pan.extended.0.map(|b| format!("{b:02x}")).concat(),
            )
            .spawn()
            .unwrap(),
    );
    client.wait_for(f.0.join("admit")).await;
    let router = ap.stack().unwrap();
    while router.state.core.lock().permitting_joins_until.is_none() {
        assert!(client.0.try_wait().unwrap().is_none());
        sleep(Duration::from_millis(20)).await;
    }
    let plug = Arc::new(Ziggurat::new(
        Arc::new(child_radio),
        TokioSpawner::default(),
        || {
            Application::new(vec![Endpoint {
                endpoint: 1,
                profile_id: 260,
                device_id: 81,
                device_version: 0,
                servers: vec![Box::new(Basic::new("Lab", "lumi.plug")), Box::new(Relay)],
                client_clusters: vec![],
            }])
        },
        |_| MemoryNvram::default(),
    ));
    let task = plug.clone();
    let run = tokio::spawn(async move { task.run().await });
    let ieee_address = Eui64([0xa0; 8]);
    let joined = plug
        .steer(SteeringConfig {
            ieee_address,
            tc_link_key: WELL_KNOWN_LINK_KEY,
            extended_pan_id: None,
            primary_channels: ChannelMask(1 << 25),
            secondary_channels: ChannelMask(0),
            scan_duration: 4,
        })
        .await
        .unwrap();
    client.wait_for(f.0.join("switched")).await;
    assert!(stack.state.core.lock().has_unique_link_key(ieee_address));
    assert!(joined.state.core.lock().has_unique_link_key(TC));
    assert!(RELAY.swap(false, Ordering::SeqCst));
    // The device changes locally. Its unsolicited report must reach MQTT.
    request_aps(&plug, Nwk(0), vec![0x18, 201, 10, 0, 0, 16, 0])
        .delivered()
        .await
        .unwrap();
    while client.0.try_wait().unwrap().is_none() {
        sleep(Duration::from_millis(20)).await;
    }
    assert!(client.0.wait().unwrap().success());
    assert!(RELAY.load(Ordering::SeqCst));
    assert!(router.state.core.lock().permitting_joins_until.is_none());
    server.abort();
    let _ = server.await;
    drop(stack);
    plug.shutdown().await.unwrap();
    run.abort();
    ap.shutdown().await.unwrap();
    host_node.stop().await.unwrap();
}
