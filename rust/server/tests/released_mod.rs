//! Plays as the game does with the released mod, 0.3.2 (no window, no game): signs in over TLS with the pass that mod
//! carries, asks for friends, connects to the encrypted lobby, uploads a score, a hero and an account save, hosts a public
//! game and finds it. Then the server stops, this build's server goes on with the same folder, and everything has to be
//! there: every row, the certificate, and the players.
//!
//! By itself both are this build's server. With an older one's program in D3MP_TEST_OLD_SERVER, the folder is made by that
//! one. D3MP_TEST_SERVER: another program than this build's own.
//! The ports are the server's own, 8460 and 8461, so nothing else may use them at this address:
const HOST: &str = "127.0.0.77";

mod network;

use std::io::{Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use demonware::auth::account_id;
use demonware::channel::{self, Derived};
use demonware::ticket;
use demonware::wire::{Reader, Writer};
use network::{Network, ANA, BIA};
use serde_json::{json, Value};
use tokio_rustls::rustls;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(program: &Path, net: &Network, data: &Path) -> Server {
    let mut c = Command::new(program);
    // (nothing of this computer's own settings)
    for (name, _) in std::env::vars().filter(|(n, _)| n.starts_with("D3MP_") || n.starts_with("INFINITY_")) {
        c.env_remove(name);
    }
    let server = Server(c.arg(HOST).arg(&net.url).arg(data).stdout(Stdio::null()).spawn().unwrap());
    let until = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect((HOST, 8461)).is_err() {
        assert!(Instant::now() < until, "the server did not start");
        std::thread::sleep(Duration::from_millis(100));
    }
    server
}

/// One HTTPS request, trusting only the server's own authority and by the name in its certificate, as the mod does.
fn https(data: &Path, request: String) -> (u16, String) {
    let mut roots = rustls::RootCertStore::empty();
    let ca = std::fs::read(data.join("ca.pem")).unwrap();
    rustls_pemfile::certs(&mut &ca[..]).for_each(|c| roots.add(c.unwrap()).unwrap());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap();
    let config = config.with_root_certificates(roots).with_no_client_auth();
    let tls = rustls::ClientConnection::new(Arc::new(config), "diablo3mp.local".try_into().unwrap()).unwrap();
    let mut s = rustls::StreamOwned::new(tls, TcpStream::connect((HOST, 8460)).unwrap());
    s.sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer);
    let answer = String::from_utf8(answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), body.into())
}

