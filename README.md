# Diablo3MP

Online play for Diablo III Recomp (the PC build of the Switch version, game 2.7.7) on Windows and Linux: a mod that gives the game a working
network, and the server it signs in to. Discord: https://discord.gg/ZQqmRuD4MJ

> **Beta.** Released for Windows and Linux, the Steam Deck too, with a server that is open to everybody. Signing in with an
> Infinity account, friends, invites, seasons, and hosting and joining public games work. Something doesn't? Say so on Discord.

## What is here

| Folder | What |
|---|---|
| `rust/demonware` | the online service: sign-in, encrypted lobby, public games, NAT check, leaderboards, heroes |
| `rust/server` | the server program |
| `rust/mod` | the mod: sockets, DNS, TLS, network state and account for the game |
| `rust/starter` | sets the game up from the player's files, and starts it with the mod loaded |
| `rust/sdk` | loads the Infinity SDK's library, for the mod and the starter |
| `infinity-sdk` | the [Infinity SDK](https://github.com/InfinityMP/infinity-sdk): accounts, friends, passes and the server list |
| `nx` | the patch that lets the game on a Nintendo Switch play on the same servers ([more](nx/README.md)) |

## Build

Windows x64, with [Rust](https://rustup.rs):

    cd rust
    cargo test --release
    cargo build --release -p diablo3mp-server
    cargo build --release -p diablo3mp-mod -p diablo3mp-starter
    cargo clean --release -p infinity
    cd ../infinity-sdk
    cargo build --release --locked -p infinity --no-default-features --features system-tls --target-dir ../rust/target

The programs are in `rust/target/release`, with the Infinity SDK's library (`infinity.dll`), which the mod loads. Build the
mod and that library apart from the server, as here: together, they would get the server's TLS library, whose license does
not go with the mod's. `package.ps1` refuses them then.

To try the starter, the mod and a server without the game and without a window, `cargo build --release -p diablo3mp-mod
--example game` makes a stand-in for it (`rust/mod/examples/game.rs` says how to use it).

Linux x86-64, with podman (in WSL too): `linux/build.sh` tests and builds the mod, the starter and the library in an Ubuntu 22.04
container, into `rust/target/x86_64-unknown-linux-gnu/release`. They run on glibc 2.35 or newer; playing online needs a processor
with AVX2, ADX, BMI and AES (Intel since 2015, AMD since 2017). The
server is plain Rust: `cargo build --release -p diablo3mp-server` on either system.

## Run a server

    diablo3mp-server <address or name players reach it on> <Identity Provider's URL> [data folder]

With a local address, only local players get in. With any other, the server listens on all its addresses. The first start
makes the server's certificate in the data folder (`diablo3mp-data`). Players need its `ca.pem`; the other files there are
the server's own, keep them private.

| Port | For |
|---|---|
| TCP 8460 | sign-in |
| TCP 8461 | lobby |
| UDP 8461 | NAT check, and introducing players to each other |

Players are Infinity accounts: the server takes a player's gamertag only from the Identity Provider, by a pass made for
`https://<address or name>:8460` and for this game (passes of mods before 0.6 name no game, and are good too). Accounts
that are banned or deleted are disconnected. The Infinity SDK (`infinity-sdk`) does this, and the listing below; it keeps
the provider's public keys in the data folder, so players also get in while the provider is down.

Games are hosted by the players themselves, over UDP 3074 (another port if it is taken).

To list a server that is open to the internet at a Beholder, set `D3MP_BEHOLDER` (its URL), `D3MP_NAME` and, if you like,
`D3MP_REGION` in the server's environment. The server signs its listing with a key of its own, which it makes in the data
folder (`infinity.key`; a server from before 0.6 goes on with the one in its `beholder.key`). The game's own servers have
the secret of the app at Infinity instead: in a file that only the server may read, named by `D3MP_SECRET_FILE`, or in
`D3MP_SECRET`. Never put it in the code or on the command line.

A player who keeps flooding the server with requests (over 10 a second, after 300 at once, for 30 seconds) is written to
its log. With `D3MP_FLOOD=enforce` in its environment the server also refuses what is too much and kicks the player, for
10 minutes, then an hour, then a day; `off` turns the counting off.

### Seasons

Seasons run as in the original game: 3 months each, then 7 days with "Season ended", then the next one starts by
itself. The server only tells the game the season's number and dates (and, from season 14, its theme, as the original's);
the game does the rest, from its own data: when a season ends, seasonal heroes become regular ones, and the Season
Journey, conquests and rewards of the new number appear. The game's data has them for every season from 4 on (they come
back every 12 seasons); seasons 1 to 3 have no Season Journey rewards.

    diablo3mp-server seasons <data folder>                   lists them
    diablo3mp-server seasons <data folder> start <number>    starts that season now, ending the one running
    diablo3mp-server seasons <data folder> reset <number>    starts over at that season (see below)

