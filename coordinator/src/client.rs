//! Local managed API. Only the authenticated AP transport listens on LAN.
mod bridge;
#[path = "../../crates/ziggurat-protocol/src/delivery.rs"]
mod delivery;
#[path = "../../crates/ziggurat-server/src/join_routes.rs"]
mod join_routes;
mod local;
#[path = "../../crates/ziggurat-protocol/src/send_tracker.rs"]
mod send_tracker;

use crate::{Error, Host};
pub(crate) use bridge::dispatch;
use fabric_wire as wire;
use futures_util::stream::FuturesUnordered;
use futures_util::{SinkExt, StreamExt};
use join_routes::JoinRoutes;
use send_tracker::{ConfirmKind, SendTracker};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio::time::timeout;
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::WebSocketConfig,
    },
};
use ziggurat_driver::runtime::TokioRuntime;
use ziggurat_driver::sync::Notify;
use ziggurat_driver::zigbee_stack::ZigbeeStack;
use ziggurat_driver::ziggurat::Subscription;

type Stack = ZigbeeStack<Host, TokioRuntime>;
type Socket = WebSocketStream<TcpStream>;
const TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) async fn serve(
    listener: TcpListener,
    stack: Arc<Stack>,
    mut events: Subscription,
    ingress: broadcast::Sender<wire::IngressPayload>,
    allow_zcl: bool,
) -> Result<(), Error> {
    let mut clients = FuturesUnordered::new();
    let joins = Arc::new(Mutex::new(JoinRoutes::default()));
    let (frames, _) = broadcast::channel(256);
    loop {
        tokio::select! {
            event = events.recv() => {
                joins.lock().unwrap().observe(&stack, &event);
                if let Some(frame) = delivery::notification_frame(&event) {
                    let _ = frames.send(frame);
                }
            }
            result = listener.accept() => {
                let (tcp, _) = result?;
                if clients.len() < 16 {
                    clients.push(connection(tcp, stack.clone(), joins.clone(), frames.subscribe(), &ingress, allow_zcl));
                }
            }
            Some(_) = clients.next(), if !clients.is_empty() => {
                // Bad handshakes and closed sockets are local to one client.
            }
        }
    }
}

async fn write(socket: &mut Socket, bytes: Vec<u8>) -> Result<(), Error> {
    timeout(TIMEOUT, socket.send(Message::Binary(bytes.into()))).await??;
    Ok(())
}

async fn connection(
    tcp: TcpStream,
    stack: Arc<Stack>,
    joins: Arc<Mutex<JoinRoutes>>,
    mut frames: broadcast::Receiver<Vec<u8>>,
    ingress: &broadcast::Sender<wire::IngressPayload>,
    allow_zcl: bool,
) -> Result<(), Error> {
    tcp.set_nodelay(true)?;
    let host = tcp.local_addr()?.to_string();
    let config = WebSocketConfig::default()
        .max_message_size(Some(4096))
        .max_frame_size(Some(4096));
    let mut arrivals = None;
    let mut zcl = false;
    let mut socket = timeout(
        TIMEOUT,
        accept_hdr_async_with_config(
            tcp,
            |req: &Request, mut response: Response| {
                if req.headers().contains_key("origin")
                    || req.headers().get("host").is_none_or(|v| v != host.as_str())
                    || req.uri() != "/"
                {
                    return Err(Response::builder().status(403).body(None).unwrap());
                }
                if req
                    .headers()
                    .get("x-fabric-ingress")
                    .is_some_and(|v| v == "1")
                {
                    arrivals = Some(ingress.subscribe());
                    response
                        .headers_mut()
                        .insert("x-fabric-ingress", "1".parse().unwrap());
                }
                // Opt in per connection. The loopback service still requires
                // trusted local clients. Negotiation is not authentication.
                zcl = allow_zcl && req.headers().get("x-fabric-zcl").is_some_and(|v| v == "1");
                if zcl {
                    response
                        .headers_mut()
                        .insert("x-fabric-zcl", "1".parse().unwrap());
                }
                Ok(response)
            },
            Some(config),
        ),
    )
    .await??;
    let hello = wire::Notification::Hello(wire::HelloPayload {
        protocol_version: wire::PROTOCOL_VERSION,
        configured: true,
    });
    write(&mut socket, hello.frame().ok_or("invalid hello")?).await?;
    let mut sends = SendTracker::new(Arc::new(Notify::new()));
    let wake = sends.wake();
    loop {
        tokio::select! {
            // A lagged observer reconnects with an explicit gap. Its queue
            // cannot suppress ordinary notifications to unrelated clients.
            Some(event) = async { Some(arrivals.as_mut()?.recv().await) }, if arrivals.is_some() => {
                let frame = wire::Notification::Ingress(event?).frame().ok_or("invalid ingress")?;
                write(&mut socket, frame).await?;
            }
            frame = frames.recv() => write(&mut socket, frame?).await?,
            _ = wake.notified() => {
                while let Some(confirm) = sends.next_confirm() {
                    write(&mut socket, confirm.frame().ok_or("invalid confirm")?).await?;
                }
            }
            msg = socket.next() => match msg.transpose()? {
                Some(Message::Binary(data)) => {
                    handle(&mut socket, &stack, &joins, &mut sends, &data, zcl).await?;
                }
                Some(Message::Close(_)) | None => {
                    let _ = timeout(TIMEOUT, socket.flush()).await;
                    return Ok(());
                }
                Some(Message::Ping(_) | Message::Pong(_)) => {}
                _ => return Err("expected binary frame".into()),
            }
        }
    }
}

