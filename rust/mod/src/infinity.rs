// SPDX-License-Identifier: GPL-2.0-or-later
//! The Infinity SDK in the game (diablo3mp-sdk): opened once, and what it tells while the game runs. Diablo III has no place
//! where a mod could show this, so what matters to the player goes to the mod's log; the launcher shows the rest.

use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use diablo3mp_sdk::{Account, Friend, SIGNED_IN, SIGNED_OUT};
use diablo3mp_sdk::{Event, Sdk, E_SIGNED_OUT, WAIT};

use crate::{config, host, identity, log};

static SDK: OnceLock<Sdk> = OnceLock::new();
/// Whoever takes the SDK's events: one at a time.
static EVENTS: Mutex<()> = Mutex::new(());

fn log_line(line: &str) {
    log!("infinity: {line}");
}

pub fn open(library: &Path, folder: &Path) -> Result<(), String> {
    SDK.set(Sdk::open(library, folder, log_line)?).map_err(|_| "opened twice")?;
    std::thread::spawn(watch);
    Ok(())
}

fn heard(e: Event) {
    match e {
        Event::Pass(Ok(())) => identity::again(),
        Event::Pass(Err(why)) => log!("infinity: no pass for this server: {why}"),
        Event::Invite(who, to) => log!("infinity: {who} invites you to {to}: answer in the launcher, or join them in the game"),
        Event::Play(to) if same_server(&to, &config().endpoint) => log!("infinity: chosen in the launcher: this server"),
        Event::Play(_) => log!("infinity: chosen in the launcher: another place than this server. Pick the server there, and start again"),
        _ => {}
    }
}

/// Takes the SDK's events, and sees who is signed in.
fn watch() {
    let Some(s) = SDK.get() else { return };
    let mut was = Account { state: u32::MAX, ..Account::default() };
    while !host::stopping() {
        {
            let _one = EVENTS.lock().unwrap();
            while let Some(e) = s.poll() {
                heard(e);
            }
        }
        let a = s.account();
        if (a.state, a.online, &a.name, &a.uid) != (was.state, was.online, &was.name, &was.uid) {
            match a.state {
                SIGNED_IN if a.online => log!("infinity: {} is signed in", a.name),
                SIGNED_IN => log!("infinity: {} is signed in on this computer; Infinity has not answered", a.name),
                SIGNED_OUT if a.message.is_empty() => log!("infinity: nobody is signed in"),
                SIGNED_OUT => log!("infinity: nobody is signed in: {}", a.message),
                n => log!("infinity: the account cannot play now ({n}): {}", a.message),
            }
            identity::changed(&a);
            was = a;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    s.playing_on(None);
}

fn same_server(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
}

pub fn account() -> Option<Account> {
    SDK.get().map(Sdk::account)
}

/// The pass for this server, waiting for it at most `wait`. Err: why there is none.
pub fn server_pass(address: &str, wait: Duration) -> Result<String, String> {
    let s = SDK.get().ok_or("no Infinity SDK")?;
    let until = Instant::now() + wait;
    loop {
        // (when the game starts, the player is known a moment before there are passes: nobody is signed in, it says then)
        let got = s.server_pass(address).map_err(|e| if e == E_SIGNED_OUT && s.account().state == SIGNED_IN { WAIT } else { e });
        match got {
            Ok(pass) => return Ok(pass),
            Err(WAIT) if Instant::now() < until && !host::stopping() => std::thread::sleep(Duration::from_millis(100)),
            Err(WAIT) => return Err("Infinity has not answered".into()),
            Err(e) => return Err(format!("no pass ({e})")), // (the SDK's event says why)
        }
    }
}

pub fn playing_on(address: Option<&str>) {
    if let Some(s) = SDK.get() {
        s.playing_on(address);
    }
}

/// The friends, and whether each plays on this same server: the game reaches nobody on another one.
pub fn friends() -> Option<Vec<(Friend, bool)>> {
    let s = SDK.get()?;
    let _one = EVENTS.lock().unwrap();
    while let Some(e) = s.poll() {
        heard(e);
    }
    let here = |f: &Friend| s.place(f, heard).is_some_and(|at| same_server(&at, &config().endpoint));
    Some(s.friends()?.into_iter().map(|f| (here(&f), f)).map(|(here, f)| (f, here)).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_same_server() {
        let same = |a| super::same_server(a, "https://play.example:8460");
        assert!(same("https://Play.example:8460/") && !same("https://other.example:8460") && !same(""));
    }
}
