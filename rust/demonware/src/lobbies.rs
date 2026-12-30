//! The games open now with their players' gamertags, for a status page: the same JSON as the other Infinity servers'
//! GET /seat/v1/lobbies. Nothing in it names a session or an address. Each player has `platform` (1 PC, 2 Switch, 3 PS5)
//! when their pass said it, so that a launcher can show it; left out when not known.
//!
//! A public game is in the hosts' list (games.rs), but only with its host. Who else is in it, and which players share a
//! private one, comes from their presence, where the game keeps the session it is in: the host's address, the
//! session's id and its key, as the host listed them.

use std::collections::HashMap;

use serde_json::{json, Value};

/// A session's id (8 bytes) and key (16).
pub type Session = [u8; 24];

/// Most players in one game.
const MAX_PLAYERS: usize = 4;

/// Where the host's address starts in the presence, in bits, and its length in bytes.
const ADDRESS_AT: usize = 4 * 8 + 1;
const ADDRESS: usize = 67;

pub struct Seen {
    pub id: u64,
    pub name: String,
    pub platform: Option<u8>,
    pub session: Option<Session>,
}

pub struct Public {
    pub host: u64,
    pub max: u32,
    pub session: Option<Session>,
}

fn bits<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    let (from, shift) = (at / 8, at % 8);
    let b = data.get(from..from + N + 1)?;
    Some(std::array::from_fn(|i| (u16::from_le_bytes([b[i], b[i + 1]]) >> shift) as u8))
}

/// The session a player's presence says they are in.
pub fn session(presence: &[u8]) -> Option<Session> {
    let ip: [u8; 4] = bits(presence, ADDRESS_AT)?;
    let s: Session = bits(presence, ADDRESS_AT + ADDRESS * 8)?;
    (ip != [0; 4] && s[..8] != [0; 8] && s[8..] != [0; 16]).then_some(s)
}

/// A player as the list shows them, with `players` and the other fields given.
fn shown(p: &Seen, mut fields: Value) -> Value {
    fields["name"] = json!(p.name);
    if let Some(platform) = p.platform {
        fields["platform"] = json!(platform);
    }
    fields
}

