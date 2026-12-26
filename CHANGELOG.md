# Changelog

## 0.6.0

- Online play is built on the Infinity SDK. With the Infinity Launcher nothing changes: you are signed in already, with the
  same gamertag, heroes, scores and friends as before.
- Without the launcher you sign in once: `diablo3mp sign-in --install <folder>` prints a page to open and the code it has to
  show. A `pin` in settings.ini is not read any more, and stays where it is. `sign-out` ends it.
- `diablo3mp servers --install <folder>` lists the servers there are.
- When another account signs in while you play, or you sign out, the game loses the server and signs in again as who is
  there now. Until now it went on as the one before.
- The log says why Infinity gives no pass, such as for an account that may not play.
- The mod's folder has new files: infinity.dll (Linux: libinfinity.so), Infinity's library, and INFINITY-LICENSES.txt.
- 0.6.0 and 0.3.2 play on the same servers, and 0.3.2 can still be put back: your settings and saves are the same for both.
  Update together with your friends: one with 0.3.2 can show as offline to one with 0.6.0.
- Linux: the mod does not need OpenSSL any more.
- For the Nintendo Switch: a patch for the Infinity app (nx-patch.zip), to play on the same servers.
- `diablo3mp achievements` prints the names of the game's achievements from your own game files, for a server's Discord bot.
- Server: Quick Match finds public games of players in other languages too, those in yours first.
- Server: built on the Infinity SDK. It takes a pass only when it was made for this game; those of older mods, which name no
  game, stay good. It keeps its database, its certificate and its place in the server list as they are. The game's own
  servers list themselves with the app's secret, from `D3MP_SECRET_FILE` or `D3MP_SECRET`.

## 0.3.2

- The last release before this file was kept.
