// SPDX-License-Identifier: GPL-2.0-or-later
//! The player's Infinity account, friends and passes, and the list of servers, from the Infinity SDK (its
//! include/infinity.h, MIT). The library is a file of its own beside the mod (infinity.dll, on Linux libinfinity.so), loaded
//! while the program runs, as infinity_load.h does it: nothing of it is built into the mod or the starter.
//!
//! A player whom the launcher signed in on this computer is signed in here too: nothing here sees a key or PIN.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

/// Diablo3MP's App ID at Infinity, which is no secret: the only place it is written.
pub const APP_KEY: &str = "app_diablo3mp_8c0b1322a47d318042ec4b5e";

pub const OK: i32 = 0;
/// Started: an event tells when it is ready.
pub const WAIT: i32 = 1;
/// Needs a signed-in player.
pub const E_SIGNED_OUT: i32 = -2;
const MAX_PASS: usize = 1025;

/// Account::state
pub const SIGNED_OUT: u32 = 0;
pub const SIGN_IN_OPEN: u32 = 1;
pub const CHOOSE_NAME: u32 = 2;
pub const SIGNED_IN: u32 = 3;
pub const HELD: u32 = 4;

const FRIEND_PLAYING: u32 = 2;
const LISTING_SERVER: u32 = 2;

#[repr(C)]
struct Config {
    size: u32,
    flags: u32,
    app_key: *const c_char,
    version: *const c_char,
    data_folder: *const c_char,
    identity: *const c_char,
    beholder: *const c_char,
    records: *const c_char,
    log: Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
    user: *mut c_void,
}

#[repr(C)]
struct RawEvent {
    size: u32,
    kind: u32,
    error: i32,
    peer: u32,
    id: [u8; 64],
    name: [u8; 32],
    text: [u8; 256],
}

#[repr(C)]
struct RawAccount {
    size: u32,
    state: u32,
    online: u32,
    name: [u8; 32],
    id: [u8; 64],
    avatar_url: [u8; 256],
    code: [u8; 16],
    url: [u8; 256],
    message: [u8; 256],
}

#[repr(C)]
#[derive(Clone)]
struct RawFriend {
    size: u32,
    state: u32,
    joinable: u32,
    name: [u8; 32],
    id: [u8; 64],
    avatar_url: [u8; 256],
    game: [u8; 48],
    join: [u8; 64],
}

#[repr(C)]
#[derive(Clone)]
struct RawListing {
    size: u32,
    kind: u32,
    players: u32,
    max_players: u32,
    official: u32,
    compatible: u32,
    id: [u8; 64],
    name: [u8; 64],
    region: [u8; 20],
    version: [u8; 36],
    address: [u8; 256],
    data: [u8; 200],
    data_size: u32,
}

/// The functions of infinity.h used here.
struct Library {
    open: unsafe extern "C" fn(*const Config, *mut *mut c_void) -> c_int,
    close: unsafe extern "C" fn(*mut c_void),
    poll: unsafe extern "C" fn(*mut c_void, *mut RawEvent) -> c_int,
    account: unsafe extern "C" fn(*mut c_void, *mut RawAccount) -> c_int,
    sign_in: unsafe extern "C" fn(*mut c_void) -> c_int,
    sign_in_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    sign_out: unsafe extern "C" fn(*mut c_void) -> c_int,
    friends: unsafe extern "C" fn(*mut c_void, *mut RawFriend, u32) -> c_int,
    browse: unsafe extern "C" fn(*mut c_void) -> c_int,
    join: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    leave: unsafe extern "C" fn(*mut c_void) -> c_int,
    listings: unsafe extern "C" fn(*mut c_void, *mut RawListing, u32) -> c_int,
    server_pass: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_char, u32) -> c_int,
    playing_on: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
}

