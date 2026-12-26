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
/// Why the last pass was refused, in the network's words.
static REFUSED: Mutex<Option<String>> = Mutex::new(None);

fn log_line(line: &str) {
    log!("infinity: {line}");
}

pub fn open(library: &Path, folder: &Path) -> Result<(), String> {
    SDK.set(Sdk::open(library, folder, log_line)?).map_err(|_| "opened twice")?;
    std::thread::spawn(watch);
    Ok(())
}

/// Takes the SDK's events, and sees who is signed in.
fn watch() {
    let Some(s) = SDK.get() else { return };
    let mut was = Account { state: u32::MAX, ..Account::default() };
    while !host::stopping() {
        while let Some(e) = s.poll() {
            match e {
                Event::Pass(Err(why)) => *REFUSED.lock().unwrap() = Some(why),
                Event::Pass(Ok(())) => *REFUSED.lock().unwrap() = None,
                Event::Invite(who, to) => log!("infinity: {who} invites you to {to}: answer in the launcher, or join them in the game"),
                Event::Play(to) if same_server(&to, &config().endpoint) => log!("infinity: chosen in the launcher: this server"),
                Event::Play(_) => log!("infinity: chosen in the launcher: another place than this server. Pick the server there, and start again"),
                _ => {}
            }
        }
        let a = s.account();
        if (a.state, &a.name, &a.uid) != (was.state, &was.name, &was.uid) {
            match a.state {
                SIGNED_IN => log!("infinity: {} is signed in", a.name),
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

pub fn same_server(a: &str, b: &str) -> bool {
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
            Err(WAIT) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Err(WAIT) => return Err("Infinity has not answered yet".into()),
            Err(e) => {
                // (the event with the reason may be a moment behind)
                std::thread::sleep(Duration::from_millis(300));
                let why = REFUSED.lock().unwrap().clone();
                return Err(why.map_or_else(|| format!("no pass ({e})"), |why| format!("no pass: {why}")));
            }
        }
    }
}

pub fn playing_on(address: Option<&str>) {
    if let Some(s) = SDK.get() {
        s.playing_on(address);
    }
}

pub fn friends() -> Option<Vec<Friend>> {
    SDK.get()?.friends()
}
