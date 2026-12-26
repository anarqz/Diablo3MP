// SPDX-License-Identifier: GPL-2.0-or-later
//! Sets up Diablo III Recomp from the player's game files, and starts it with the mod (diablo3mp_mod.dll, on Linux
//! libdiablo3mp_mod.so; next to this program). The game's own files are not changed.
//!
//!   diablo3mp setup --install <folder> [--game <nsp> --update <nsp> --keys <prod.keys>] [--dlc <folder>]
//!   diablo3mp play --install <folder> [--settings <file>] [--save <folder>]
//!   diablo3mp sign-in --install <folder> [--gamertag <name>]    without a launcher: prints the page to open
//!   diablo3mp sign-out --install <folder>    of such a sign-in
//!   diablo3mp servers --install <folder>     the servers players can choose
//!   diablo3mp achievements --install <folder>    (for a server's Discord bot: achievements.rs)
//!
//! setup: see setup.rs. play ends with the game, and with its exit code. The settings file (settings.ini next to this
//! program if not given):
//!   server    the Diablo3MP server, https://<host>:8460
//!   identity  (optional) the Identity Provider the player's account is at; Infinity's if not given
//!   beholder  (optional) the network's Beholder, for its list of friends and servers; Infinity's if not given
//!   pin_name  (optional) the player's gamertag, shown also offline
//!   ca        (optional) the server's certificate authority; ca.pem next to the settings file if not given
//! A launcher's INFINITY_IDENTITY and INFINITY_BEHOLDER count more than these two. The player's account itself is the one
//! the launcher signed in on this computer, or of sign-in: the mod has it from the Infinity SDK (infinity.dll, on Linux
//! libinfinity.so, next to the mod). Without one of these files, a server or an answer from it, the game starts without the
//! mod, for playing offline, and why is printed and in game.log in the save folder.
//!
//! No step opens a window: what a launcher shows comes from the lines printed here. play ends with exit code 75 when the
//! game has to be set up (again) first, such as after an update.

#![cfg_attr(windows, windows_subsystem = "windows")] // (no console window; see os::console)

mod achievements;
mod network;
mod os;
mod setup;

use std::error::Error;
use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{absolute, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The exit code of a game that could not load the mod it was given (its runtime/mod_api.h).
const MOD_FAILED: i32 = 86;
/// This program's: setup is needed before play.
const SET_UP_FIRST: i32 = 75;
/// The game's, by D3_RESTART_EXIT: the player chose "Restart Now" in its settings.
const RESTART: i32 = 87;

/// What the settings file says about playing online. The launcher writes it before each start: "key = value" lines.
struct Settings(String);

impl Settings {
    fn get(&self, key: &str) -> Option<&str> {
        let lines = self.0.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.starts_with([';', '#']));
        let mut pairs = lines.filter_map(|l| l.split_once('='));
        pairs.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().trim_matches('"')).filter(|v| !v.is_empty())
    }

    fn need(&self, key: &str) -> Result<&str, String> {
        self.get(key).ok_or_else(|| format!("the settings file has no {key}"))
    }
}

/// The network that the settings name, as the Infinity SDK reads it. What the launcher set already stays.
fn network(settings: &Settings) -> Vec<(&'static str, OsString)> {
    let named = [("INFINITY_IDENTITY", "identity"), ("INFINITY_BEHOLDER", "beholder")].into_iter();
    named
        .filter(|(name, _)| std::env::var_os(name).is_none_or(|v| v.is_empty()))
        .filter_map(|(name, key)| Some((name, settings.get(key)?.trim_end_matches('/').into())))
        .collect()
}

/// The server's own URL and its address.
fn server(url: &str) -> Result<(String, Ipv4Addr), Box<dyn Error>> {
    let url = url.trim_end_matches('/');
    let host = url.strip_prefix("https://").and_then(|u| u.strip_suffix(":8460")).ok_or("server must be https://<host>:8460")?;
    let found = (host, 8460).to_socket_addrs()?.find_map(|a| match a {
        SocketAddr::V4(a) => Some(*a.ip()),
        _ => None,
    });
    Ok((url.into(), found.ok_or("the server has no IPv4 address")?))
}

/// "--name value" or "--name=value"
pub struct Args(Vec<(String, OsString)>);

