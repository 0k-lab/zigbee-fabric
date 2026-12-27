//! Filter authenticated Ethernet and local router RF ingress. A global
//! CCM decrypt hook also sees APS frames and every node in the simulator.
use super::{Storage, Store, invalid, require_durable};
use fabric_wire::IngressPayload;
use ring::digest::{SHA256, digest};
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use tokio::sync::broadcast;
use ziggurat_ieee_802154::types::Eui64;

#[path = "ingress.rs"]
mod ingress;
use ingress::Frame;

struct Receipt {
    peer: Option<Eui64>,
    psdu: Vec<u8>,
    reply: mpsc::Sender<bool>,
}

impl Storage {
    pub(crate) fn ingress(
        &self,
        events: Option<broadcast::Sender<IngressPayload>>,
    ) -> impl Fn(Option<Eui64>, &[u8]) -> bool + Send + Sync + 'static {
        let owner = Arc::downgrade(&self.inner);
        let waiting = Mutex::new(Vec::new());
        move |peer, psdu| {
            let Some(store) = owner.upgrade() else {
                return false;
            };
            // One outstanding request per blocking peer worker. The first
            // arrival waits for the previous commit and drains everything
            // already queued. An idle network pays no batching delay.
            let (reply, result) = mpsc::channel();
            let first = {
                let mut queue = waiting.lock().unwrap();
                queue.push(Receipt {
                    peer,
                    psdu: psdu.to_vec(),
                    reply,
                });
                queue.len() == 1
            };
            if first {
                let mut locked = store.lock().unwrap();
                let batch = std::mem::take(&mut *waiting.lock().unwrap());
                require_durable(locked.receive_batch(batch, events.as_ref()));
            }
            result.recv().unwrap_or(false)
        }
    }
}

impl Store {
    #[cfg(test)]
    pub(super) fn receive(&mut self, psdu: &[u8]) -> io::Result<bool> {
        Ok(self.receive_frames(&[psdu], None)?[0])
    }

    #[cfg(test)]
    pub(super) fn receive_frames(
        &mut self,
        frames: &[&[u8]],
        tap: Option<(Eui64, &broadcast::Sender<IngressPayload>)>,
    ) -> io::Result<Vec<bool>> {
        let (reply, results) = mpsc::channel();
        let batch = frames
            .iter()
            .map(|frame| Receipt {
                peer: tap.map(|t| t.0),
                psdu: frame.to_vec(),
                reply: reply.clone(),
            })
            .collect();
        let commit = self.receive_batch(batch, tap.map(|t| t.1));
        let decisions = results.try_iter().collect::<Vec<_>>();
        if commit.is_err() {
            assert!(decisions.is_empty());
        }
        commit?;
        assert_eq!(decisions.len(), frames.len());
        Ok(decisions)
    }

    fn receive_batch(
        &mut self,
        batch: Vec<Receipt>,
        events: Option<&broadcast::Sender<IngressPayload>>,
    ) -> io::Result<()> {
        let mut dirty = false;
        let mut receipts = Vec::with_capacity(batch.len());
        for item in batch {
            let (accepted, event) = self.check_frame(&item.psdu, item.peer, events, &mut dirty)?;
            receipts.push((item.reply, accepted, event));
        }
        if dirty {
            self.save()?;
        }
        // No observer, driver or transport ACK can see an uncommitted frame.
        for (reply, accepted, event) in receipts {
            if let Some((tx, payload)) = events.zip(event) {
                let _ = tx.send(payload);
            }
            let _ = reply.send(accepted);
        }
        Ok(())
    }

    fn check_frame(
        &mut self,
        psdu: &[u8],
        peer: Option<Eui64>,
        events: Option<&broadcast::Sender<IngressPayload>>,
        dirty: &mut bool,
    ) -> io::Result<(bool, Option<IngressPayload>)> {
        let mut observation = None;
        let (sender, counter, key) = match ingress::check(psdu, &self.entries, |frame| {
            if let Some((ap, tx)) = peer.zip(events)
                && tx.receiver_count() != 0
            {
                observation = Some(super::observation::describe(ap, frame));
            }
        })
        .ok_or_else(invalid)?
        {
            Frame::Drop => return Ok((false, None)),
            Frame::Pass => return Ok((true, None)),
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
            return Ok((false, None));
        }
        self.replay.insert(id, counter);
        *dirty = true;
        Ok((true, observation))
    }
}