async fn handle(
    socket: &mut Socket,
    stack: &Stack,
    joins: &Mutex<JoinRoutes>,
    sends: &mut SendTracker,
    data: &[u8],
    zcl: bool,
) -> Result<(), Error> {
    let (header, offset) = wire::Header::parse(data).ok_or("short header")?;
    let id = header.request_id;
    if id == 0 || sends.send_id(id).is_some() {
        return Err("ambiguous request id".into());
    }
    let mut local_reply = None;
    let result: Result<_, wire::Error> = if header.frame_type != wire::FrameType::Request {
        Err(wire::Status::InvalidRequest.into())
    } else if sends.pending() >= 64 {
        Err(wire::Status::BudgetExhausted.into())
    } else {
        async {
            let request = bridge::parse(header.command, &data[offset..], zcl)?;
            if let wire::Request::SendUnicast(p) = &request
                && p.destination.0 == 0
            {
                local_reply = Some(local::reply(stack, p)?);
                let reply = wire::Response::SendUnicastResult(wire::SendUnicastResultPayload {
                    aps_seq: stack.next_aps_counter(),
                });
                return Ok((reply, Vec::new()));
            }
            let (hint, kind) = match &request {
                wire::Request::SendUnicast(p) => (
                    joins.lock().unwrap().hint(stack, p.destination),
                    if p.flags.aps_ack {
                        ConfirmKind::UnicastApsAck
                    } else {
                        ConfirmKind::UnicastNoAck
                    },
                ),
                _ => (None, ConfirmKind::Broadcast),
            };
            let (reply, events, send) = dispatch(stack, request, hint).await?;
            if let Some(handle) = send {
                sends.insert(id, handle, kind);
                sends.wake().notify_one();
            }
            Ok((reply, events))
        }
        .await
    };
    let response = match result {
        Ok((reply, events)) => {
            for event in events {
                write(socket, event.frame(id).ok_or("invalid event")?).await?;
            }
            reply.frame(header.command, id)
        }
        Err(e) => e.frame(header.command, id),
    };
    write(socket, response).await?;
    if let Some(notification) = local_reply {
        // A local handoff never requests an over-the-air APS ACK. Keep the
        // response private to avoid collisions between clients' ZDO TSNs.
        let confirm = wire::Notification::SendConfirm(
            id,
            wire::SendConfirmPayload {
                status: wire::SendStatus::Success,
            },
        );
        write(socket, confirm.frame().ok_or("invalid handoff")?).await?;
        write(
            socket,
            notification.frame().ok_or("invalid local ZDP response")?,
        )
        .await?;
    }
    Ok(())
}
