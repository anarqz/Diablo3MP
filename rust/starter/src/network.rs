// SPDX-License-Identifier: GPL-2.0-or-later
//! Signing in without a launcher, and the list of servers, both by the Infinity SDK (diablo3mp-sdk). No browser is opened:
//! the page and the code are printed.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use diablo3mp_sdk::{Event, Sdk, CHOOSE_NAME, HELD, SIGNED_IN, SIGNED_OUT, SIGN_IN_OPEN};

type Done = Result<(), Box<dyn Error>>;

/// The page waits this long for the player.
const PLAYER: Duration = Duration::from_secs(15 * 60);
const NETWORK: Duration = Duration::from_secs(20);

/// The SDK as the game has it: its library next to this program, and its key in the game's save folder.
fn open(folder: &Path) -> Result<Sdk, Box<dyn Error>> {
    std::fs::create_dir_all(folder)?;
    let library = std::env::current_exe()?.with_file_name(crate::os::INFINITY);
    let quiet = |_: &str| {};
    Ok(Sdk::open(&library, folder, quiet)?)
}

fn tick() {
    std::thread::sleep(Duration::from_millis(100));
}

pub fn sign_in(folder: &Path, gamertag: Option<&str>) -> Done {
    let sdk = open(folder)?;
    let begun = Instant::now();
    if !sdk.account().name.is_empty() {
        while sdk.account().state == SIGNED_IN && sdk.account().uid.is_empty() && begun.elapsed() < NETWORK {
            tick();
        }
        let a = sdk.account();
        match a.state {
            SIGNED_IN => println!("{} is signed in already.", a.name),
            HELD => return Err(a.message.into()),
            _ => {}
        }
        if a.state == SIGNED_IN {
            return Ok(());
        }
    }
    if sdk.sign_in() < 0 {
        return Err("signing in could not start".into());
    }
    let (mut shown, mut named) = (String::new(), false);
    while begun.elapsed() < PLAYER {
        let a = sdk.account();
        match a.state {
            SIGN_IN_OPEN if a.code != shown => {
                println!("Open {}\nand see that it shows this code: {}", a.url, a.code);
                shown = a.code;
            }
            CHOOSE_NAME if named && a.message.is_empty() => {}
            CHOOSE_NAME => {
                let Some(name) = gamertag.filter(|_| !named) else {
                    let why = if a.message.is_empty() { "This account has no gamertag yet.".into() } else { a.message };
                    return Err(format!("{why} Sign in again with --gamertag <name>; {} is free.", a.name).into());
                };
                sdk.sign_in_name(name);
                named = true;
            }
            SIGNED_IN => {
                println!("{} is signed in.", a.name);
                return Ok(());
            }
            HELD => return Err(a.message.into()),
            // (signed out before there was a page: it is being asked for)
            SIGNED_OUT if !a.message.is_empty() => return Err(a.message.into()),
            SIGNED_OUT if !shown.is_empty() => return Err("Nobody signed in.".into()),
            SIGNED_OUT if begun.elapsed() > NETWORK => return Err("Infinity does not answer.".into()),
            _ => {}
        }
        tick();
    }
    Err("Nobody signed in.".into())
}

pub fn sign_out(folder: &Path) -> Done {
    let sdk = open(folder)?;
    sdk.sign_out();
    let begun = Instant::now();
    while sdk.account().state != SIGNED_OUT {
        if begun.elapsed() > NETWORK {
            return Err("signing out did not work".into());
        }
        tick();
    }
    println!("Signed out of Diablo3MP on this computer.");
    Ok(())
}

/// One line for each server: address, name, region, players, separated by tabs.
pub fn servers(folder: &Path) -> Done {
    let sdk = open(folder)?;
    sdk.browse();
    let begun = Instant::now();
    while begun.elapsed() < NETWORK {
        match sdk.poll() {
            Some(Event::Listings(Ok(()))) => {
                for s in sdk.servers() {
                    println!("{}\t{}\t{}\t{}", s.address, s.name, s.region, s.players);
                }
                return Ok(());
            }
            Some(Event::Listings(Err(why))) => return Err(format!("no list of servers: {why}").into()),
            Some(_) => {}
            None => tick(),
        }
    }
    Err("no list of servers: Infinity does not answer".into())
}
