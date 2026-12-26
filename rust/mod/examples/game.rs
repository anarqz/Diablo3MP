// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands in for the game, to try the starter, the mod and a server without it, and without a window: under the game's name
//! in an install folder (bin/lasrecomp.exe) the starter starts it like the game. It loads the mod (D3_MOD), signs in as the
//! game does, over the mod's own sockets, TLS and account, keeps a connection to the lobby, looks at its friends, and prints
//! all that. When the server ends the connection it signs in again.
//!   FAKE_SECONDS   how long it plays (10 if not given)
//! There is nothing of the game in it.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Buf {
    addr: u64,
    size: u64,
}

// (runtime/ipc.h, as in src/host.rs; the room after it is for the fields that the mod does not use)
#[repr(C)]
struct Req {
    kind: u32,
    cmd: u32,
    data: *const u8,
    data_size: u32,
    pid: u64,
    copy: [u32; 8],
    moved: [u32; 8],
    ncopy: c_int,
    nmoved: c_int,
    bufs: [[Buf; 8]; 4], // x a b c
    counts: [c_int; 4],
    room: [u64; 32],
}

#[repr(C)]
struct Resp {
    result: u32,
    data: [u8; 0x200],
    data_size: u32,
    copy: [u32; 8],
    moved: [u32; 8],
    ncopy: c_int,
    nmoved: c_int,
    objects: [*mut Service; 8],
    nobjects: c_int,
    room: [u64; 32],
}

type Handler = unsafe extern "C" fn(*mut Service, *mut Req, *mut Resp);

#[repr(C)]
struct Service {
    name: *const c_char,
    handler: Handler,
    state: *mut c_void,
    refs: c_int,
    on_close: Option<unsafe extern "C" fn(*mut Service)>,
}

type Find = unsafe extern "C" fn(*const c_char) -> *mut Service;

#[repr(C)]
struct Api {
    version: u32,
    size: u32,
    service_new: unsafe extern "C" fn(*const c_char, Handler, *mut c_void) -> *mut Service,
    service_lookup: Find,
    event_pair: unsafe extern "C" fn(*mut u32, *mut u32) -> *mut Event,
    stopping: *const c_int,
    set_find_service: unsafe extern "C" fn(Find),
}

#[repr(C)]
struct Event {
    kind: c_int,
    refs: c_int,
    signaled: bool,
}

static FIND: OnceLock<Find> = OnceLock::new();
static mut STOPPING: c_int = 0;

unsafe extern "C" fn service_new(name: *const c_char, handler: Handler, state: *mut c_void) -> *mut Service {
    Box::into_raw(Box::new(Service { name, handler, state, refs: 1, on_close: None }))
}
/// The runtime's own acc:u0: a user, whose objects say nothing.
unsafe extern "C" fn own(_: *mut Service, _: *mut Req, resp: *mut Resp) {
    (*resp).objects[0] = service_new(c"own".as_ptr(), own, std::ptr::null_mut());
    (*resp).nobjects = 1;
}
unsafe extern "C" fn service_lookup(name: *const c_char) -> *mut Service {
    service_new(name, own, std::ptr::null_mut())
}
unsafe extern "C" fn event_pair(w: *mut u32, r: *mut u32) -> *mut Event {
    (*w, *r) = (1, 2);
    Box::into_raw(Box::new(Event { kind: 0, refs: 1, signaled: false }))
}
unsafe extern "C" fn set_find_service(f: Find) {
    let _ = FIND.set(f);
}

#[cfg(windows)]
unsafe fn start_function(path: &std::ffi::OsStr) -> *mut c_void {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(path: *const u16) -> *mut c_void;
        fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    let wide: Vec<u16> = path.encode_wide().chain([0]).collect();
    GetProcAddress(LoadLibraryW(wide.as_ptr()), c"d3_mod_start".as_ptr())
}
#[cfg(target_os = "linux")]
unsafe fn start_function(path: &std::ffi::OsStr) -> *mut c_void {
    use std::os::unix::ffi::OsStrExt;
    let path = CString::new(path.as_bytes()).unwrap();
    libc::dlsym(libc::dlopen(path.as_ptr(), libc::RTLD_NOW), c"d3_mod_start".as_ptr())
}

struct Object(*mut Service);

