# Changelog

## 0.6.1

- On the PC you play as before, on the same servers and with friends who still have 0.6.0. Your settings and saves stay as they are.
- When another account signs in on your computer while Infinity does not answer, the game does not sign in to the server as the
  one before any more.
- For the Nintendo Switch: the patch names no server any more. Each time the game signs in, it asks Infinity's list and plays on
  the server that the Infinity app left for it while that is listed, or else on an official one. The server's address in the
  patch of 0.6.0 is off: update the patch, or open the Infinity app once with the game closed before you play.
- On the Switch you can play on the official server only, for now. If you picked another one in the Infinity app, choose
  Automatic there.
- Server: its list of games says what each player plays on (1 PC, 2 Switch, 3 PS5), as their Infinity pass says, so the
  launcher can show it. A player whose pass does not say it is listed as before. Players with 0.6.0 and 0.6.1 can play on
  either.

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
- When Infinity does not answer, the game waits for it once, for up to 10 seconds, and not again and again.
- The game shows a friend as online only when they play on the same server as you, where you can join them. After a sign-out
  the friends of the account before are gone from the list.
- When a file of the mod is missing or damaged, as after an antivirus took it, the game starts for playing offline and says why.
- Linux: the mod does not need OpenSSL any more.
- Linux: playing online now needs a processor with AVX2, ADX, BMI and AES (Intel since 2015, AMD since 2017); on an older one
  the game still starts, for playing offline.
- For the Nintendo Switch: a patch for the Infinity app (nx-patch.zip), to play on the same servers.
- `diablo3mp achievements` prints the names of the game's achievements from your own game files, for a server's Discord bot.
- Server: Quick Match finds public games of players in other languages too, those in yours first.
- Server: built on the Infinity SDK. It takes a pass only when it was made for this game; those of older mods, which name no
  game, stay good. It keeps its database, its certificate and its place in the server list as they are. The game's own
  servers list themselves with the app's secret, from `D3MP_SECRET_FILE` or `D3MP_SECRET`.

## 0.3.2

- The last release before this file was kept.
