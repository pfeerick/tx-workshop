# Contributing to TX Workshop

## The clean-room rule

TX Workshop is written independently of EdgeTX, OpenTX and Companion. **Don't contribute code that is copied or adapted from any of them**, including from their forks, and including code that you or an AI tool remember from them. Translating their code to Rust counts as adapting it.

You can work from:

- [the specification](docs/specification.md). It is a copy, so open an issue if something in it is wrong or missing, and don't change it here
- EdgeTX's public user manual
- files that a radio saved
- what a running radio or simulator does

If you need a fact that those don't give you, open an issue and ask. Don't look it up in the source code.

More things must stay out of the repository:

- **EdgeTX's simulator module.** Don't add it to the repository or to builds.
- **EdgeTX's SD card and sound packs**, or anything taken from them. TX Workshop's licence doesn't cover them, and the scripts in them are source code, so don't open those. The names and sizes of the files are fine.
- **Themes from EdgeTX's collection**, or anything taken from them, such as their pictures. Many people made them, and the collection has no licence for all of them. Make up your own themes for tests.
- **Files from someone's radio**, or anything taken from them. They can identify a person. Write your own test files, and say in the pull request where each one came from.

## Set up

You need [Git](https://git-scm.com) and [rustup](https://rustup.rs). The first time you build, rustup installs the Rust version named in `rust-toolchain.toml`.

Then install what your system needs for [GPUI](https://gpui.rs/docs/installation/), the user interface framework.

### Windows

Install [Visual Studio](https://visualstudio.microsoft.com/downloads/) or its Build Tools, with the **Desktop development with C++** workload. It includes the compiler and the Windows SDK. On a PC with an Arm processor, also select the ARM64 build tools.

### macOS

Install Xcode from the App Store. The Command Line Tools alone aren't enough for a normal build, because GPUI compiles its graphics code with Xcode's Metal compiler. Then run:

```sh
sudo xcode-select --switch /Applications/Xcode.app
sudo xcodebuild -license accept
xcrun --sdk macosx metal --version
```

If the last command says that the Metal toolchain is missing, run `xcodebuild -downloadComponent MetalToolchain`.

To work on the app without Xcode, install only the Command Line Tools with `xcode-select --install`, and add `--features gpui_platform/runtime_shaders` to `cargo build`, `cargo run` and `cargo test`. The app then compiles its graphics code each time it starts. `scripts/package.sh` still needs Xcode.

### Linux

On Ubuntu or Debian:

```sh
sudo apt install build-essential pkg-config libfontconfig-dev libwayland-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libvulkan1 libasound2-dev
```

On Fedora:

```sh
sudo dnf install gcc pkgconf-pkg-config fontconfig-devel wayland-devel \
    libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel vulkan-loader \
    alsa-lib-devel
```

You also need a graphics driver with Vulkan or OpenGL. Most desktop systems already have one.

## Build, run and test

These work the same on all three systems:

```sh
git clone https://github.com/pfeerick/tx-workshop.git
cd tx-workshop
cargo run                  # build and start the app
cargo test --workspace     # run all tests
```

To open a card straight away, name its folder: `cargo run -- path/to/card`. It needs a `RADIO` folder with `radio.yml`, and a `MODELS` folder with the model that `currModelFilename` names. Work on a copy of a card, not the card itself.

Press **Simulator** in the app to try the simulated radio. The app keeps the modules that it downloads in a `tx-workshop/simulator` folder, outside this repository: in `~/Library/Application Support` on macOS, `%LOCALAPPDATA%` on Windows and `~/.local/share` on Linux. In a debug build, the first start after a new module takes much longer than in a release build.

The first build takes a few minutes, because it compiles GPUI. Later ones are much faster.

The tests don't need EdgeTX's simulator module. They run a small stand-in, written for this project in `crates/simulator/tests/stand_in.wat`. To check that a real module works on your computer, download one, for the [Jumper T15](https://sim.edgetx.org/edgetx-t15-simulator.wasm) or the [RadioMaster TX16S MK3](https://sim.edgetx.org/edgetx-tx16smk3-simulator.wasm), and run:

```sh
cargo run --release -p tx-workshop-simulator --example try_module -- path/to/module.wasm
```

It saves the radio's screen as `screen.ppm`. If you change `crates/simulator`, also run its tests with the real module of each radio. Set the environment variable `TX_WORKSHOP_MODULE` to the module's full path, then run:

```sh
cargo test --release -p tx-workshop-simulator --test real_module -- --ignored
```

If you change how the app compares the model with the one on the simulated radio, also run this test with the module of a radio that has sticks and a colour screen. Set `TX_WORKSHOP_MODULE` as above, and `TX_WORKSHOP_BOARD` to the radio's name in `radio.yml`, such as `tx16smk3`. Without that, it is a T15:

```sh
cargo test -p tx-workshop a_real_radio -- --ignored
```

The tests for sound don't need speakers and don't make any noise. If you change `crates/sound`, also listen to it on a computer with speakers. It should be smooth, without gaps or clicks:

```sh
cargo run -p tx-workshop-sound --example try_sound
cargo run -p tx-workshop-sound --example try_preview
```

The second one plays the radio's own sounds. With the path of a `.wav` file after `--`, it plays that instead, or says why a radio couldn't.

The tests of `crates/joystick` don't need a joystick either. If you change it, also try it with one, or with a radio that is connected as a USB joystick. Its example lists what is connected and shows what you move:

```sh
cargo run -p tx-workshop-joystick --example try_joystick
```

Windows and macOS should need nothing for it. Most Linux desktops let the person who is logged in use joysticks. If yours doesn't, the example says "Permission denied", and the first line below allows it. Save it in `/etc/udev/rules.d/70-tx-workshop-joystick.rules`, run `sudo udevadm control --reload`, and plug the joystick in again.

Linux passes on only one axis of each kind. A radio can have two sliders, for example, if its USB joystick settings say so. The second line lets the app read them all:

```
SUBSYSTEM=="input", ENV{ID_INPUT_JOYSTICK}=="1", TAG+="uaccess"
KERNEL=="hidraw*", ATTRS{idVendor}=="1209", ATTRS{idProduct}=="4f54", TAG+="uaccess"
```

On Linux, a few more tests plug made-up joysticks into the kernel, and check that it reads them as `crates/joystick` does on Windows and macOS:

```sh
sudo modprobe uhid
sudo --preserve-env=PATH,HOME "$(which cargo)" test --target-dir target/as-root -p tx-workshop-joystick -- --ignored
```

The tests of `crates/packs` make their own small packs, and download nothing. To see what EdgeTX's real packs would change on a card, run the example in that folder. It downloads them to `target/packs`, and changes the card only if you add `write` at the end:

```sh
cargo run -p tx-workshop-packs --example try_packs -- path/to/card t15 2.12.3 en_gb-libby
```

The tests of `crates/themes` make up their own themes, and download nothing. To list the real ones in EdgeTX's collection, run its example. With a card and a theme's name, it shows what that theme would change on the card, and changes it only if you add `write` at the end. The downloads are kept in `target/themes`:

```sh
cargo run -p tx-workshop-themes --example try_themes
cargo run -p tx-workshop-themes --example try_themes -- path/to/card "Dark Theme"
```

A card has another file system than your computer. If you change how `crates/card` writes, also run its tests on a card or an image of one. The tests make their folders in the one that `TMPDIR` names, or `TMP` on Windows. On macOS, for example:

```sh
hdiutil create -size 200m -fs FAT32 -volname TESTCARD testcard.dmg
hdiutil attach testcard.dmg
TMPDIR=/Volumes/TESTCARD cargo test -p tx-workshop-card
hdiutil detach /Volumes/TESTCARD
```

The tests of `crates/firmware` use a stand-in for a radio, and never look for a real one. To try it with a radio, run its example, which only reads. It finds a radio in DFU mode, or one whose bootloader shows its `EDGETX_UF2` drive, and saves a copy of its firmware in a folder:

```sh
cargo run --release -p tx-workshop-firmware --example try_firmware -- find
cargo run --release -p tx-workshop-firmware --example try_firmware -- read target/firmware
```

[EdgeTX's manual](https://manual.edgetx.org/) says how to start DFU mode on each radio. What the computer needs for it:

- **macOS** needs nothing.
- **Linux** needs a rule that lets you use the radio. Save this line as `/etc/udev/rules.d/70-tx-workshop.rules`, run `sudo udevadm control --reload`, and plug the radio in again:

  ```
  SUBSYSTEM=="usb", ATTR{idVendor}=="0483", ATTR{idProduct}=="df11", TAG+="uaccess"
  ```

- **Windows** needs the WinUSB driver for the device `STM32 BOOTLOADER`. [Zadig](https://zadig.akeo.ie/) can install it while the radio is in DFU mode. A radio with an STM32H7 restarts in the middle, and Windows can show it as another device then, which may need the driver too.

If you change what `crates/firmware` accepts, also check it with the files of an [EdgeTX release](https://github.com/EdgeTX/edgetx/releases). Unpack the release's firmware zip outside this repository, and never add a file from it. Each line should name the same radio as the file does:

```sh
cargo run --release -p tx-workshop-firmware --example try_firmware -- check path/to/files/*
```

Never write to a radio to test a change unless you know how to get it going again. The specification says how for each kind of radio.

The tests of `crates/logs` use made-up logs. To see whether it can read real ones, run its example with the folder that they are in. It prints only counts and what went wrong, because logs can show where someone flew. Its output never has a name or a value from a file, so you can put it in an issue:

```sh
cargo run --release -p tx-workshop-logs --example check_logs -- path/to/card/LOGS
```

To look at the reports that `crates/report` makes without starting the app, run its example with a radio's settings file, a model file and an existing folder. It writes `radio.pdf` and `model.pdf` to the folder, and the same reports as web pages. A picture for the model can follow the folder:

```sh
cargo run -p tx-workshop-report --example make_report -- crates/describe/tests/radio.yml crates/describe/tests/glider.yml target
```

To see what `crates/splash` makes of a picture, run its example with the picture, a radio without colour and the name for the new file:

```sh
cargo run -p tx-workshop-splash --example make_splash -- picture.png gx12 target/splash.png
```

If you change how `crates/splash` stores the picture, also run its test with the real modules of a radio with greys and one without, such as the X9D+ 2019 and the GX12. Set `TX_WORKSHOP_MODULE` as above:

```sh
cargo test --release -p tx-workshop-splash --test real_module -- --ignored
```

To make the same ready-to-run app that GitHub Actions builds, run `scripts/package.sh`. It puts the app for your computer in `dist/`, with the licences of the libraries inside it. It needs Python 3. On Windows, run it from Git Bash.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

GitHub Actions runs the same checks, then builds, tests and starts the app on Windows, Linux and macOS, on x64 and arm64. You can download the finished apps from the run's page.

If your change affects how to set up, build, run or test the app, update this file in the same pull request.

### Adding a dependency

Its licence must be compatible with GPL version 3 or later. `deny.toml` lists the licences we accept, and GitHub Actions checks every dependency against it. To check it yourself:

```sh
cargo install --locked cargo-deny
cargo deny check licenses bans sources
```

`scripts/collect-licences.py` adds each Rust library's licence to the ready-to-run apps. If a library brings in code with a licence of its own, such as C code, check that this licence ends up in the package too. If you add other people's work to this repository, such as a font, put its licence next to it and add it to the list in that script.

## Where things are

| Folder | What it holds |
| --- | --- |
| `crates/app` | The app itself, package `tx-workshop` |
| `crates/model` | Reads and edits model files, and reads the radio's settings. No user interface. |
| `crates/describe` | Puts the settings of a model in words, for the screens, reports and comparisons. No user interface. |
| `crates/archive` | Reads and writes zips, and refuses unsafe ones, for the other library crates |
| `crates/card` | Changes files on a card so that nothing is lost if it is pulled out halfway, for the other library crates |
| `crates/download` | Downloads a file or a part of one, for the other library crates |
| `crates/etx` | Opens and saves `.etx` files, and puts them on a card, without a user interface |
| `crates/firmware` | Opens, downloads and saves firmware files, and reads and writes a radio's firmware over USB, without a user interface |
| `crates/joystick` | Reads USB joysticks, gamepads and connected radios, and moves the simulated radio's controls with them, without a user interface |
| `crates/logs` | Reads the radio's log files and prepares them for graphs, without a user interface |
| `crates/packs` | Gets EdgeTX's SD card and sound packs, and puts them on a card, without a user interface |
| `crates/report` | Makes reports of models and of the radio's settings, as PDF files, as pictures of the pages for a preview and as web pages, without a user interface |
| `crates/simulator` | Loads and runs the simulator module, without a user interface |
| `crates/sound` | Plays the simulated radio's sound on the computer's speakers, and tracks and the radio's own sounds without a simulator |
| `crates/splash` | Makes and changes the splash screen of radios without colour, and puts it in a firmware file, without a user interface |
| `crates/themes` | Gets themes from EdgeTX's collection, and puts them on a card, without a user interface |
| `docs` | A copy of the specification |
| `packaging` | Files that go into the ready-to-run apps |
| `scripts` | Scripts to pack the app, collect its libraries' licences and check that it starts |

New folders under `crates/` join the workspace automatically.

## Licence

By contributing, you agree that your work is licensed under the GNU General Public License, version 3 or any later version. Start each source file with `// SPDX-License-Identifier: GPL-3.0-or-later`.
