//! Serverless collaboration.
//!
//! The person sharing a book becomes the *host*: their app opens an iroh
//! endpoint (QUIC, addressed by public key). Guests dial that key directly.
//! iroh punches through NATs so the traffic normally flows peer-to-peer; when
//! a direct path is impossible it falls back to a public relay, which only
//! ever sees end-to-end encrypted packets. Nothing of ours runs in between.
//!
//! The invite code is the host's endpoint ticket (key + ways to reach it).
//! An optional password is checked with a challenge/response before any book
//! data is sent.
//!
//! Topology is a star: guests talk to the host, the host relays to the other
//! guests. Because the document is a CRDT the order messages arrive in does
//! not matter.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use iroh::Endpoint;
use iroh::endpoint::presets;
use iroh_tickets::endpoint::EndpointTicket;
use serde::{Deserialize, Serialize};

use crate::book::ElementWire;
use crate::i18n::{t, tf};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Both sides first say which version they are, as plain text. That part must
/// never change, so that any two versions can tell each other apart.
const ALPN: &[u8] = b"flyleaf/sync/5";
/// Flyleaf 0.1.0, which does not say its version. Only used to explain why it
/// cannot join or be joined.
const ALPN_0_1_0: &[u8] = b"flyleaf/sync/4";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_FRAME: usize = 256 << 20;
const PASSWORD_CONTEXT: &str = "flyleaf 2026 session password proof v1";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatLine {
    pub name: String,
    pub color: [u8; 3],
    pub text: String,
    pub ts: i64,
}

/// Application messages exchanged once a peer is admitted.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Msg {
    /// A Loro update blob.
    Update(Vec<u8>),
    /// Where somebody's cursor is.
    Presence { peer: u64, name: String, color: [u8; 3], page: String, x: f32, y: f32, visible: bool },
    Chat(ChatLine),
    /// Full book state plus chat backlog, sent by the host to a new guest.
    Snapshot { book: Vec<u8>, chat: Vec<ChatLine> },
    /// Who somebody is: sent once on joining and again when it changes.
    Profile { peer: u64, name: String, color: [u8; 3], avatar: Vec<u8> },
    /// What somebody is in the middle of drawing or dragging. Never stored;
    /// an empty list means "nothing in progress".
    Draft { peer: u64, page: String, els: Vec<ElementWire> },
    PeerLeft(u64),
    /// The host is closing the session on purpose.
    Ended,
}

#[derive(Serialize, Deserialize)]
enum Wire {
    Hello { name: String, color: [u8; 3] },
    Challenge { nonce: [u8; 32], needs_password: bool },
    Auth { proof: [u8; 32] },
    Welcome { peer_id: u64 },
    Denied(String),
    Msg(Msg),
}

#[derive(Clone, Debug)]
pub enum NetEvent {
    /// Host only: the endpoint is up and this is the code to hand out.
    Ready { invite: String },
    Status(String),
    /// Guest only: the host let us in.
    Welcome { peer_id: u64 },
    /// Host only: somebody passed the handshake and needs a snapshot.
    PeerJoined { peer: u64, name: String, color: [u8; 3] },
    PeerLeft(u64),
    /// Host only: somebody with another version was turned away.
    Refused { version: String },
    Msg(Msg),
    Failed(String),
}

enum Cmd {
    Broadcast(Msg),
    SendTo(u64, Msg),
    Shutdown,
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub name: String,
    pub color: [u8; 3],
    pub page: String,
    pub x: f32,
    pub y: f32,
    pub visible: bool,
    /// The page and place their cursor was last seen at.
    pub seen: Option<(String, f32, f32)>,
    /// Small PNG profile picture; empty when the peer has none.
    pub avatar: Vec<u8>,
    pub draft_page: String,
    pub draft: Vec<ElementWire>,
}

impl Peer {
    fn new(name: &str, color: [u8; 3]) -> Self {
        Self {
            name: name.to_owned(),
            color,
            page: String::new(),
            x: 0.0,
            y: 0.0,
            visible: false,
            seen: None,
            avatar: Vec::new(),
            draft_page: String::new(),
            draft: Vec::new(),
        }
    }
}