impl Args {
    fn read(mut list: impl Iterator<Item = OsString>) -> Result<Args, String> {
        let mut found = Vec::new();
        while let Some(a) = list.next() {
            let (name, value) = os::split_option(&a);
            let name = name.strip_prefix("--").ok_or_else(|| format!("{name}: not an option"))?.to_string();
            let value = match value {
                Some(v) => v,
                None => list.next().ok_or_else(|| format!("--{name} needs a value"))?,
            };
            found.push((name, value));
        }
        Ok(Args(found))
    }

    /// None also when the value is empty.
    pub fn path(&self, name: &str) -> Option<&Path> {
        self.0.iter().find(|(n, v)| n == name && !v.is_empty()).map(|(_, v)| Path::new(v))
    }
}

/// Whether the processor has what the encryption of the Linux build needs (rust/mod/src/graviola.rs).
#[cfg(target_os = "linux")]
fn encrypts() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("adx")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("aes")
        && is_x86_feature_detected!("pclmulqdq")
}

/// Err: a file that playing online needs is missing or damaged, as when an antivirus took it.
fn whole(module: &Path, sdk: &Path) -> Result<(), Box<dyn Error>> {
    let name = |f: &Path| f.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if let Some(gone) = [module, sdk].into_iter().find(|f| !f.exists()) {
        return Err(format!("{} is missing next to this program. Install Diablo3MP again, and see that no antivirus takes it away.", name(gone)).into());
    }
    #[cfg(target_os = "linux")]
    if !encrypts() {
        return Err("this processor is too old for playing online on Linux: it needs AVX2, ADX, BMI and AES.".into());
    }
    if !diablo3mp_sdk::loads(sdk) {
        return Err(format!("{} cannot be loaded. Install Diablo3MP again; this system may also be too old for it.", name(sdk)).into());
    }
    Ok(())
}

/// What the mod needs for playing online, or why it cannot be.
fn online(file: &Path) -> Result<Vec<(&'static str, OsString)>, Box<dyn Error>> {
    let settings = Settings(std::fs::read_to_string(file).map_err(|e| format!("the settings file: {e}"))?);
    let (endpoint, address) = server(settings.need("server")?)?;
    let ca = file.with_file_name(settings.get("ca").unwrap_or("ca.pem"));
    if !ca.exists() {
        return Err("the server's ca.pem is missing".into());
    }
    // (more than once: on some networks one connection stays without an answer while the next gets through at once)
    let mut tries = [1, 1, 2, 3, 3].into_iter().map(|s| TcpStream::connect_timeout(&(address, 8460).into(), Duration::from_secs(s)));
    let answer = tries.find(|r| !matches!(r, Err(e) if e.kind() == ErrorKind::TimedOut)).ok_or("the server does not answer")?;
    answer.map_err(|e| format!("the server does not answer: {e}"))?;
    let mut given = vec![
        ("D3MP_SERVER", address.to_string().into()),
        ("D3MP_ENDPOINT", endpoint.into()),
        ("D3MP_CA", ca.into()),
        ("D3_MENU_ALL", "1".into()), // (the runtime hides the online menus)
    ];
    given.extend(network(&settings));
    Ok(given)
}

/// The settings file, and the save folder.
fn files(args: &Args) -> Result<(PathBuf, PathBuf), Box<dyn Error>> {
    let install = absolute(args.path("install").ok_or("--install is missing")?)?;
    let file = args.path("settings").map_or(Ok(std::env::current_exe()?.with_file_name("settings.ini")), absolute)?;
    Ok((file, args.path("save").map_or(Ok(install.join("data").join("save")), absolute)?))
}

/// The save folder, for what asks the network from this program: on the network that the settings name.
fn on_network(args: &Args) -> Result<PathBuf, Box<dyn Error>> {
    let (file, save) = files(args)?;
    let settings = Settings(std::fs::read_to_string(file).unwrap_or_default());
    network(&settings).into_iter().for_each(|(name, value)| std::env::set_var(name, value));
    Ok(save)
}