/// at: now, in milliseconds.
pub fn view(at: u64, mut players: Vec<Seen>, games: &[Public]) -> Value {
    players.sort_by(|a, b| (a.name.to_lowercase(), a.id).cmp(&(b.name.to_lowercase(), b.id)));
    players.dedup_by_key(|p| p.id); // (one still connected twice, after a lost connection)
    let online = players.len();
    let mut lobbies = Vec::new();
    let mut add = |kind: &str, max: usize, members: Vec<Seen>| {
        let players: Vec<Value> = members.iter().map(|p| shown(p, json!({"players": 1}))).collect();
        lobbies.push(json!({"kind": kind, "state": "playing", "capacity": max, "players": players}));
    };

    for g in games {
        let max = (g.max as usize).clamp(1, MAX_PLAYERS);
        let Some(host) = players.iter().position(|p| p.id == g.host) else { continue };
        let mut members = vec![players.remove(host)];
        let (mut rest, mut room) = (Vec::new(), max - 1);
        for p in players.drain(..) {
            if room > 0 && g.session.is_some() && p.session == g.session {
                members.push(p);
                room -= 1;
            } else {
                rest.push(p);
            }
        }
        players = rest;
        add("match", max, members);
    }

    // Not listed: a game among friends when two or more share it. Alone, a player may as well be in the menus.
    let mut shared: HashMap<Session, usize> = HashMap::new();
    for s in players.iter().filter_map(|p| p.session) {
        *shared.entry(s).or_default() += 1;
    }
    let mut private: Vec<(Session, Vec<Seen>)> = Vec::new();
    let mut idle = Vec::new();
    for p in players {
        let Some(s) = p.session.filter(|s| (2..=MAX_PLAYERS).contains(&shared[s])) else {
            idle.push(shown(&p, json!({"players": 1, "searching": false})));
            continue;
        };
        match private.iter_mut().find(|(k, _)| *k == s) {
            Some((_, members)) => members.push(p),
            None => private.push((s, vec![p])),
        }
    }
    for (_, members) in private {
        add("friend", MAX_PLAYERS, members);
    }

    json!({
        "at": at,
        "players": {"online": online, "inLobbies": online - idle.len(), "searching": 0},
        "lobbies": lobbies,
        "idle": idle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A presence as the game packs it: a number, then one bit off the bytes.
    fn presence(ip: [u8; 4], s: Session) -> Vec<u8> {
        let mut plain = ip.to_vec();
        plain.resize(ADDRESS, 0xFF);
        plain.extend(s);
        let mut out = vec![0u8; 112];
        for (i, b) in plain.iter().enumerate() {
            let v = (*b as u16) << 1;
            out[4 + i] |= v as u8;
            out[5 + i] |= (v >> 8) as u8;
        }
        out
    }

    fn seen(id: u64, name: &str, s: u8) -> Seen {
        Seen { id, name: name.into(), platform: None, session: (s != 0).then_some([s; 24]) }
    }

    fn names(v: &Value) -> Vec<&str> {
        v.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect()
    }

    #[test]
    fn sessions_from_presence() {
        let s: Session = std::array::from_fn(|i| (i * 37 + 129) as u8);
        assert_eq!(session(&presence([203, 0, 113, 7], s)), Some(s));
        assert_eq!(session(&presence([0; 4], s)), None);
        assert_eq!(session(&presence([203, 0, 113, 7], [0; 24])), None);
        assert_eq!(session(&[0xFF; 90]), None, "too short");
    }

    #[test]
    fn who_is_where() {
        let players = vec![
            seen(1, "Host", 0), // (its presence has not come yet)
            seen(2, "Guest", 7),
            seen(3, "Ana", 8),
            seen(4, "Bia", 8),
            seen(5, "Menu", 9),
            seen(2, "Guest", 7),
        ];
        let games = [Public { host: 1, max: 4, session: Some([7; 24]) }, Public { host: 99, max: 4, session: Some([9; 24]) }];
        let v = view(1_800_000_000_000, players, &games);
        let kinds: Vec<_> = v["lobbies"].as_array().unwrap().iter().map(|l| (l["kind"].as_str().unwrap(), names(&l["players"]))).collect();
        assert_eq!(kinds, [("match", vec!["Host", "Guest"]), ("friend", vec!["Ana", "Bia"])]);
        assert_eq!(names(&v["idle"]), ["Menu"]);
        assert_eq!(v["players"], json!({"online": 5, "inLobbies": 4, "searching": 0}));
    }

    #[test]
    fn what_each_plays_on() {
        let on = |id, name: &str, s, platform| Seen { platform, ..seen(id, name, s) };
        let players = vec![on(1, "Host", 7, Some(2)), on(2, "Guest", 7, None), on(3, "Ana", 8, Some(1)), on(4, "Bia", 8, Some(3)), on(5, "Menu", 0, Some(2))];
        let v = view(0, players, &[Public { host: 1, max: 4, session: Some([7; 24]) }]);
        assert_eq!(v["lobbies"][0]["players"], json!([{"name": "Host", "players": 1, "platform": 2}, {"name": "Guest", "players": 1}]));
        assert_eq!(v["lobbies"][1]["players"], json!([{"name": "Ana", "players": 1, "platform": 1}, {"name": "Bia", "players": 1, "platform": 3}]));
        assert_eq!(v["idle"], json!([{"name": "Menu", "players": 1, "searching": false, "platform": 2}]));
    }

    #[test]
    fn no_more_than_fit() {
        let crowd = |s| (1..=5).map(|i| seen(i, &format!("P{i}"), s)).collect::<Vec<_>>();
        let v = view(0, crowd(7), &[Public { host: 1, max: 4, session: Some([7; 24]) }]);
        assert_eq!((names(&v["lobbies"][0]["players"]).len(), names(&v["idle"]).len()), (4, 1));
        // Five in one unlisted session is no game: whatever the bytes are, they do not say who plays together.
        assert_eq!(names(&view(0, crowd(7), &[])["idle"]).len(), 5);
    }
}
