# TX Workshop

TX Workshop is a desktop app for people who fly with EdgeTX radios. It opens and edits the radio's models, and runs them in a simulated radio, where you can also try other radio settings. New settings are tried in the simulated radio before they go on a card. It knows the 49 radios that EdgeTX has a simulator for, such as the Jumper T15, the RadioMaster TX16S and the RadioMaster GX12. It runs on Windows, Linux and macOS, on x64 and arm64.

**This is an independent project. It is not part of EdgeTX, and the EdgeTX project does not endorse or support it.** It is written from scratch and contains no code from EdgeTX, OpenTX or Companion.

## Where it is now

Development has just started. The app can already:

- open the folder of a radio's SD card, and keep a list of your transmitters, each with a name, its card's folder and its own defaults. You can add one before it has a card
- make a new transmitter without a card, with your stick mode, channel order and internal module
- show the mixes of any model on the card. Choosing one here doesn't change which one is selected on the radio
- choose which model the radio starts with
- look at a report of a model or of the radio's settings, choose its look and sections, and print it or save it as a PDF or a web page
- open `.etx` files, change the models and settings in them, and make new ones from a card
- write the models and settings of an `.etx` file to a radio's card, after showing what changes there
- compare two models, also from two cards or different radios, and see each setting that differs (in the **Tools** menu)
- create, copy and delete models, bring deleted ones back, and put back the copies that the app keeps when it changes them for another owner's ID
- edit, add, move and delete mixes and input lines, and save them without touching any other setting in the file
- name inputs and outputs, and set each output's limits, subtrim, direction, curve and centre
- draw curves by dragging their points, and use them in mixes, input lines and outputs
- set up the model on one page: its name, timers, trims, throttle, pre-start checks, customizable switches with their colours, USB joystick and helicopter, and which pages the radio shows
- edit flight modes with their trims, global variables, logical switches and special functions, with a warning where the radio would do something unexpected
- copy, duplicate and paste mixes, input lines, curves, logical switches, functions and sensors, also between models, and see what is different there
- choose tracks, scripts and the model's picture from the files on the card, and hear a sound or track without the simulator
- arrange the main screens, widgets and top bar of radios with colour, and the telemetry screens of the others
- choose the mixer scripts of a model, with their inputs
- sort models by labels, in the language of the radio
- set up the internal and external transmitter module, the failsafe and the trainer
- set up telemetry sensors, also calculated ones, and the signal alarms and climb tones
- ask which version to keep if the radio changed the same part of the model too
- see every download in one place, or get all card packs, themes, simulators or a release's firmware with one button. See the size of each and whether there is a newer version, and remove those that you don't need
- get EdgeTX's SD card and sound packs, and put them on a card. You see what would change first, and the app keeps a copy of each file that it replaces
- see the themes on a card in their own colours, choose one, and get more from EdgeTX's collection
- show the values of a log file that the radio saved, all in one graph or in one for each unit, with colours of your choice, and list the logs on a card
- find a radio that is connected over USB in DFU mode, or that shows its bootloader's drive, and save a copy of its firmware
- write other firmware to it: one of EdgeTX's releases, a file, or a copy that you saved. **So far this has only been tried with one real radio, a RadioMaster GX12 in DFU mode**, where it took 22 seconds. Other radios, and those that show a UF2 drive, haven't been tried
- draw the splash screen of a radio without a colour screen, which it shows when it starts, write on it, or make it from another picture. It goes into a new firmware file
- show the radio's own settings, its global functions included, in the order of the radio's menus, with a field to find one by its name. You can change them, and save them to the card. The app tries the new settings in the radio's simulator before each save, and keeps a copy of the old file on your computer, which it can put back
- choose where the app keeps backups of the files that it changes, for how long, and whether it keeps them, for the whole app or for one transmitter
- follow the computer's light or dark mode, or always use one of them
- run the model in a simulated radio next to the table, with its screen, keys, sticks, trims, switches, knobs and sound, and customizable switches in the colours of their lights. It can have a window of its own, and the radio's screen can be zoomed in
- watch what the simulated radio works out: its flight mode, channels, logical switches and global variables
- control the simulated radio with a USB joystick, a gamepad, or a real radio that is connected as a joystick. **This has only been tried with made-up joysticks so far**
- send the edited model to the simulated radio, and take over what was changed on it, with the trims that were moved there

Nearly all of these radios have only been tried in the simulator, not with a real radio's card, so work on a copy of yours.

### The simulated radio