/// Handle owned by the UI thread. Dropping it ends the session.
pub struct Session {
    cmd: UnboundedSender<Cmd>,
    events: std::sync::mpsc::Receiver<NetEvent>,
    pub is_host: bool,
    pub my_id: u64,
    pub invite: Option<String>,
    pub status: String,
    pub failed: Option<String>,
    pub peers: BTreeMap<u64, Peer>,
}

#[derive(Clone)]
struct Emit {
    tx: std::sync::mpsc::Sender<NetEvent>,
    ctx: egui::Context,
}

impl Emit {
    fn send(&self, event: NetEvent) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

fn err(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

pub fn parse_invite(code: &str) -> Result<EndpointTicket> {
    let s = code.trim();
    let s = s.strip_prefix("flyleaf://join/").or_else(|| s.strip_prefix("flyleaf:")).unwrap_or(s);
    s.parse::<EndpointTicket>().map_err(|_| anyhow!(t("That invite code is not valid.")))
}

fn password_proof(password: &str, nonce: &[u8; 32]) -> blake3::Hash {
    let key = blake3::derive_key(PASSWORD_CONTEXT, password.as_bytes());
    blake3::keyed_hash(&key, nonce)
}

impl Session {
    fn start<F>(
        ctx: &egui::Context,
        is_host: bool,
        run: impl FnOnce(Emit, UnboundedReceiver<Cmd>) -> F + Send + 'static,
    ) -> Session
    where
        F: Future<Output = Result<()>>,
    {
        let (cmd_tx, cmd_rx) = unbounded_channel();
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        let emit = Emit { tx: ev_tx, ctx: ctx.clone() };
        let spawned = std::thread::Builder::new().name("flyleaf-net".to_owned()).spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match runtime {
                Ok(rt) => {
                    if let Err(e) = rt.block_on(run(emit.clone(), cmd_rx)) {
                        emit.send(NetEvent::Failed(e.to_string()));
                    }
                }
                Err(e) => emit.send(NetEvent::Failed(e.to_string())),
            }
        });
        Session {
            cmd: cmd_tx,
            events: ev_rx,
            is_host,
            my_id: rand::random(),
            invite: None,
            status: t("Starting…").to_owned(),
            failed: spawned.err().map(|e| e.to_string()),
            peers: BTreeMap::new(),
        }
    }

    /// Start sharing. An empty password means anyone with the code may join.
    pub fn host(ctx: &egui::Context, password: String) -> Session {
        Session::start(ctx, true, move |emit, cmd| host_main(emit, cmd, password))
    }

    pub fn join(
        ctx: &egui::Context,
        code: String,
        password: String,
        name: String,
        color: [u8; 3],
    ) -> Session {
        Session::start(ctx, false, move |emit, cmd| {
            guest_main(emit, cmd, code, password, name, color)
        })
    }

    /// Send to everyone else in the session.
    pub fn broadcast(&self, msg: Msg) {
        let _ = self.cmd.send(Cmd::Broadcast(msg));
    }

    /// Host only: send to one guest.
    pub fn send_to(&self, peer: u64, msg: Msg) {
        let _ = self.cmd.send(Cmd::SendTo(peer, msg));
    }