impl Library {
    /// None: no such file, or one without these functions.
    fn load(path: &Path) -> Option<Library> {
        let lib = library(path)?;
        /// SAFETY: F is the function's type, as include/infinity.h (version 1) declares it.
        unsafe fn function<F: Copy>(lib: *mut c_void, name: &CStr) -> Option<F> {
            const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
            // SAFETY: a function's address, of the type the caller says.
            symbol(lib, name).map(|at| unsafe { std::mem::transmute_copy::<*mut c_void, F>(&at) })
        }
        // SAFETY: the functions of infinity.h version 1, with these types.
        unsafe {
            Some(Library {
                open: function(lib, c"infinity_open")?,
                close: function(lib, c"infinity_close")?,
                poll: function(lib, c"infinity_poll")?,
                account: function(lib, c"infinity_account")?,
                sign_in: function(lib, c"infinity_sign_in")?,
                sign_in_name: function(lib, c"infinity_sign_in_name")?,
                sign_out: function(lib, c"infinity_sign_out")?,
                friends: function(lib, c"infinity_friends")?,
                browse: function(lib, c"infinity_browse")?,
                join: function(lib, c"infinity_join")?,
                leave: function(lib, c"infinity_leave")?,
                listings: function(lib, c"infinity_listings")?,
                server_pass: function(lib, c"infinity_server_pass")?,
                playing_on: function(lib, c"infinity_playing_on")?,
            })
        }
    }
}

#[cfg(windows)]
fn library(path: &Path) -> Option<*mut c_void> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // (a damaged file is no reason for a window of Windows' own)
    // SAFETY: a zero-ended path; the library stays loaded for as long as the program runs.
    let lib = unsafe {
        let mut was = 0;
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut was);
        let lib = windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide.as_ptr());
        SetThreadErrorMode(was, std::ptr::null_mut());
        lib
    };
    (!lib.is_null()).then_some(lib)
}

#[cfg(windows)]
fn symbol(lib: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: a library from `library`, and a zero-ended name.
    let at = unsafe { windows_sys::Win32::System::LibraryLoader::GetProcAddress(lib, name.as_ptr().cast()) };
    at.map(|f| f as *mut c_void)
}

#[cfg(target_os = "linux")]
fn library(path: &Path) -> Option<*mut c_void> {
    use std::os::unix::ffi::OsStrExt;
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zero-ended path; the library stays loaded for as long as the program runs.
    let lib = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    (!lib.is_null()).then_some(lib)
}

#[cfg(target_os = "linux")]
fn symbol(lib: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: a library from `library`, and a zero-ended name.
    let at = unsafe { libc::dlsym(lib, name.as_ptr()) };
    (!at.is_null()).then_some(at)
}

/// A zero-ended text out of a fixed field.
fn text(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).into_owned()
}

fn zeroed<T>() -> T {
    // SAFETY: only for the plain C structs above, for which all zeroes is a valid value.
    unsafe { std::mem::zeroed() }
}

fn zero_ended(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| format!("{s:?}: has a zero in it"))
}

/// Where the SDK's lines go. It may come from any thread.
pub type Log = fn(&str);

unsafe extern "C" fn log_line(user: *mut c_void, line: *const c_char) {
    // SAFETY: `user` is the Log that open gave, and the line a zero-ended text for as long as this call (infinity.h).
    let (log, line) = unsafe { (std::mem::transmute::<*mut c_void, Log>(user), CStr::from_ptr(line)) };
    log(&line.to_string_lossy());
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Account or friends changed: ask for them.
    Changed,
    /// The list of servers is there, or why it is not.
    Listings(Result<(), String>),
    /// There is a pass, or why there is none, in words for the player.
    Pass(Result<(), String>),
    /// Somebody invites the player: who, and where to.
    Invite(String, String),
    /// Chosen outside the game: a server's address, or a room's id.
    Play(String),
    Other,
}

