//! Filter authenticated Ethernet and local router RF ingress. A global
//! CCM decrypt hook also sees APS frames and every node in the simulator.
use super::{Store, invalid};
use ring::digest::{SHA256, digest};
use std::io;

#[path = "ingress.rs"]
mod ingress;
use ingress::Frame;

impl Store {
    pub(super) fn receive(&mut self, psdu: &[u8]) -> io::Result<bool> {
        let (sender, counter, key) =
            match ingress::check(psdu, &self.entries).ok_or_else(invalid)? {
                Frame::Drop => return Ok(false),
                Frame::Pass => return Ok(true),
                Frame::Authenticated {
                    sender,
                    counter,
                    key,
                } => (sender, counter, key),
            };
        let id = (
            digest(&SHA256, &key.0).as_ref().try_into().unwrap(),
            sender.0,
        );
        if self.replay.get(&id).is_some_and(|last| counter <= *last) {
            return Ok(false);
        }
        self.replay.insert(id, counter);
        self.save()?;
        Ok(true)
    }
}
