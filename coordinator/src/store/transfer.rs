//! Forward-only transfer in the original private registry. No backup input,
//! no second copy of the ZLS2 sessions and no sockets during conversion.
use super::{Replay, STATE, Store, check_path, codec, invalid, pilot, present, private};
use crate::{Error, Pan, Row, lan};
use fabric_transport::Zls2Peer;
use ring::digest::{SHA256, digest};
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use ziggurat_ieee_802154::types::Eui64;

fn locked(path: &Path, dir: bool) -> io::Result<File> {
    let file = private(path, dir)?;
    file.try_lock()?;
    check_path(path, &file)?;
    Ok(file)
}

fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    private(path, false)?
        .take(max as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > max {
        return Err(invalid());
    }
    Ok(data)
}

fn validate(root: &Path, rows: &[Row], eui: Eui64, local: Ipv4Addr) -> Result<(), Error> {
    let pan = Pan::validate(rows)?;
    let key = rows
        .iter()
        .find_map(|r| match r {
            Row::NetworkKey { key, .. } => Some(key),
            _ => None,
        })
        .ok_or_else(invalid)?;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let expected = format!(
        "durable=1\nchannel=25\npan={:04x}\nepid={}\nkey={}\ncoordinator_eui={}\ncoordinator_ip={local}\n",
        pan.id.0,
        hex(&pan.extended.to_be_bytes()),
        hex(&key.0),
        hex(&eui.to_be_bytes())
    );
    if pan.eui != eui
        || pan.channel != 25
        || read(&root.join("coordinator.conf"), 512)? != expected.as_bytes()
    {
        return Err("PAN or coordinator configuration mismatch".into());
    }
    Ok(())
}

fn source(root: &Path, retired: bool, marker: &str) -> Result<Vec<u8>, Error> {
    let name = if retired {
        "coordinator.retired"
    } else {
        "coordinator.snapshot"
    };
    let data = read(&root.join(name), fabric_wire::MAX_SNAPSHOT)?;
    if read(&root.join(marker), 32)? != digest(&SHA256, &data).as_ref() {
        return Err("invalid final checkpoint seal".into());
    }
    Ok(data)
}

fn floor(root: &Path, eui: Eui64) -> Result<(u32, u32), Error> {
    let bytes = read(&root.join("coordinator.floor"), 64)?;
    let mut fields = std::str::from_utf8(&bytes)?.split_whitespace().skip(1);
    let mut next = || {
        fields
            .next()
            .ok_or_else(invalid)?
            .parse::<u32>()
            .map_err(|_| invalid())
    };
    let (nwk, aps) = (next()?, next()?);
    if bytes != format!("{:016x} {nwk} {aps}\n", u64::from_le_bytes(eui.0)).as_bytes() {
        return Err("incorrect pilot counter floor".into());
    }
    Ok((nwk, aps))
}

fn candidate(
    root: &Path,
    eui: Eui64,
    local: Ipv4Addr,
    bytes: &[u8],
) -> Result<(Vec<Row>, Replay, usize), Error> {
    let peers = lan::preflight(root, eui, local)?;
    let registry: Vec<_> = peers.iter().map(|p| (p.nwk, p.eui64)).collect();
    let (entries, replay) = pilot::convert(bytes, eui, floor(root, eui)?, &registry)?;
    validate(root, &entries, eui, local)?;
    Ok((entries, replay, peers.len()))
}

/// A running pilot can change files during this check. It never grants
/// ownership. Transfer repeats the same validation under exclusive locks.
pub(crate) fn check(root: &Path, eui: Eui64, local: Ipv4Addr) -> Result<(), Error> {
    let bytes = read(
        &root.join("coordinator.snapshot"),
        fabric_wire::MAX_SNAPSHOT,
    )?;
    let (_, replay, count) = candidate(root, eui, local, &bytes)?;
    println!(
        "Read-only LAN check passed: APs={count} replay={}",
        replay.len()
    );
    Ok(())
}

