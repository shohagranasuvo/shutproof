<div align="center">
<img src="assets/icon.png" width="96" alt="">

# Shutproof

**Shut the lid. The work keeps going.**

Close your laptop and Claude Code, builds, downloads and everything else keep running.<br>
Free, open source, for Windows, macOS and Linux.

[![Build and test](https://github.com/shohagranasuvo/shutproof/actions/workflows/build.yml/badge.svg)](https://github.com/shohagranasuvo/shutproof/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/shohagranasuvo/shutproof)](https://github.com/shohagranasuvo/shutproof/releases/latest)

[![A laptop closes and Claude Code stops. With Shutproof on, it closes and keeps working.](media/demo.gif)](media/demo.mp4)

[Watch the video with sound](media/demo.mp4)
</div>

## Download

Get the file for your system from the [latest release](https://github.com/shohagranasuvo/shutproof/releases/latest).

| System | File | Notes |
|---|---|---|
| **Windows** 10 and 11 | `...-windows-x64-setup.exe` | No administrator needed. There is also a portable `.exe`. |
| **macOS** 11 or later | `...-macos-universal.dmg` | Apple silicon and Intel. Asks for your password once. |
| **Ubuntu** 24.04 or later | `shutproof_..._amd64.deb` | `sudo apt install ./shutproof_*_amd64.deb` |
| **Other Linux** | `...-linux-x86_64.tar.gz` | Unpack, then `./install.sh`. Needs systemd, GTK 4.14 and libadwaita 1.5. |

<details>
<summary><b>Windows or macOS says the app is from an unknown developer</b></summary>

The downloads are not signed with a paid certificate, so both systems warn the first time.

- **Windows:** choose *More info*, then *Run anyway*.
- **macOS:** open the app once, then go to *System Settings > Privacy & Security* and choose *Open Anyway*.

Every release has a `SHA256SUMS.txt` to check your download against, and is built in public by
[GitHub Actions](.github/workflows/build.yml) from the code you see here.
</details>

## What it does

- **One switch.** On: the lid does nothing. Off: your laptop behaves as before.
- **Opens without a password**, if you want. Turn that off and the screen locks when you close the lid.
- **Saves the battery.** At 15% on battery it lets the laptop sleep. Choose any limit from 5% to 50%.
- **Shows proof.** "Lid closed for 42 min, never slept. Battery 79% to 71%."
- **Cleans up.** Turning it off, quitting or uninstalling puts your settings back.
- **Private.** No account, no tracking, no internet connection.

> [!WARNING]
> **Do not put a running laptop in a bag.** It can get very hot. With *Open without Password* on,
> anyone who opens the lid can use your laptop.

## How it works

| | Lid | Screen lock | After a crash |
|---|---|---|---|
| **Linux** | A systemd-logind block lock | GNOME or freedesktop idle inhibitor | The system releases both at once |
| **Windows** | Sets the power plan's lid action to "Do nothing" | `SetThreadExecutionState` | Your old lid action comes back at the next start |
| **macOS** | `pmset disablesleep` | `caffeinate` | Sleep is allowed again at the next start |

macOS only lets an administrator change that setting. The first time, Shutproof asks for your
password and adds the file `/etc/sudoers.d/shutproof`, which allows exactly two commands:
`pmset -a disablesleep 0` and `pmset -a disablesleep 1`.

## Tested

Every change is built, installed and used on real Windows, macOS and Ubuntu machines. See
[TESTING.md](TESTING.md) for what is covered and **what is not yet**: a real lid has only been closed on
Linux so far. If you try it on a Windows laptop or a MacBook, please
[tell us how it went](https://github.com/shohagranasuvo/shutproof/issues).

## Command line (Linux)

```
shutproof on | off | toggle | status
```

## Remove it

- **Windows:** Settings > Apps > Shutproof > Uninstall.
- **macOS:** turn the switch off, choose Quit in the menu bar, delete the app, then run
  `sudo rm /etc/sudoers.d/shutproof; rm ~/Library/LaunchAgents/Shutproof.plist`.
- **Ubuntu:** `sudo apt remove shutproof`. From the `.tar.gz` or source: `./install.sh --uninstall`.

## Build it yourself

You need [Rust](https://rustup.rs).

```
./install.sh                                  # Linux: build and install, no sudo
cargo build --release -p shutproof-desktop    # Windows and macOS
cargo test --workspace                        # Linux
```

The rules for when to stay awake live in `crates/core` and are shared by every system.
`crates/linux` is the GTK app, `crates/desktop` is the app for Windows and macOS.

## License

[MIT](LICENSE)
