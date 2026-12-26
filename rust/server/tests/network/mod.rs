//! A made-up Infinity network for the tests, on this computer: its Identity service and its list of servers, with only
//! what a server asks of them.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};

/// The accounts of two players.
pub const ANA: (&str, &str) = ("Ana", "0123456789abcdef0123456789abcdef");
pub const BIA: (&str, &str) = ("Bia", "fedcba9876543210fedcba9876543210");

#[derive(Default)]
pub struct State {
    /// Accounts that may no longer play.
    pub banned: HashSet<String>,
    /// The announcements that came: their signature and body.
    pub announced: Vec<(String, String)>,
    /// How often each path was asked for.
    pub asked: HashMap<String, usize>,
    /// It keeps to itself whose accounts a player's friends are.
    pub names_only: bool,
}

pub struct Network {
    pub url: String,
    key: Ed25519KeyPair,
    pub state: Arc<Mutex<State>>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn read(text: &str) -> Option<Value> {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text.split('.').nth(1)?).ok()?).ok()
}

impl Network {
    pub fn start() -> Network {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = URL_SAFE_NO_PAD.encode(key.public_key());
        let state = Arc::<Mutex<State>>::default();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let its = state.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let (state, public) = (its.clone(), public.clone());
                std::thread::spawn(move || answer(s, &state, &public));
            }
        });
        Network { url, key, state }
    }

    /// A pass for `who` at `server`. `more`: other claims, or those above with another value.
    pub fn pass(&self, who: (&str, &str), server: &str, more: Value) -> String {
        self.signed(&self.key, who, server, more)
    }

    pub fn forged(&self, who: (&str, &str), server: &str) -> String {
        self.signed(&Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap(), who, server, json!({}))
    }

    fn signed(&self, key: &Ed25519KeyPair, (name, uid): (&str, &str), server: &str, more: Value) -> String {
        let mut claims = json!({"v": 1, "iss": self.url, "kid": "id1", "sub": name.to_lowercase(), "uid": uid, "name": name,
            "aud": server, "iat": now(), "exp": now() + 600});
        more.as_object().unwrap().iter().for_each(|(k, v)| claims[k] = v.clone());
        let text = format!("nplnid1.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
        format!("{text}.{}", URL_SAFE_NO_PAD.encode(key.sign(text.as_bytes())))
    }

    pub fn asked(&self, path: &str) -> usize {
        self.state.lock().unwrap().asked.get(path).copied().unwrap_or(0)
    }
}

fn answer(s: TcpStream, state: &Mutex<State>, public: &str) {
    let mut r = BufReader::new(s);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line.trim().is_empty() {
            break;
        }
        lines.push(line.trim().to_string());
    }
    let header = |name: &str| lines.iter().find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string()));
    let mut body = vec![0; header("content-length").map_or(0, |n| n.parse().unwrap())];
    r.read_exact(&mut body).unwrap();
    let body = String::from_utf8(body).unwrap();
    let asked: Value = serde_json::from_str(&body).unwrap_or_default();
    let path = lines[0].split(' ').nth(1).unwrap().to_string();
    let mut s = state.lock().unwrap();
    *s.asked.entry(path.clone()).or_default() += 1;
    let (status, reply) = match path.as_str() {
        "/identity/v1/keys" => (200, json!({"keys": [{"kid": "id1", "publicKey": public}]})),
        // (each is the other's friend, and both of one who never plays)
        "/identity/v1/friends/names" => {
            let me = read(&header("authorization").unwrap()).unwrap()["uid"].clone();
            let of = [ANA, BIA, ("Cid", "00112233445566778899aabbccddeeff")].into_iter().filter(|(_, uid)| me != *uid);
            let mut a = json!({"friends": of.clone().map(|f| f.0).collect::<Vec<_>>()});
            if !s.names_only {
                a["friendAccounts"] = of.map(|(name, uid)| json!({"name": name, "uid": uid})).collect();
            }
            (200, a)
        }
        "/identity/v1/seats/friends" => {
            let me = read(asked["token"].as_str().unwrap()).unwrap()["uid"].clone();
            let among = asked["among"].as_array().unwrap().iter().filter(|a| **a != me).cloned().collect::<Vec<_>>();
            (200, json!({"friends": among}))
        }
        "/identity/v1/seats/check" => {
            let tokens = asked["tokens"].as_array().unwrap().iter().enumerate();
            let banned = |t: &Value| s.banned.contains(read(t.as_str().unwrap()).unwrap()["uid"].as_str().unwrap());
            let gone: Vec<Value> = tokens.filter(|(_, t)| banned(t)).map(|(n, _)| json!({"index": n, "reason": "BANNED"})).collect();
            (200, json!({"gone": gone, "unread": []}))
        }
        "/v2/diablo3mp/announce" => {
            s.announced.push((header("beholder-signature").unwrap(), body));
            (200, json!({}))
        }
        _ => (404, json!({"error": {"code": "NOT_FOUND"}})),
    };
    drop(s);
    let reply = reply.to_string();
    let _ = write!(
        r.get_mut(),
        "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}