struct Answer {
    result: u32,
    data: Vec<u8>,
    object: Object,
}

impl Answer {
    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.data[at..at + 4].try_into().unwrap())
    }
}

impl Object {
    fn named(name: &str) -> Object {
        let name = Box::leak(CString::new(name).unwrap().into_boxed_c_str());
        Object(unsafe { FIND.get().unwrap()(name.as_ptr()) })
    }

    fn ask(&self, cmd: u32, data: &[u8], sent: &[&[u8]], wanted: &mut [&mut [u8]]) -> Answer {
        let mut req: Req = unsafe { std::mem::zeroed() };
        let mut resp: Box<Resp> = Box::new(unsafe { std::mem::zeroed() });
        (req.cmd, req.data, req.data_size) = (cmd, data.as_ptr(), data.len() as u32);
        for (to, b) in req.bufs[1].iter_mut().zip(sent) {
            *to = Buf { addr: b.as_ptr() as u64, size: b.len() as u64 };
        }
        for (to, b) in req.bufs[2].iter_mut().zip(wanted.iter_mut()) {
            *to = Buf { addr: b.as_mut_ptr() as u64, size: b.len() as u64 };
        }
        (req.counts[1], req.counts[2]) = (sent.len() as c_int, wanted.len() as c_int);
        unsafe { ((*self.0).handler)(self.0, &mut req, &mut *resp) };
        Answer { result: resp.result, data: resp.data.to_vec(), object: Object(resp.objects[0]) }
    }
}

/// bsd: the number of an answer, or its error.
fn number(a: &Answer) -> Result<i32, u32> {
    match a.u32(4) {
        0 => Ok(a.u32(0) as i32),
        e => Err(e),
    }
}

