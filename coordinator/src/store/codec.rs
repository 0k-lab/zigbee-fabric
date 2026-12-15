//! The public driver exposes typed NVRAM rows without a storage encoding.
//! Fixed-width little endian fields, one-byte tags, SHA-256 over the complete body.
use super::Replay;
use ring::digest::{SHA256, digest};
use ziggurat_driver::zigbee_stack::Persisted as P;

#[path = "row_codec.rs"]
mod row_codec;

const MAGIC: &[u8] = b"FABN\x02";

pub(super) fn encode(rows: &[P], replay: &Replay) -> Option<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(replay.len()).ok()?.to_le_bytes());
    for ((key_hash, sender), counter) in replay {
        out.extend(key_hash);
        out.extend(sender);
        out.extend(counter.to_le_bytes());
    }
    row_codec::append(&mut out, rows)?;
    out.extend_from_slice(digest(&SHA256, &out).as_ref());
    Some(out)
}

pub(super) fn decode(bytes: &[u8]) -> Option<(Vec<P>, Replay)> {
    let (body, hash) = bytes.split_last_chunk::<32>()?;
    if digest(&SHA256, body).as_ref() != hash {
        return None;
    }
    let (count, mut remaining) = body.strip_prefix(MAGIC)?.split_first_chunk::<4>()?;
    let mut replay = Replay::new();
    for _ in 0..u32::from_le_bytes(*count) {
        let (hash, rest) = remaining.split_first_chunk::<32>()?;
        let (sender, rest) = rest.split_first_chunk::<8>()?;
        let (counter, rest) = rest.split_first_chunk::<4>()?;
        remaining = rest;
        let id = (*hash, *sender);
        let counter = u32::from_le_bytes(*counter);
        if counter == u32::MAX || replay.insert(id, counter).is_some() {
            return None;
        }
    }
    Some((row_codec::decode(remaining)?, replay))
}