A running server takes a change at once; players get it when their game next connects. Season numbers only go up: a
save remembers the last season it saw, and one that sees a lower number can refuse every new seasonal hero until it is
deleted. `start` refuses a number that is not higher. `reset` is for starting over, when every player starts a new save:
it also forgets every hero and account save players uploaded. A new server starts at season 37, from 2020 to 2036.

Weekends have bonuses, as Blizzard ran them: +100% experience every weekend (Friday 00:00 to Monday 00:00 UTC), and
+100% legendary and gold find as well on the last weekend of each month (the one starting on its last Friday). The game
shows them under Community Events. It takes them, like the season, when it connects: a player who stays connected from
a weekday into the weekend gets the bonuses when they next connect.

### Leaderboards and heroes

The server keeps Greater Rift scores, and the heroes players upload, in `diablo3mp.db` (SQLite) in the data folder. This
prints them as JSON for a website, also while the server runs:

    diablo3mp-server export <data folder>

Heroes live on the players' own computers, so the server cannot check scores or heroes: each is marked `"checked": false`.

Each player also has `achievements`: the game's own (Diablo III's, not Nintendo's), from the account the game uploads.
`earned` counts them; `recent` lists those earned in the last 7 days, newest first (at most 50), as `{"id", "at"}` with
`at` in Unix seconds on the player's clock. `null`: no account uploaded yet. Read every snapshot and tell each `id` once
per player, and a bot sees every achievement. Their names are the game's text, so they are not here: the starter prints
them from your own game files, one per line (id, points, title, description, separated by tabs):

    diablo3mp achievements --install <folder> > achievements.tsv

## Play

[Diablo3MP's build of Diablo III Recomp](https://github.com/anarqz/Diablo3Recomp) must be unpacked in a folder: it
loads the mod (`D3_MOD`, `source/runtime/mod_api.h` there), which the original build does not. Keep the mod's files
together: `diablo3mp.exe`, `diablo3mp_mod.dll` and `infinity.dll` are for Windows, `diablo3mp`, `libdiablo3mp_mod.so` and
`libinfinity.so` for Linux. Once,
to unpack your own game files and build the game (about 20 minutes; keep 25 GB free):

    diablo3mp setup --install <folder> --game <base game NSP> --update <update 2.7.7 NSP> --keys <prod.keys> [--dlc <folder>]

Your files are read where they are, and not changed. A setup that was stopped goes on when started again. Then:

    diablo3mp play --install <folder> [--settings <file>] [--save <folder>]

You play with your Infinity account. The Infinity Launcher signs you in for every game on this computer; without it, sign in
once with

    diablo3mp sign-in --install <folder>

which prints a page to open in a browser and the code that it has to show (`diablo3mp sign-out` ends it). The settings file
(`settings.ini` next to the mod), as the launcher writes it:

    server = https://<server address>:8460
    pin_name = <gamertag, shown also offline>
    identity = <the Identity Provider's URL; Infinity's if left out>
    beholder = <the URL of its list of servers and friends; Infinity's if left out>
    ca = <the server's ca.pem; next to this file if left out>

`diablo3mp servers --install <folder>` lists the servers there are: address, name, region and players. The files of 0.3.2
work as they are; the `pin` in them is not read.

None of these opens a window of its own: progress is printed, for a launcher to show. `play` ends with exit code 75 when the game
has to be set up (again) first, such as after an update of Diablo III Recomp.

Without a server, when it does not answer, or when a file of the mod is missing, the game starts for playing offline: `play`
prints why, and `game.log` in the save folder (`data/save`) begins with it. The mod's own log there is `diablo3mp.log`.

`package.ps1` makes the zip a launcher installs, one for both systems.

## License

Server: AGPL-3.0. Mod and starter: GPL-2.0-or-later. Switch patch: GPL-3.0-or-later. See [NOTICE.md](NOTICE.md).