    /// Drain pending network events, keeping the roster and status current.
    pub fn poll(&mut self) -> Vec<NetEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match &event {
                NetEvent::Ready { invite } => {
                    self.invite = Some(invite.clone());
                    self.status = t("Sharing").to_owned();
                }
                NetEvent::Status(s) => self.status = s.clone(),
                NetEvent::Welcome { peer_id } => {
                    self.my_id = *peer_id;
                    self.status = t("Connected").to_owned();
                }
                NetEvent::PeerJoined { peer, name, color } => {
                    self.peers.insert(*peer, Peer::new(name, *color));
                }
                NetEvent::PeerLeft(id) | NetEvent::Msg(Msg::PeerLeft(id)) => {
                    self.peers.remove(id);
                }
                NetEvent::Msg(Msg::Presence { peer, name, color, page, x, y, visible }) => {
                    if *peer != self.my_id {
                        let entry =
                            self.peers.entry(*peer).or_insert_with(|| Peer::new(name, *color));
                        entry.name = name.clone();
                        entry.color = *color;
                        entry.page = page.clone();
                        entry.x = *x;
                        entry.y = *y;
                        entry.visible = *visible;
                        // Without a visible cursor, x and y mean nothing.
                        if *visible {
                            entry.seen = Some((page.clone(), *x, *y));
                        }
                    }
                }
                NetEvent::Msg(Msg::Profile { peer, name, color, avatar }) => {
                    if *peer != self.my_id {
                        let entry =
                            self.peers.entry(*peer).or_insert_with(|| Peer::new(name, *color));
                        entry.name = name.clone();
                        entry.color = *color;
                        entry.avatar = avatar.clone();
                    }
                }
                NetEvent::Msg(Msg::Draft { peer, page, els }) => {
                    if let Some(entry) = self.peers.get_mut(peer) {
                        entry.draft_page = page.clone();
                        entry.draft = els.clone();
                    }
                }
                NetEvent::Failed(e) => {
                    self.failed = Some(e.clone());
                    self.status = t("Disconnected").to_owned();
                }
                NetEvent::Refused { .. } | NetEvent::Msg(_) => {}
            }
            out.push(event);
        }
        out
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.is_host {
            // Let guests know this is deliberate, not a dropped connection.
            let _ = self.cmd.send(Cmd::Broadcast(Msg::Ended));
        }
        let _ = self.cmd.send(Cmd::Shutdown);
    }
}

// ------------------------------------------------------------------ framing

async fn write_frame<W: AsyncWrite + Unpin>(send: &mut W, frame: &Wire) -> Result<()> {
    let bytes = postcard::to_stdvec(frame)?;
    send.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
    send.write_all(&bytes).await?;
    send.flush().await?;
    Ok(())
}

async fn read_frame<R: AsyncRead + Unpin>(recv: &mut R) -> Result<Wire> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        bail!("frame too large");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(postcard::from_bytes(&buf)?)
}

async fn write_version<W: AsyncWrite + Unpin>(send: &mut W) -> Result<()> {
    send.write_all(&[VERSION.len() as u8]).await?;
    send.write_all(VERSION.as_bytes()).await?;
    send.flush().await?;
    Ok(())
}

async fn read_version<R: AsyncRead + Unpin>(recv: &mut R) -> Result<String> {
    let len = recv.read_u8().await?;
    let mut buf = vec![0u8; len as usize];
    recv.read_exact(&mut buf).await?;
    let text: String = String::from_utf8_lossy(&buf)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ".-+".contains(*c))
        .take(24)
        .collect();
    Ok(if text.is_empty() { "?".to_owned() } else { text })
}

/// Why a book shared from another version cannot be joined, and who has to
/// update.
fn version_mismatch(host: &str) -> String {
    let parts = |v: &str| -> Vec<u64> {
        v.split(['.', '-', '+']).map_while(|part| part.parse().ok()).collect()
    };
    let versions: [(&str, &dyn std::fmt::Display); 2] = [("host", &host), ("mine", &VERSION)];
    if parts(host) > parts(VERSION) {
        tf("This book is shared from Flyleaf {host}, but you have {mine}. Update Flyleaf to join it.", &versions)
    } else {
        tf("This book is shared from Flyleaf {host}, but you have {mine}. Ask the host to update, then join again.", &versions)
    }
}

async fn write_loop<W: AsyncWrite + Unpin>(mut send: W, mut queue: UnboundedReceiver<Wire>) {
    while let Some(frame) = queue.recv().await {
        if write_frame(&mut send, &frame).await.is_err() {
            break;
        }
    }
}

// --------------------------------------------------------------------- host