pub(crate) fn transfer(root: &Path, eui: Eui64, local: Ipv4Addr) -> Result<(), Error> {
    let mut store = Store::lock(root)?;
    let _owner = locked(&root.join("coordinator.conf"), false)?;
    let _inventory = locked(&root.join("aps.txt"), false)?;
    let snapshot = root.join("coordinator.snapshot");
    let retired = root.join("coordinator.retired");
    let committed = root.join("coordinator.transferred");
    let fenced = present(&retired)?;
    if present(&committed)?
        || present(&snapshot)? == fenced
        || (!fenced && present(&root.join(STATE))?)
    {
        return Err("already transferred or ambiguous PAN ownership".into());
    }
    let mut sessions = Vec::new();
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        if let Some(id) = name.to_str().and_then(|s| s.strip_prefix("issued-"))
            && Eui64::try_from_hex(id).is_ok()
            && present(&root.join(id))?
        {
            sessions.push(locked(&root.join(id), true)?);
        }
    }
    let bytes = source(root, fenced, "coordinator.final")?;
    let count;
    (store.entries, store.replay, count) = candidate(root, eui, local, &bytes)?;
    // A retry can only finish the same unpublished transfer. Never replace
    // an existing PAN, even when only one counter differs.
    let saved = root.join(STATE);
    let published = present(&saved)?;
    if published
        && read(&saved, super::MAX_BYTES as usize)?
            != codec::encode(&store.entries, &store.replay).ok_or_else(invalid)?
    {
        return Err("existing state differs from final checkpoint".into());
    }
    if !fenced {
        fs::rename(snapshot, retired)?;
    }
    store.directory.sync_all()?;
    if !published {
        store.save()?;
    }
    fs::rename(root.join("coordinator.final"), committed)?;
    store.directory.sync_all()?;
    println!("Transfer committed for {count} APs. Both coordinators stopped.");
    Ok(())
}

pub(crate) struct Owner {
    pub store: Store,
    pub peers: Vec<Zls2Peer>,
    pub config: File,
    pub inventory: File,
}

pub(crate) fn resume(root: &Path, eui: Eui64, local: Ipv4Addr) -> Result<Owner, Error> {
    let mut store = Store::lock(root)?;
    let config = locked(&root.join("coordinator.conf"), false)?;
    let inventory = locked(&root.join("aps.txt"), false)?;
    if present(&root.join("coordinator.snapshot"))? || present(&root.join("coordinator.final"))? {
        return Err("pilot is not fenced".into());
    }
    source(root, true, "coordinator.transferred")?;
    store.load_state()?;
    validate(root, store.entries(), eui, local)?;
    let (nwk, aps) = floor(root, eui)?;
    if !store
        .entries
        .iter()
        .any(|r| matches!(r, Row::NwkFrameCounter(n) if *n >= nwk))
        || !store
            .entries
            .iter()
            .any(|r| matches!(r, Row::ApsFrameCounter(n) if *n >= aps))
    {
        return Err("PAN predates transfer".into());
    }
    let peers = lan::peers(root, eui, local)?;
    Ok(Owner {
        store,
        peers,
        config,
        inventory,
    })
}

// Watch atomic publication only. Keep the previous file open to prevent
// inode reuse and serialize each read with the offline registry tool.
pub(crate) async fn watch(
    root: &Path,
    mut current: File,
    eui: Eui64,
    local: Ipv4Addr,
    radio: &crate::Host,
) {
    let path = root.join("aps.txt");
    let mut failed = false;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let mut reload = || -> io::Result<()> {
            if current.metadata()?.ino() == path.symlink_metadata()?.ino() {
                return Ok(());
            }
            let next = locked(&path, false)?;
            let peers = lan::peers(root, eui, local)?;
            check_path(&path, &next)?;
            radio.replace_peers(peers)?;
            current = next;
            current.unlock()?;
            Ok(())
        };
        let result = reload();
        if result.is_err() && !failed {
            eprintln!("AP reload rejected, retaining previous inventory");
        }
        failed = result.is_err();
    }
}
