# What is tested

Run by [GitHub Actions](.github/workflows/build.yml) on every change. A release is only published if all of it passes.

| Check | Ubuntu 24.04 | Windows Server 2025 | macOS |
|---|:-:|:-:|:-:|
| 18 tests of the shared rules (battery limit, lock, sleep once, clean stop, refusal) | yes | yes | yes |
| Install from the real download, then remove or restore | yes | yes | yes |
| The system itself confirms: blocked when on, released when off | yes | yes | yes |
| A forced kill does not leave the laptop stuck awake | yes | yes, after restart or `--restore` | yes, after restart or `--restore` |
| The window opens on a real desktop | yes | yes | yes |
| A second copy does not start | yes | yes | yes |
| Closing the window keeps it running, opening it again shows it | | yes | |
| Starts hidden at login, already protecting | | yes | yes |
| Every control, by mouse and by keyboard | by hand | yes | yes |
| Works without administrator rights | by hand | yes | one-time setup, tested |

Also done by hand on an Ubuntu 26.04 laptop with GNOME 50: 200 fast on/off switches, light and dark, and a
short real lid close ("Lid closed for 2 sec, never slept").

# What is not tested yet

Build machines have no lid and no battery, so these need real laptops:

- Closing the lid on a **Windows laptop** or a **MacBook**. The setting is proven to change; the lid itself is not.
- Hours with the lid closed, on any system.
- Going to sleep when the battery reaches the limit with the lid closed. Only the decision is tested.
- Locking the screen on lid close when *Open without Password* is off.
- Linux desktops other than GNOME. KDE Plasma handles the lid itself and may ignore the lock.
- Managed work laptops, where a policy can override the lid setting.

Reports are welcome in [Issues](https://github.com/shohagranasuvo/shutproof/issues): your laptop, your system
version, and what *Last Time* says.