type Peers = Arc<Mutex<HashMap<u64, UnboundedSender<Wire>>>>;

fn relay(peers: &Peers, except: Option<u64>, msg: &Msg) {
    if let Ok(peers) = peers.lock() {
        for (id, tx) in peers.iter() {
            if Some(*id) != except {
                let _ = tx.send(Wire::Msg(msg.clone()));
            }
        }
    }
}

async fn host_main(emit: Emit, mut cmd: UnboundedReceiver<Cmd>, password: String) -> Result<()> {
    emit.send(NetEvent::Status(t("Opening connection…").to_owned()));
    let endpoint =
        Endpoint::builder(presets::N0).alpns(vec![ALPN.to_vec(), ALPN_0_1_0.to_vec()]).bind().await.map_err(err)?;
    // Wait until we know how others can reach us, but do not hang forever
    // when the machine is offline: LAN peers can still connect.
    let _ = tokio::time::timeout(Duration::from_secs(8), endpoint.online()).await;
    let ticket = EndpointTicket::new(endpoint.addr());
    emit.send(NetEvent::Ready { invite: format!("flyleaf:{ticket}") });

    let peers: Peers = Arc::default();
    loop {
        tokio::select! {
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break };
                let emit = emit.clone();
                let peers = peers.clone();
                let password = password.clone();
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    // A failed handshake only concerns that one peer.
                    let _ = serve_peer(conn, emit, peers, password).await;
                });
            }
            command = cmd.recv() => match command {
                Some(Cmd::Broadcast(msg)) => relay(&peers, None, &msg),
                Some(Cmd::SendTo(id, msg)) => {
                    if let Ok(peers) = peers.lock() {
                        if let Some(tx) = peers.get(&id) {
                            let _ = tx.send(Wire::Msg(msg));
                        }
                    }
                }
                Some(Cmd::Shutdown) | None => break,
            }
        }
    }
    // Give the goodbye a moment to leave before the connections close.
    tokio::time::sleep(Duration::from_millis(200)).await;
    endpoint.close().await;
    Ok(())
}

/// Turn away a guest with 0.1.0 in the way that version understands: it shows
/// the reason it is given.
async fn refuse_0_1_0(
    conn: &iroh::endpoint::Connection,
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
) -> Result<()> {
    read_frame(&mut recv).await?;
    write_frame(&mut send, &Wire::Challenge { nonce: rand::random(), needs_password: false }).await?;
    read_frame(&mut recv).await?;
    let reason =
        format!("This book is shared from Flyleaf {VERSION}, but you have 0.1.0. Update Flyleaf to join it.");
    write_frame(&mut send, &Wire::Denied(reason)).await?;
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
    Ok(())
}