fn event(e: &RawEvent) -> Event {
    let done = || match (e.error, text(&e.text)) {
        (OK, _) => Ok(()),
        (n, why) if why.is_empty() => Err(format!("error {n}")),
        (_, why) => Err(why),
    };
    match e.kind {
        1 | 2 => Event::Changed,
        3 => Event::Invite(text(&e.name), text(&e.text)),
        4 => Event::Listings(done()),
        8 => Event::Pass(done()),
        9 => Event::Play(if e.text[0] != 0 { text(&e.text) } else { text(&e.id) }),
        _ => Event::Other,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub state: u32,
    /// Infinity has answered. False too for a moment after the start.
    pub online: bool,
    pub name: String,
    /// The account's id at Infinity: 32 hex digits. A moment after the name.
    pub uid: String,
    /// While signing in: the page to open, and the code it has to show.
    pub url: String,
    pub code: String,
    /// Why the player cannot play, or why signing in did not work.
    pub message: String,
}

impl Account {
    pub fn signed_in(&self) -> bool {
        self.state == SIGNED_IN && !self.uid.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Friend {
    pub uid: String,
    pub name: String,
    /// Plays Diablo3MP where the player can follow: what Sdk::place takes. "": does not.
    pub join: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub region: String,
    pub address: String,
    pub players: u32,
    pub official: bool,
}

/// The SDK, open. Dropped, it closes, which waits for a request on its way.
pub struct Sdk {
    lib: Library,
    inf: *mut c_void,
}

// SAFETY: every function of infinity.h may be called from any thread (its rules).
unsafe impl Send for Sdk {}
unsafe impl Sync for Sdk {}

impl Drop for Sdk {
    fn drop(&mut self) {
        // SAFETY: open since `open`, and closed only here.
        unsafe { (self.lib.close)(self.inf) }
    }
}

/// Whether the library is there and can be loaded: without it nothing here works.
pub fn loads(path: &Path) -> bool {
    Library::load(path).is_some()
}

impl Sdk {
    /// `library`: infinity.dll or libinfinity.so; `folder`: where it may keep its small key. Which network it is, the SDK
    /// takes from the launcher that started the program (INFINITY_IDENTITY, INFINITY_BEHOLDER); without one, Infinity.
    pub fn open(library: &Path, folder: &Path, log: Log) -> Result<Sdk, String> {
        let lib = Library::load(library).ok_or_else(|| format!("{}: not the Infinity SDK", library.display()))?;
        let (app, version) = (zero_ended(APP_KEY)?, zero_ended(env!("CARGO_PKG_VERSION"))?);
        let folder = zero_ended(&folder.to_string_lossy())?;
        let config = Config {
            size: size_of::<Config>() as u32,
            flags: 0,
            app_key: app.as_ptr(),
            version: version.as_ptr(),
            data_folder: folder.as_ptr(),
            identity: std::ptr::null(),
            beholder: std::ptr::null(),
            records: std::ptr::null(),
            log: Some(log_line),
            user: log as *mut c_void,
        };
        let mut inf = std::ptr::null_mut();
        // SAFETY: a config of its size, with texts that live until it returns.
        let done = unsafe { (lib.open)(&config, &mut inf) };
        if done != OK || inf.is_null() {
            return Err(format!("the Infinity SDK did not start ({done}): see the log"));
        }
        Ok(Sdk { lib, inf })
    }

    /// The next event. The SDK keeps them until they are taken.
    pub fn poll(&self) -> Option<Event> {
        let mut e = RawEvent { size: size_of::<RawEvent>() as u32, ..zeroed() };
        // SAFETY: an event of its size.
        (unsafe { (self.lib.poll)(self.inf, &mut e) } == 1).then(|| event(&e))
    }

    pub fn account(&self) -> Account {
        let mut a = RawAccount { size: size_of::<RawAccount>() as u32, ..zeroed() };
        // SAFETY: an account of its size.
        if unsafe { (self.lib.account)(self.inf, &mut a) } != OK {
            return Account::default();
        }
        let [name, uid, url, code, message] = [&a.name[..], &a.id, &a.url, &a.code, &a.message].map(text);
        Account { state: a.state, online: a.online != 0, name, uid, url, code, message }
    }

    /// Starts signing in to this game: Account then has a page and a code. Nothing here opens a browser.
    pub fn sign_in(&self) -> i32 {
        // SAFETY: open.
        unsafe { (self.lib.sign_in)(self.inf) }
    }

    /// A new player's gamertag.
    pub fn sign_in_name(&self, name: &str) -> i32 {
        // SAFETY: a zero-ended text.
        zero_ended(name).map_or(-1, |name| unsafe { (self.lib.sign_in_name)(self.inf, name.as_ptr()) })
    }

    /// Signs out of this game alone.
    pub fn sign_out(&self) -> i32 {
        // SAFETY: open.
        unsafe { (self.lib.sign_out)(self.inf) }
    }

    pub fn friends(&self) -> Option<Vec<Friend>> {
        let mut list = vec![RawFriend { size: size_of::<RawFriend>() as u32, ..zeroed() }; 256];
        // SAFETY: room for list.len() friends, each with its size.
        let n = unsafe { (self.lib.friends)(self.inf, list.as_mut_ptr(), list.len() as u32) };
        let n = usize::try_from(n).ok()?.min(list.len());
        let join = |f: &RawFriend| if f.state == FRIEND_PLAYING && f.joinable != 0 { text(&f.join) } else { String::new() };
        Some(
            list[..n]
                .iter()
                .filter(|f| f.state <= FRIEND_PLAYING) // (not those who were asked, or who ask)
                .map(|f| Friend { uid: text(&f.id), name: text(&f.name), join: join(f) })
                .collect(),
        )
    }

    /// The address of the server that a friend plays on. infinity.h tells it only as the event that follows infinity_join, at
    /// once and without the network, so nobody else may poll meanwhile; `other` takes the events that come before it.
    pub fn place(&self, friend: &Friend, mut other: impl FnMut(Event)) -> Option<String> {
        let join = zero_ended(&friend.join).ok().filter(|j| !j.is_empty())?;
        // SAFETY: a zero-ended text.
        if unsafe { (self.lib.join)(self.inf, join.as_ptr()) } != OK {
            return None;
        }
        while let Some(e) = self.poll() {
            match e {
                Event::Play(address) => return Some(address),
                e => other(e),
            }
        }
        // (a player's own room, which this game does not have)
        // SAFETY: open.
        unsafe { (self.lib.leave)(self.inf) };
        None
    }

    /// Asks for the list of servers: Event::Listings when it is there.
    pub fn browse(&self) -> i32 {
        // SAFETY: open.
        unsafe { (self.lib.browse)(self.inf) }
    }

    pub fn servers(&self) -> Vec<Server> {
        let mut list = vec![RawListing { size: size_of::<RawListing>() as u32, ..zeroed() }; 256];
        // SAFETY: room for list.len() listings, each with its size.
        let n = unsafe { (self.lib.listings)(self.inf, list.as_mut_ptr(), list.len() as u32) };
        let list = &list[..usize::try_from(n).unwrap_or(0).min(list.len())];
        let servers = list.iter().filter(|l| l.kind == LISTING_SERVER);
        let [name, region, address] = [|l: &RawListing| text(&l.name), |l: &RawListing| text(&l.region), |l: &RawListing| text(&l.address)];
        servers
            .map(|l| Server { name: name(l), region: region(l), address: address(l), players: l.players, official: l.official != 0 })
            .collect()
    }

    /// The pass for this server. Err: WAIT, when it is being made, or why there is none.
    pub fn server_pass(&self, address: &str) -> Result<String, i32> {
        let address = zero_ended(address).map_err(|_| -1)?;
        let mut out = vec![0u8; MAX_PASS];
        // SAFETY: room for the longest pass.
        match unsafe { (self.lib.server_pass)(self.inf, address.as_ptr(), out.as_mut_ptr().cast(), MAX_PASS as u32) } {
            OK => Ok(text(&out)),
            e => Err(e),
        }
    }

    /// The game plays on this server now, so friends see it and can follow; None: it left.
    pub fn playing_on(&self, address: Option<&str>) {
        let address = address.and_then(|a| zero_ended(a).ok());
        // SAFETY: a zero-ended text, or NULL.
        unsafe { (self.lib.playing_on)(self.inf, address.as_ref().map_or(std::ptr::null(), |a| a.as_ptr())) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_as_in_infinity_h() {
        // (x86-64: pointers are 8 bytes)
        assert_eq!(size_of::<Config>(), 8 + 6 * 8 + 8 + 8);
        assert_eq!(size_of::<RawEvent>(), 16 + 64 + 32 + 256);
        assert_eq!(size_of::<RawAccount>(), 12 + 32 + 64 + 256 + 16 + 256 + 256);
        assert_eq!(size_of::<RawFriend>(), 12 + 32 + 64 + 256 + 48 + 64);
        assert_eq!(size_of::<RawListing>(), 24 + 64 + 64 + 20 + 36 + 256 + 200 + 4);
    }

    #[test]
    fn texts() {
        assert_eq!(text(b"Ana\0rest"), "Ana");
        assert_eq!(text(b"full"), "full");
    }

    #[test]
    fn events() {
        let of = |kind, error, id: &str, words: &str| {
            let mut e = RawEvent { kind, error, ..zeroed() };
            e.id[..id.len()].copy_from_slice(id.as_bytes());
            e.text[..words.len()].copy_from_slice(words.as_bytes());
            event(&e)
        };
        assert_eq!(of(8, 0, "", "https://a.example:8460"), Event::Pass(Ok(())));
        assert_eq!(of(8, -4, "https://a.example:8460", "not a tester"), Event::Pass(Err("not a tester".into())));
        assert_eq!(of(4, -3, "", ""), Event::Listings(Err("error -3".into())));
        assert_eq!(of(9, 0, "K7Q2-M9XD", ""), Event::Play("K7Q2-M9XD".into()));
        assert_eq!(of(9, 0, "", "https://a.example:8460"), Event::Play("https://a.example:8460".into()));
    }
}
