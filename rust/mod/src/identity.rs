// SPDX-License-Identifier: GPL-2.0-or-later
//! The player's Infinity account, from the Infinity SDK (infinity.rs): the gamertag, the account id, and the pass for
//! the Diablo3MP server (an identity token made for its address, good for minutes), which the server checks.
//!
//! The game keeps the account it signed in with. When another one signs in on this computer, or the player signs out, its
//! connections to the server end: the game then says that it lost the server, and signs in again as who is there now.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;

use crate::{config, infinity, log, sockets};

#[derive(Debug)]
pub struct Account {
    /// The account at Infinity.
    pub uid: String,
    /// The account id the game knows the player by: see account_id.
    pub id: u64,
    pub gamertag: String,
    /// The identity token, passed on to the server, which checks it.
    pub token: String,
}

/// How long the game may wait for a pass when there is none yet: once. The game asks on a thread of its own, so while Infinity
/// does not answer, every call after that gets its answer at once.
const WAIT: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(10);

/// One asks at a time: the others then have its answer.
static ASKING: Mutex<()> = Mutex::new(());
/// The last failure, and when: not asked again for a while, unless something changed.
static FAILED: Mutex<Option<(Instant, String)>> = Mutex::new(None);
/// The game has waited, in vain.
static WAITED: AtomicBool = AtomicBool::new(false);
/// The account (uid) the game plays as.
static PLAYING: Mutex<Option<String>> = Mutex::new(None);

/// 60 bits of Infinity's account id (32 hex digits) with the top bit set and room for the local players 2 to 4 next to
/// it. The server makes the same number.
pub fn account_id(uid: &str) -> Option<u64> {
    let first = uid.get(..16).filter(|_| uid.len() == 32)?;
    Some((u64::from_str_radix(first, 16).ok()? >> 4 | 1 << 59) & !7)
}

/// The account in a pass, as the server reads it.
fn read(token: &str) -> Option<Account> {
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?).ok()?;
    let (uid, gamertag) = (claims["uid"].as_str()?, claims["name"].as_str()?);
    Some(Account { uid: uid.into(), id: account_id(uid)?, gamertag: gamertag.into(), token: token.into() })
}

fn sign_in(wait: Duration) -> Result<Account, String> {
    let me = infinity::account().ok_or("no Infinity SDK")?;
    // (its id, and so its pass, comes a moment after the name: that is waited for)
    if me.state != infinity::SIGNED_IN {
        return Err(if me.message.is_empty() { "nobody is signed in to Infinity on this computer".into() } else { me.message });
    }
    let pass = infinity::server_pass(&config().endpoint, wait)?;
    read(&pass).ok_or_else(|| "the pass is not an identity token".into())
}

/// Whether `now` ends the play of the account `was`: another player, or nobody. (A short break of the network, or a pass
/// that is refused, does not: the server decides about those who are on it.)
fn ends(was: Option<&str>, now: &infinity::Account) -> bool {
    was.is_some_and(|was| now.state == infinity::SIGNED_OUT || now.signed_in() && now.uid != was)
}

fn end() {
    log!("identity: the account that plays is not signed in here any more: the connections to the server end");
    *PLAYING.lock().unwrap() = None;
    infinity::playing_on(None);
    sockets::disconnect();
}

/// There is a pass now.
pub fn again() {
    *FAILED.lock().unwrap() = None;
}

/// The SDK says so when somebody signs in or out, and when Infinity answers.
pub fn changed(now: &infinity::Account) {
    again();
    if now.online {
        WAITED.store(false, Relaxed);
    }
    let was = PLAYING.lock().unwrap().clone();
    if ends(was.as_deref(), now) {
        end();
    }
}

/// The number the game knows the player by, which needs no pass. None: nobody is signed in, or it is not known yet.
pub fn id() -> Option<u64> {
    let known = infinity::account().filter(|a| a.signed_in()).and_then(|a| account_id(&a.uid));
    known.or_else(|| account().map(|a| a.id))
}

/// The signed-in account, with a pass that is good now (the SDK renews it by itself). See WAIT.
pub fn account() -> Option<Arc<Account>> {
    let _one = ASKING.lock().unwrap();
    if FAILED.lock().unwrap().as_ref().is_some_and(|(at, _)| at.elapsed() < RETRY) {
        return None;
    }
    match sign_in(if WAITED.load(Relaxed) { Duration::ZERO } else { WAIT }) {
        Ok(a) => {
            WAITED.store(false, Relaxed);
            *FAILED.lock().unwrap() = None;
            let was = PLAYING.lock().unwrap().clone();
            if was.as_ref() != Some(&a.uid) {
                if was.is_some() {
                    end(); // (before the SDK's own word of it)
                }
                log!("identity: signed in as {}", a.gamertag);
                *PLAYING.lock().unwrap() = Some(a.uid.clone());
                infinity::playing_on(Some(&config().endpoint));
            }
            Some(Arc::new(a))
        }
        Err(e) => {
            WAITED.store(true, Relaxed);
            let mut failed = FAILED.lock().unwrap();
            if failed.as_ref().is_none_or(|(_, last)| *last != e) {
                log!("identity: {e}");
            }
            *failed = Some((Instant::now(), e));
            None
        }
    }
}

/// The gamertag for the game's profile: the SDK's, at once when the launcher signed the player in.
pub fn gamertag() -> String {
    infinity::account().map(|a| a.name).filter(|n| !n.is_empty()).unwrap_or_else(|| config().gamertag.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_ids_as_the_server() {
        assert_eq!(account_id("0123456789abcdef0123456789abcdef"), Some(0x0812_3456_789a_bcd8));
        assert_eq!(account_id("0123"), None);
        assert_eq!(account_id("not hexadecimal digits, but 32 !"), None);
    }

    #[test]
    fn reads_its_token() {
        let claims = r#"{"v":1,"sub":"ana","uid":"0123456789abcdef0123456789abcdef","name":"Ana","game":"diablo3mp"}"#;
        let a = read(&format!("nplnid1.{}.sig", URL_SAFE_NO_PAD.encode(claims))).unwrap();
        assert_eq!((a.gamertag.as_str(), a.id), ("Ana", 0x0812_3456_789a_bcd8));
        assert!(read("x").is_none());
    }

    #[test]
    fn only_another_player_ends_the_play() {
        let of = |state, uid: &str| infinity::Account { state, uid: uid.into(), ..Default::default() };
        assert!(ends(Some("a"), &of(infinity::SIGNED_IN, "b")) && ends(Some("a"), &of(infinity::SIGNED_OUT, "")));
        assert!(!ends(Some("a"), &of(infinity::SIGNED_IN, "a")) && !ends(None, &of(infinity::SIGNED_IN, "b")));
        // (its id comes a moment after the name)
        assert!(!ends(Some("a"), &of(infinity::SIGNED_IN, "")) && !ends(Some("a"), &of(diablo3mp_sdk::HELD, "a")));
    }
}