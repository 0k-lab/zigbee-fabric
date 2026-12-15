//! Filter authenticated Ethernet and local router RF ingress. A global
//! CCM decrypt hook also sees APS frames and every node in the simulator.
use super::{Store, invalid};
use fabric_wire::IngressPayload;
use ring::digest::{SHA256, digest};
use std::io;
use tokio::sync::broadcast;
use ziggurat_ieee_802154::types::Eui64;

#[path = "ingress.rs"]
mod ingress;
use ingress::Frame;

impl Store {
    #[cfg(test)]
    pub(super) fn receive(&mut self, psdu: &[u8]) -> io::Result<bool> {
        self.receive_from(psdu, None)
    }

    pub(super) fn receive_from(
        &mut self,
        psdu: &[u8],
        tap: Option<(Eui64, &broadcast::Sender<IngressPayload>)>,
    ) -> io::Result<bool> {
        let mut observation = None;
        let (sender, counter, key) = match ingress::check(psdu, &self.entries, |frame| {
            if let Some((ap, tx)) = tap
                && tx.receiver_count() != 0
            {
                observation = Some((tx, super::observation::describe(ap, frame)));
            }
        })
        .ok_or_else(invalid)?
        {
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
        if let Some((tx, event)) = observation {
            let _ = tx.send(event);
        }
        Ok(true)
    }
}
