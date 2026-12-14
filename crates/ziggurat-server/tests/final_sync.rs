//! Real process exits on a synthetic PAN. No physical AP or radio.
use futures_util::{SinkExt, StreamExt};
use ring::digest::{SHA256, digest};
use std::fs::{self, File};
use std::net::{TcpListener, UdpSocket};
use std::os::unix::fs::MetadataExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use ziggurat_protocol as proto;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    fn stop(mut self, signal: &str) -> ExitStatus {
        assert!(
            Command::new("kill")
                .arg(signal)
                .arg(self.0.id().to_string())
                .status()
                .unwrap()
                .success()
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "coordinator stop timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[tokio::test]
async fn fabric_final_checkpoint_requires_a_quiescent_successful_stop() {
    const EUI: &str = "0200000000000abc";
    const AP: &str = "0200000000010001";
    let dir = std::env::temp_dir().join(format!("zloe-final-{}", std::process::id()));
    let kit = dir.join(AP);
    assert!(
        Command::new(env!("CARGO_BIN_EXE_zloe-provision"))
            .arg("--fabric")
            .arg(&dir)
            .arg("--output")
            .arg(&kit)
            .args([
                "--coordinator-eui",
                EUI,
                "--coordinator-ip",
                "127.0.0.1",
                "--channel",
                "25",
                "--router-eui",
                AP,
                "--router-nwk",
                "3141"
            ])
            .status()
            .unwrap()
            .success()
    );
    let ap = UdpSocket::bind("127.0.0.1:0").unwrap();
    let inventory = format!("v1\n{AP} {}\n", ap.local_addr().unwrap());
    fs::write(dir.join("aps.txt"), &inventory).unwrap();
    let marker = dir.join("coordinator.final");
    let snapshot = dir.join("coordinator.snapshot");
    let floor = dir.join("coordinator.floor");
    let conf = File::open(dir.join("coordinator.conf")).unwrap();
    let ap_dir = File::open(&kit).unwrap();
    for (signal, corrupt) in [
        ("-TERM", false),
        ("-KILL", false),
        ("-INT", false),
        ("-TERM", true),
    ] {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let mut server = Server(
            Command::new(env!("CARGO_BIN_EXE_ziggurat"))
                .env_remove("NOTIFY_SOCKET")
                .env("RUST_LOG", "warn")
                .arg("--fabric")
                .arg(&dir)
                .args([
                    "--coordinator-eui",
                    EUI,
                    "--zloe-security",
                    "psk",
                    "--zloe-port",
                    "19790",
                    "--listen",
                    &addr.to_string(),
                ])
                .spawn()
                .unwrap(),
        );
        let mut client = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                assert!(server.0.try_wait().unwrap().is_none());
                if let Ok((client, _)) = connect_async(format!("ws://{addr}")).await {
                    return client;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(!marker.exists());
        assert!(conf.try_lock().is_err());
        assert!(ap_dir.try_lock().is_err());
        let mut next_seq = None;
        if corrupt {
            fs::write(&floor, "invalid\n").unwrap();
        } else if signal == "-TERM" {
            // Change the APS sequence after the first tick. Keep this client
            // connected throughout shutdown, like a running Zigbee2MQTT.
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let bytes = fs::read(&snapshot).unwrap();
                    if let Some(seq) = proto::parse::<proto::RouterSnapshot>(&bytes)
                        .unwrap()
                        .aps_seq
                    {
                        next_seq = Some(seq.wrapping_add(1));
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let group = vec![0x32, 4, 0, 0, 1, 0, 4, 1, 6, 0, 1, 0, 30, 0, 3, 0, 17, 1, 1];
                client.send(Message::Binary(group.into())).await.unwrap();
                loop {
                    let data = client.next().await.unwrap().unwrap().into_data();
                    if data.first() == Some(&0x32) {
                        assert_eq!(data.as_ref(), &[0x32, 5, 0, 0]);
                        break;
                    }
                }
            })
            .await
            .unwrap();
        }
        let status = server.stop(signal);
        conf.try_lock().unwrap();
        ap_dir.try_lock().unwrap();
        assert_eq!(fs::read_to_string(dir.join("aps.txt")).unwrap(), inventory);
        if signal == "-KILL" || corrupt {
            assert!(!status.success());
            assert!(!marker.exists());
        } else {
            assert!(status.success());
            let bytes = fs::read(&snapshot).unwrap();
            let saved = proto::parse::<proto::RouterSnapshot>(&bytes).unwrap();
            assert!(saved.aps_seq.is_some());
            if next_seq.is_some() {
                assert_eq!(saved.aps_seq, next_seq);
            }
            let state = saved.config.state;
            assert_eq!(
                fs::read_to_string(&floor).unwrap(),
                format!(
                    "{EUI} {} {}\n",
                    state.network_key_tx_counter, state.aps_frame_counter
                )
            );
            assert_eq!(fs::metadata(&marker).unwrap().mode() & 0o777, 0o600);
            assert_eq!(fs::read(&marker).unwrap(), digest(&SHA256, &bytes).as_ref());
        }
        ap_dir.unlock().unwrap();
        conf.unlock().unwrap();
    }
    fs::remove_dir_all(dir).unwrap();
}
