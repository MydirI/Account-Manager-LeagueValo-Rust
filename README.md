# Riot Account Manager (Rust)

Rust rewrite of [Account-Manager-LeagueValo](https://github.com/MydirI/Account-Manager-LeagueValo):
one standalone `riot-account-manager.exe` (~7 MB), no Python needed.

## Features

- Animated, looping carousel of your accounts with OP.GG summoner icon, Riot ID and solo-queue rank
- One click (or **Enter**) on the centered account launches League of Legends or Valorant and signs in
- Navigation: **‹ / ›** buttons, mouse wheel, **← / →** keys; click a side account to center it
- Right-click an account to edit or delete it; **+** to add one
- If the Riot Client isn't waiting on its login form (game open, client stuck, another account
  signed in), the app offers to close and restart it when you pick an account (asks first)
- Login field detection works with any client language, any Windows display scaling, any monitor,
  and even when the Riot Client is behind other windows
- Credentials are only typed when the Riot Client is really the foreground window (typed
  directly, never through the clipboard)

## Usage

Download `riot-account-manager.exe` from the [latest release](https://github.com/MydirI/Account-Manager-LeagueValo-Rust/releases/latest),
put it anywhere and run it. Data is stored in `%APPDATA%\RiotAccountManager`, so a new version
can be downloaded anywhere without losing your accounts:

| Path | Content |
|---|---|
| `data/profiles_data.json` | your accounts (**passwords in plain text**) |
| `data/cache.json` | OP.GG cache (3 h) |
| `assets/summoner_icon/` | downloaded icons |
| `logs/riot-account-manager.log` | login / OP.GG log, useful when something fails |

On first start, the accounts of an older version that kept its `data/` folder next to the
`.exe` (including the Python version) are copied there automatically; the old folder is left
untouched. To start it with Windows, put a shortcut to the `.exe` in `shell:startup`.

### On a USB stick

Copy `riot-account-manager.exe` to the stick and run it from there: accounts, cache, icons and
logs then stay on the stick, next to the `.exe`, and nothing is stored in the PC's `%APPDATA%`.
The first time, the app offers to copy the accounts of the PC it is running on. The stick and the
PC keep separate lists afterwards. To update, replace only the `.exe`.

USB hard disks and SSDs look like internal drives to Windows: put an empty `portable.txt` next to
the `.exe` to get the same behaviour. The Riot Client must be installed on the PC you plug into.

**Passwords are in plain text: anyone who finds the stick can read them.** Use an encrypted stick
(BitLocker To Go) if you can.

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
