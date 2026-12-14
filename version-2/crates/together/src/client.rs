//! One player's connection to a group: a single thread that ends when the group does.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Error, HandshakeError, Message, WebSocket};

use crate::matching::{self, LocalGame};
use crate::pick;
use crate::protocol::{ClientMsg, Phase, Player, Room, ServerMsg, WireGame, MAX_GAMES, VERSION};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

const WAIT: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(100);
const PING: Duration = Duration::from_secs(20);
const DEAD: Duration = Duration::from_secs(70);
const LOST: &str = "The connection to the group was lost.";

pub enum Mode {
    Create,
    Join(String),
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Start,
    Reroll,
    Lock,
    Back,
    Close,
}

enum Command {
    Games(Vec<LocalGame>, bool),
    Act(Action),
    Look(Value),
    Leave,
}

/// The group as the interface shows it: plain data, the same shape for any view of it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct View {
    pub open: bool,
    /// Why it is no longer open, in words for the player.
    pub why: Option<String>,
    /// A refused request, shown once.
    pub error: Option<String>,
    pub code: String,
    pub you: u32,
    pub host: bool,
    pub phase: Phase,
    pub round: u32,
    pub players: Vec<PlayerView>,
    /// Games every ready player ticked.
    pub shared: Vec<GameView>,
    pub pick: Option<PickView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerView {
    pub id: u32,
    pub name: String,
    pub look: Value,
    pub ready: bool,
    pub here: bool,
    pub host: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameView {
    pub key: String,
    pub title: String,
    /// This player's library number for it, if they have it ticked.
    pub mine: Option<i64>,
    /// Seconds played, by player id.
    pub secs: BTreeMap<u32, u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickView {
    /// Counting from 1.
    pub index: usize,
    pub total: usize,
    pub game: GameView,
}

fn view(room: &Room, you: u32, mine: &[(i64, WireGame)]) -> View {
    let taking_part = |p: &&Player| match room.phase {
        Phase::Lobby => p.here && p.ready,
        _ => room.taking_part.contains(&p.id),
    };
    let mut lists: Vec<(u32, &[WireGame])> = room
        .players
        .iter()
        .filter(taking_part)
        .map(|p| (p.id, p.games.as_slice()))
        .collect();
    lists.sort_by_key(|(id, _)| *id);
    let mut shared: Vec<GameView> = matching::shared(&lists)
        .into_iter()
        .map(|s| GameView {
            mine: s.copies.get(&you).and_then(|copy| {
                mine.iter()
                    .find(|(_, w)| w.keys == copy.keys && w.title == copy.title)
                    .map(|(id, _)| *id)
            }),
            secs: s.copies.iter().map(|(p, g)| (*p, g.secs)).collect(),
            key: s.key,
            title: s.title,
        })
        .collect();
    // picked from the key order, then listed by name
    let pick = (room.phase != Phase::Lobby && !shared.is_empty()).then(|| {
        let at = room.n as usize % shared.len();
        PickView {
            index: at + 1,
            total: shared.len(),
            game: shared[pick::order(room.seed, shared.len())[at]].clone(),
        }
    });
    shared.sort_by_key(|g| g.title.to_lowercase());
    View {
        open: true,
        why: None,
        error: None,
        code: room.code.clone(),
        you,
        host: room.host == you,
        phase: room.phase,
        round: room.round,
        players: room
            .players
            .iter()
            .map(|p| PlayerView {
                id: p.id,
                name: p.name.clone(),
                look: p.look.clone(),
                ready: p.ready,
                here: p.here,
                host: p.id == room.host,
            })
            .collect(),
        shared,
        pick,
    }
}

/// Dropping it leaves the group and waits for the thread to end.
pub struct Client {
    tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// Connects and says hello; `on_view` is then called from the group's thread.
    pub fn connect(
        server: &str,
        mode: Mode,
        name: &str,
        look: Value,
        on_view: impl Fn(View) + Send + 'static,
    ) -> Result<Self, String> {
        let path = match mode {
            Mode::Create => "new".to_string(),
            Mode::Join(code) => clean_code(&code)?,
        };
        let mut socket = open(&format!("{}/ws/{path}", server.trim_end_matches('/')))?;
        let hello = ClientMsg::Hello {
            v: VERSION,
            name: name.chars().take(24).collect(),
            look,
        };
        send(&mut socket, &hello).map_err(|_| LOST.to_string())?;
        tcp(&socket)
            .ok_or(LOST)?
            .set_read_timeout(Some(TICK))
            .map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("together".into())
            .spawn(move || run(socket, rx, on_view))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            thread: Some(thread),
        })
    }

    /// Replaces this player's ticked games.
    pub fn set_games(&self, games: Vec<LocalGame>, ready: bool) {
        let _ = self.tx.send(Command::Games(games, ready));
    }

    /// Changes how this player looks to the others.
    pub fn set_look(&self, look: Value) {
        let _ = self.tx.send(Command::Look(look));
    }

    pub fn act(&self, action: Action) {
        let _ = self.tx.send(Command::Act(action));
    }

    /// Whether the group's thread has finished.
    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Leave);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Codes are read aloud and typed: spaces, dashes and case do not matter.