/// The account token the mod gives the game, with the Infinity pass inside (the mod's account.rs).
fn token(pass: &str, id: u64) -> String {
    let part = |s: &str| URL_SAFE_NO_PAD.encode(s);
    let now = network::now();
    let claims = json!({
        "iss": "https://e0d67c509fb203858ebcb2fe3f88c2aa.baas.nintendo.com", "sub": format!("{id:016x}"),
        "aud": "01001b300b9be000", "iat": now, "exp": now + 3 * 3600, "typ": "id_token", "d3mp_identity": pass, "d3mp_guest": 0,
    });
    let head = part(r#"{"alg":"RS256","kid":"diablo3mp","typ":"JWT"}"#);
    format!("{head}.{}.{}", part(&claims.to_string()), URL_SAFE_NO_PAD.encode([0u8; 256]))
}

fn sign_in(data: &Path, token: &str) -> Result<[u8; ticket::SIZE], u16> {
    let extra = json!({"token": token, "username": "x"}).to_string();
    let body = json!({"auth_task": "78", "iv_seed": "123", "title_id": "5745", "extra_data": extra}).to_string();
    let head = format!("POST /auth/ HTTP/1.1\r\nHost: diablo3mp.local\r\nContent-Length: {}\r\n\r\n", body.len());
    match https(data, head + &body) {
        (200, answer) => {
            let v: Value = serde_json::from_str(&answer).unwrap();
            assert_eq!((v["code"].as_str(), v["auth_task"].as_str()), (Some("700"), Some("79")));
            Ok(STANDARD.decode(v["client_ticket"].as_str().unwrap()).unwrap().try_into().unwrap())
        }
        (status, _) => Err(status),
    }
}

/// The mod's own question, every few seconds.
fn friends(data: &Path, token: &str) -> String {
    let (status, list) =
        https(data, format!("GET /friends HTTP/1.1\r\nHost: diablo3mp.local\r\nAuthorization: Bearer {token}\r\n\r\n"));
    assert_eq!(status, 200);
    list
}

struct Game {
    s: TcpStream,
    keys: Derived,
    seq: u32,
}

impl Game {
    fn connect(ticket: &[u8; ticket::SIZE]) -> Game {
        let mut s = TcpStream::connect((HOST, 8461)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let mut hello: Vec<u8> = [200u32, 200, 210, 220, 0x1FFFFF].iter().flat_map(|v| v.to_le_bytes()).collect();
        hello.extend([3; 8]);
        s.write_all(&hello).unwrap();
        let greeting = frame(&mut s).unwrap();
        let mut f = channel::frame(channel::MSG_AUTH, &[&[0; 8][..], ticket, &[0; 8]].concat());
        let end = f.len() - 8;
        let keys = channel::derive(&[&hello[8..], &greeting, &f[..end]].concat(), ticket::lobby_key(ticket));
        f[end..].copy_from_slice(&keys.tag);
        s.write_all(&f).unwrap();
        let answer = frame(&mut s).unwrap();
        assert_eq!((answer[5], &answer[6..]), (channel::MSG_AUTH_OK, &keys.check[..]));
        Game { s, keys, seq: 0 }
    }

    /// The next message of this kind, or None when the server ended the connection.
    fn next(&mut self, kind: u8) -> Option<Vec<u8>> {
        loop {
            let (inner, p) = channel::open(&self.keys.from_server, &frame(&mut self.s)?).unwrap();
            if inner == kind {
                return Some(p);
            }
        }
    }

    /// A task's results: what comes after how many there are, and that number.
    fn task(&mut self, service: u8, task: u8, args: &Writer) -> (u32, Vec<u8>) {
        self.seq += 1;
        let p = [&[service, demonware::wire::T_U8, task], &args.0[..], &[0]].concat();
        self.s.write_all(&channel::seal(&self.keys.from_client, self.seq, channel::INNER_TASK, &p)).unwrap();
        let reply = self.next(channel::INNER_REPLY).expect("the server ended the connection");
        let mut r = Reader::new(&reply);
        assert_eq!((r.u64().is_some(), r.u32(), r.u8()), (true, Some(0), Some(task)), "task {task}/{service} failed");
        let n = r.u32().unwrap();
        if n > 0 {
            assert_eq!(r.u32(), Some(n));
        }
        // (not r.rest(), which takes a closing zero off)
        let left = r.rest().len();
        (n, reply[reply.len() - left - reply.last().map_or(0, |b| (*b == 0) as usize)..].to_vec())
    }
}

fn frame(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut f = vec![0; 4];
    s.read_exact(&mut f).ok()?;
    let n = u32::from_le_bytes(f[..4].try_into().unwrap()) as usize;
    f.resize(4 + n, 0);
    s.read_exact(&mut f[4..]).ok()?;
    Some(f)
}

fn w(fill: impl FnOnce(&mut Writer) -> &mut Writer) -> Writer {
    let mut w = Writer::default();
    fill(&mut w);
    w
}

const BOARDS: [u32; 2] = [2, 100_002];
const PACKED: u64 = 150 << 56 | 0xFFF000 << 32 | 2;

/// What a player leaves on the server.
fn play(game: &mut Game, id: u64, packed: u64) {
    for board in BOARDS {
        game.task(4, 1, &w(|w| w.u32(board).u64(id).u8(4).i64((packed >> 1) as i64).u64(packed).i64(5).blob(&[0, 1])));
    }
    for (name, size) in [("account", 40_000), ("hero-00112233445566aa", 90_000)] {
        let data: Vec<u8> = (0..size).map(|i| (i * 31 + id as usize) as u8).collect();
        game.task(10, 10, &w(|w| w.string("switch").string(name).bool(true).blob(&data)));
    }
    game.task(23, 1, &w(|w| w.u32(7).i64(2)));
}

/// Ranks and scores of the first players on a board.
fn ranks(game: &mut Game, board: u32) -> Vec<(u64, i64, u64, String)> {
    let (n, p) = game.task(4, 4, &w(|w| w.u32(board).u64(1).u32(35).u32(0)));
    let mut r = Reader::new(&p);
    let row = |_| {
        let row = (r.u64().unwrap(), r.i64().unwrap(), r.u64().unwrap(), r.string().unwrap());
        let _ = (r.u32().unwrap(), r.u64().unwrap(), r.i64().unwrap());
        assert_eq!(r.blob(), Some(vec![0, 1]));
        row
    };
    (0..n).map(row).collect()
}

/// Every row of every table, and the tables as they were made.
fn rows(data: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(data.join("diablo3mp.db")).unwrap();
    let list = |sql: &str| -> Vec<String> {
        let mut q = db.prepare(sql).unwrap();
        let n = q.column_count();
        let row = q.query_map([], |r| Ok((0..n).map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap())).collect::<Vec<_>>().join("|")));
        let mut all: Vec<String> = row.unwrap().map(Result::unwrap).collect();
        all.sort();
        all
    };
    let mut all = list("SELECT type, name, sql FROM sqlite_master");
    for table in ["players", "scores", "files", "counters", "seasons"] {
        let found = list(&format!("SELECT * FROM {table}"));
        assert!(!found.is_empty(), "{table} is empty");
        println!("{table}: {} rows", found.len());
        all.extend(found.into_iter().map(|r| format!("{table}|{r}")));
    }
    all
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_released_mod_plays_on_with_its_data() {
    let dir = Folder(std::env::temp_dir().join(format!("d3mp-released-{}", std::process::id())));
    let data = dir.0.as_path();
    std::fs::create_dir_all(data).unwrap();
    let program = |name| std::env::var_os(name).map(PathBuf::from);
    let new = program("D3MP_TEST_SERVER").unwrap_or_else(|| env!("CARGO_BIN_EXE_diablo3mp-server").into());
    let old = program("D3MP_TEST_OLD_SERVER").unwrap_or_else(|| new.clone());
    println!("first {}, then {}", old.display(), new.display());

    let net = Network::start();
    let here = format!("https://{HOST}:8460");
    let id = |who: (&str, &str)| account_id(who.1).unwrap();
    // (0.3.2's passes name no game)
    let carried = |who, more| token(&net.pass(who, &here, more), id(who));
    let (ana, bia) = (carried(ANA, json!({})), carried(BIA, json!({})));

    let server = start(&old, &net, data);
    for (who, token, packed) in [(ANA, &ana, PACKED), (BIA, &bia, PACKED + 1000)] {
        play(&mut Game::connect(&sign_in(data, token).unwrap()), id(who), packed);
    }
    drop(server);
    let (left, files) = (rows(data), ["ca.pem", "server.pem", "server.key"].map(|f| std::fs::read(data.join(f)).unwrap()));

    let server = start(&new, &net, data);
    assert!(rows(data) == left, "the new server changed the data when it started");
    assert!(["ca.pem", "server.pem", "server.key"].map(|f| std::fs::read(data.join(f)).unwrap()) == files);

    // Both come back with what the released mod sends, and see their scores.
    let (mut a, mut b) = (Game::connect(&sign_in(data, &ana).unwrap()), Game::connect(&sign_in(data, &bia).unwrap()));
    for board in BOARDS {
        let score = |who: (&str, &str), rank, packed: u64| (id(who), (packed >> 1) as i64, rank, who.0.to_string());
        assert_eq!(ranks(&mut a, board), [score(BIA, 1, PACKED + 1000), score(ANA, 2, PACKED)]);
    }
    // Friends: online once the game has said what it does.
    let line = |who: (&str, &str), online: u8| format!("{:016x} {online} {}\n", id(who), who.0);
    b.task(68, 3, &w(|w| w.string("x").u64(id(BIA)).string("switch").u8(1).blob(&[5; 112])));
    let list = friends(data, &ana);
    assert!(list.starts_with(&line(BIA, 1)) && list.ends_with(" 0 Cid\n"), "{list}");
    assert!(friends(data, &bia).starts_with(&line(ANA, 0)));
    // An invitation, and a public game.
    a.task(6, 14, &w(|w| w.u64(id(BIA)).blob(b"join me")));
    let push = b.next(channel::INNER_PUSH).unwrap();
    let mut r = Reader::new(&push);
    assert_eq!((r.u32(), r.u64(), r.string().as_deref(), r.blob().as_deref()), (Some(21), Some(id(ANA)), Some("Ana"), Some(&b"join me"[..])));
    assert_eq!(a.task(21, 1, &w(|w| w.blob(&[1; 67]).u32(0).u32(4).u32(9))).0, 1);
    let (n, found) = b.task(21, 5, &w(|w| w.u32(1).u32(0).u32(10)));
    assert_eq!((n, Reader::new(&found).blob()), (1, Some(vec![1; 67])));
    // Their public address, over UDP.
    let udp = UdpSocket::bind((HOST, 0)).unwrap();
    udp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    udp.send_to(&[30, 2, 0], (HOST, 8461)).unwrap();
    let mut p = [0; 64];
    let size = udp.recv(&mut p).unwrap();
    assert_eq!((size, &p[..7]), (9, &[31, 2, 0, 127, 0, 0, 77][..]));
    assert_eq!(p[7..9], udp.local_addr().unwrap().port().to_le_bytes());

    // A newer mod's pass names the game; another game's, or a made-up one, opens nothing.
    assert!(sign_in(data, &carried(ANA, json!({"game": "diablo3mp"}))).is_ok());
    assert_eq!(sign_in(data, &carried(ANA, json!({"game": "mkwmp"}))).unwrap_err(), 403);
    assert_eq!(sign_in(data, &token(&net.forged(ANA, &here), id(ANA))).unwrap_err(), 403);

    // Playing has added nothing but when they were last here.
    let without_time = |all: Vec<String>| -> Vec<String> {
        all.into_iter().map(|r| if r.starts_with("players|") { r.rsplit_once('|').unwrap().0.into() } else { r }).collect()
    };
    assert!(without_time(rows(data)) == without_time(left));

    // A ban ends the play of one, and only of that one.
    net.state.lock().unwrap().banned.insert(BIA.1.into());
    assert_eq!(b.next(channel::INNER_PUSH), None);
    assert_eq!(sign_in(data, &bia).unwrap_err(), 403);
    a.task(12, 6, &Writer::default());
    drop(server);
}