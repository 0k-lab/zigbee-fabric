//! Kill only the child started by this test. No APs, no live network state.
use std::io::{BufRead, BufReader};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_fabric-coordinator");

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn process_crash_advances_both_reservations() {
    let dir = std::env::temp_dir().join(format!("fabric-process-{}", std::process::id()));
    let init = || {
        Command::new(BIN)
            .arg("init")
            .arg(&dir)
            .arg("20")
            .output()
            .unwrap()
            .status
    };
    assert!(init().success());
    assert!(!init().success());
    let port = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
        .to_string();
    let start = || {
        let mut child = Running(
            Command::new(BIN)
                .arg("run")
                .arg(&dir)
                .arg(&port)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let stdout = child.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(BufReader::new(stdout).lines().next());
        });
        let line = rx
            .recv_timeout(Duration::from_secs(25))
            .unwrap()
            .unwrap()
            .unwrap();
        let field = |prefix: &str| {
            line.split_whitespace()
                .find_map(|s| s.strip_prefix(prefix))
                .unwrap()
                .to_owned()
        };
        assert!(line.starts_with("Ready 127.0.0.1:"));
        assert_eq!(field("channel="), "20");
        let counters = [field("nwk_tx="), field("aps_tx=")].map(|n| n.parse::<u32>().unwrap());
        (child, field("pan="), counters)
    };
    let (first, pan, before) = start();
    drop(first);
    let (second, same_pan, after) = start();
    assert_eq!(pan, same_pan);
    assert!(after[0] > before[0] && after[1] > before[1]);
    eprintln!("NWK/APS across process crash {before:?} -> {after:?}");
    drop(second);
    std::fs::remove_dir_all(dir).unwrap();
}