The simulator runs EdgeTX's own simulator modules, one for each type of radio. The EdgeTX project makes them and publishes them under the GNU GPL, version 2. **They aren't part of TX Workshop.** Press **Simulator** in the app to download the one for your radio from `sim.edgetx.org`, 5 to 7 MB, or to choose a file that you have. **Simulators** on the first screen lists them all, to update or remove them. Everything else works without them.

The simulated radio works on a temporary copy of your card. Nothing it does reaches the card, or the table, until you say so. It speaks with the voice on your card, or with one that you downloaded in the app.

Below the radio's screen, **Control with** chooses between the mouse and what is connected to the computer. For a real radio, plug it in with a USB cable and choose the joystick there. It sends the channels of its model, not its sticks. The app expects the sticks on the first four channels, in the order that the radio's settings have for new models, so select a simple model on it. If something moves the wrong stick, **Set up** changes that, and the app asks for each stick of a joystick that it can't guess.

Most Linux desktops let you use joysticks. If yours doesn't, the app says "Permission denied" below that choice. Save these two lines in `/etc/udev/rules.d/70-tx-workshop-joystick.rules`, run `sudo udevadm control --reload`, and plug the joystick in again. The second line is for real radios, because Linux passes on only one of two sliders without it:

```
SUBSYSTEM=="input", ENV{ID_INPUT_JOYSTICK}=="1", TAG+="uaccess"
KERNEL=="hidraw*", ATTRS{idVendor}=="1209", ATTRS{idProduct}=="4f54", TAG+="uaccess"
```

If the app says that Linux hides axes of another joystick, add one more line like the second, with the two numbers that the app shows for it.

### SD card and sound packs

The EdgeTX project makes packs with the scripts, widgets, themes and voices that a radio's SD card should have. **They aren't part of TX Workshop**, and its licence doesn't cover them. **SD card** in the list at the side downloads them from EdgeTX's pages on GitHub ([SD card packs](https://github.com/EdgeTX/edgetx-sdcard/releases), [voices](https://github.com/EdgeTX/edgetx-sdcard-sounds/releases)) when you ask for it, and puts them on the open card. Your models and the radio's settings stay as they are. If the card comes out halfway, open it again and the app finishes the change.

### Firmware

EdgeTX's firmware isn't part of TX Workshop either. **Firmware** in the Tools menu downloads it from [EdgeTX's releases](https://github.com/EdgeTX/edgetx/releases) when you ask for it. The app only writes firmware that is for the connected radio, offers to save what the radio has first, and checks what it wrote. If writing stops in the middle, the radio doesn't work until all of it is there. The app remembers that, and the radio's DFU mode is still there to write it again.

**Themes** in the radio's settings shows the themes on your card in their own colours, and gets more from [EdgeTX's collection](https://github.com/EdgeTX/themes) when you ask for it. They aren't part of TX Workshop. Many people made them, so look at a theme's own notes before you pass it on.

## Try a build

Every pull request and every change to `master` builds the app for all six targets:

1. Sign in to GitHub. It only offers these downloads to people who are signed in.
2. Open the latest run on the [Actions page](https://github.com/pfeerick/tx-workshop/actions/workflows/ci.yml).
3. Under **Artifacts**, download the file for your computer. They are kept for 30 days.

| Computer | File |
| --- | --- |
| Mac with Apple silicon | `tx-workshop-macos-arm64.dmg` |
| Mac with an Intel processor | `tx-workshop-macos-x64.dmg` |
| Windows, most PCs | `tx-workshop-windows-x64.zip` |
| Windows on Arm | `tx-workshop-windows-arm64.zip` |
| Linux, most PCs | `tx-workshop-linux-x64.tar.gz` |
| Linux on Arm | `tx-workshop-linux-arm64.tar.gz` |

On a Mac, open the file and drag **TX Workshop** to **Applications**. On Windows or Linux, unpack it and start `tx-workshop.exe` or `tx-workshop`.

The builds aren't signed with a paid developer certificate, so your system may warn you the first time:

- **macOS:** try to open the app once, then go to **System Settings > Privacy & Security** and choose **Open Anyway**. If that isn't offered, run `xattr -dr com.apple.quarantine "/Applications/TX Workshop.app"` in Terminal.
- **Windows:** choose **More info**, then **Run anyway**.

The Linux builds are made on Ubuntu 24.04 and need a system at least as new, with a Vulkan or OpenGL graphics driver and the ALSA sound library (`libasound.so.2`), which most desktop systems have.

## Contribute

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build, run and test the app. Please read its clean-room rule before you write any code.

## Licence

TX Workshop is free software under the GNU General Public License, version 3 or (at your option) any later version. See [LICENSE](LICENSE).

The ready-to-run apps list the libraries they contain, with their licences, in the `licences` folder. On a Mac, they are also inside the app.
