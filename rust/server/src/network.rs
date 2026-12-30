//! The network, through the Infinity SDK's server side: who a player is and whether they still may play, on the word of
//! the Identity service (their account and gamertag come only from the pass it signed for this server), and the server's
//! place in the list. It also gives the player's friends to mods from before 0.6, which ask the server for them.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD}, Engine};
use demonware::auth::{account_id, Carried};
use demonware::lobby::Lobby;
use demonware::log;
use demonware::ticket::{self, Player};
use infinity::http::{Http, Method, QUICK};
use infinity::server::{Config, Info, Meta, MetaValue, Server};
use infinity::{code, token, Log};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::Value;

use crate::Error;

/// The game's id at Infinity: a pass for another game opens nothing here.
const GAME: &str = "diablo3mp";
/// How long a sign-in may wait for the network's public keys, which are on their way after the very first start.
const WAIT: Duration = Duration::from_secs(8);
const FRIENDS_EVERY: Duration = Duration::from_secs(30);

type Friends = Vec<(u64, String)>;

/// What the list says of the server.
pub struct Listing {
    beholder: String,
    name: String,
    region: String,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

impl Listing {
    /// None: D3MP_BEHOLDER is not set, so the server is not listed.
    pub fn from_environment() -> Option<Listing> {
        Some(Listing {
            beholder: var("D3MP_BEHOLDER")?.trim_end_matches('/').into(),
            name: var("D3MP_NAME").unwrap_or_else(|| "Diablo3MP".into()),
            region: var("D3MP_REGION").unwrap_or_default(),
        })
    }
}

/// The app's secret, from the file D3MP_SECRET_FILE names, or from D3MP_SECRET. Empty: neither is set.
pub fn secret() -> Result<String, Error> {
    let Some(file) = var("D3MP_SECRET_FILE") else { return Ok(var("D3MP_SECRET").unwrap_or_default()) };
    let text = std::fs::read_to_string(&file).map_err(|e| format!("D3MP_SECRET_FILE: {file}: {e}"))?;
    match text.trim() {
        "" => Err(format!("D3MP_SECRET_FILE: {file} is empty").into()),
        secret => Ok(secret.into()),
    }
}

/// The 32 bytes an Ed25519 key is made from, out of its PKCS#8 form.
fn seed(pkcs8: &[u8]) -> Option<[u8; 32]> {
    let key = Ed25519KeyPair::from_pkcs8_maybe_unchecked(pkcs8).ok()?;
    let seed: [u8; 32] = pkcs8.get(16..48)?.try_into().ok()?;
    let same = Ed25519KeyPair::from_seed_unchecked(&seed).ok()?;
    (same.public_key().as_ref() == key.public_key().as_ref()).then_some(seed)
}

/// Servers up to 0.5 kept the key they are listed with in beholder.key. While that file is there the SDK gets the same
/// key, in its own form, so the server keeps its place in the list. beholder.key itself is only read: a server of
/// before can go on with it.
fn key_of_before(data: &Path, file: &Path) -> Result<(), Error> {
    let old = match std::fs::read(data.join("beholder.key")) {
        Ok(old) => old,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("beholder.key: {e}").into()),
    };
    let text = format!("{}\n", B64.encode(seed(&old).ok_or("beholder.key holds no key")?));
    if std::fs::read(file).ok().as_deref() != Some(text.as_bytes()) {
        crate::write_private(file, text.as_bytes())?;
    }
    Ok(())
}

/// The last pass an account came with.
struct Pass {
    text: String,
    /// The account's own id.
    uid: String,
    /// Which of Network::servers it was made for.
    server: usize,
    at: Instant,
    /// The SDK knows that this one plays here, and asks now and then whether they still may.
    seated: bool,
}

pub struct Network {
    identity: String,
    /// The SDK's server, one for each address that passes for this one may name: its own first, which is the one listed,
    /// then others it also takes (the one it is moving from or to).
    servers: Vec<Server>,
    listing: Option<Listing>,
    http: Http,
    passes: Mutex<HashMap<u64, Pass>>,
    friends: Mutex<HashMap<u64, (Instant, Arc<Friends>)>>,
}

