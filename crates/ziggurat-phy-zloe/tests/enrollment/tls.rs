//! Private in-memory TLS fixture. A disposable CA stands in for installation
//! credentials. Check both SPKI pins separately even for CA-valid peers.
use super::{Claim, Hash, hash};
use rustls::{ClientConnection, Connection, ServerConnection, pki_types::CertificateDer};
use ziggurat_ieee_802154::types::Eui64;
use ziggurat_phy_zloe::security::{NetworkSecrets, NodeIdentity, Role, node_name};

const NAME: Eui64 = Eui64([2; 8]);

pub fn pin(cert: &CertificateDer<'_>) -> Hash {
    let cert = webpki::EndEntityCert::try_from(cert).unwrap();
    hash(cert.subject_public_key_info().as_ref())
}

fn transfer(from: &mut Connection, to: &mut Connection) {
    let mut buf = Vec::new();
    while from.wants_write() {
        assert!(from.write_tls(&mut buf).unwrap() > 0);
    }
    let mut input = buf.as_slice();
    while !input.is_empty() {
        assert!(to.read_tls(&mut input).unwrap() > 0);
        to.process_new_packets().unwrap();
    }
}

pub struct Lab {
    ca: NetworkSecrets,
    pub host: NodeIdentity,
}

impl Lab {
    pub fn new() -> Self {
        let ca = NetworkSecrets::derive(&[42; 16], Eui64([7; 8])).unwrap();
        let host = ca.issue(Eui64([1; 8]), Role::Coordinator).unwrap();
        Self { ca, host }
    }

    pub fn radio(&self) -> NodeIdentity {
        // Even a redirected candidate with the correct DNS name must fail.
        self.ca.issue(NAME, Role::Satellite).unwrap()
    }

    pub fn connect(&self, host: &NodeIdentity, ap: &NodeIdentity, claim: Claim) -> Option<Channel> {
        let client = self.ca.client_config(host).unwrap();
        let server = self.ca.server_config(ap).unwrap();
        let name = node_name(NAME).try_into().unwrap();
        let mut client = Connection::Client(ClientConnection::new(client.into(), name).unwrap());
        let mut server = Connection::Server(ServerConnection::new(server.into()).unwrap());
        for _ in 0..4 {
            transfer(&mut client, &mut server);
            transfer(&mut server, &mut client);
            if !client.is_handshaking() && !server.is_handshaking() {
                break;
            }
        }
        assert!(!client.is_handshaking() && !server.is_handshaking());
        if pin(client.peer_certificates()?.first()?) != claim.ap
            || pin(server.peer_certificates()?.first()?) != claim.host
        {
            return None;
        }
        let export = |conn: &Connection| {
            conn.export_keying_material([0; 32], b"EXPORTER-fabric-setup-test", Some(&claim.id))
                .unwrap()
        };
        Some(Channel {
            claim,
            host: export(&client),
            ap: export(&server),
        })
    }
}

// Only the TLS fixture can construct a channel. Simulated RPCs use the
// authenticated peer identities. No setup wire codec is implied.
pub struct Channel {
    claim: Claim,
    pub host: Hash,
    pub ap: Hash,
}

impl Channel {
    pub fn claim(&self) -> Claim {
        self.claim
    }
}
