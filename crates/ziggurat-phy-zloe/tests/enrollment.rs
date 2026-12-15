//! Offline ADR 0011 transaction model. No sockets, flash, PAN keys or RF.
#[path = "enrollment/tls.rs"]
mod tls;

use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use tls::{Channel, Lab, pin};
use ziggurat_phy_zloe::security::{
    NodeIdentity, enrollment_proof, new_enrollment_code, proof_matches,
};

type Hash = [u8; 32];

fn hash(input: &[u8]) -> Hash {
    digest::digest(&digest::SHA256, input)
        .as_ref()
        .try_into()
        .unwrap()
}

#[derive(Clone, Copy, PartialEq)]
struct Claim {
    ap: Hash,
    host: Hash,
    id: [u8; 16],
}

impl Claim {
    fn new(host: &NodeIdentity, ap: &NodeIdentity) -> Self {
        let mut id = [0; 16];
        SystemRandom::new().fill(&mut id).unwrap();
        Self {
            host: pin(&host.cert),
            ap: pin(&ap.cert),
            id,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Block {
    Denied,
    Conflict,
    NeedsReview,
}

type Result<T> = std::result::Result<T, Block>;
use Block::*;

#[derive(Clone, Copy, PartialEq)]
struct Kit {
    eui: u64,
    nwk: u16,
    sender: u64,
    key: Hash,
}

impl Kit {
    // Match the standalone issuer's unicast and coordinator sender domains.
    fn validate(self) -> Result<()> {
        if matches!(self.eui, 0 | u64::MAX)
            || !(1..0xfff8).contains(&self.nwk)
            || !(1..(1 << 63)).contains(&self.sender)
            || self.key == [0; 32]
        {
            return Err(Denied);
        }
        Ok(())
    }

    fn digest(self, claim: Claim) -> Hash {
        let mut data = claim.id.to_vec();
        data.extend(self.eui.to_be_bytes());
        data.extend(self.nwk.to_be_bytes());
        data.extend(self.sender.to_be_bytes());
        data.extend(self.key);
        hash(&data)
    }

    fn overlaps(self, prior: Self) -> bool {
        self.eui == prior.eui
            || self.nwk == prior.nwk
            || self.sender == prior.sender
            || self.key == prior.key
    }
}

#[derive(Default)]
struct Saved {
    owner: Option<Claim>,
    staged: Option<Kit>,
    // Keep a receipt with the claim so a missing kit cannot be reissued.
    receipt: Option<Hash>,
}

struct Ap {
    identity: NodeIdentity,
    saved: Saved,
    window: Option<(String, u8)>,
}

impl Ap {
    fn restart(&mut self) {
        self.window = None;
    }

    fn claim(&mut self, link: &Channel, now: u64, proof: Hash) -> Result<()> {
        if self.saved.owner.is_some() || link.claim().ap != pin(&self.identity.cert) {
            return Err(Denied);
        }
        let (secret, remaining) = self.window.take().ok_or(Denied)?;
        if now >= 60 {
            return Err(Denied);
        }
        if !proof_matches(&secret, &link.ap, b'C', &proof) {
            if remaining > 1 {
                self.window = Some((secret, remaining - 1));
            }
            return Err(Denied);
        }
        self.saved.owner = Some(link.claim());
        Ok(())
    }

    fn verify(&self, link: &Channel) -> Result<Claim> {
        match self.saved.owner {
            Some(owner) if owner == link.claim() => Ok(owner),
            Some(_) => Err(Denied),
            None => Err(NeedsReview),
        }
    }

    fn stage(&mut self, link: &Channel, kit: Kit) -> Result<Hash> {
        let owner = self.verify(link)?;
        kit.validate()?;
        let receipt = kit.digest(owner);
        match (self.saved.staged, self.saved.receipt) {
            (None, None) => {
                self.saved.staged = Some(kit);
                self.saved.receipt = Some(receipt);
            }
            (Some(prior), Some(tag)) if prior == kit && tag == receipt => (),
            _ => return Err(NeedsReview),
        }
        Ok(receipt)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Reserved,
    Enrolled,
    Revoked,
}

#[derive(Clone, Copy, PartialEq)]
struct Record {
    claim: Claim,
    kit: Kit,
    phase: Phase,
}

// An append-only list models durable reservations, including lost APs.
// The caller supplies a previously saved transaction and revision.
#[derive(Default, Clone)]
struct Inventory {
    revision: u64,
    records: Vec<Record>,
}

impl Inventory {
    fn reserve(&mut self, expected: u64, ap: &Ap, link: &Channel, kit: Kit) -> Result<()> {
        let claim = ap.verify(link)?;
        kit.validate()?;
        if let Some(old) = self.records.iter().find(|r| r.claim.id == claim.id) {
            if old.phase == Phase::Revoked {
                return Err(Denied);
            }
            return if old.claim == claim && old.kit == kit {
                Ok(())
            } else {
                Err(NeedsReview)
            };
        }
        if ap.saved.staged.is_some() || ap.saved.receipt.is_some() {
            return Err(NeedsReview);
        }
        if self.revision != expected
            || self
                .records
                .iter()
                .any(|r| r.claim.ap == claim.ap || kit.overlaps(r.kit))
        {
            return Err(Conflict);
        }
        self.records.push(Record {
            claim,
            kit,
            phase: Phase::Reserved,
        });
        self.revision += 1;
        Ok(())
    }

    fn commit(&mut self, expected: u64, ap: &Ap, link: &Channel, receipt: Hash) -> Result<()> {
        let claim = ap.verify(link)?;
        let row = self
            .records
            .iter_mut()
            .find(|r| r.claim == claim)
            .ok_or(NeedsReview)?;
        if row.phase == Phase::Revoked {
            return Err(Denied);
        }
        if ap.saved.staged != Some(row.kit)
            || ap.saved.receipt != Some(receipt)
            || receipt != row.kit.digest(claim)
        {
            return Err(NeedsReview);
        }
        if row.phase == Phase::Reserved {
            if self.revision != expected {
                return Err(Conflict);
            }
            row.phase = Phase::Enrolled;
            self.revision += 1;
        }
        Ok(())
    }

    fn revoke(&mut self, expected: u64, claim: Claim) -> Result<()> {
        if expected != self.revision {
            return Err(Conflict);
        }
        let row = self
            .records
            .iter_mut()
            .find(|r| r.claim == claim)
            .ok_or(NeedsReview)?;
        if row.phase != Phase::Revoked {
            row.phase = Phase::Revoked;
            self.revision += 1;
        }
        Ok(())
    }

    fn admits(&self, ap: &Ap, link: &Channel) -> bool {
        self.records.iter().any(|r| {
            r.claim == link.claim()
                && r.phase == Phase::Enrolled
                && ap.saved.owner == Some(r.claim)
                && ap.saved.staged == Some(r.kit)
                && ap.saved.receipt == Some(r.kit.digest(r.claim))
        })
    }
}

fn setup(lab: &Lab) -> (Ap, Channel, String) {
    // Combine two independent 128-bit codes for the proposed 256-bit secret.
    let secret = new_enrollment_code() + &new_enrollment_code();
    let ap = Ap {
        identity: lab.radio(),
        window: Some((secret.clone(), 3)),
        saved: Saved::default(),
    };
    let claim = Claim::new(&lab.host, &ap.identity);
    let link = lab.connect(&lab.host, &ap.identity, claim).unwrap();
    (ap, link, secret)
}

fn verified(lab: &Lab) -> (Ap, Channel) {
    let (mut ap, link, secret) = setup(lab);
    let proof = enrollment_proof(&secret, &link.host, b'C');
    ap.claim(&link, 1, proof).unwrap();
    (ap, link)
}

fn kit(id: u8) -> Kit {
    Kit {
        eui: 0x11223344550000 + u64::from(id),
        nwk: u16::from(id),
        sender: u64::from(id),
        key: [id; 32],
    }
}

#[test]
fn invalid_kit_cannot_consume_a_reservation_or_stage_on_a_verified_ap() {
    let lab = Lab::new();
    let (mut ap, link) = verified(&lab);
    let mut host = Inventory::default();
    let valid = kit(1);
    for bad in [
        Kit { eui: 0, ..valid },
        Kit {
            eui: u64::MAX,
            ..valid
        },
        Kit { nwk: 0, ..valid },
        Kit {
            nwk: 0xfff8,
            ..valid
        },
        Kit { sender: 0, ..valid },
        Kit {
            sender: 1 << 63,
            ..valid
        },
        Kit {
            key: [0; 32],
            ..valid
        },
    ] {
        assert_eq!(host.reserve(0, &ap, &link, bad), Err(Denied));
        assert_eq!(ap.stage(&link, bad), Err(Denied));
        assert!(host.records.is_empty() && host.revision == 0 && ap.saved.staged.is_none());
    }
    host.reserve(0, &ap, &link, valid).unwrap();
    assert!(ap.stage(&link, valid).is_ok());
}

#[test]
fn forged_candidate_wrong_client_and_replayed_proof_cannot_claim() {
    let lab = Lab::new();
    let (mut ap, link, secret) = setup(&lab);
    let claim = link.claim();
    assert!(lab.connect(&lab.host, &lab.radio(), claim).is_none());
    assert!(lab.connect(&lab.radio(), &ap.identity, claim).is_none());
    let other = lab.connect(&lab.host, &ap.identity, claim).unwrap();
    let proof = enrollment_proof(&secret, &link.host, b'C');
    assert_eq!(ap.claim(&other, 1, proof), Err(Denied));
    assert_eq!(
        ap.claim(&link, 2, enrollment_proof("wrong", &link.host, b'C')),
        Err(Denied)
    );
    assert!(ap.saved.owner.is_none());
    ap.claim(&link, 3, proof).unwrap();
    assert_eq!(ap.claim(&link, 4, proof), Err(Denied));
    let next = Claim::new(&lab.host, &ap.identity);
    let fresh = lab.connect(&lab.host, &ap.identity, next).unwrap();
    assert_eq!(
        ap.claim(&fresh, 5, enrollment_proof(&secret, &fresh.host, b'C')),
        Err(Denied)
    );
    assert_eq!(ap.stage(&fresh, kit(1)), Err(Denied));
}

#[test]
fn expiry_retry_limit_and_reboot_close_an_unclaimed_window() {
    let lab = Lab::new();
    for attempt in 0..3 {
        let (mut ap, link, secret) = setup(&lab);
        let proof = enrollment_proof(&secret, &link.host, b'C');
        match attempt {
            0 => assert_eq!(ap.claim(&link, 60, proof), Err(Denied)),
            1 => ap.restart(),
            _ => {
                for i in 1..=3 {
                    assert_eq!(ap.claim(&link, i, [0; 32]), Err(Denied));
                }
            }
        }
        assert_eq!(ap.claim(&link, 4, proof), Err(Denied));
        assert!(ap.saved.owner.is_none());
    }
}

#[test]
fn reconnect_after_lost_claim_stage_and_commit_replies_is_idempotent() {
    let lab = Lab::new();
    let (mut ap, link) = verified(&lab);
    let claim = link.claim();
    let reconnect = |ap: &Ap| lab.connect(&lab.host, &ap.identity, claim).unwrap();
    let mut host = Inventory::default();
    ap.restart();
    let link = reconnect(&ap);
    host.reserve(0, &ap, &link, kit(1)).unwrap();
    ap.stage(&link, kit(1)).unwrap(); // receipt lost
    assert!(!host.admits(&ap, &link));
    ap.restart();
    let link = reconnect(&ap);
    host.reserve(0, &ap, &link, kit(1)).unwrap();
    assert_eq!(host.reserve(0, &ap, &link, kit(2)), Err(NeedsReview));
    assert_eq!(ap.stage(&link, kit(2)), Err(NeedsReview));
    assert_eq!(host.commit(1, &ap, &link, [0; 32]), Err(NeedsReview));
    let receipt = ap.stage(&link, kit(1)).unwrap();
    assert_eq!(host.commit(0, &ap, &link, receipt), Err(Conflict));
    assert!(!host.admits(&ap, &link));
    host.commit(1, &ap, &link, receipt).unwrap(); // reply lost
    let mut restarted = host.clone();
    let link = reconnect(&ap);
    restarted.commit(1, &ap, &link, receipt).unwrap();
    assert!(restarted.admits(&ap, &link));
    assert_eq!((restarted.revision, restarted.records.len()), (2, 1));
    let mut missing = Inventory::default();
    assert_eq!(missing.reserve(0, &ap, &link, kit(1)), Err(NeedsReview));
    ap.saved.staged = None;
    assert!(!restarted.admits(&ap, &link));
    assert_eq!(ap.stage(&link, kit(1)), Err(NeedsReview));
    assert_eq!(restarted.commit(2, &ap, &link, receipt), Err(NeedsReview));
}

#[test]
fn receipt_is_bound_to_the_transaction_and_configuration() {
    let lab = Lab::new();
    let (mut ap, link) = verified(&lab);
    let mut host = Inventory::default();
    host.reserve(0, &ap, &link, kit(1)).unwrap();
    let receipt = ap.stage(&link, kit(1)).unwrap();
    let stale = Claim::new(&lab.host, &ap.identity);
    for tag in [kit(1).digest(stale), kit(2).digest(link.claim())] {
        assert_eq!(host.commit(1, &ap, &link, tag), Err(NeedsReview));
        assert!(!host.admits(&ap, &link));
    }
    host.commit(1, &ap, &link, receipt).unwrap();
    assert!(host.admits(&ap, &link));
}

#[test]
fn replacing_a_lost_ap_preserves_other_members_and_spent_identities() {
    let lab = Lab::new();
    let mut host = Inventory::default();
    let mut enroll = |id| {
        let (mut ap, link) = verified(&lab);
        host.reserve(host.revision, &ap, &link, kit(id)).unwrap();
        let receipt = ap.stage(&link, kit(id)).unwrap();
        host.commit(host.revision, &ap, &link, receipt).unwrap();
        (ap, link, receipt)
    };
    let (a, old, receipt) = enroll(1);
    let (b, other, _) = enroll(2);
    let untouched = host.records[1];
    assert_eq!(host.revoke(2, old.claim()), Err(Conflict));
    assert!(host.admits(&a, &old));
    host.revoke(4, old.claim()).unwrap();
    let mut host = host.clone();
    assert!(!host.admits(&a, &old));
    assert!(host.admits(&b, &other));
    assert_eq!(host.commit(5, &a, &old, receipt), Err(Denied));
    assert_eq!(host.reserve(5, &a, &old, kit(1)), Err(Denied));
    let (mut ap, link) = verified(&lab);
    for reused in [
        Kit {
            eui: kit(1).eui,
            ..kit(3)
        },
        Kit {
            nwk: kit(1).nwk,
            ..kit(3)
        },
        Kit {
            sender: kit(1).sender,
            ..kit(3)
        },
        Kit {
            key: kit(1).key,
            ..kit(3)
        },
    ] {
        assert_eq!(host.reserve(5, &ap, &link, reused), Err(Conflict));
    }
    host.reserve(5, &ap, &link, kit(3)).unwrap();
    let receipt = ap.stage(&link, kit(3)).unwrap();
    assert!(host.admits(&b, &other));
    host.commit(6, &ap, &link, receipt).unwrap();
    assert!(host.admits(&ap, &link) && host.admits(&b, &other) && !host.admits(&a, &old));
    assert!(host.records[1] == untouched);
}