impl Network {
    pub fn open(data: &Path, identity: &str, endpoints: &[String], listing: Option<Listing>, secret: &str) -> Result<Self, Error> {
        let open = |(n, address): (usize, &String)| -> Result<Server, Error> {
            // (not server.key: that is the certificate's)
            let key_file = data.join(if n == 0 { "infinity.key".into() } else { format!("infinity-{}.key", n + 1) });
            if secret.is_empty() {
                key_of_before(data, &key_file)?;
            }
            Ok(Server::open(Config {
                secret_key: secret.into(),
                game: GAME.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                address: address.clone(),
                key_file,
                identity: identity.into(),
                beholder: listing.as_ref().map(|l| l.beholder.clone()).unwrap_or_default(),
                log: Log::new(|line| log!("infinity: {line}")),
                ..Config::default()
            })?)
        };
        Ok(Network {
            identity: infinity::base(identity),
            servers: endpoints.iter().enumerate().map(open).collect::<Result<_, _>>()?,
            listing,
            http: Http::default(),
            passes: Mutex::default(),
            friends: Mutex::default(),
        })
    }

    /// Who brings this pass, and which address it was made for. Blocks while the network's keys are on their way.
    fn check(&self, pass: &str) -> Result<(usize, token::Player), String> {
        let until = Instant::now() + WAIT;
        loop {
            let mut wait = false;
            for (n, server) in self.servers.iter().enumerate() {
                match server.check(pass) {
                    Ok(p) => return Ok((n, p)),
                    Err(e) => wait |= e == code::WAIT,
                }
            }
            if !wait {
                return Err("the pass is not good for this server and game, or is out of date".into());
            }
            if Instant::now() >= until {
                return Err("the network's keys have not come, so no pass can be checked".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The player a pass proves. May block: see check.
    pub fn player(&self, who: &Carried) -> Result<Player, String> {
        let (server, p) = self.check(&who.identity)?;
        let id = account_id(&p.id).ok_or("a pass without an account id")?;
        let mut passes = self.passes.lock().unwrap();
        match passes.get_mut(&id) {
            Some(known) if known.text == who.identity => known.at = Instant::now(),
            old => {
                if let Some(old) = old.filter(|o| o.seated && o.server != server) {
                    self.servers[old.server].left(&old.uid);
                }
                passes.insert(id, Pass { text: who.identity.clone(), uid: p.id.clone(), server, at: Instant::now(), seated: false });
            }
        }
        Ok(player(&p, id, who.guest, plays_on(&who.identity)))
    }

    /// Runs for good: tells the SDK who plays here, ends the play of accounts that were banned or deleted, and keeps
    /// what the list says up to date.
    pub fn watch(&self, lobby: &Lobby) {
        let mut listed = code::OK;
        loop {
            self.seat(lobby);
            if let Some(l) = &self.listing {
                let done = self.servers[0].announce(Info {
                    name: l.name.clone(),
                    region: l.region.clone(),
                    players: lobby.accounts().len() as u32,
                    max: crate::MAX_OPEN as u32,
                    // (how many public games are open: only the number)
                    details: Meta::from([("rooms".into(), MetaValue::Int(lobby.games() as i64))]),
                });
                if done != code::OK && listed == code::OK {
                    log!("infinity: not listed: D3MP_NAME, D3MP_REGION or this server's address is not one the list takes");
                }
                listed = done;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn seat(&self, lobby: &Lobby) {
        let here = lobby.accounts();
        let mut passes = self.passes.lock().unwrap();
        for (id, p) in passes.iter_mut() {
            let server = &self.servers[p.server];
            match (here.contains(id), p.seated) {
                (true, false) => p.seated = server.entered(&p.text) == code::OK,
                (false, true) => {
                    server.left(&p.uid);
                    p.seated = false;
                }
                _ => {}
            }
        }
        // (one who is away may come back with the ticket they have, without another sign-in)
        passes.retain(|_, p| p.seated || p.at.elapsed() < ticket::TTL);
        for server in &self.servers {
            while let Some(id) = server.gone().and_then(|p| account_id(&p.id)) {
                log!("infinity: {id:016x} may no longer play");
                passes.remove(&id);
                lobby.expel(id);
            }
        }
    }

    /// The friends of the pass's account. Blocks while it asks; when that fails, the last answer stands.
    pub fn friends(&self, who: &Carried) -> Result<Arc<Friends>, String> {
        let id = self.player(&Carried { guest: 0, ..who.clone() })?.id;
        let last = self.friends.lock().unwrap().get(&id).cloned();
        if let Some((_, list)) = last.as_ref().filter(|(at, _)| at.elapsed() < FRIENDS_EVERY) {
            return Ok(list.clone());
        }
        let url = format!("{}/identity/v1/friends/names", self.identity);
        let answer = self.http.send(Method::Get, &url, &[("Authorization", &format!("Bearer {}", who.identity))], None, QUICK);
        let list = match answer.and_then(|r| if r.ok() { Ok(r.body) } else { Err(r.why()) }) {
            Ok(answer) => Arc::new(friends(&answer).unwrap_or_else(|| self.friends_here(id))),
            Err(e) => {
                log!("infinity: friends: {e}");
                last.ok_or(e)?.1
            }
        };
        let mut all = self.friends.lock().unwrap();
        all.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(3600));
        all.insert(id, (Instant::now(), list.clone()));
        Ok(list)
    }

    /// Those of a player's friends who play here too: all a server is told by a network that keeps the rest to itself.
    fn friends_here(&self, id: u64) -> Friends {
        let passes = self.passes.lock().unwrap();
        let found = passes.get(&id).and_then(|p| self.servers[p.server].friends(&p.uid)).unwrap_or_default();
        found.into_iter().filter_map(|f| Some((account_id(&f.id)?, f.name))).collect()
    }
}

/// A guest plays on the console of the account they are a guest of.
fn player(p: &token::Player, id: u64, guest: u8, platform: Option<u8>) -> Player {
    let name = if guest == 0 { p.name.clone() } else { format!("{} {}", p.name, guest + 1) };
    Player { uid: if guest == 0 { p.id.clone() } else { String::new() }, id: id + guest as u64, name, platform }
}

/// What the player of a pass plays on: 1 PC, 2 Switch, 3 PS5, as the software that asked Identity for it said of itself
/// (its claim "platform"; NobodyPlaysLonelyNow's seat reads it the same way). Anything else: not known. For a pass the SDK
/// took: this reads it and checks nothing (the SDK's Player doesn't have it).
fn plays_on(pass: &str) -> Option<u8> {
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(pass.split('.').nth(1)?).ok()?).ok()?;
    claims["platform"].as_u64().filter(|p| (1..=3).contains(p)).map(|p| p as u8)
}

/// None: the answer does not say whose accounts they are.
fn friends(answer: &Value) -> Option<Friends> {
    let list = answer["friendAccounts"].as_array()?;
    Some(list.iter().filter_map(|f| Some((account_id(f["uid"].as_str()?)?, f["name"].as_str()?.to_string()))).collect())
}

#[cfg(test)]
#[path = "../tests/network/mod.rs"]
mod standin;

#[cfg(test)]
mod tests {
    use super::standin::{self, ANA, BIA};
    use super::*;
    use demonware::store::Store;
    use serde_json::json;

    const HERE: &str = "https://play.example.net:8460";

    #[test]
    fn what_a_pass_says_it_plays_on() {
        let pass = |claims: &str| format!("e30.{}.x", URL_SAFE_NO_PAD.encode(claims));
        assert_eq!(plays_on(&pass(r#"{"sub":"a","platform":2}"#)), Some(2));
        assert_eq!(plays_on(&pass(r#"{"platform":1}"#)), Some(1));
        assert_eq!(plays_on(&pass(r#"{"platform":3}"#)), Some(3));
        for nothing in [r#"{"sub":"a"}"#, r#"{"platform":0}"#, r#"{"platform":4}"#, r#"{"platform":"2"}"#, r#"{"platform":-1}"#] {
            assert_eq!(plays_on(&pass(nothing)), None, "{nothing}");
        }
        assert_eq!(plays_on("not a pass"), None);
        let ana = token::Player { id: "a".repeat(32), name: "Ana".into(), since: 0, until: 0 };
        assert_eq!(player(&ana, 8, 1, Some(2)).platform, Some(2), "a guest plays on the same console");
    }

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("d3mp-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn open(dir: &Folder, net: &standin::Network, at: &[&str], listing: Option<Listing>, secret: &str) -> Result<Network, Error> {
        let at: Vec<String> = at.iter().map(|a| a.to_string()).collect();
        Network::open(&dir.0, &net.url, &at, listing, secret)
    }

    fn with(identity: String, guest: u8) -> Carried {
        Carried { identity, guest }
    }

    #[test]
    fn only_a_proven_gamertag() {
        let (dir, net) = (Folder::new("proven"), standin::Network::start());
        let server = open(&dir, &net, &[HERE], None, "").unwrap();
        let good = net.pass(ANA, HERE, json!({}));
        let p = server.player(&with(good.clone(), 0)).unwrap();
        assert_eq!((p.name.as_str(), p.uid.as_str(), Some(p.id)), ("Ana", ANA.1, account_id(ANA.1)));
        let second = server.player(&with(good, 1)).unwrap();
        assert_eq!((second.name.as_str(), second.uid.as_str(), second.id), ("Ana 2", "", p.id + 1));
        let old = standin::now() - 3600;
        for bad in [
            net.pass(ANA, "https://other.example.net", json!({})),
            net.pass(ANA, HERE, json!({"iat": old, "exp": old + 600})),
            net.pass(ANA, HERE, json!({"uid": ""})),
            net.pass(ANA, HERE, json!({"iss": "https://id.example.net"})),
            net.forged(ANA, HERE),
            "made up".into(),
        ] {
            assert!(server.player(&with(bad, 0)).is_err());
        }
    }

    /// A pass another game's server or app was given does not open this one; one that names no game, as those of mods
    /// up to 0.5, still does.
    #[test]
    fn only_this_games_passes() {
        let (dir, net) = (Folder::new("games"), standin::Network::start());
        let server = open(&dir, &net, &[HERE], None, "").unwrap();
        let of = |claims| server.player(&with(net.pass(ANA, HERE, claims), 0));
        assert!(of(json!({})).is_ok() && of(json!({"game": GAME})).is_ok() && of(json!({"game": GAME, "app": "switch"})).is_ok());
        for other in ["deluxekartmp", "Diablo3MP", ""] {
            assert!(of(json!({"game": other})).is_err(), "{other}");
        }
    }

    /// While the server moves to another name, passes for either open it.
    #[test]
    fn two_addresses_at_once() {
        let (dir, net) = (Folder::new("two"), standin::Network::start());
        let new = "https://new.example.net:8460";
        let server = open(&dir, &net, &[HERE, new], None, "").unwrap();
        for (n, at) in [HERE, new].into_iter().enumerate() {
            let id = server.player(&with(net.pass(ANA, at, json!({})), 0)).unwrap().id;
            assert_eq!(server.passes.lock().unwrap()[&id].server, n);
        }
        assert!(server.player(&with(net.pass(ANA, "https://other.example.net:8460", json!({})), 0)).is_err());
    }

    #[test]
    fn friends_for_older_mods() {
        let (dir, net) = (Folder::new("friends"), standin::Network::start());
        let server = open(&dir, &net, &[HERE], None, "").unwrap();
        let (ana, bia) = (with(net.pass(ANA, HERE, json!({})), 0), with(net.pass(BIA, HERE, json!({})), 0));
        let list = server.friends(&ana).unwrap();
        let (bia_id, ana_id) = (account_id(BIA.1).unwrap(), account_id(ANA.1).unwrap());
        assert_eq!((list.len(), &list[0]), (2, &(bia_id, "Bia".to_string())));
        // A network that keeps accounts to itself: those who play here.
        net.state.lock().unwrap().names_only = true;
        for who in [&ana, &bia] {
            server.player(who).unwrap();
            assert_eq!(server.servers[0].entered(&who.identity), code::OK);
        }
        let until = Instant::now() + Duration::from_secs(10);
        while server.friends_here(bia_id).is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(*server.friends(&bia).unwrap(), [(ana_id, "Ana".to_string())]);
    }

    /// The public key that signed the last announcement, which has to be good.
    fn listed_as(net: &standin::Network) -> (Vec<u8>, Value) {
        let until = Instant::now() + Duration::from_secs(15);
        let (signature, body) = loop {
            if let Some(a) = net.state.lock().unwrap().announced.pop() {
                break a;
            }
            assert!(Instant::now() < until, "not listed");
            std::thread::sleep(Duration::from_millis(50));
        };
        let says: Value = serde_json::from_str(&body).unwrap();
        let public = B64.decode(says["publicKey"].as_str().unwrap()).unwrap();
        let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &public);
        key.verify(format!("beholder-v2\nannounce\n{GAME}\n\n{body}").as_bytes(), &B64.decode(signature).unwrap()).unwrap();
        (public, says)
    }

    /// The key of a server from before the SDK goes on being the one it is listed with; the app's secret comes first.
    #[test]
    fn keeps_its_place_in_the_list() {
        let (dir, net) = (Folder::new("listed"), standin::Network::start());
        let old = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        std::fs::write(dir.0.join("beholder.key"), old.as_ref()).unwrap();
        std::fs::write(dir.0.join("server.key"), "the certificate's").unwrap();
        let before = Ed25519KeyPair::from_pkcs8(old.as_ref()).unwrap().public_key().as_ref().to_vec();
        let app = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap().public_key().as_ref().to_vec();
        let secret = format!("secret_diablo3mp_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([9; 32]));
        // (twice without the secret: what the first start made is there at the second)
        for (secret, want) in [("", &before), ("", &before), (secret.as_str(), &app), ("", &before)] {
            net.state.lock().unwrap().announced.clear();
            let listing = Listing { beholder: net.url.clone(), name: "A server".into(), region: "sa-east".into() };
            let server = Arc::new(open(&dir, &net, &[HERE], Some(listing), secret).unwrap());
            let info = Info { name: "A server".into(), region: "sa-east".into(), players: 3, max: 4000, details: Meta::from([("rooms".into(), MetaValue::Int(2))]) };
            assert_eq!(server.servers[0].announce(info), code::OK);
            let (public, says) = listed_as(&net);
            assert_eq!(&public, want);
            let of = |k: &str| says[k].clone();
            assert_eq!((of("name"), of("region"), of("endpoint")), (json!("A server"), json!("sa-east"), json!(HERE)));
            assert_eq!((of("players"), of("capacity"), of("meta")), (json!(3), json!(4000), json!({"rooms": 2})));
        }
        assert_eq!(std::fs::read(dir.0.join("beholder.key")).unwrap(), old.as_ref());
        assert_eq!(std::fs::read(dir.0.join("server.key")).unwrap(), b"the certificate's");
        for bad in ["secret_mkwmp_CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk", "secret_diablo3mp_short", "app_diablo3mp_0123"] {
            let why = open(&dir, &net, &[HERE], None, bad).err().unwrap().to_string();
            assert!(!why.contains("CQkJ") && !why.contains("short"), "{why}");
        }
        std::fs::write(dir.0.join("beholder.key"), "not a key").unwrap();
        assert!(open(&dir, &net, &[HERE], None, "").is_err());
    }

    /// One who signed in and is not in the lobby is not asked about, but is known when they come.
    #[test]
    fn seats_follow_the_lobby() {
        let (dir, net) = (Folder::new("seats"), standin::Network::start());
        let server = open(&dir, &net, &[HERE], None, "").unwrap();
        let lobby = Lobby::new(Store::in_memory().unwrap(), Default::default());
        let id = server.player(&with(net.pass(ANA, HERE, json!({})), 0)).unwrap().id;
        server.seat(&lobby);
        assert!(!server.passes.lock().unwrap()[&id].seated);
        assert_eq!(net.asked("/identity/v1/seats/check"), 0);
        // (as after the player left)
        server.passes.lock().unwrap().get_mut(&id).unwrap().seated = true;
        server.seat(&lobby);
        assert!(!server.passes.lock().unwrap()[&id].seated);
    }
}