fn numbers(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn connect(bsd: &Object, port: u16) -> Result<u32, u32> {
    let fd = number(&bsd.ask(2, &numbers(&[2, 1, 6]), &[], &mut []))? as u32;
    let mut to = [0; 16];
    to[..8].copy_from_slice(&[16, 2, (port >> 8) as u8, port as u8, 198, 51, 100, 1]);
    number(&bsd.ask(14, &numbers(&[fd]), &[&to], &mut [])).map(|_| fd)
}

struct Game {
    account: Object,
    bsd: Object,
    ssl: Object,
    friends: Object,
}

impl Game {
    fn id(&self) -> u64 {
        u64::from_le_bytes(self.account.ask(1, &[], &[], &mut []).data[..8].try_into().unwrap())
    }

    fn token(&self) -> String {
        let mut out = vec![0; 0x2000];
        let asked = Instant::now();
        let n = self.account.ask(3, &[], &[], &mut [&mut out]).u32(0) as usize;
        if asked.elapsed() > Duration::from_millis(200) {
            println!("       the token took {:.1} s", asked.elapsed().as_secs_f64());
        }
        String::from_utf8(out[..n].to_vec()).unwrap()
    }

    /// The sign-in, and what the server answered.
    fn sign_in(&self) -> Result<String, String> {
        let token = self.token();
        if token.is_empty() {
            return Err("no token".into());
        }
        let fd = connect(&self.bsd, 443).map_err(|e| format!("connecting: error {e}"))?;
        let tls = self.ssl.ask(0, &[], &[], &mut []).object.ask(2, &[], &[], &mut []).object;
        tls.ask(0, &numbers(&[fd]), &[], &mut []);
        let shaken = tls.ask(8, &[], &[], &mut []).result;
        if shaken != 0 {
            return Err(format!("no TLS: {shaken:x}"));
        }
        let extra = serde_json::json!({"token": token, "username": "x"}).to_string();
        let body = serde_json::json!({"auth_task": "78", "iv_seed": "123", "title_id": "5745", "extra_data": extra}).to_string();
        let request = format!("POST /auth/ HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        tls.ask(11, &[], &[request.as_bytes()], &mut []);
        let mut answer = Vec::new();
        loop {
            let mut room = vec![0; 0x4000];
            let n = tls.ask(10, &[], &[], &mut [&mut room]).u32(0) as usize;
            if n == 0 {
                break;
            }
            answer.extend(&room[..n]);
        }
        let answer = String::from_utf8_lossy(&answer).into_owned();
        match answer.split(' ').nth(1) {
            Some("200") => Ok(answer),
            status => Err(format!("the server said {status:?}")),
        }
    }

    fn friends(&self) -> Vec<String> {
        let mut out = vec![0; 0x200 * 16];
        let n = self.friends.ask(10101, &numbers(&[0]), &[], &mut [&mut out]).u32(0) as usize;
        let name = |f: &[u8]| CStr::from_bytes_until_nul(&f[0x18..0x39]).unwrap().to_string_lossy().into_owned();
        out.chunks(0x200).take(n).map(|f| format!("{}{}", name(f), if f[0x58] == 2 { " (here)" } else { "" })).collect()
    }
}

fn main() {
    if std::env::args().any(|a| a == "--d3-check") {
        return;
    }
    let begun = Instant::now();
    let say = |what: String| println!("{:6.2} {what}", begun.elapsed().as_secs_f64());
    let Some(module) = std::env::var_os("D3_MOD") else {
        let menus = if std::env::var_os("D3_MENU_ALL").is_some() { "shown" } else { "hidden" };
        return say(format!("no mod: offline, the online menus {menus}"));
    };
    let api = Api {
        version: 1,
        size: size_of::<Api>() as u32,
        service_new,
        service_lookup,
        event_pair,
        stopping: &raw const STOPPING,
        set_find_service,
    };
    let start = unsafe { start_function(&module) };
    if start.is_null() {
        say("the mod is not there".into());
        std::process::exit(86);
    }
    let start: unsafe extern "C" fn(*const Api) -> *const c_char = unsafe { std::mem::transmute(start) };
    let why = unsafe { start(&api) };
    if !why.is_null() {
        say(format!("the mod does not load: {}", unsafe { CStr::from_ptr(why) }.to_string_lossy()));
        std::process::exit(86);
    }
    if FIND.get().is_none() {
        return say("the mod leaves the game offline".into());
    }
    let users = Object::named("acc:u0");
    let game = Game {
        account: users.ask(101, &[0; 16], &[], &mut []).object,
        bsd: Object::named("bsd:u"),
        ssl: Object::named("ssl"),
        friends: Object::named("friend:u").ask(0, &[], &[], &mut []).object,
    };
    let mut user = [0; 16];
    user[15] = 1;
    let profile = users.ask(5, &user, &[], &mut []).object.ask(1, &[], &[], &mut []);
    say(format!("profile {}", CStr::from_bytes_until_nul(&profile.data[0x18..0x38]).unwrap().to_string_lossy()));

    let seconds = std::env::var("FAKE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    let (mut lobby, mut told, mut friends, mut looked) = (None, String::new(), Vec::new(), None::<Instant>);
    while begun.elapsed() < Duration::from_secs(seconds) {
        if lobby.is_none() {
            let now = match game.sign_in() {
                Ok(_) => format!("signed in as {:016x}", game.id()),
                Err(why) => format!("not signed in: {why}"),
            };
            if now.starts_with("signed") {
                let fd = connect(&game.bsd, 3074).unwrap();
                game.bsd.ask(20, &numbers(&[fd, 4, 0x800]), &[], &mut []); // (from now on it does not wait)
                lobby = Some(fd);
            }
            if now != told {
                say(now.clone());
                told = now;
            }
        }
        let asked = Instant::now();
        game.id();
        if asked.elapsed() > Duration::from_millis(200) {
            println!("       the account's number took {:.1} s", asked.elapsed().as_secs_f64());
        }
        if let Some(fd) = lobby {
            let mut b = [0; 64];
            let got = number(&game.bsd.ask(8, &numbers(&[fd, 0]), &[], &mut [&mut b]));
            if !matches!(got, Err(11)) {
                say(format!("the lobby's connection ended: {got:?}"));
                game.bsd.ask(26, &numbers(&[fd]), &[], &mut []);
                (lobby, told) = (None, String::new());
            }
        }
        if looked.is_none_or(|at| at.elapsed() > Duration::from_secs(2)) {
            looked = Some(Instant::now());
            let now = game.friends();
            if now != friends {
                say(format!("friends: {}", now.join(", ")));
                friends = now;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    unsafe { (&raw mut STOPPING).write_volatile(1) };
    std::thread::sleep(Duration::from_secs(1));
    say("ended".into());
}