async fn serve_peer(
    conn: iroh::endpoint::Connection,
    emit: Emit,
    peers: Peers,
    password: String,
) -> Result<()> {
    let (mut send, mut recv) = conn.accept_bi().await.map_err(err)?;
    if conn.alpn() == ALPN_0_1_0 {
        emit.send(NetEvent::Refused { version: "0.1.0".to_owned() });
        return refuse_0_1_0(&conn, send, recv).await;
    }
    let version = read_version(&mut recv).await?;
    write_version(&mut send).await?;
    if version != VERSION {
        emit.send(NetEvent::Refused { version });
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
        return Ok(());
    }
    let Wire::Hello { name, color } = read_frame(&mut recv).await? else {
        bail!("unexpected frame");
    };
    let nonce: [u8; 32] = rand::random();
    let challenge = Wire::Challenge { nonce, needs_password: !password.is_empty() };
    write_frame(&mut send, &challenge).await?;
    let Wire::Auth { proof } = read_frame(&mut recv).await? else {
        bail!("unexpected frame");
    };
    // `Hash` equality is constant time.
    if !password.is_empty() && blake3::Hash::from(proof) != password_proof(&password, &nonce) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        write_frame(&mut send, &Wire::Denied("Wrong password.".to_owned())).await?;
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
        return Ok(());
    }

    let peer_id: u64 = rand::random();
    write_frame(&mut send, &Wire::Welcome { peer_id }).await?;
    let (tx, rx) = unbounded_channel();
    if let Ok(mut peers) = peers.lock() {
        peers.insert(peer_id, tx);
    }
    let writer = tokio::spawn(write_loop(send, rx));
    emit.send(NetEvent::PeerJoined { peer: peer_id, name, color });

    loop {
        match read_frame(&mut recv).await {
            Ok(Wire::Msg(msg)) => {
                if !matches!(msg, Msg::Snapshot { .. }) {
                    relay(&peers, Some(peer_id), &msg);
                }
                emit.send(NetEvent::Msg(msg));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }

    if let Ok(mut peers) = peers.lock() {
        peers.remove(&peer_id);
    }
    writer.abort();
    relay(&peers, None, &Msg::PeerLeft(peer_id));
    emit.send(NetEvent::PeerLeft(peer_id));
    Ok(())
}

// -------------------------------------------------------------------- guest

async fn guest_main(
    emit: Emit,
    mut cmd: UnboundedReceiver<Cmd>,
    code: String,
    password: String,
    name: String,
    color: [u8; 3],
) -> Result<()> {
    let ticket = parse_invite(&code)?;
    emit.send(NetEvent::Status(t("Connecting…").to_owned()));
    let endpoint = Endpoint::bind(presets::N0).await.map_err(err)?;
    let addr = ticket.endpoint_addr().clone();
    let connected = tokio::time::timeout(Duration::from_secs(40), endpoint.connect(addr.clone(), ALPN))
        .await
        .map_err(|_| anyhow!(t("Could not reach the host. Are they still sharing?")))?;
    let conn = match connected {
        Ok(conn) => conn,
        Err(e) => {
            // Does it answer to the old version instead?
            let old = endpoint.connect(addr, ALPN_0_1_0);
            if let Ok(Ok(conn)) = tokio::time::timeout(Duration::from_secs(10), old).await {
                conn.close(0u32.into(), b"version");
                bail!(version_mismatch("0.1.0"));
            }
            return Err(err(e));
        }
    };
    let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;

    write_version(&mut send).await?;
    let version = read_version(&mut recv).await?;
    if version != VERSION {
        conn.close(0u32.into(), b"version");
        endpoint.close().await;
        bail!(version_mismatch(&version));
    }
    write_frame(&mut send, &Wire::Hello { name, color }).await?;
    let Wire::Challenge { nonce, needs_password } = read_frame(&mut recv).await? else {
        bail!("unexpected reply from host");
    };
    if needs_password && password.is_empty() {
        bail!(t("This session needs a password."));
    }
    let proof = *password_proof(&password, &nonce).as_bytes();
    write_frame(&mut send, &Wire::Auth { proof }).await?;
    match read_frame(&mut recv).await? {
        Wire::Welcome { peer_id } => emit.send(NetEvent::Welcome { peer_id }),
        Wire::Denied(reason) => bail!(reason),
        _ => bail!("unexpected reply from host"),
    }

    // Reading happens in its own task so a half-read frame is never dropped.
    let reader_emit = emit.clone();
    let mut reader = tokio::spawn(async move {
        loop {
            match read_frame(&mut recv).await {
                Ok(Wire::Msg(msg)) => reader_emit.send(NetEvent::Msg(msg)),
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });

    let mut lost = false;
    loop {
        tokio::select! {
            _ = &mut reader => { lost = true; break }
            command = cmd.recv() => match command {
                Some(Cmd::Broadcast(msg)) | Some(Cmd::SendTo(_, msg)) => {
                    if write_frame(&mut send, &Wire::Msg(msg)).await.is_err() {
                        lost = true;
                        break;
                    }
                }
                Some(Cmd::Shutdown) | None => break,
            }
        }
    }
    reader.abort();
    conn.close(0u32.into(), b"bye");
    endpoint.close().await;
    if lost {
        bail!(t("The connection to the host was lost."));
    }
    Ok(())
}
