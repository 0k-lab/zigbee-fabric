//! Offline CLI handover from a synthetic mixed kit. No UART, sockets or live state.
use ring::digest::{SHA256, digest};
use std::fs::{self, DirBuilder, File, Permissions};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::process::Command;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn handover_consumes_only_one_fenced_and_independently_pinned_export() {
    let root = std::env::temp_dir().join(format!("zloe-handover-{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&root).unwrap();
    let src = root.join("retired");
    let dst = root.join("staged");
    let common = [
        "--coordinator-eui",
        "0011223344556677",
        "--router-eui",
        "00112233445566aa",
        "--router-nwk",
        "1234",
    ];
    assert!(
        Command::new(env!("CARGO_BIN_EXE_zloe-provision"))
            .args(common)
            .args([
                "--channel",
                "25",
                "--coordinator-ip",
                "10.0.0.1",
                "--output"
            ])
            .arg(&src)
            .status()
            .unwrap()
            .success()
    );
    let read = |file: &str| fs::read(src.join(file)).unwrap();
    let write = |file: &str, b: &[u8]| {
        fs::write(src.join(file), b).unwrap();
        fs::set_permissions(src.join(file), Permissions::from_mode(0o600)).unwrap();
    };
    let mut link = read("linux.state");
    let config = read("configure.bin");
    let pin = digest(
        &SHA256,
        &[&config[19..27], &config[17..19], &link[..40]].concat(),
    );
    for file in ["backbone.key", "peer.bin", "configure.bin", "start.bin"] {
        fs::remove_file(src.join(file)).unwrap();
    }
    let mut raw = read("coordinator.snapshot");
    write("coord.eui", &raw[17..25]);
    let seal = || {
        let mut hashes = Vec::new();
        for file in [
            "linux.state",
            "coordinator.conf",
            "coordinator.snapshot",
            "coord.eui",
        ] {
            hashes.extend_from_slice(digest(&SHA256, &read(file)).as_ref());
        }
        let seal = digest(&SHA256, &hashes);
        write("pilot.stopped", seal.as_ref());
        write("pilot.retired", seal.as_ref());
        hex(seal.as_ref())
    };
    let run = |seal: &str, pin: &str| {
        Command::new(env!("CARGO_BIN_EXE_zloe-handover"))
            .args(common)
            .args([
                "--coordinator-ip",
                "10.0.0.2",
                "--router-ip",
                "10.0.0.3",
                "--ap-pin",
                pin,
                "--seal-sha256",
                seal,
                "--retired",
            ])
            .arg(&src)
            .arg("--output")
            .arg(&dst)
            .output()
            .unwrap()
    };
    let pin = hex(pin.as_ref());
    let reject = |seal: &str, pin: &str| {
        assert!(!run(seal, pin).status.success());
        assert!(!dst.exists() && src.join("pilot.retired").is_file());
    };
    reject(&seal(), &pin); // fresh v1 state
    link[40..48].copy_from_slice(&4096u64.to_be_bytes());
    link[48] = 128;
    link[63] = 32;
    write("linux.state", &link);
    reject(&seal(), &pin);
    raw[0] = 2;
    raw[42..46].copy_from_slice(&17000001u32.to_le_bytes());
    raw[81..85].copy_from_slice(&17000002u32.to_le_bytes());
    raw.push(42);
    write("coordinator.snapshot", &raw);
    let final_seal = seal();
    reject(&"00".repeat(32), &pin);
    reject(&final_seal, &"11".repeat(32));
    write("pilot.retired", &[0; 32]);
    reject(&final_seal, &pin);
    assert_eq!(seal(), final_seal);
    write("pilot.active", &[]);
    reject(&final_seal, &pin);
    fs::remove_file(src.join("pilot.active")).unwrap();
    let saved = root.join("link");
    fs::rename(src.join("linux.state"), &saved).unwrap();
    symlink(&saved, src.join("linux.state")).unwrap();
    reject(&final_seal, &pin);
    fs::rename(saved, src.join("linux.state")).unwrap();
    for lock in ["coord.eui", "coordinator.conf", ""] {
        let file = File::open(src.join(lock)).unwrap();
        file.try_lock().unwrap();
        reject(&final_seal, &pin);
    }
    raw[95] ^= 1;
    write("coordinator.snapshot", &raw);
    reject(&final_seal, &pin);
    raw[95] ^= 1;
    write("coordinator.snapshot", &raw);
    let result = run(&final_seal, &pin);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let staged = |name: &str| fs::read(dst.join(name)).unwrap();
    assert!(staged("00112233445566aa/linux.state") == link);
    assert!(staged("coordinator.snapshot") == raw);
    assert_eq!(staged("00112233445566aa/linux.state.floor").len(), 32);
    assert!(staged("coordinator.floor") == b"0011223344556677 17000001 17000002\n");
    assert!(staged("aps.txt") == b"v1\n00112233445566aa 10.0.0.3:19790\n");
    assert!(
        staged("issued-00112233445566aa") == format!("1234 {}\n", hex(&link[32..40])).as_bytes()
    );
    assert!(
        staged("coordinator.conf")
            .ends_with(b"coordinator_eui=0011223344556677\ncoordinator_ip=10.0.0.2\n")
    );
    assert!(src.join("pilot.consumed").exists() && !src.join("pilot.retired").exists());
    assert!(!src.join("linux.state").exists() && !src.join("coordinator.snapshot").exists());
    fs::rename(&dst, root.join("final")).unwrap();
    assert!(!run(&final_seal, &pin).status.success() && !dst.exists());
    fs::remove_dir_all(root).unwrap();
}
