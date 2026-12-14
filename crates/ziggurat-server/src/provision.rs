//! Shared on-disk format for private offline coordinator tools.
use std::fs::OpenOptions;
use std::io::Write;
use std::net::Ipv4Addr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use ziggurat_protocol::NetworkState;

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

pub(super) fn write_new(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(name))?;
    f.write_all(data)?;
    f.sync_all()
}

pub(super) fn config(state: &NetworkState, ip: Option<Ipv4Addr>) -> String {
    let mut text = format!(
        "durable=1\nchannel={}\npan={:04x}\nepid={}\nkey={}\n",
        state.channel,
        state.pan_id.0,
        hex(&state.extended_pan_id.to_be_bytes()),
        hex(&state.network_key.0),
    );
    if let Some(ip) = ip {
        text.push_str(&format!(
            "coordinator_eui={}\ncoordinator_ip={}\n",
            hex(&state.ieee_address.to_be_bytes()),
            ip,
        ));
    }
    text
}