fn play(args: &Args) -> Result<i32, Box<dyn Error>> {
    let install = absolute(args.path("install").ok_or("play needs --install")?)?;
    let data = install.join("data");
    if !data.join("extracted").join(os::GAME_CODE).exists() {
        println!("The game is not set up yet.");
        return Ok(SET_UP_FIRST);
    }
    // (the player's keys, if a setup was killed while it used them)
    let _ = std::fs::remove_dir_all(setup::keys_folder(&data));
    let program = std::env::current_exe()?;
    let module = program.with_file_name(os::MOD);
    let (file, save) = files(args)?;
    std::fs::create_dir_all(&save)?;
    let sdk = program.with_file_name(os::INFINITY);
    let online = whole(&module, &sdk).and_then(|()| online(&file)).inspect_err(|e| println!("playing offline: {e}"));
    let game = install.join("bin").join(os::GAME);
    let ours = os::takes_mods(&game);
    if online.is_ok() && !ours {
        return Err("This Diablo III Recomp cannot load mods: install Diablo3MP's build of it.".into());
    }
    // (exit code 3: something is left for its setup, such as code that an update of the game changed)
    if ours && os::helper(&game).arg("--d3-check").current_dir(&data).env("LARECOMP_DATA_ROOT", &data).env("D3_SETUP_OUT", "0")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?.code() == Some(3)
    {
        println!("The game has to be set up again.");
        return Ok(SET_UP_FIRST);
    }
    let mut log = std::fs::File::create(save.join("game.log"))?;
    if let Err(why) = &online {
        writeln!(log, "Diablo3MP: playing offline: {why}")?;
    }
    let mut game = Command::new(game);
    // (the gamertag also offline: the game would show this computer's user name)
    if let Some(name) = std::fs::read_to_string(&file).ok().and_then(|t| Settings(t).get("pin_name").map(str::to_string)) {
        game.env("D3_PLAYER_NAME", name);
    }
    game.current_dir(&data)
        .env("LARECOMP_SAVE_DIR", &save)
        .env("LARECOMP_NO_LAUNCHER", "1")
        .env("D3_RESTART_EXIT", RESTART.to_string())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    if let Ok(online) = online {
        game.env("D3_MOD", &module).env("D3MP_LOG", save.join("diablo3mp.log")).env("D3MP_INFINITY", &sdk);
        game.env("D3MP_DATA", &save).envs(online);
        // (the gamertag until the SDK says it: see the mod's identity.rs)
        if let Some(name) = std::fs::read_to_string(&file).ok().and_then(|t| Settings(t).get("pin_name").map(str::to_string)) {
            game.env("D3MP_NAME", name);
        }
    }
    loop {
        let mut child = game.spawn()?;
        println!("playing {}", child.id());
        match child.wait()?.code().unwrap_or(1) {
            RESTART => println!("The game starts again."),
            MOD_FAILED => return Err("The mod did not load: see game.log in the save folder.".into()),
            code => return Ok(code),
        }
    }
}

fn main() {
    os::console();
    let mut list = std::env::args_os().skip(1);
    let what = list.next().unwrap_or_default();
    let done = Args::read(list).map_err(Into::into).and_then(|args| match what.to_str() {
        Some("setup") => setup::run(&args).map(|()| 0),
        Some("play") => play(&args),
        Some("sign-in") => {
            let gamertag = args.path("gamertag").map(|n| n.to_string_lossy());
            network::sign_in(&on_network(&args)?, gamertag.as_deref()).map(|()| 0)
        }
        Some("sign-out") => network::sign_out(&on_network(&args)?).map(|()| 0),
        Some("servers") => network::servers(&on_network(&args)?).map(|()| 0),
        Some("achievements") => achievements::run(args.path("install").ok_or("achievements needs --install")?).map(|()| 0),
        _ => Err("usage: diablo3mp setup|play|sign-in|sign-out|servers|achievements --install <folder> ...".into()),
    });
    std::process::exit(done.unwrap_or_else(|e| {
        println!("{e}");
        1
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_the_released_launcher() {
        // (0.3.2's, with a key this version leaves alone)
        let s = Settings("server = https://play.example:8460\nidentity = https://id.example/\npin_name = Ana\npin = d.1\n".into());
        assert_eq!((s.get("pin_name"), s.need("server")), (Some("Ana"), Ok("https://play.example:8460")));
        assert_eq!(network(&s), [("INFINITY_IDENTITY", "https://id.example".into())]);
        assert_eq!(network(&Settings("identity=\nbeholder=\n".into())), []);
    }

    #[test]
    fn options() {
        let read = |a: &[&str]| Args::read(a.iter().map(OsString::from));
        let a = read(&["--install", "C:\\My Games", "--game=D:\\a=b.nsp", "--dlc="]).unwrap();
        assert_eq!(a.path("install"), Some(Path::new("C:\\My Games")));
        assert_eq!(a.path("game"), Some(Path::new("D:\\a=b.nsp")));
        assert_eq!((a.path("dlc"), a.path("keys")), (None, None));
        assert!(read(&["--install"]).is_err() && read(&["install"]).is_err());
    }
}