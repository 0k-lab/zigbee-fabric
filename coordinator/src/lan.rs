//! Read a provisioned Fabric inventory. The transfer owner checks the PAN and
//! network key and fences the previous process. Never synthesize an AP session.
use crate::store::{present, private};
use fabric_transport::Zls2Peer;
use ring::digest;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::Path;
use ziggurat_ieee_802154::types::{Eui64, Nwk};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid Fabric AP registry or checkpoint",
    )
}

fn text(path: &Path, max: u64) -> io::Result<String> {
    let mut s = String::new();
    private(path, false)?.take(max + 1).read_to_string(&mut s)?;
    if !s.is_ascii() || s.len() as u64 > max || s.contains('\r') {
        return Err(invalid());
    }
    Ok(s)
}

fn fixed<const N: usize>(path: &Path) -> io::Result<[u8; N]> {
    let mut f = private(path, false)?;
    if f.metadata()?.len() != N as u64 {
        return Err(invalid());
    }
    let mut data = [0; N];
    f.read_exact(&mut data)?;
    Ok(data)
}

fn id(eui: Eui64) -> String {
    format!("{:016x}", u64::from_le_bytes(eui.0))
}

struct Issued {
    eui: Eui64,
    nwk: Nwk,
    sender: u64,
}

// Include retired identities in collision checks. Their kits may be absent.
fn reservations(root: &Path, coordinator: Eui64) -> io::Result<HashMap<String, Issued>> {
    let mut records = HashMap::new();
    let mut nwks = HashSet::new();
    let mut senders = HashSet::new();
    let mut radios = HashSet::new();
    let mut hubs = HashSet::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(invalid)?;
        if let Some(factory) = name.strip_prefix("hub-radio-") {
            let radio = Eui64::try_from_hex(factory).map_err(|_| invalid())?;
            if factory != id(radio)
                || [[0; 8], [255; 8]].contains(&radio.0)
                || !radios.insert(factory.to_owned())
                || !hubs.insert(text(&entry.path(), 16)?)
            {
                return Err(invalid());
            }
        }
        let Some(key) = name.strip_prefix("issued-") else {
            continue;
        };
        let eui = Eui64::try_from_hex(key).map_err(|_| invalid())?;
        let record = text(&entry.path(), 22)?;
        let (nwk, sender) = record.trim_end().split_once(' ').ok_or_else(invalid)?;
        let nwk = Nwk::try_from_hex(nwk).map_err(|_| invalid())?;
        let sender = u64::from_str_radix(sender, 16).map_err(|_| invalid())?;
        if key != id(eui)
            || eui == coordinator
            || [[0; 8], [255; 8]].contains(&eui.0)
            || record != format!("{:04x} {sender:016x}\n", nwk.0)
            || !(1..0xfff8).contains(&nwk.0)
            || !(1..(1 << 63)).contains(&sender)
            || !nwks.insert(nwk)
            || !senders.insert(sender)
        {
            return Err(invalid());
        }
        records.insert(key.to_owned(), Issued { eui, nwk, sender });
    }
    // A physical EUI can be the historical coordinator, never an issued
    // router. Keep all reservations, even after revocation.
    if hubs.iter().any(|key| !records.contains_key(key))
        || radios.iter().any(|key| records.contains_key(key))
    {
        return Err(invalid());
    }
    Ok(records)
}

pub(crate) fn peers(root: &Path, coordinator: Eui64, local: Ipv4Addr) -> io::Result<Vec<Zls2Peer>> {
    load(root, coordinator, local, Mode::Runtime)
}

/// Read-only cold handover. The previous owner must have finished all writes.
pub(crate) fn preflight(
    root: &Path,
    coordinator: Eui64,
    local: Ipv4Addr,
) -> io::Result<Vec<Zls2Peer>> {
    load(root, coordinator, local, Mode::Transfer)
}

pub(crate) enum Mode<'a> {
    Runtime,
    Transfer,
    // Inventory edits validate the proposed set before its atomic publication.
    Registry(&'a str, &'a HashSet<Eui64>),
    Archive(&'a HashSet<Eui64>),
}