pub fn clean_code(code: &str) -> Result<String, String> {
    let code: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let ok = code.len() == 8
        && code
            .chars()
            .all(|c| "23456789ABCDEFGHJKLMNPQRSTUVWXYZ".contains(c));
    ok.then_some(code)
        .ok_or_else(|| "A group code is 8 letters and numbers.".into())
}

fn tcp(socket: &Socket) -> Option<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Rustls(s) => Some(&s.sock),
        MaybeTlsStream::Plain(s) => Some(s),
        _ => None,
    }
}

fn open(url: &str) -> Result<Socket, String> {
    const AWAY: &str = "The group server could not be reached.";
    let request = url.into_client_request().map_err(|_| AWAY)?;
    let uri = request.uri();
    let secure = uri.scheme_str() == Some("wss");
    let host = uri.host().ok_or(AWAY)?;
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let stream = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.find_map(|a| TcpStream::connect_timeout(&a, WAIT).ok()))
        .ok_or(AWAY)?;
    let _ = stream.set_read_timeout(Some(WAIT));
    let _ = stream.set_write_timeout(Some(WAIT));
    let connector = if secure {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        // deprecated only for lacking post-quantum key exchange; it is what the app already links
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Connector::Rustls(Arc::new(tls))
    } else {
        Connector::Plain
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(4 << 20))
        .max_frame_size(Some(4 << 20));
    match tungstenite::client_tls_with_config(request, stream, Some(config), Some(connector)) {
        Ok((socket, _)) => Ok(socket),
        Err(HandshakeError::Failure(Error::Http(response))) => {
            Err(match response.status().as_u16() {
                404 => "No group has that code.",
                409 => "That group is full.",
                429 => "Too many tries. Wait a minute.",
                _ => "The group server refused the connection.",
            }
            .into())
        }
        Err(_) => Err(AWAY.into()),
    }
}

fn send(socket: &mut Socket, msg: &ClientMsg) -> Result<(), Error> {
    let text = serde_json::to_string(msg).map_err(|e| Error::Io(e.into()))?;
    socket.send(Message::text(text))
}

fn run(mut socket: Socket, rx: Receiver<Command>, on_view: impl Fn(View)) {
    let mut mine: Vec<(i64, WireGame)> = Vec::new();
    let (mut you, mut room, mut last) = (0, None::<Room>, View::default());
    let (mut heard, mut pinged) = (Instant::now(), Instant::now());
    let why = 'life: loop {
        loop {
            let msg = match rx.try_recv() {
                Ok(Command::Games(games, ready)) => {
                    mine = games
                        .iter()
                        .take(MAX_GAMES)
                        .map(|g| (g.id, g.wire()))
                        .filter(|(_, w)| !w.title.is_empty())
                        .collect();
                    let games = mine.iter().map(|(_, w)| w.clone()).collect();
                    ClientMsg::Games { games, ready }
                }
                Ok(Command::Look(look)) => ClientMsg::Look { look },
                Ok(Command::Act(Action::Start)) => ClientMsg::Start,
                Ok(Command::Act(Action::Reroll)) => ClientMsg::Reroll,
                Ok(Command::Act(Action::Lock)) => ClientMsg::Lock,
                Ok(Command::Act(Action::Back)) => ClientMsg::Back,
                Ok(Command::Act(Action::Close)) => ClientMsg::Close,
                // the player left: say nothing more
                Ok(Command::Leave) | Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return;
                }
                Err(TryRecvError::Empty) => break,
            };
            if send(&mut socket, &msg).is_err() {
                break 'life LOST;
            }
        }
        if pinged.elapsed() > PING {
            pinged = Instant::now();
            let _ = socket.send(Message::Ping(Default::default()));
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                match serde_json::from_str::<ServerMsg>(&text) {
                    Ok(ServerMsg::Welcome { you: id, code }) => {
                        you = id;
                        last.code = code;
                    }
                    Ok(ServerMsg::Room { room: new }) => {
                        last = view(&new, you, &mine);
                        room = Some(new);
                        on_view(last.clone());
                    }
                    Ok(ServerMsg::Closed { why }) => {
                        break match why.as_str() {
                            "host" => "The host closed the group.",
                            "expired" => "The group ran out of time.",
                            _ => "The group has ended.",
                        };
                    }
                    Ok(ServerMsg::Error { msg }) => {
                        if let Some(room) = &room {
                            last = view(room, you, &mine);
                        }
                        on_view(View {
                            open: true,
                            error: Some(msg),
                            ..last.clone()
                        });
                    }
                    Err(_) => break "The group server sent something unreadable. Update Launched.",
                }
            }
            Ok(Message::Close(_)) => break "The group has ended.",
            Ok(_) => heard = Instant::now(),
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                if heard.elapsed() > DEAD {
                    break LOST;
                }
            }
            Err(_) => break LOST,
        }
    };
    let _ = socket.close(None);
    let _ = socket.flush();
    on_view(View {
        open: false,
        why: Some(why.into()),
        error: None,
        ..last
    });
}
