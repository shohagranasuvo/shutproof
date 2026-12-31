# What is tested

Run by [GitHub Actions](.github/workflows/build.yml) on every change. A release is only published if all of it passes.

| Check | Ubuntu 24.04 | Windows Server 2025 | Windows 11 | macOS |
|---|:-:|:-:|:-:|:-:|
| 39 tests of the shared rules: heat, timer, AI tools, battery, lock, clean stop | yes | yes | | yes |
| Install from the real download, then remove or restore | yes | yes | | yes |
| The system itself confirms: blocked when on, released when off | yes | yes | yes | yes |
| Lowers the power and puts it back | by hand | yes | yes | not possible there |
| A forced kill does not leave the laptop stuck awake | yes | after restart or `--restore` | | after restart or `--restore` |
| The timer ends and lets go | yes | rules only | | rules only |
| Finds a running agent and the model a local server has loaded | yes | rules only | | rules only |
| The window opens on a real desktop | yes | yes | | yes |
| A second copy does not start | yes | yes | | yes |
| Starts hidden at login, already protecting | | yes | | yes |
| Every control works by mouse | by hand | yes | | yes |
| Almost no processor time with the window closed, one redraw per reading with it open | by hand | yes | | |
| Works without administrator rights | by hand | | yes | one-time setup, tested |

Also done on an Ubuntu 26.04 laptop (AMD, GNOME 50): the real lid closed for 1, 6 and 9 minutes without
sleeping, 200 fast on/off switches, power lowered and given back with a simulated temperature, and a crash
while the power was lowered.

# What is not tested yet

Build machines have no lid, no battery and no temperature sensor, so these need real laptops:

- Closing the lid on a **Windows laptop** or a **MacBook**. The setting is proven to change; the lid itself is not.
- Low Power Mode on a real Mac. The build Mac does not have it.
- Real heat. The decision and the power change are tested, but with simulated temperatures.
- Temperature and graphics readings on Windows and macOS laptops, and on NVIDIA and Intel graphics.
- Many hours with the lid closed, on any system.
- Going to sleep when the battery reaches the limit with the lid closed. Only the decision is tested.
- Locking the screen on lid close when *Open without Password* is off.
- Linux desktops other than GNOME. KDE Plasma handles the lid itself and may ignore the lock.
- Managed work laptops, where a policy can override the settings.

Reports are welcome in [Issues](https://github.com/shohagranasuvo/shutproof/issues): your laptop, your system
version, and what *Last Time* says.
