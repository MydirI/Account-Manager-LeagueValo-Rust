# Riot Account Manager (Rust)

Rust rewrite of [Account-Manager-LeagueValo](https://github.com/MydirI/Account-Manager-LeagueValo):
one standalone `riot-account-manager.exe` (~7 MB), no Python needed.

## Features

- Animated, looping carousel of your accounts with OP.GG summoner icon, Riot ID and solo-queue rank
- One click (or **Enter**) on the centered account launches League of Legends or Valorant and signs in
- Navigation: **‹ / ›** buttons, mouse wheel, **← / →** keys; click a side account to center it
- Right-click an account to edit or delete it; **+** to add one
- Login field detection works with any client language, any Windows display scaling, any monitor,
  and even when the Riot Client is behind other windows
- Credentials are only typed when the Riot Client is really the foreground window, and the
  clipboard is cleared afterwards

## Usage

Download `riot-account-manager.exe` from the [latest release](https://github.com/MydirI/Account-Manager-LeagueValo-Rust/releases/latest),
put it in a folder and run it. Data is stored next to it:

| Path | Content |
|---|---|
| `data/profiles_data.json` | your accounts (**passwords in plain text**) |
| `data/cache.json` | OP.GG cache (3 h) |
| `assets/summoner_icon/` | downloaded icons |
| `logs/riot-account-manager.log` | login / OP.GG log, useful when something fails |

The file formats are the same as the Python version: drop the `.exe` into the Python app's
folder to reuse its accounts.

Accounts are searched on OP.GG in the EUW region. The Riot Client location is read from
`C:\ProgramData\Riot Games\RiotClientInstalls.json` (default `C:\Riot Games\Riot Client`).

## Building

Requires Rust (`rustup`) with the `stable-x86_64-pc-windows-gnu` toolchain and MinGW-w64
binutils on the `PATH` (e.g. `winget install BrechtSanders.WinLibs.POSIX.UCRT`), or the MSVC
toolchain with Visual Studio Build Tools.

```powershell
cargo build --release
```

Tests (`cargo test --release`) cover the login field detection on synthetic forms.

## Disclaimer

Not affiliated with Riot Games or OP.GG. Use at your own risk.