pub(crate) fn load(
    root: &Path,
    coordinator: Eui64,
    local: Ipv4Addr,
    mode: Mode<'_>,
) -> io::Result<Vec<Zls2Peer>> {
    private(root, true)?;
    let conf = text(&root.join("coordinator.conf"), 512)?;
    let identity = format!(
        "coordinator_eui={}\ncoordinator_ip={local}\n",
        id(coordinator)
    );
    if !conf.starts_with("durable=1\n")
        || !conf.ends_with(&format!("\n{identity}"))
        || conf.lines().count() != 7
    {
        return Err(io::Error::other(
            "LAN coordinator identity or address mismatch",
        ));
    }
    let records = reservations(root, coordinator)?;
    // At most one active entry for each issued address.
    let max = 3 + 39 * records.len() as u64;
    let stored;
    let inventory = match mode {
        Mode::Registry(value, _) if value.len() as u64 <= max => value,
        Mode::Registry(..) => return Err(invalid()),
        _ => {
            stored = text(&root.join("aps.txt"), max)?;
            &stored
        }
    };
    let mut lines = inventory.split_terminator('\n');
    if lines.next() != Some("v1") || !inventory.ends_with('\n') {
        return Err(invalid());
    }
    let mut peers = Vec::new();
    let mut seen = HashSet::new();
    let mut endpoints = HashSet::new();
    for line in lines {
        let (key, endpoint) = line.split_once(' ').ok_or_else(invalid)?;
        let ap = records.get(key).ok_or_else(invalid)?;
        let addr: SocketAddrV4 = endpoint.parse().map_err(|_| invalid())?;
        if endpoint != addr.to_string() || !seen.insert(key) || !endpoints.insert(addr) {
            return Err(invalid());
        }
        peers.push(Zls2Peer {
            eui64: ap.eui,
            nwk: ap.nwk,
            addr: addr.into(),
            state: root.join(key).join("linux.state"),
        });
    }
    Zls2Peer::check_lan(local, coordinator, &peers)?;
    let mut keys = HashSet::new();
    for (key, ap) in records {
        let bundle = root.join(&key);
        let active = seen.contains(key.as_str());
        if !active && (!matches!(mode, Mode::Transfer | Mode::Archive(_)) || !present(&bundle)?) {
            continue;
        }
        private(&bundle, true)?;
        let path = bundle.join("linux.state");
        let state = fixed::<64>(&path)?;
        let fingerprint = digest::digest(&digest::SHA256, &state[..32]);
        if state[32..40] != ap.sender.to_be_bytes() || !keys.insert(fingerprint.as_ref().to_vec()) {
            return Err(io::Error::other(
                "AP sender mismatch or duplicate transport key",
            ));
        }
        let floor = path.with_added_extension("floor");
        if !matches!(mode, Mode::Runtime) {
            if present(&path.with_added_extension("next"))?
                || present(&floor.with_added_extension("next"))?
            {
                return Err(io::Error::other("pending ZLS2 checkpoint"));
            }
            // A newly issued kit has no floor until the owner opens it.
            // Never relax the migration preflight for an unconfirmed peer.
            let confirmed = match mode {
                Mode::Transfer => active,
                Mode::Registry(_, seen) | Mode::Archive(seen) => seen.contains(&ap.eui),
                Mode::Runtime => unreachable!(),
            };
            if !confirmed && !matches!(mode, Mode::Transfer) && !present(&floor)? {
                if state[40..] != [0; 24] || state[..32] == [0; 32] {
                    return Err(invalid());
                }
            } else {
                Zls2Peer::verify_floor(ap.eui, &state, &fixed(&floor)?, confirmed)?;
            }
        } else {
            // Session::load_managed verifies the floor under the AP directory
            // lock and can complete an interrupted authenticated update.
            for file in [&floor, &path.with_added_extension("next")] {
                if present(file)? {
                    private(file, false)?;
                }
            }
        }
    }
    Ok(peers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Fixture;
    use ring::hmac;
    use std::fs::{DirBuilder, OpenOptions, Permissions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};

    const TC: Eui64 = Eui64([1; 8]);
    const LOCAL: Ipv4Addr = Ipv4Addr::new(10, 1, 2, 3);
    const AP: &str = "00112233445566aa";
    const ROW: &str = "00112233445566aa 10.1.2.4:19790\n";

    fn write(path: &Path, bytes: impl AsRef<[u8]>) {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .unwrap()
            .write_all(bytes.as_ref())
            .unwrap();
    }

    fn setup() -> Fixture {
        let f = Fixture::new();
        write(
            &f.0.join("coordinator.conf"),
            format!(
                "durable=1\nchannel=25\npan=1234\nepid=1234567800000000\nkey={}\ncoordinator_eui={}\ncoordinator_ip={LOCAL}\n",
                "42".repeat(16),
                id(TC)
            ),
        );
        write(&f.0.join("aps.txt"), format!("v1\n{ROW}"));
        write(&f.0.join(format!("issued-{AP}")), "1abc 0000000000000011\n");
        write(&f.0.join(format!("hub-radio-{}", id(TC))), AP);
        let bundle = f.0.join(AP);
        DirBuilder::new().mode(0o700).create(&bundle).unwrap();
        let mut state = [0; 64];
        state[..32].fill(42);
        state[39] = 17;
        state[46] = 16;
        state[48] = 128;
        state[63] = 12;
        write(&bundle.join("linux.state"), state);
        let mut ctx = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, &state[..32]));
        ctx.update(b"ZLS2 floor v1");
        ctx.update(&Eui64::from_hex(AP).0);
        ctx.update(&state[32..]);
        write(&bundle.join("linux.state.floor"), ctx.sign());
        f
    }

    #[test]
    fn stopped_inventory_requires_committed_state_and_preserves_files() {
        let f = setup();
        let check = || preflight(&f.0, TC, LOCAL);
        let active = check().unwrap();
        assert_eq!(active, peers(&f.0, TC, LOCAL).unwrap());
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].eui64, Eui64::from_hex(AP));
        assert_eq!(active[0].nwk, Nwk(0x1abc));
        let path = &active[0].state;
        let before = fs::read(path).unwrap();
        let pending = path.with_added_extension("next");
        write(&pending, &before);
        assert!(check().is_err());
        assert_eq!(fs::read(&pending).unwrap(), before);
        fs::remove_file(pending).unwrap();
        let mut stale = before.clone();
        stale[63] -= 1;
        write(path, &stale);
        assert!(check().is_err());
        assert_eq!(fs::read(path).unwrap(), stale);
        write(&f.0.join("aps.txt"), "v1\n");
        assert!(peers(&f.0, TC, LOCAL).unwrap().is_empty());
        assert!(check().is_err(), "inactive but present AP still checked");
        write(path, &before);
        assert!(check().unwrap().is_empty());
        let floor = path.with_added_extension("floor");
        fs::remove_file(&floor).unwrap();
        assert!(check().is_err());
        assert!(!floor.exists());
    }

    #[test]
    fn inventory_rejects_unknown_duplicate_or_foreign_bindings() {
        let f = setup();
        assert!(peers(&f.0, Eui64([2; 8]), LOCAL).is_err());
        assert!(peers(&f.0, TC, Ipv4Addr::LOCALHOST).is_err());
        let check = || peers(&f.0, TC, LOCAL);
        for row in [
            ROW.to_uppercase(),
            ROW.replace(AP, "00112233445566bb"),
            ROW.repeat(2),
            ROW.replace("10.1.2.4", "10.1.2.3"),
            ROW.replace("10.1.2.4", "127.0.0.1"),
            ROW.replace("19790", "19791"),
            ROW.trim_end().to_owned(),
        ] {
            write(&f.0.join("aps.txt"), format!("v1\n{row}"));
            assert!(check().is_err());
        }
        write(&f.0.join("aps.txt"), format!("v1\n{ROW}"));
        let retired = f.0.join("issued-00112233445566cc");
        write(&retired, "1abc 0000000000000012\n");
        assert!(check().is_err(), "retired NWK reused");
        write(&retired, "1abd 0000000000000011\n");
        assert!(check().is_err(), "retired sender reused");
        write(&retired, "1abd 0000000000000012\n");
        assert_eq!(preflight(&f.0, TC, LOCAL).unwrap().len(), 1);
        write(&f.0.join(format!("issued-{AP}")), "1abc 0000000000000013\n");
        assert!(check().is_err(), "sender mismatch");
    }

    #[test]
    fn radio_reservations_cover_legacy_and_independent_hubs() {
        let f = setup();
        let check = || peers(&f.0, TC, LOCAL);
        let other = "0200000000000011";
        let marker = f.0.join("hub-radio-0011223344556677");
        write(&marker, other);
        assert!(check().is_err(), "unknown logical AP");
        write(
            &f.0.join(format!("issued-{other}")),
            "1abd 0000000000000012\n",
        );
        check().unwrap();
        write(&marker, AP);
        assert!(check().is_err(), "two radios for one AP");
        write(&marker, other);
        for bad in [
            AP,
            other,
            "ffffffffffffffff",
            "0000000000000000",
            "AB",
            "00112233445566AA",
        ] {
            let wrong = f.0.join(format!("hub-radio-{bad}"));
            fs::rename(&marker, &wrong).unwrap();
            assert!(check().is_err(), "{bad}");
            fs::rename(wrong, &marker).unwrap();
        }
    }

    #[test]
    fn private_registry_rejects_links_and_shared_files() {
        let f = setup();
        let check = || peers(&f.0, TC, LOCAL);
        let inventory = f.0.join("aps.txt");
        fs::set_permissions(&inventory, Permissions::from_mode(0o644)).unwrap();
        assert!(check().is_err());
        fs::set_permissions(&inventory, Permissions::from_mode(0o600)).unwrap();
        let copy = f.0.join("copy");
        fs::hard_link(&inventory, &copy).unwrap();
        assert!(check().is_err());
        fs::remove_file(copy).unwrap();
        let bundle = f.0.join(AP);
        let target = f.0.join("moved");
        fs::rename(&bundle, &target).unwrap();
        symlink(target, bundle).unwrap();
        assert!(check().is_err());
    }
}
