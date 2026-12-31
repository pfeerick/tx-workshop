# EdgeTX radio specification

> This is a copy, exported on 31 December 2026. The [live document](https://claude.ai/artifact/FbdrafQDDQixsvDA2k64iQ) is the master copy, so questions and corrections belong there. Don’t edit this file. It has other examples where that one quotes real files. Otherwise it is the same.

This is what a builder needs for TX Workshop, an app to open, edit and save models and settings for EdgeTX radios, and to try them in the simulator. It covers all 49 radios that have a simulator. Rules that follow the screen are given by screen type, such as colourlcd or bw128, and “Screen types” explains those names. Rules that don’t follow the screen are given by radio. Where a rule names neither, it is the same on all radios as far as we know. It holds facts only, with no EdgeTX or Companion code. It was written by a Claude thread that has read their source, so builders must not contact that thread or open that source.

Facts come from EdgeTX commit 55c0344 (version 3.1.0). Each has a letter for how it is known:

- **R**: seen in the running simulator, or in files saved by a radio. R doesn’t mean that every radio was tried. An R without a radio’s name was seen on a colourlcd radio, nearly always the T15 and sometimes only the TX16S. Don’t read it as tested on bw128 or bw212.
- **M**: read from the compiled module’s list of imports and exports
- **S**: read in EdgeTX’s source and not checked by running it

## What the app should do

1. Run on Windows, Linux and macOS, on x64 and arm64, without Qt. Rust with GPUI is the chosen framework.
2. Open a radio’s SD card folder and show the selected model.
3. Show the model’s mixes in a table, and let people edit, add, delete and move them. Also show the radio’s own settings, read-only.
4. Save without losing anything the app doesn’t understand. A setting nobody changed must stay exactly as it was.
5. Run the radio in a simulator next to the table, with its screen, keys, sticks, switches, knobs and buttons, and show the channel outputs.
6. Send edited mixes to the simulated radio.
7. Warn before overwriting mixes that were also changed on the radio.

Old OpenTX `.bin` files are out of scope. How the app looks and is organised is up to the builders. They should not imitate Companion’s screens.

## Screen types

Much of what differs between radios follows the screen. This specification uses these names:

| Name | Screen | Radios | Run in the simulator for this specification |
| --- | --- | --- | --- |
| `bw128` | 128 by 64, black and white | `boxer`, `bumblebee`, `commando8`, `gx12`, `mt12`, `n14`, `pocket`, `t12max`, `t14`, `t20`, `t20v2`, `tpros`, `tprov2`, `tx12mk2`, `v14`, `v14lcd`, `x7access`, `zorro` | `boxer`, `gx12`, `mt12` |
| `bw212` | 212 by 64, 16 greys | `x9d+2019`, `x9e` | Both |
| `colourlcd` | Any colour screen, in the five sizes below | 29 radios | The ones below |
| `c320x240` | 320 by 240 | `gx10`, `pa01`, `v12` | `gx10`, `v12` |
| `c320x480` | 320 by 480, upright | `el18`, `nb4p`, `nv14` | `el18`, `nb4p` |
| `c480x272` | 480 by 272 | `c14`, `f16`, `h17`, `t16`, `t18`, `t18h7`, `tx16s`, `v15`, `v16`, `x10`, `x10express`, `x12s` | `tx16s`, `v16`, `x12s` |
| `c480x320` | 480 by 320 | `gx15`, `pl18`, `pl18ev`, `pl18u`, `st16`, `t15`, `t15h7`, `t15pro`, `t22`, `tx15` | `t15` |
| `c800x480` | 800 by 480 | `tx16smk3` | `tx16smk3` |

- **bw** means `bw128` and `bw212` together.
- The sizes have the same names as the SD card zips. There are two sizes 480 wide and two 320 wide, so use the full name.
- Most tests were on the `t15`. The other radios in the last column were run for some tests only. A few facts in this document name a radio that isn’t in that column, such as the `pa01`.

**What follows the screen type:**

|  | colourlcd | bw212 | bw128 | Known by |
| --- | --- | --- | --- | --- |
| First model file | `model1.yml` | `model00.yml` | `model00.yml` | R |
| Selected model in `radio.yml` | `currModelFilename`, a file name | `currModel`, a number | `currModel`, a number | R on `t15`, `gx12` and `tx16smk3`, rest S |
| `MODELS/labels.yml` | Yes | No | No | R |
| Deleting a model on the radio | Moves it to `MODELS/DELETED` | Removes the file | Removes the file | S |
| Mix with the source `NONE` | Only that line is ignored | No mix after it is used | No mix after it is used | R |
| Main screens in the model | `screenData`, `topbarData` | `screens` | `screens` | R |
| Model picture, `bitmap` | Yes | Yes | No | S |
| A named global variable as a source | `GV1:Rat` | `GV1` | `GV1` | R on `t15`, rest S |
| `lightAutoOff: 0` | Acts as 5 seconds | Stays 0 | Stays 0 | R on `t15`, rest S |
| `backlight_mode_off` | Becomes keys | Stays off | Stays off | R on `t15`, rest S |
| `modelGVDisabled` | Kept | Kept | Turned off again | S |
| What `simuLcdCopy` gives | 16-bit colour | 4 bits a dot | 1 bit a dot | R |
| `simuUiTree…` functions | Yes | No | No | M |

R in this table means it was the same on every radio of that type in the first table that was tested. The mix with `NONE` was tried on 13 radios: `t15`, `tx16s`, `tx16smk3`, `el18`, `nb4p`, `v12`, `gx10`, `x12s`, `boxer`, `gx12`, `mt12`, `x9d+2019` and `x9e`.

**Settings in `radio.yml` that only some types have** (S):

- **colourlcd:** `currModelFilename`, `selectedTheme`, `blOffBright`, `keyShortcuts`, `qmFavorites`, `modelSelectLayout`, `labelSingleSelect`, `labelMultiMode`, `favMultiMode`, `radioThemesDisabled` and `trainerTipOnly`.
- **bw128:** `invertLCD`.

**What goes by radio, and not by screen:** sticks, knobs, sliders, switches, buttons, trims and their order, keys, module types and speeds, antennas, serial ports, battery values, the number of global variables, and which special functions are offered. These are in “Rules for all 49 radios” and the sections that they belong to.

### Limits by screen type

**Limits** depend on the screen and, for sensors and global variables, also on the processor. The names of timers, flight modes, channels, inputs, lines, curves and global variables, and the number of sensors, were tried on the same 13 radios and matched on each (R). The rest is S. Names are in bytes. The radio cuts a longer name and drops sensors past the limit when it saves. The screen size is in `radios.json`.

| Limit | colourlcd | bw212: `x9d+2019`, `x9e` | bw128 |
| --- | --- | --- | --- |
| Model name | 15 | 12 | 10 |
| Timer name | 8 | 8 | 3 |
| Flight mode name | 10 | 10 | 6 |
| Channel name | 6 | 6 | 4 |
| Input name | 4 | 4 | 3 |
| Mix or input line name | 6 | 6 | 6 |
| Curve, global variable, switch or knob name | 3 | 3 | 3 |
| Sensor name | 4 | 4 | 4 |
| Picture name in `bitmap` | 14 | 10 | None |
| Telemetry sensors | 60, or 99 on the newer radios below | 60 | 40 |
| Custom scripts | 9 | 7 | 7 |

- **Global variables:** 15 on the newer radios and 9 on the rest. The newer ones are `c14`, `gx10`, `gx15`, `h17`, `n14`, `pa01`, `st16`, `t15h7`, `t15pro`, `t18h7`, `t22`, `tx15`, `tx16smk3`, `v12` and `v15`. The simulator also gives the number, with `simuGetNumGVars`.
- **The exception:** `n14` has 15 global variables but 40 sensors, because it is a bw128 radio.
- **The same everywhere:** 60 models, 32 channels, 64 mixes, 64 input lines, 32 inputs, 32 curves with 512 points in total, 9 flight modes, 64 logical switches, 64 special functions and 3 timers.
- **Helicopter settings:** all but `mt12` have them.

## SD card

| Fact | Known by |
| --- | --- |
| `RADIO/radio.yml` holds the radio’s settings. On bw radios the number `currModel` gives the selected model. On colourlcd its `currModelFilename` names the selected model’s file, such as `model1.yml`. | R |
| Models are in `MODELS/`, one file each. | R |
| `MODELS/labels.yml` is the radio’s own index of models, on colourlcd only. The app doesn’t need to write it to change mixes. | R |
| `radio.yml` can start with a `checksum` line that covers the rest of the file. The app never writes `radio.yml`, so it can ignore it when reading. See Radio settings below. | R |
| The radio rewrites a model in place, so a reader can catch it half written: the file was empty at first and grew for about 0.1 seconds. Wait until the file stops changing. | R |
| The radio may still have unsaved changes in memory. The simulated radio saves about 1 second after the last change, and each new change restarts that wait. Stopping the simulator properly saves at once. | R |
| The radio can rewrite the selected model when it starts, even if nobody changed it. It did so for 18 of 35 real T15 models. Their mixes stayed the same. It happens 1 to 3 seconds after the start, when some settings are missing from the file, such as customSwitches. | R |

### A full card

`simuCreateDefaults` makes only the settings and the first model, and the radio runs with just those (R). A full card adds the rest. This comes from EdgeTX’s SD card project, read on 27 December 2026.

**Download:** https://github.com/EdgeTX/edgetx-sdcard/releases has one zip for each screen size. Each release also has `sdcard.json`, which names the zip for each radio. The one in `latest` lists all 49. Older releases know fewer. Read that file instead of building the list into the app.

| Zip | Radios | Size |
| --- | --- | --- |
| `bw128x64.zip` | All bw128 radios | 0.05 MB |
| `bw212x64.zip` | `x9d+2019`, `x9e` | 0.1 MB |
| `c320x240.zip` | `gx10`, `pa01`, `v12` | 1.6 MB |
| `c320x480.zip` | `el18`, `nb4p`, `nv14` | 1.4 MB |
| `c480x272.zip` | `c14`, `f16`, `h17`, `t16`, `t18`, `t18h7`, `tx16s`, `v15`, `v16`, `x10`, `x10express`, `x12s` | 3.6 MB |
| `c480x320.zip` | `gx15`, `pl18`, `pl18ev`, `pl18u`, `st16`, `t15`, `t15h7`, `t15pro`, `t22`, `tx15` | 2.2 MB |
| `c800x480.zip` | `tx16smk3` | 2.8 MB |

- The release `latest` follows development, for example https://github.com/EdgeTX/edgetx-sdcard/releases/download/latest/c480x320.zip. It suits the simulator modules, which also follow development. Numbered releases are for released firmware.
- In `sdcard.json`, each item of `targets` has the radio’s name, its short name ending in a dash, and the zip’s name without `.zip`. The short name for `x9d+2019` is `x9dp2019-`.
- Unzip it into the top of the card.

| Folder | What it holds | In the zip |
| --- | --- | --- |
| `THEMES` | Themes | Backgrounds and four themes, colour only |
| `WIDGETS` | Scripts for the main screen | Yes, colour only |
| `TEMPLATES` | Model templates and wizards | Yes, colour only |
| `SCRIPTS` | Lua scripts, in folders such as `TOOLS`, `FUNCTIONS`, `MIXES` and `TELEMETRY` | Yes, differs by zip |
| `SOUNDS` | Voice files, with a folder for each language | Only a note |
| `IMAGES` | The user’s model pictures | Only a note |
| `MODELS`, `RADIO`, `LOGS`, `SCREENSHOTS`, `FIRMWARE` | The user’s own files | Only notes |

- **Voices** are a separate download, from https://github.com/EdgeTX/edgetx-sdcard-sounds/releases. See Sound below.
- **Order:** unzip, add the voices, then let the simulator make `RADIO` and the first model. Never replace a file that is already in `MODELS` or `RADIO`.
- `edgetx.sdcard.version` at the top of the card holds the card’s version. Keep the one from the zip.
- The project has no licence file, and its scripts have different authors. So download the zip for each user, and don’t include it in the app.
- Editing and running a model needs none of this, unless the model uses a script, a voice, a picture or a widget.

**Which release fits:** take the newest one with the same first two numbers as the firmware. The third number needn’t match, because the card and the sounds are released less often than the firmware. This was read on 27 December 2026.

| Firmware | Card | Sounds |
| --- | --- | --- |
| 2.10 | v2.10.5 | v2.10.3 |
| 2.11, such as 2.11.9 | v2.11.5 | v2.11.4 |
| 2.12, such as 2.12.2 | v2.12.3 | v2.12.3 |
| 3.0 and later, and the simulator modules | `latest`, until there is a numbered release | v2.12.3, until there is a newer one |

The matching rule is a recommendation from how the releases are numbered. No file states it.

- **Finding the versions:** GitHub lists every release and its files as JSON at https://api.github.com/repos/EdgeTX/edgetx-sdcard/releases and https://api.github.com/repos/EdgeTX/edgetx-sdcard-sounds/releases. The app may read them. `tag_name` is the version, `prerelease` marks test releases, and each item of `assets` has `name` and `browser_download_url`.
- GitHub allows 60 such requests an hour from one address without signing in. So ask only when the user opens the download page, and keep the answer for a while. If the list can’t be read, offer the newest numbered release.

**The version file:** `edgetx.sdcard.version` is only a note for people and programs. The radio’s firmware never opens it, so a wrong or missing one changes nothing and gives no warning (S for 3.1, R on the T15). It isn’t exact: `latest` and v2.12.0 both have 2.12.

**Compiled scripts:** the radio saves a compiled `.luac` beside each `.lua` it runs, and gives it the same date and time as the `.lua`.

- **A real radio** uses the `.luac` unless the `.lua` has a newer date (S). So it can go on using an old one, when the new `.lua` has the same or an earlier date.
- **The simulator** always prefers the `.lua` (R), so this problem doesn’t show there.
- **When updating**, remove the `.luac` beside each `.lua` that is replaced or removed. The radio makes a new one. Keep a `.luac` that never had a `.lua` beside it, because some scripts come only in that form. The card zips have none.
- Dates in the zips are the day they were built. Keep them when unzipping.

## File format

Model files are a small subset of YAML.

| Fact | Known by |
| --- | --- |
| Each line holds one `key: value`. Nesting is by indentation, with spaces. | R |
| The radio writes Windows line endings (CR LF) and indents nested settings by 3 spaces. | R |
| The radio writes a list item as one space and a dash on a line of its own. The item’s settings follow, indented by 3 spaces. | R |
| Files from other tools can have LF endings, indent by 2 spaces and put an item’s first setting on the dash line. The radio reads them. Expect both styles on one card. | R |
| Quotes around text are optional when reading. The radio writes them. | R |
| Inside quotes, `\xHH` is a byte in hexadecimal. The radio also reads `\b`, `\t`, `\n`, `\f` and `\r`. | S |
| Unknown settings are ignored. If the same setting appears twice, the last one counts. | R |
| A missing number counts as 0, so a mix with no `weight` has no effect. | R |
| The order of settings doesn’t matter. | R |
| An empty list is left out of the file. | R |
| `semver` at the top is the firmware version that wrote the file. Version 3.1.0 also reads files from 2.12.0 and later, and from other radios. | R |
| `header` holds the model’s `name`, of up to 15 bytes on colourlcd, 12 on bw212 and 10 on bw128, with its `bitmap` and `labels`. | R, length S |

When the radio saves, it drops settings it doesn’t know (S). The app must not.

## Mixes

Mixes are the items of the top-level list `mixData`. A model has at most 64 mixes and 32 channels (S).

| Setting | Meaning | Known by |
| --- | --- | --- |
| `destCh` | Channel, counted from 0. CH1 is 0. | R |
| `srcRaw` | Source, see below. `NONE` means the line has no effect. On bw radios it also ends the list, so no mix after it is used. | R |
| `weight` | Percentage from -500 to 500, or a source to take it from | R, limits S |
| `offset` | Percentage from -500 to 500 added after the weight, or a source | R, limits S |
| `mltpx` | `ADD`, `MUL` or `REPL` | R |
| `swtch` | The switch that turns the line on, see below. `NONE` means always on. | R |
| `flightModes` | Nine digits, one for each flight mode, FM0 first. `1` turns the line off in that mode. | R |
| `name` | Up to 6 bytes | S |
| `delayUp`, `delayDown` | Wait before the line turns on or off, in tenths of a second, up to 250 | R for up, rest S |
| `delayPrec` | `1` changes the delays to hundredths of a second | R |
| `speedUp`, `speedDown` | Time for a full move from -100% to 100% or back, in tenths of a second, up to 250. 0 is no limit on speed. | R for up, rest and limits S |
| `speedPrec` | `1` changes the speeds to hundredths of a second | S |
| `carryTrim` | `0` includes the stick’s trim, `1` leaves it out | S |
| `mixWarn` | Warning sound 1 to 3 while the line is active, or 0 for none | S |
| `curve` | A nested `type` and `value`. See Curves below. | S |

### How lines combine

- The first line of a channel sets its value, whatever its `mltpx` says (R).
- `ADD` adds to the value so far. `REPL` replaces it. `MUL` multiplies it, so 50% and then 50% gives 25% (R).
- The radio adds up a channel’s lines correctly even if other channels’ lines are between them (R). It writes them in channel order, so the app should too.

### Older files

Weights and offsets in older files can name global variables as `GV1` to `GV9`, or `-GV1` for the negative. They mean the same as `gv(0)` to `gv(8)` and `!gv(0)` (R for the first variable, rest S).

## Names of sources

A `!` in front inverts a source (R). Which sticks, knobs, sliders, switches, buttons and trims there are depends on the radio, not on its screen. The ones in this table are the T15’s. `radios.json` has the list for each radio, and car radios have other stick names.

| In the file | What it is | Known by |
| --- | --- | --- |
| `I0` to `I31` | The model’s inputs. Their names are in the list `inputNames`: `val` is the name, under the input’s number from 0. In the list expoData, chn is the input that a line belongs to, and `name` names only that line. | R |
| `Rud`, `Ele`, `Thr`, `Ail` | Sticks | R |
| `MIN`, `MAX` | Always -100% and always 100% | R |
| P1, P2 | S1 and S2 knobs | R |
| SA to SF | Switches: up is -100%, middle 0%, down 100% | R |
| SW1 to SW6 | The six buttons: on is 100%, off is -100% | R |
| GR1 | Which button of group 1 is on. With all six in the group, SW1 is -100%, SW6 is 100%, and the rest are evenly spaced. | R |
| T1 to T4 | Trims | S |
| `ch(0)` to `ch(31)` | Channels, counted from 0 | R |
| gv(0) to gv(8) | Global variables, counted from 0. Radios with 15 of them go up to `gv(14)`. As a weight or offset, a value of 30 means 30%. As a source it means 30 out of 1024, about 3%. | R for gv(0), rest S |
| `ls(1)` to `ls(64)` | Logical switches, counted from 1 | S |
| `tr(0)` to `tr(15)` | Trainer channels, only useful when `trainerData` has a `mode` other than `OFF` | S |
| `CYC1` to `CYC3` | Helicopter swash, only useful when `swashR` has a `type` other than `TYPE_NONE` | S |

Other names exist, such as `tele(…)` for telemetry and `Tmr1` for timers. Show an unknown name as it is written, and never change it.

A control that the radio doesn’t have, for example on the T15 `SL1`, `P3` or `SG`, becomes `NONE` once the radio loads and saves the model (R). The app should keep the name and warn that the radio will drop it. A weight or a line’s switch becomes NONE in the same way, an unknown mltpx becomes ADD, and a longer line name is cut to 6 characters (R). This can be in the file 1 to 3 seconds after the start without anyone touching the radio, or only after the next change. The app must not report these as changes made on the radio.

## Names of switches

A `!` in front means “not” (R). The switches and buttons here are the T15’s. Other radios have others, by the same rules.

| In the file | What it is | Known by |
| --- | --- | --- |
| `SA0`, `SA1`, `SA2` | Switch SA up, middle or down. The same goes for the other switches. | R for `SA2`, rest S |
| SW10, SW12 | Button SW1 off or on. The same goes for SW2 to SW6. | R for SW1, rest S |
| `L1` to `L64` | Logical switches | S |
| `FM0` to `FM8` | Flight modes | S |
| TrimRudLeft, TrimRudRight, TrimEleDown, TrimEleUp, TrimThrDown, TrimThrUp, TrimAilLeft, TrimAilRight | A trim button, on while it is held. Files from radios with more trims also have names such as TrimT5Down. | Names R for TrimEleDown and TrimThrDown, rest S |
| `ON` | Always on | R |

On the T15, SA to SD have three positions. SE and SF have two, up and down (R). SF springs back up when released (S).

The model’s `customSwitches` setting says how each of the six buttons works, with a `type`, a `group` and a start state. In a new model all six are in group 1, and SW1 starts on. Pressing a button turns it on and the others in its group off (R).

Only 18 radios have such buttons: those listed for `PUSH_CUST_SWITCH` under Special functions. The `pa01` has four and the rest six (S).

| Setting | Values | Source |
| --- | --- | --- |
| `type` | `2POS` changes with each press, `TOGGLE` is on while held, `NONE` isn’t used, and `GLOBAL` follows the radio’s own setting. Don’t offer `3POS`: the radio keeps it in the file, but the button then does nothing. | R, `GLOBAL` S |
| `group` | `0` for none, or `1` to `3` | R |
| `start` | `START_OFF`, `START_ON` or `START_PREVIOUS`, which uses `state`. A `TOGGLE` button always starts off. | R |
| `state` | `0` or `1`, the last position. The radio writes it, so don’t offer it. | R |
| `cfsGroupOn` | By group from 1, each with a `v`. `1` means one button in the group always stays on. It is a setting and not the radio’s own state, so offer it. | R |

- With `v: 0`, pressing the button that is on turns the whole group off. With `v: 1` it stays on (R).
- A new model has `v: 1` for group 1.
- With `v: 1` and every button on `START_OFF`, all are off until the first press (R).
- In one group, set `START_ON` for one button only and `START_OFF` for the others, or use `START_PREVIOUS` for all. The radio’s own screen keeps to this (S).
- Don’t allow `TOGGLE` in a group with `v: 1`. The radio’s screen changes it to `2POS` (S), and in the simulator such a button stayed on after it was let go (R).
- Older files use `functionSwitchConfig`, `functionSwitchGroup`, `functionSwitchStartConfig` and `functionSwitchLogicalState` instead (S). Keep them as they are.

### Names that people give

People can name many of these. The radio shows the given name instead of the built-in one, and the built-in one if the name is empty (R). Files always use the built-in names for sources and switches (R). The radio cuts a longer name to the length below. These lengths are for colourlcd and bw212. On bw128 inputs have 3, channels 4, flight modes 6 and timers 3 (R).

**How names look on the radio’s screen:**

- On colourlcd radios a named global variable shows both names, as in `GV1:Rat` (R on the T15). Bw radios show only `GV1` as a source (S).
- A stick’s name also replaces its trim’s name (R).
- Without a given name, the radio shows for example `Rud` for a stick, `S1` for a knob, `L01` for a logical switch, `TR1` for a trainer channel, `GR1` for a button group and `01` for the first input (R on the T15). A knob’s label depends on the radio.
- A minus in front means the source is reversed (R).

| What | Where its name is | Longest, in bytes | Known by |
| --- | --- | --- | --- |
| Inputs | Model, `inputNames`: `val`, by number from 0 | 4 | R |
| Channels | Model, `limitData`: `name`, by number from 0 | 6 | R |
| Global variables | Model, the `gvars` that isn’t indented: `name`, by number from 0. The `gvars` inside `flightModeData` holds values. | 3 | R |
| Flight modes | Model, `flightModeData`: `name`, by number from 0 | 10 | R |
| Timers | Model, `timers`: `name`, by number from 0 | 8 | R |
| Buttons SW1 to SW6 | Model, `customSwitches`: `name`, by `SW1` to `SW6`. See below. | 3 | R |
| Curves | Model, `curves`: `name`, by number from 0 | 3 | S |
| Telemetry sensors | Model, `telemetrySensors`: `label`, by number from 0 | 4 | S |
| Switches SA to SF | `radio.yml`, `switchConfig`: `name`, by `SA` to `SF` | 3 | R |
| Knobs S1 and S2 | `radio.yml`, `potsConfig`: `name`, by `P1` and `P2` | 3 | R |
| Sticks | `radio.yml`, `sticksConfig`: `name`, by number: 0 rudder, 1 elevator, 2 throttle, 3 aileron. The list is missing if no stick has a name. | 3 | R |

Logical switches have no names. The radio drops a `name` there when it saves (R).

A button’s name comes from the model, unless its `type` in `customSwitches` is `GLOBAL`. Then it comes from `switchConfig` in `radio.yml`. If the type isn’t `GLOBAL` and the model’s name is empty, the radio shows `SW1` and so on, even if `radio.yml` has a name for that button (R).

## Inputs

Input lines are the items of the top-level list `expoData`, sorted by `chn`. A model has at most 64 lines and 32 inputs (S).

| Setting | Meaning | Known by |
| --- | --- | --- |
| `chn` | The input the line belongs to, counted from 0 | R |
| `srcRaw` | Source, as for mixes | R |
| `mode` | The side of the source the line works on: `3` both, `2` zero and above, `1` below zero | R |
| `weight`, `offset` | Percentage from -100 to 100, or a source to take it from | R, limits S |
| `curve` | A nested `type` and `value`, see Curves | R |
| `swtch`, `flightModes` | As for mixes | R for `swtch`, `flightModes` S |
| `trimSource` | `0` uses the stick’s own trim, `1` none, `-1` to `-4` trim T1 to T4 | R for 0, -2 and -3, rest S |
| `scale` | Only for a telemetry source: the sensor value that counts as 100%, with the sensor’s decimals. `200` is 20.0 V for a sensor with one decimal. | R |
| `name` | Names this line only, up to 6 bytes | S |

- An input uses only its first line whose switch, flight mode and side all match (R for switch and side). So a line without a switch belongs last.
- The curve comes first, then the weight, then the offset (R).
- If no line matches, the input is 0 (S).
- A negative weight or a falling curve also reverses the trim (S).

## Outputs

`limitData` holds one entry for each channel, by number from 0. A channel without an entry has the default values.

| Setting | Meaning | Known by |
| --- | --- | --- |
| `min` | Lower limit in tenths of a percent, stored as the difference from -100%. `0` is -100%, `500` is -50%, `-300` is -130%. | R |
| `max` | Upper limit in the same way, as the difference from 100%. `0` is 100%, `-300` is 70%, `300` is 130%. | R |
| `offset` | Subtrim in tenths of a percent, -1000 to 1000 | R, limits S |
| `symetrical` | How the subtrim works, see below. The spelling is the file’s. | R |
| `revert` | `1` reverses the channel | R |
| `curve` | `0` for none, or a curve’s number counted from 1. A negative number is the curve read from right to left. | R |
| `ppmCenter` | Difference from a 1500 µs centre, -500 to 500. It doesn’t change the channel’s percentage. | R, limits S |
| `name` | Up to 6 bytes, or 4 on bw128 | R |

- `min`, `max` and `offset` can also name a global variable, such as `GV1` or `-GV1`. Then its value is a whole percentage, not a difference: 30 is a limit of 30% (R).
- The order is curve, then subtrim and limits, then reverse (R).
- With `symetrical: 0`, full stick still reaches both limits, so the two sides get different slopes. A 20% subtrim gives 60% at half stick and 100% at full. With `1`, both sides keep their slope and the result is cut off at the limits: 70% at half stick, and -80% at full stick the other way (R).
- The radio offers limits beyond 100% only when the model’s `extendedLimits` is `1`, and then up to 150% (S). It still obeys a larger limit from the file when `extendedLimits` is `0` (R). The app should only offer what the radio offers. The lower limit goes no higher than 0%, and the upper no lower than 0% (R). Resetting a channel on the radio puts every setting back to its default but keeps the name (R).

## Curves

Inputs and mixes have a `curve` with a `type` and a `value`. The value can be a number or a source.

| `type` | `value` | Known by |
| --- | --- | --- |
| `0` Differential | -100 to 100. A positive number makes the negative side smaller, a negative number the positive side. With 40, full stick gives 100% and -60%. | R |
| `1` Expo | -100 to 100. 50 gives 31% at half stick, -50 gives 69%. 0 is a straight line. | R |
| `2` Function | `1` x above 0, otherwise 0. `2` x below 0, otherwise 0. `3` x without its sign. `4` 100% above 0, otherwise 0. `5` -100% below 0, otherwise 0. `6` 100% above 0, otherwise -100%. | R |
| `3` Custom curve | A curve’s number counted from 1, or negative to read it from right to left. `0` is none. | R |

### Custom curves

`curves` holds up to 32 curves by number from 0 (S):

| Setting | Meaning | Known by |
| --- | --- | --- |
| `type` | `0` for evenly spaced points, `1` for points at chosen positions | R |
| `smooth` | `1` for a rounded line, `0` for straight lines between points | R |
| `points` | The number of points minus 5. A curve has 2 to 17 points, so -3 to 12. | R, limits S |
| `name` | Up to 3 bytes | R |

The points’ values are in a separate top-level `points`, a single list for all curves together. Each item is `val`, -100 to 100, by number from 0. Items that are 0 are left out (R).

- The curves’ values follow each other in curve order, without gaps. A curve that isn’t in the file still takes 5 places (R). So the first value of a curve is found by adding up the sizes of all curves before it.
- With evenly spaced points, a curve of n points takes n places, for the heights from left to right (R).
- With chosen positions, it takes n heights and then n-2 positions. The first and last positions are always -100 and 100 and aren’t stored (R). Positions must not go down from left to right (S).
- When a curve’s size or type changes, move the values of every later curve. Otherwise those curves change shape (S, follows from the storage above).
- The list has 512 places (S). With all 32 curves at 5 points, 160 are in use.

## Flight modes and global variables

`flightModeData` holds flight modes FM0 to FM8 by number.

| Setting | Meaning | Known by |
| --- | --- | --- |
| `name` | Up to 10 bytes, or 6 on bw128 | R |
| `swtch` | The switch that selects it. FM0 has none. | R |
| `fadeIn`, `fadeOut` | Tenths of a second, 0 to 250 | R, limits S |
| `trim` | By trim number: 0 rudder, 1 elevator, 2 throttle, 3 aileron. Each has a `value` and a `mode`. | R for 0 to 2, aileron S |
| `gvars` | By global variable number from 0, each with a `val` | R |

- The lowest-numbered mode from FM1 to FM8 whose switch is on is active. If there is none, FM0 is (R).
- A change between modes takes the old mode’s `fadeOut` or the new mode’s `fadeIn`, whichever is longer. Outputs, trims and global variables all move smoothly (R).
- A trim’s `value` is -128 to 128, or -512 to 512 when the model’s `extendedTrims` is `1` (S). A value of 40 moves the stick’s inputs by about 8% (R).

A trim’s `mode` in FM1 to FM8:

| `mode` | Meaning | Known by |
| --- | --- | --- |
| 2 × n | Uses the trim of FM n. If n is the mode itself, it has its own trim. | R |
| 2 × n + 1 | The trim of FM n plus its own `value` | R |
| 18 | No trim. The trim buttons act as a three-position switch. | No trim R, buttons S |
| 31 | No trim | R |

A global variable’s `val` in a flight mode:

- -1024 to 1024 is its own value (R, limits S).
- 1025 or more uses the value of another flight mode: 1025 is the first mode, 1026 the second, and so on, not counting the mode itself. In FM1, 1025 is FM0 and 1026 is FM2 (R).
- A variable missing from FM1 to FM8 uses FM0’s value, and the radio leaves out 1025 when it saves (R).
- FM0 always has its own values (S).

The top-level `gvars` holds each variable’s properties, by number from 0:

| Setting | Meaning | Known by |
| --- | --- | --- |
| `name` | Up to 3 bytes | R |
| `min` | The lowest value plus 1024. `0` is -1024 and `1014` is -10. | R |
| `max` | 1024 minus the highest value. `0` is 1024 and `974` is 50. | R |
| `prec` | `1` shows one decimal, so a stored 30 is 3.0, also when used as a weight | R |
| `unit` | `0` none, `1` percent | S |
| `popup` | `1` shows a message on the radio when it changes | S |

## Logical switches

`logicalSw` holds up to 64 logical switches by number from 0, so `0` is `L1`.

| Setting | Meaning | Known by |
| --- | --- | --- |
| `func` | The function, see below | R |
| `def` | Its values, as one text with commas | R |
| `andsw` | A switch that must also be on. `NONE` is ignored. | R |
| `delay` | Turns on only after this many tenths of a second, 0 to 250. Not used by `FUNC_EDGE`. | R, limits and `FUNC_EDGE` S |
| `duration` | Turns off again after this many tenths of a second, 0 to 250. `0` is no limit. | R, limits S |
| `lsPersist` | For `FUNC_STICKY`: `1` keeps its state when the radio restarts | R |
| `lsState` | The state the radio saved. The app shouldn’t offer it for editing. | R |

| `func` | `def` | On when | Known by |
| --- | --- | --- | --- |
| `FUNC_NONE` | empty | Never. The switch isn’t used. | S |
| `FUNC_VEQUAL` | source,number | They are equal | R |
| `FUNC_VALMOSTEQUAL` | source,number | They are nearly equal, within 1 when tested with a stick | R |
| `FUNC_VPOS`, `FUNC_VNEG` | source,number | The source is above, or below | R |
| `FUNC_APOS`, `FUNC_ANEG` | source,number | The same, ignoring the source’s sign | R |
| `FUNC_DIFFEGREATER` | source,number | The source has moved by at least the number since it was last on. A negative number means downwards. | R |
| `FUNC_ADIFFEGREATER` | source,number | The same, in either direction | R |
| `FUNC_EQUAL`, `FUNC_GREATER`, `FUNC_LESS` | source,source | The first is equal to, above or below the second | R |
| `FUNC_AND`, `FUNC_OR`, `FUNC_XOR` | switch,switch | Both, at least one, or exactly one is on | R |
| `FUNC_STICKY` | switch,switch | The first switch turns it on when it comes on, the second turns it off | R |
| `FUNC_EDGE` | switch,min,max | A short pulse, see below | R |
| `FUNC_TIMER` | on,off | Keeps going on and off for these times, in tenths of a second | R |

**Names on the radio**, in the order of its list (R on the T15 and MK3):

| `func` | Name |
| --- | --- |
| `FUNC_NONE` | --- |
| `FUNC_VEQUAL` | a=x |
| `FUNC_VALMOSTEQUAL` | a\~x |
| `FUNC_VPOS` | a>x |
| `FUNC_VNEG` | a\<x |
| `FUNC_APOS` | \|a\|>x |
| `FUNC_ANEG` | \|a\|\<x |
| `FUNC_AND` | AND |
| `FUNC_OR` | OR |
| `FUNC_XOR` | XOR |
| `FUNC_EDGE` | Edge |
| `FUNC_EQUAL` | a=b |
| `FUNC_GREATER` | a>b |
| `FUNC_LESS` | a\<b |
| `FUNC_DIFFEGREATER` | Δ≥x |
| `FUNC_ADIFFEGREATER` | \|Δ\|≥x |
| `FUNC_TIMER` | Timer, or Tim on bw128 (S) |
| `FUNC_STICKY` | Sticky, or Stky on bw128 (S) |

- **`NONE` counts as on in `FUNC_AND`, `FUNC_OR` and `FUNC_XOR`** (R for the first two, `FUNC_XOR` S). `FUNC_OR` with one empty switch is therefore always on. The app should warn about it.
- In `FUNC_STICKY`, an empty switch does nothing (R).
- `FUNC_EDGE` with `min` and `max` in tenths gives a pulse when the switch is released after being on for at least `min` and at most `max` (R). With `-` as `max` there is no upper limit (R). With `<` the pulse comes as soon as `min` is reached, without waiting for the release (R). `min` can be 0 (R).
- The pulses last about a tenth of a second, or as long as `duration` (R).
- `FUNC_TIMER` times go from 1 to 1750 tenths. The radio offers steps of 1 below 20, 5 below 600 and 10 above. `FUNC_EDGE` uses the same steps (S).
- Numbers are percentages for sticks, inputs and channels. For telemetry they include the sensor’s decimals, so 12.3 V is `123` (R). For global variables they are the stored number (R), and for timers seconds (S).
- A comparison with telemetry is false until the sensor has data, and again when the connection is lost (R).

**The numbers the radio offers** when comparing a source with a number:

| Source | Lowest to highest | Known by |
| --- | --- | --- |
| Sticks, inputs, knobs, switches, trainer, `MIN`, `MAX` | -100 to 100 | R |
| Channels | -100 to 100, or -150 to 150 when `extendedLimits` is `1` | S |
| Trims | -128 to 128, or -512 to 512 when `extendedTrims` is `1` | S |
| Global variables | The variable’s own lowest and highest value | R |
| Timers | -32399 to 32399 seconds | R |
| `TX_VOLTAGE` | 0 to 255, in tenths of a volt | R |
| `TX_TIME` | 0 to 1439, in minutes | R |
| Telemetry sensors | -30000 to 30000 | R |

The function changes the range:

- `FUNC_APOS` and `FUNC_ANEG` start at 0 (R).
- `FUNC_DIFFEGREATER` goes from minus to plus the distance between the lowest and highest, at most 30000 (R). `FUNC_ADIFFEGREATER` goes from 0 to that distance (S).
- For `FUNC_EDGE`, `min` goes from 0 to 1750 (S), and `max` from the step above `min` to 2750 (R for the 2750).

A trim of 128 counts as 100, so a trim is above 99 but not above 100 at its normal end (R). With extended trims, 512 counts as 400 (R). The radio doesn’t correct a number outside the range when it loads a model, but its edit screen does (S).

## Special functions

`customFn` holds up to 64 special functions by number from 0. Each has `swtch`, `func` and `def`. The radio drops one whose `swtch` is `NONE` when it saves (R). `radio.yml` can have its own `customFn` for all models (S).

`def` is one text with commas. After the values below comes the on or off setting, `1` or `0`. Functions marked “repeat” then have a third part: `1x` plays once, `!1x` plays once but not when the radio starts, and a number is the seconds between repeats, up to 60 (R for the forms, the rest S).

| `func` | Values in `def` | Known by |
| --- | --- | --- |
| `OVERRIDE_CHANNEL` | channel from 0, percentage. With several active for one channel, the last one wins. | R |
| `TRAINER` | `sticks`, one stick’s name, or `chans` | Form R |
| `INSTANT_TRIM` | none. Copies stick positions into the trims, except throttle. Only for sticks used through an input. | R |
| `RESET` | `Tmr1` to `Tmr3`, `All`, `Tele`, `Trims`, or a sensor’s number from 0 | Form R, `Tmr1` and `Trims` tested |
| `SET_TIMER` | `Tmr1` to `Tmr3`, seconds | R |
| `ADJUST_GVAR` | variable from 0, how, value. See below. | R |
| `VOLUME`, `BACKLIGHT` | source | Form R |
| `SET_FAILSAFE` | `Int` or `Ext` | Form R |
| `PLAY_SOUND` | a sound’s name, repeat | Form R |
| `PLAY_TRACK` | file name of up to 8 bytes without extension, repeat | Form R |
| `PLAY_VALUE` | source, repeat | Form R |
| `BACKGND_MUSIC` | file name, as above | Form R |
| `PLAY_SCRIPT`, `RGB_LED` | file name, then after the on or off setting `On` to keep running or `1x` for once | Form R |
| `HAPTIC` | pattern `0` to `3`, repeat | Form R |
| `LOGS` | tenths of a second between lines, 1 to 255 | Form R |
| `SET_SCREEN` | screen from 1, repeat. On colourlcd it is one of the model’s main screens (S). On bw, `1` to `4` are the telemetry screens and `0` goes back to the main screen (R on the GX12 and X9D+ 2019, as TX Workshop saw). On bw, a screen of type `NONE` can’t be opened, and nothing happens while a menu is open (S). | Form R |
| `PUSH_CUST_SWITCH` | button from 0, tenths of a second to hold it, 0 to 255 | R, hold time S |
| `BACKGND_MUSIC_PAUSE`, `VARIO`, `SCREENSHOT`, `RACING_MODE`, `DISABLE_TOUCH`, `DISABLE_KEYS`, `DISABLE_AUDIO_AMP`, `RANGECHECK`, `BIND`, `TEST` | none. `def` is only `1` or `0`. | Form R |

**Names on the radio** (R on the T15 and MK3, apart from `LCD_TO_VIDEO` and the names for other radios, which are S):

| `func` | Name |
| --- | --- |
| `OVERRIDE_CHANNEL` | Override |
| `TRAINER` | Trainer |
| `INSTANT_TRIM` | Instant Trim |
| `RESET` | Reset |
| `SET_TIMER` | Set |
| `ADJUST_GVAR` | Adjust |
| `VOLUME` | Volume |
| `SET_FAILSAFE` | Set Failsafe |
| `RANGECHECK` | Range Check |
| `BIND` | Module Bind |
| `PLAY_SOUND` | Play Sound |
| `PLAY_TRACK` | Play Track |
| `PLAY_VALUE` | Play Value |
| `PLAY_SCRIPT` | Lua Script |
| `BACKGND_MUSIC` | BgMusic |
| `BACKGND_MUSIC_PAUSE` | BgMusic \|\| |
| `VARIO` | Vario |
| `HAPTIC` | Haptic |
| `LOGS` | SD Logs |
| `BACKLIGHT` | Backlight, or Brightness on `bumblebee`, `gx12`, `n14`, `t14`, `t20`, `t20v2`, `tpros`, `tprov2` and `v14` |
| `SCREENSHOT` | Screenshot |
| `RACING_MODE` | Racing Mode |
| `DISABLE_TOUCH` | No Touch |
| `DISABLE_KEYS` | No Keys |
| `SET_SCREEN` | Set Main Screen |
| `DISABLE_AUDIO_AMP` | Audio Amp Off (R on the T15) |
| `RGB_LED` | RGB leds |
| `LCD_TO_VIDEO` | LCD to Video |
| `PUSH_CUST_SWITCH` | Push CS |

The radio shows the name of a function it doesn’t offer, if a file has it. `RANGECHECK` is an example.

Bw128 radios use shorter names for some: Overr., Ply Trk, Play Val and Lua. All bw radios have Set Screen instead of Set Main Screen (S).

**Functions a radio doesn’t offer:** some aren’t in the radio’s list. Leave them out there too, but keep one that a file already has. The rules are S for all 49 radios. On the T15 and MK3, `TEST` shows as ---, and so does `DISABLE_AUDIO_AMP` on the MK3 (R).

| `func` | Offered on |
| --- | --- |
| `TEST`, `RANGECHECK`, `BIND` | None |
| `DISABLE_AUDIO_AMP` | All except `gx10`, `gx15`, `n14`, `pl18`, `pl18ev`, `tx15`, `tx16smk3`, `x7access`, `x9d+2019`, `x9e` and `x12s` |
| `RGB_LED` | `c14`, `gx10`, `gx12`, `gx15`, `mt12`, `n14`, `nb4p`, `pa01`, `pl18`, `pl18ev`, `pl18u`, `st16`, `t14`, `t15h7`, `t15pro`, `t18h7`, `t22`, `tx15`, `tx16smk3`, `v12`, `v14`, `v14lcd`, `v15` and `v16` |
| `PUSH_CUST_SWITCH` | `bumblebee`, `gx10`, `gx12`, `gx15`, `pa01`, `st16`, `t15`, `t15h7`, `t15pro`, `t18h7`, `t20`, `t20v2`, `t22`, `tprov2`, `tx15`, `tx16smk3`, `v12` and `v15` |
| `DISABLE_TOUCH` | All colourlcd radios |
| `DISABLE_KEYS` | All except `el18`, `nb4p`, `nv14`, `pa01`, `pl18`, `pl18ev`, `pl18u` and `v12`, and only while keyLockEnabled is 1 in radio.yml |
| `LCD_TO_VIDEO` | `f16` only. Its `def` is only `1` or `0`. |

`OVERRIDE_CHANNEL`, `ADJUST_GVAR` and `PUSH_CUST_SWITCH` are offered only in a model, not in the `customFn` of `radio.yml` (S).

**The numbers the radio offers** in special functions:

| Value | Lowest to highest | Known by |
| --- | --- | --- |
| `OVERRIDE_CHANNEL` percentage | -100 to 100, or -150 to 150 when `extendedLimits` is `1` | R |
| `SET_TIMER` seconds | 0 to 32399 | R |
| `ADJUST_GVAR` with `Cst` | The variable’s own lowest and highest value | R |
| `ADJUST_GVAR` with `IncDec` | From minus to plus the distance between the variable’s lowest and highest value | R |

**The app must check these itself**, because the radio doesn’t correct them when it loads a file (R). An override of 600% was sent to the channel as 600%, and 40000 seconds was saved as 4294941760.

- “Form R” means the radio read and saved `def` unchanged. What the function does was not tested.
- Sounds: `Bp1`, `Bp2`, `Bp3`, `Wrn1`, `Wrn2`, `Chee`, `Rata`, `Tick`, `Sirn`, `Ring`, `SciF`, `Robt`, `Chrp`, `Tada`, `Crck`, `Alrm` (R for `Bp1`, `Bp2`, `Wrn1`, `Tick` and `Tada`, rest S).
- `ADJUST_GVAR` has five ways: `Cst` with a number, `Src` with a source as a percentage, `SrcRaw` with a source where 100% is 1024, `GVar` with another variable such as `gv(2)`, and `IncDec` with a step added each time the switch comes on (R). The result stays within the variable’s limits, and is saved in the flight mode (R).
- In `GVar`, write `gv(2)`, not `2`. The radio reads a bare number as `gv(0)` (R).
- Quote `def` if a file name is in it. A file name shorter than 8 bytes may be followed by `\x00` marks up to 8. Older files have these, and the radio reads both forms (R).
- An older `def` can lack the repeat part. Its last number is then the repeat, and the function is on: 2,5 becomes 2,1,5 (R). A 0 becomes 1x, so it does not mean off. For functions without a repeat, the last part is the on or off setting. Without it, the function is on (R).
- An unknown `func` becomes `OVERRIDE_CHANNEL`, and it can be on. If its values start with two numbers, the radio reads them as a channel and a percentage, and turns it on unless the third part is something other than 1. So 5,1 holds channel 6 at 1% while the switch is on. Otherwise it is off (R). The app should show such a function as unknown, keep it as written, and warn before running or copying the model to a radio.
- Tracks and music are `.wav` files in the language’s folder, such as `SOUNDS/en`. Function scripts are in `SCRIPTS/FUNCTIONS` and light scripts in `SCRIPTS/RGBLED` (S).
- `DISABLE_KEYS` only works when the radio’s key lock setting is on (S).

**The tones of `PLAY_SOUND`.** Each step is a tone and then a pause. The values are from the firmware (S). TX Workshop measured the sounds in all 49 simulators and found them the same on each (R). The same code runs on real radios, and the values were the same in 2.8.5, 2.10.6, 2.11.5 and 2.12.6 (S). No real radio was tested.

| Sound | Steps: pitch, tone and pause, how many times |
| --- | --- |
| `Bp1` | 2250 Hz, 60 and 20 ms, once |
| `Bp2` | 2250 Hz, 120 and 20 ms, once |
| `Bp3` | 2250 Hz, 200 and 20 ms, once |
| `Wrn1` | 2850 Hz, 120 and 40 ms, 3 times |
| `Wrn2` | 3150 Hz, 120 and 40 ms, 3 times |
| `Chee` | 3150 Hz and rising by 20 Hz every 10 ms, 80 and 20 ms, 3 times |
| `Rata` | 3750 Hz, 40 and 80 ms, 11 times |
| `Tick` | 3750 Hz, 40 and 400 ms, 3 times |
| `Sirn` | 450 Hz and rising by 20 Hz every 10 ms, 160 and 40 ms, 3 times |
| `Ring` | 3000 Hz, 40 and 20 ms, 11 times. Then 40 and 80 ms, twice. Then 40 and 20 ms, 11 times |
| `SciF` | 2550 Hz and falling by 10 Hz every 10 ms, 80 and 20 ms, 3 times. Then 1950 Hz and rising by 10 Hz every 10 ms, 80 and 20 ms, 3 times. Then 2250 Hz, 80 and 20 ms, once |
| `Robt` | 2250 Hz, 40 and 20 ms, twice. Then 1650 Hz, 120 and 20 ms, twice. Then 2550 Hz, 120 and 20 ms, twice |
| `Chrp` | 3450 Hz, 40 and 20 ms, 3 times. Then 3870 Hz, 40 and 20 ms, 4 times |
| `Tada` | 1650 Hz, 80 and 40 ms, once. Then 2850 Hz, 80 and 40 ms, once. Then 3450 Hz, 64 and 36 ms, 3 times |
| `Crck` | 2550 Hz, 40 and 80 ms, 4 times. Then 40 and 160 ms, twice. Then 40 and 80 ms, 4 times |
| `Alrm` | 1650 Hz, 32 and 68 ms, 3 times. Then 2250 Hz, 64 and 156 ms, twice. Then 1650 Hz, 64 and 76 ms, 3 times. Then 2250 Hz, 32 and 168 ms, twice |

A rising or falling tone starts again from its first pitch each time. Three settings in `radio.yml` change the sounds (S):

- **`speakerPitch`** is added to every pitch.
- **`beepLength`** changes the tones but not the pauses: 0 is a third, 1 is half, 2 is normal, 3 is double and 4 is three times as long.
- **`beepMode`:** with `mode_quiet` or `mode_alarms`, `PLAY_SOUND` is silent.

The tones have some overtones, so a plain sine wave sounds a little softer than the radio.

### SD log files

`LOGS` writes a text file with commas between the values into the card’s `LOGS` folder. The first line has the headings, and each later line has one moment. The columns were seen in the simulator for the `t15`, `gx12`, `mt12` and `nb4p` (R). The rest is S. Older versions were only read, not run. Those are 2.8.0 to 2.12.6 and 3.0.0-rc2.

**Columns, in this order:**

1. `Date` and `Time`, such as `2026-12-28` and `06:17:34.780`. The last digit of the time is always 0.
2. The telemetry sensors that have `logs` set to 1. The heading is the sensor’s name and its unit, such as `RxBt(V)`. A sensor without a unit has only its name.
3. The sticks, then the knobs and sliders, from -1024 to 1024.
4. The switches: -1 is up, 0 is the middle and 1 is down. The heading is the person’s own name for the switch, if it has one.
5. `LSW`, all 64 logical switches as one number in hex. The lowest bit is `L1`.
6. `CH1(us)` to `CH32(us)`, the channels in microseconds.
7. `TxBat(V)`, the transmitter’s battery.

**The file’s name** is the model’s name, the date and the time, such as `MODEL01-2026-12-28-061734.csv`. A model without a name is called `MODEL01`, with the word for “model” in the firmware’s language, such as `MODELL01` or `模型01`.

**Without a clock:** only the `commando8` has none, in every version checked. Its files are named only after the model, so each later flight is added to the same file. There is no `Date` column. `Time` counts hundredths of a second since the radio was switched on, so it starts again within the file.

**What changed between versions:**

| What | Older | Newer |
| --- | --- | --- |
| Stick headings | 2.8 and 2.9: in the firmware’s language, see below | From 2.10: `Rud`, `Ele`, `Thr`, `Ail` in every language. Car radios have `ST`, `TH` |
| Knobs and sliders | 2.8 and 2.9: all that the radio type can have, even if they are missing or turned off. Names are those on the radio, such as `S1`, `6P` or `LS` | From 2.10: only those that are present and turned on. Names are those in the model file, such as `P1` or `SL1` |
| Buttons `SW1` to `SW6` | 2.10, 2.11: no column. 2.8 and 2.9 had them on the `tpro` | From 2.12: a column each |
| No connection, or a sensor’s value is too old | Up to 2.10: the last value is written again | From 2.11: 0 or empty, also for calculated sensors |
| One file a day (`oneLogPerDay`) | Not there | 2.11.6 and later 2.11 versions, and from 2.12.1. Not in 2.12.0. The name then has no time |
| Characters in the model’s name | Up to 2.10.1: written as they are | From 2.10.2: `" : \ / < > ? *` become `_` |
| Milliseconds and microseconds | 2.8: `mS`, `uS` | From 2.9: `ms`, `us`. The Taiwanese firmware still has `mS`, `uS` |
| While USB is connected | 2.8 and 2.9.0: keeps logging | From 2.9.1: stops |

The date, the time, the values and the order of the columns are the same in all these versions.

**Languages:** `Date`, `Time`, `LSW`, `CH1(us)` and `TxBat(V)` are never translated. In 2.8 and 2.9 the sticks are. These names were read from 2.8.5, in the order rudder, elevator, throttle, aileron:

| Language | Stick headings |
| --- | --- |
| Czech | `Smě`, `Výš`, `Pln`, `Kři` |
| Danish | `Sid`, `Høj`, `Gas`, `Kræ` |
| French | `Dir`, `Prf`, `Gaz`, `Ail` |
| German | `Sei`, `Höh`, `Gas`, `Que` |
| Italian | `Dir`, `Ele`, `Mot`, `Ale` |
| Polish | `SK`, `SW`, `Gaz`, `Lot` |
| Portuguese | `Lem`, `Pfd`, `Mot`, `Ail` |
| Swedish | `Rod`, `Hjd`, `Gas`, `Ske` |
| All others | `Rud`, `Ele`, `Thr`, `Ail` |

A unit is cut to its first 3 bytes. French firmware from 2.9 has `km/` for km/h. Ukrainian firmware has a cut-off letter for knots, so its heading isn’t valid UTF-8. Read such a file anyway. Japanese 2.8 and 2.9.0 write `@C`, `@F` and `@` for degrees.

**Reading a file safely, in every version:**

- The headings are written only when the file is empty. If a sensor appears, or its `logs` setting changes, while the file is open, later lines have other columns than the headings.
- Radios add to a file that already exists. With one file a day, or without a clock, one file can hold several flights with different columns.
- So compare the number of values in each line with the number of headings. If they differ, count from the end: from the sticks onward the columns stay the same, unless the hardware settings changed. Equal numbers don’t prove that the sensors are the same.
- A GPS sensor is one column with latitude, a space and longitude, and is empty without a position. A text sensor is in double quotes, and a quote inside it isn’t marked.

## Mixer scripts

A mixer script is a Lua program that reads inputs and gives outputs, which mixes can use as sources. The files are in `SCRIPTS/MIXES`. The model lists its scripts in `scriptsData`. The points marked R were seen in the simulated T15 and Boxer. None was tested on a real radio.

```
scriptsData:
   0:
      file: "myscr"
      name: ""
      inputs:
         0:
            u:
               source: "Thr"
         2:
            u:
               value: 7
```

- **Places:** 9 on colourlcd and 7 on bw, numbered from 0.
- **`file`:** the name without `.lua`, at most 6 characters. **`name`:** the user’s own name for it, at most 6 characters.
- **Outputs as sources:** `lua(0,1)` is the second output of the script in place 0 (R). An output of 1024 is 100% (R).

### What a script declares

The script returns a table with `input`, `output`, `run` and, if it wants, `init`. `run` gets the inputs in order, and must return a number for each output.

| Item of an input | Meaning |
| --- | --- |
| 1 | Name, a text |
| 2 | `VALUE` or `SOURCE`. There are no other types (S). |
| 3, 4, 5 | For `VALUE` only: lowest, highest and usual number. If left out: -100, 100 and 0. |

- **How many:** six inputs and six outputs for each script. The radio ignores the rest (S).
- **`VALUE`:** the file holds the difference from the usual number. A usual number of 10 with `value: 7` gives the script 17 (R). The radio’s page keeps the number between lowest and highest, but loading a file doesn’t check it (S). The file has room for -32768 to 32767.
- **`SOURCE`:** sticks, channels and the like arrive as -1024 to 1024. A telemetry sensor gives 0 while there is no telemetry (S).
- **Outputs:** each is a name, a text. It is cut to 6 characters (S).
- **A wrong item stops every script.** With a number in place of an input’s name, the simulated radio turned off all Lua, and good scripts gave 0 too (R).

### Sources in the file

- **Write the name.** The radio reads `source: "Thr"` and saves it as `value` with a number, such as 89 on the T15 and 77 on the Boxer (R). Firmware 2.8 to 2.12 also reads `source` (S).
- **The numbers change.** They follow the radio’s own list of sources, which differs between radios. The list also changed between firmware versions: for example, 2.11 and 2.12 each added sources in the middle for some radios (S). The app should turn a number into a name only with the list of the same radio and firmware version, and otherwise keep the number.
- **Which one to write:** use `source` only where the script says `SOURCE`, and `value` for `VALUE`. The file doesn’t say which type an input is, so the app must read the script.
- **No inverted sources.** `source: "!Thr"` gave the script 0 (R), and the radio didn’t save it. The code is the same for every radio (S). The radio’s page doesn’t offer them (S).

### At most 32 names in a model

Count the inputs and outputs of all mixer scripts in the model, up to six of each per script. **Keep the total at 32 or less.** The radio stores each name without checking that there is room. Above the limit it writes over other memory. This is a fault in EdgeTX.

Real radios have the same code (S), so expect a crash or damaged data there too. What happens and at which exact number wasn’t tested on a real radio. The app should refuse to go above 32, and warn when it opens a model that does.

### When a script fails

| What is wrong | What a mix line with that output does |
| --- | --- |
| File missing, error in the script, or `run` returns something that isn’t a number | The line is skipped, so an earlier line still works (R) |
| No script in that place | The line works with 0 (R) |
| The script works but doesn’t have that output | The line works with 0 (R) |

The code is the same on every radio (S). A script that failed stays stopped until the scripts are loaded again, for example with the model (S).

### Time and memory

- **Time:** there is no limit that stops a mixer script. After about 50 ms the radio pauses it and goes on later (S). Until it finishes, its outputs keep their last values and the other scripts wait too, so everything they control is late. The mixer itself keeps running.
- **In the simulator:** when a script needed much longer than 50 ms for one run, `simuStop()` often didn’t return, and the simulator sometimes crashed (R, T15 and Boxer). The cause isn’t known, and it may depend on the program that runs the module. Use a time limit when stopping.
- **Memory:** on colourlcd radios, all Lua together may use 6 MB, widgets included. Above that, the radio turns off all Lua (S). The other radios have no fixed limit, only the memory they have. When that runs out, all Lua is turned off too (S).
- **How many run:** 9 or 7 scripts in total, as above. Scripts started by special and global functions share that number, and so do telemetry scripts on bw radios. Mixer scripts are loaded first (S).

## Telemetry

`telemetrySensors` holds up to 60 sensors on most colourlcd radios and bw212, 99 on the newer colourlcd ones and 40 on bw128, by number from 0 (R). The radio’s screen counts them from 1 (R).

| Setting | Meaning | Known by |
| --- | --- | --- |
| `type` | `TYPE_CUSTOM` for a received value, `TYPE_CALCULATED` for one worked out from others | R |
| `id1`, `id2`, `subId` | For a received value, they identify it: `id`, `instance` and `subId`. Don’t change them. For a calculated one, `id2` has `formula`, and `id1` has `persistentValue` when `persistent` is `1`. | R |
| `label` | Name, up to 4 bytes | R, length S |
| `unit` | A number, see below. The radio converts from the received unit. | Number R, conversion S |
| `prec` | Decimals, 0 to 2. All stored values of the sensor are whole numbers with these decimals. | R, limit S |
| `autoOffset` | `1` makes the first value received count as zero | R |
| `filter` | `1` averages the last values | S |
| `onlyPositive` | `1` turns negative values into 0 | R |
| `persistent` | `1` keeps a calculated value when the radio restarts | R |
| `logs` | `1` includes it in log files | S |
| `cfg` | Depends on the type, see below | R |

- A received value has `cfg` with `custom`: `ratio` and `offset`. The value is multiplied by `ratio` / 255, unless `ratio` is `0`, then `offset` is added in the sensor’s decimals. `ratio: 510` doubles it (R).
- With the unit rpm, they are the number of blades and a multiplier instead (S).

| `formula` | `cfg` | Value | Known by |
| --- | --- | --- | --- |
| `FORMULA_ADD` | `calc` | Sum | R |
| `FORMULA_AVERAGE`, `FORMULA_MIN`, `FORMULA_MAX` | `calc` | Average, lowest or highest | R |
| `FORMULA_MULTIPLY` | `calc`, first two sources only | Product, such as volts times amps in watts | R, limit S |
| `FORMULA_TOTALIZE` | `consumption` with `source` | Adds up every value received | R |
| `FORMULA_CONSUMPTION` | `consumption` with `source`, a current | mAh used | R |
| `FORMULA_CELL` | `cell` with `source` and `index`: `0` lowest, `1` to `8` that cell, `9` highest, `10` difference | One cell’s voltage | S |
| `FORMULA_DIST` | `dist` with `gps` and `alt` | Distance from the start | S |

- `calc` has `sources` 0 to 3, each with a `val`: a sensor’s number **counted from 1**, negative to subtract it. `0` is unused (R).
- A `val` can also be `GV1` to `GV9` or `-GV1` (R). The variable is used with the sensor’s decimals: 20 is 2.0 for a sensor with one decimal (R).
- `source`, `gps` and `alt` are also sensor numbers from 1 (R for `source`, rest S).
- When a sensor is deleted or moved, these numbers and every `tele(…)` and `T1` name must follow (S).

Units, by number (R for 1, 2, 13 to 15 and 17, rest S):

| Numbers | Units |
| --- | --- |
| 0 to 8 | none, V, A, mA, kts, m/s, ft/s, km/h, mph |
| 9 to 17 | m, ft, °C, °F, %, mAh, W, mW, dB |
| 18 to 24 | rpm, g, °, rad, ml, fl oz, ml/min |
| 25 to 29 | Hz, ms, µs, km, dBm |
| 35 to 37 | hours, minutes, seconds |
| 38 to 42 | Special: cells, date and time, GPS, bit field, text. Don’t offer these for editing. |

Names elsewhere in the model:

| Name | Meaning | Known by |
| --- | --- | --- |
| `tele(0)` | A source: the first sensor’s value, counted from 0 | R |
| `tele(-0)`, `tele(+0)` | Its lowest and highest value | R |
| `T1` to `T60` as a switch | On until sensor 1 to 60 is lost. It is also on before any data has come in. As a source, `T1` to `T4` are the trims. | R for `T1` and `T2`, rest S |
| `TELEMETRY_STREAMING` | A switch: on while telemetry comes in | R |
| `Tmr1` to `Tmr3` | A source: the timers | R for `Tmr1`, rest S |
| `TX_VOLTAGE` | A source: the radio’s battery | Name R |

- Used directly as a source in a mix, a sensor’s stored number counts out of 1024: 12.3 V with one decimal is 123, about 12%. Use an input with a `scale` instead (R).
- After the connection is lost, sensors keep their last value (R).
- **Testing with Crossfire:** the radio ignores sensor data until it has had a link statistics frame (type `14`) with a link quality above 0. Send both repeatedly (R, link quality S).
- The model’s alarms are in `rfAlarms`, with `warning` and `critical`. `disableTelemetryWarning: 1` turns them off (S). `varioData` sets the climb tones (S).

### Alarms and climb tones

| Setting | Values | Source |
| --- | --- | --- |
| `warning` and `critical` in `rfAlarms` | 0 to 100. An alarm sounds when the signal falls below the number. New models have 45 and 42. Don’t write more than 100: 200 came back as -56. | R for the stored values, rest S |
| `source` in `varioData` | The sensor, counted from 0, or `none`. Calculated sensors count from 1, so don’t mix them up. Offer only sensors in m/s or ft/s. | S |
| `min` in `varioData` | Fastest sink in m/s, plus 10. `0` is -10 m/s. The radio offers -17 to 17, so -7 to 27 in the file. | S |
| `max` in `varioData` | Fastest climb in m/s, minus 10. `0` is 10 m/s. The radio offers -17 to 17, so -27 to 7 in the file. | S |
| `centerMin` in `varioData` | Bottom of the quiet middle in tenths of m/s, plus 5. `0` is -0.5 m/s. The radio offers -1.5 to 1.5, so -10 to 20 in the file. | S |
| `centerMax` in `varioData` | Top of the middle in tenths of m/s, minus 5. `0` is 0.5 m/s. The radio offers -1.5 to 1.5, so -20 to 10 in the file. | S |
| `centerSilent` in `varioData` | `1` is silent between those two, `0` plays a tone | S |

- Keep the lowest value below the highest, for both pairs (S).
- Climb tones also need a special function, `VARIO`, that is on (S).
- `rssiSource` does nothing now. The radio sets it back to `none` when it loads the model (R). Don’t offer it.

## Creating, copying and deleting models

- A model is one file in `MODELS/`, named `model` and a number, such as `model7.yml`. The radio ignores a file with any other name (R). Bw radios always use two digits, from `model00.yml`, and the number is the model’s place in the list (S).
- **New model:** `semver` and a `header` with a `name` are enough for the radio to load it. It fills in the other settings with defaults, but there are no inputs or mixes, so every channel stays at 0 (R).
- To match the radio’s own new model, add four inputs and four mixes: one input line for each stick at 100%, and one mix from each input to channels 1 to 4. Each input has its stick’s name. The order comes from the radio’s `templateSetup` (R for TAER).
- **Copy:** copy the file to a free number and change the `name` in `header`. Everything else can stay the same (R).
- **The copy keeps the receiver number**, in `modelId` under `header` (`0` internal, `1` external transmitter). Two models with the same number can both control the same receiver, so offer to give the copy a free one (S).
- A copy also keeps saved timer values and stored telemetry values. Ask whether to reset them.
- **Delete:** move the file to `MODELS/DELETED/`, as colourlcd radios do (S). It can then be restored. Bw radios remove the file instead, so offer a backup there.
- The app doesn’t need to update `labels.yml`. When it starts, the radio adds new files to it, removes missing ones and reads changed names again (R).
- A model’s own labels are in `labels` under `header`, separated by commas. The radio uses these for a new or changed file (R).
- To select a model, change `currModelFilename` in `radio.yml`, or `currModel` on bw radios, see Writing radio settings. If that file is missing, the radio selects another model (R). So don’t delete the selected model without choosing another.
- Do all this while the radio is off or connected as USB storage. A running radio keeps its own list and selected model in memory (S).

**The transmitter in a new model:** a model made on the radio has no `moduleData`, so both transmitters are off. It doesn’t follow `internalModule`. This was the same on the T15, GX12 and TX16S MK3 (R). To turn on the internal one, add this to the model:

```yaml
moduleData:
  0:
    type: TYPE_CROSSFIRE
```

- `0` is the internal transmitter and `1` the external one.
- `type` is enough. When it saves, the radio adds `subType: 0`, `channelsStart: 0`, `channelsCount: 8`, `failsafeMode: NOT_SET`, `antennaMode: MODE_PER_MODEL` and a `mod` section (R).
- `TYPE_CROSSFIRE` covers ExpressLRS too.
- For the internal transmitter, `type` must match `internalModule` in `radio.yml`. If it doesn’t, the radio treats it as off (S). Copy the value from there, and leave the transmitter off if it is `TYPE_NONE`.
- A new `radio.yml` has `internalModule: TYPE_CROSSFIRE` on all three radios.
- The firmware also accepts `TYPE_MULTIMODULE` on the GX12, and `TYPE_MULTIMODULE`, `TYPE_XJT_PXX1` and `TYPE_ISRM_PXX2` on the T15. The MK3 accepts only `TYPE_CROSSFIRE` (S). “Which modules a radio can have” below has the rules for all radios. In a model, don’t offer a type for the internal transmitter unless the card’s `radio.yml` already has one.

Offer the internal transmitter as a choice when making a model, and say that it will transmit on the real radio.

### Labels and the model list

This is only for colourlcd radios, the ones that have `labels.yml`. The file has three parts:

- **`Labels`:** every label, in the order that the radio shows them, including labels that no model has. `selected: true` under a label means that the radio is showing only models with it.
- **`Sort`:** the order of the models. 1 is name A to Z, 2 name Z to A, 3 opened longest ago first, 4 opened most recently first (S). Any other number, 0 included, or no number acts as 1, and the radio then saves 1 (R for 0, 7 and none).
- **`Models`:** what the radio remembers about each model file.

**`hash` shows whether a model file changed.** It has 16 hex digits: 8 for the size in bytes, 4 for the date and 4 for the time. Date and time are in the FAT format, in steps of 2 seconds, and each of the three numbers has its lowest byte first. A real radio uses the same form (S). On a real T15 card the size was right for all 35 models.

- **If it matches**, the radio takes the model’s name, picture, labels and receiver numbers from `labels.yml`, and doesn’t read the model file for its list (S).
- **If it doesn’t match**, the radio reads the model file and uses the labels there. From `labels.yml` it then keeps only `lastopen` (S).
- **So write a model’s labels in the model file.** The app can leave its entry in `Models` alone, because the changed file no longer matches. This needs a changed size or a new date, so don’t restore the old date after saving.
- An old `hash` is normal. The radio works it out only when it starts, not each time it saves a model (S).
- A label in a model file that isn’t in `Labels` is added at the end of the list (R).

**Exact limits:**

| What | Limit | Known by |
| --- | --- | --- |
| One label | 16 bytes, counted before `/` and `,` are changed. The rest is cut, which can split a letter such as é or и, so the app should cut at a whole letter. | R, splitting S |
| All labels of a model | 99 bytes, with the commas between them and with `//` and `/c` | R |
| Characters taken out | `\`, `"`, `:`, `'` and `-`, and no others | S |

- **If a model has more than 99 bytes**, the radio cuts the text, and from the first label that doesn’t fit, it drops the rest (R).
- **In `Labels`** a name is written as it is, without `//` or `/c` (R). Never write a name longer than 99 bytes there.
- Capitals matter: `plane` and `Plane` are two labels (R).
- **A label with `/c` in it** goes wrong, as TX Workshop found. The radio saves `e/cf` as `e//cf`, and reads it back as `e,f` (R). Refusing `/c` is right. A capital `/C` is safe (S).

**Favorites and Unlabeled** follow the radio’s text language, `uiLanguage` in `radio.yml`. Nothing else in the file marks the favourites label: it is the one whose name is exactly the word in that language (S).

- **When it is made:** only when the radio has no labels at all, at the start or after the last label is deleted (R at the start, rest S).
- **After a change of language** the old one stays as an ordinary label, and the radio doesn’t add the new one (S).
- **What it is for:** only the setting `favMultiMode` treats it differently from other labels (S).
- **The word for Unlabeled** is refused as a label name in the radio’s own language only. With German, `Kein Label` was dropped, but `Unlabeled` was kept (R).

| `uiLanguage` | Favourites | Unlabeled |
| --- | --- | --- |
| `en`, `fi`, `nl` | `Favorites` | `Unlabeled` |
| `ar` | `المفضلة` | `بدون تصنيف` |
| `cn` | `收藏夹` | `未分组` |
| `cz` | `Oblíbené` | `Bez štítku` |
| `da` | `Favoritter` | `Typeløs` |
| `de` | `Favoriten` | `Kein Label` |
| `es` | `Favoritos` | `Sin categoría` |
| `fr` | `Favoris` | `Non catégorisé` |
| `he` | `מועדפים` | `ללא שם` |
| `it` | `Favoriti` | `Senza etic.` |
| `jp` | `お気に入り` | `ラベルなし` |
| `ko` | `즐겨찾기` | `이름 없음` |
| `pl` | `Ulubione` | `Bez etyk.` |
| `pt` | `Favoritos` | `Sem Etiqueta` |
| `ru` | `Избранное`, saved as `Избранно` | `Без названия` |
| `se` | `Favoriter` | `Utan etikett` |
| `sk` | `Obľúbené` | `Bez štítku` |
| `tw` | `收藏夾` | `未分組` |
| `ua` | `Обрані` | `Без назви` |

The words are for 3.1 (S, but R for `en`, `de` and `ru`). Older versions may have others. The Russian word is longer than 16 bytes, so the radio cuts off its last letter. The saved label then doesn’t match the full word, so a Russian radio never treats it as favourites. That is a fault in EdgeTX (R for the cut, S for the rest).

**How the list looks** is `modelSelectLayout` in `radio.yml`, the same on all colourlcd radios, upright ones too: 0 is two columns with pictures, 1 three columns with small pictures, 2 names in two columns and 3 names in one (R on the T15, TX16S MK3 and the upright `nb4p`, S for the rest).

### Editing the transmitter’s settings

These are in `moduleData` under `0` or `1`, unless the table says otherwise.

| Setting | Values | Source |
| --- | --- | --- |
| `channelsStart` | First channel sent, counted from 0. Start plus count must not pass 32. | Stored R, limit S |
| `channelsCount` | The number of channels. ExpressLRS and Crossfire always use 16 on the radio’s own screen, so write 16. A multi-protocol module takes up to 16 and an ISRM up to 24. | Stored R, limits S |
| `failsafeMode` | `NOT_SET`, `HOLD`, `CUSTOM`, `NOPULSES` or `RECEIVER`. An unknown word becomes `NOT_SET`. | R for `CUSTOM` and unknown words, rest S |
| `antennaMode` | `MODE_INTERNAL`, `MODE_ASK`, `MODE_PER_MODEL` or `MODE_EXTERNAL`. Only for radios that can switch antennas. The T15, GX12 and MK3 can’t, so don’t offer it, and keep what is there. | S |
| `telemetryBaudrate` in `mod`, `crsf` | Speed of an external ExpressLRS or Crossfire module: 0 to 5, but the numbers mean different speeds on different radios. See Module speeds below. The internal one uses `internalModuleBaudrate` in `radio.yml`, with the same numbers. | S |
| `crsfArmingMode` in `mod`, `crsf` | `0` arms with channel 5, `1` with a switch. Only for ExpressLRS 4.0 or later. | Stored R, meaning S |
| `crsfArmingTrigger` in `mod`, `crsf` | The name of that switch, such as `"SA2"` | Stored R, meaning S |
| `modelId` in the model’s `header`, `0` or `1`, `val` | Receiver number, 0 to 63. Some protocols of other modules allow fewer. | S |

**Module speeds:** `telemetryBaudrate` and `internalModuleBaudrate` use the same numbers, but there are two groups of radios:

| Speed | Most radios | `c14`, `gx10`, `gx15`, `n14`, `pa01`, `st16`, `t15h7`, `t15pro`, `t22`, `tx15`, `tx16smk3`, `v12`, `x10`, `x10express`, `x12s` |
| --- | --- | --- |
| 115k | 5 | 0 |
| 400k | 0 | 1 |
| 921k | 1 | 2 |
| 1.87M | 2 | 3 |
| 3.75M | 3 | 4 |
| 5.25M | 4 | 5 |

- Seen on the T15 and MK3 (R). The groups are S. New settings fit them: 921k is 1 on the `boxer`, `gx12`, `mt12` and `t15`, and 2 on the `tx16smk3` and `v12` (R).
- **Copying a model** between the groups must change `telemetryBaudrate`, or the module gets another speed.
- **An external module can’t use 4** on radios with the older processor, which are those with 9 global variables. When such a radio loads a `TYPE_CROSSFIRE` model with 4, it changes it to 3 (R on the T15). So don’t offer 5.25M there. On the `x10`, `x10express` and `x12s`, 4 is 3.75M and becomes 1.87M (S), so don’t offer 3.75M either.
- **The internal module** goes up to 1.87M on the `t20` and `tprov2`, and up to 5.25M on the rest (S).

**Antennas:** only the `v12`, `x10`, `x10express` and `x12s` can switch the internal module’s antenna (S). There are two settings with the same names, one in `radio.yml` and one in the model:

| `antennaMode` | In `radio.yml` | In the model’s internal module |
| --- | --- | --- |
| `MODE_INTERNAL` | Always the internal antenna | Internal antenna |
| `MODE_ASK` | Ask when the model is loaded | The same, for this model |
| `MODE_PER_MODEL` | Use the model’s setting. New files have this. | Not offered. The radio treats it as internal. |
| `MODE_EXTERNAL` | Always the external antenna. The `x12s` calls it Internal + External. | The same, for this model |

- Offer the model’s setting only while `radio.yml` has `MODE_PER_MODEL` (R on the `v12` and `x12s`).
- The `v12` has both settings for any internal module. The other three have them only while the open model’s internal module is `TYPE_XJT_PXX1` (R on the `x12s`, S on the other two).
- On the Hardware page, that depends on the open model, not on the module built in. With a model that has the internal module off, an `x12s` with an XJT shows no antenna setting. With one that uses the XJT, it shows Antenna under the internal module’s type (R).
- So offer the setting in `radio.yml` on all four radios. On the `x10`, `x10express` and `x12s`, say that it only works with models that use the XJT. With any other model, the radio uses the internal antenna, whatever the setting is (S).
- Warn before choosing the external antenna, as the radio does. Transmitting without one fitted can damage the module.

**Switches for arming:** `crsfArmingTrigger` takes any name from “Names of switches”. That covers every position of a switch, the buttons, logical switches, flight modes, trim buttons, `T1` to `T60` and `ON`, and each can have `!` in front. `SA2`, `!SA2`, `SB1`, `SW10`, `SW12`, `!SW12`, `L3`, `!L3`, `FM1`, `TrimThrUp`, `T1` and `ON` were all kept (R).

- A button needs its position: `SW1` alone becomes `NONE` (R).
- The radio’s own list leaves out `!ON`, positions the switch doesn’t have, and logical switches, flight modes and sensors that aren’t set up (S). Do the same.
- `ON` would arm the model all the time, so don’t offer it. This is advice, not something the radio does.
- If the radio finds a module older than ExpressLRS 4.0, it sets the mode back to `0` and the switch to `NONE` (S).

* **5.25M:** the radio doesn’t offer it for an external module on the T15 (R, as TX Workshop saw) and other colourlcd radios with 9 global variables (S). Its number is `4` on most radios, but `5` on the `x10`, `x10express` and `x12s`. The bw radios with 9 global variables still list it, but change it to 3.75M when they load the model (S). So leave it out on every radio with 9 global variables, unless the file already has it. 115k, which is `5` on most radios, is offered on all of them.
* **Failsafe with ExpressLRS and Crossfire:** the radio doesn’t offer it, because the receiver has its own setting. Leave `failsafeMode` at `NOT_SET` (S).
* **Custom failsafe values** are in `failsafeChannels` at the top level of the model, by channel number from 0, each with a `val`. -1024 to 1024 is -100% to 100%, `2000` holds the last position and `2001` sends nothing (stored R, meaning S). A channel at 0 is left out of the file (R).

### Which modules a radio can have

These rules cover all 49 radios on sim.edgetx.org. They describe the development version of 27 December 2026 and are S. The simulator can’t tell the app these things, so the app needs its own list. Radios are named as in their module files, for example `tx16s` in `edgetx-tx16s-simulator.wasm`.

**Internal:** a radio has at most one type, the `internalModule` in its `radio.yml`. Offer only that and off. The type says which hardware is fitted, so let people change it only in the radio settings, with a warning. There, offer only what the firmware supports:

| Internal types | Radios, with the type in a new `radio.yml` |
| --- | --- |
| `TYPE_CROSSFIRE`, `TYPE_MULTIMODULE` | `TYPE_CROSSFIRE`: `boxer`, `bumblebee`, `gx12`, `mt12`, `pocket`, `t12max`, `t14`, `t20`, `tpros`, `tx12mk2`, `v14`, `v14lcd`, `zorro`. `TYPE_MULTIMODULE`: `commando8`, `t20v2`, `tprov2`. |
| `TYPE_CROSSFIRE` only | `c14`, `gx10`, `gx15`, `h17`, `n14`, `t15h7`, `t15pro`, `t18h7`, `t22`, `tx15`, `tx16smk3`, `v12`, `v15` |
| `TYPE_CROSSFIRE`, `TYPE_MULTIMODULE`, `TYPE_XJT_PXX1`, `TYPE_ISRM_PXX2` | `TYPE_CROSSFIRE`: `t15`, `v16`. `TYPE_MULTIMODULE`: `f16`, `t16`, `t18`, `tx16s`. `TYPE_XJT_PXX1`: `x10`, `x12s`. `TYPE_ISRM_PXX2`: `x10express`. |
| `TYPE_ISRM_PXX2` only | `x7access`, `x9d+2019` |
| `TYPE_XJT_PXX1` only | `x9e` |
| `TYPE_FLYSKY_AFHDS3`, `TYPE_CROSSFIRE` | `TYPE_FLYSKY_AFHDS3`: `el18`, `pl18u`. `TYPE_CROSSFIRE`: `pa01`. |
| `TYPE_FLYSKY_AFHDS3`, `TYPE_CROSSFIRE`, `TYPE_MULTIMODULE` | `TYPE_MULTIMODULE`: `nb4p` |
| `TYPE_FLYSKY_AFHDS3` only | `st16`, where a new file has no type |
| `TYPE_FLYSKY_AFHDS2A` only | `nv14` |
| `TYPE_MULTIMODULE` only | `pl18` |
| None | `pl18ev` |

**External:** what each type needs:

| External type | Bay | Also needs |
| --- | --- | --- |
| `TYPE_PPM`, `TYPE_CROSSFIRE`, `TYPE_GHOST`, `TYPE_MULTIMODULE`, `TYPE_SBUS`, `TYPE_LEMON_DSMP` | Any | Nothing |
| `TYPE_XJT_PXX1`, `TYPE_R9M_PXX1`, `TYPE_DSM2` | Standard | Nothing |
| `TYPE_R9M_LITE_PXX1` | Small | Nothing |
| `TYPE_R9M_PXX2` | Standard | ACCESS |
| `TYPE_XJT_LITE_PXX2`, `TYPE_R9M_LITE_PXX2`, `TYPE_R9M_LITE_PRO_PXX2` | Small | ACCESS |
| `TYPE_FLYSKY_AFHDS3` | Any | A colourlcd radio, or the `n14` |
| `TYPE_ISRM_PXX2`, `TYPE_FLYSKY_AFHDS2A` | Never external | Internal only |

What each radio has:

- **Bay:** all 49 have one. It is small on `bumblebee`, `c14`, `commando8`, `gx10`, `gx12`, `mt12`, `n14`, `pa01`, `pocket`, `t20`, `t20v2`, `tpros`, `tprov2` and `zorro`, and standard on the rest.
- **ACCESS** needs a firmware option and a two-way serial port on the bay. These have both: `boxer`, `gx10`, `gx12`, `h17`, `mt12`, `pa01`, `pocket`, `t14`, `tx12mk2`, `tx15`, `tx16smk3`, `v14`, `v14lcd`, `v16`, `x7access`, `x9d+2019`, `x10express` and `zorro`.
- **ACCESS through a radio setting:** `f16`, `t15`, `t16`, `t18`, `tx16s`, `x10` and `x12s` have the option but not the port. They offer the ACCESS types only while an AUX port in `serialPort` in `radio.yml` has the mode `EXT_MODULE`. The rest never offer them.

Exceptions:

- `c14` offers only `TYPE_CROSSFIRE` and `TYPE_GHOST` outside, because its bay has only a serial line.
- `commando8` can use one module at a time. Turn one off before the other goes on.
- Internal `TYPE_ISRM_PXX2` and external `TYPE_GHOST` can’t be on together.
- Internal `TYPE_XJT_PXX1` isn’t offered while the external type is `TYPE_CROSSFIRE`, `TYPE_GHOST`, `TYPE_R9M_PXX2` or `TYPE_LEMON_DSMP`.
- No external module is offered while the trainer mode is `MASTER_SBUS_EXT` or `MASTER_CPPM_EXT`.

`TYPE_FLYSKY` is an old name for `TYPE_FLYSKY_AFHDS2A`. If its `subType` is `AFHDS3`, it means `TYPE_FLYSKY_AFHDS3`. If a file has a type the radio doesn’t offer, keep it and warn.

### Settings of each module type

The T15 loaded and saved `type`, `subType` and the settings under `mod` for every type here except `TYPE_CROSSFIRE`, described above, and `TYPE_R9M_LITE_PXX2` (R). Limits and meanings are S.

| Type | `subType` | Channels | Failsafe | Receiver number |
| --- | --- | --- | --- | --- |
| `TYPE_PPM` | `NOTLM` no telemetry, `MLINK` | 1 to 16 | No | None |
| `TYPE_XJT_PXX1`, `TYPE_XJT_LITE_PXX2` | `D16`, `D8`, `LR12` | Up to 16, 8 and 12 | `D16` only | 0 to 63, none for `D8` |
| `TYPE_ISRM_PXX2` | `ACCESS`, `D16` | Up to 24 and 16 | Yes | 0 to 63 |
| `TYPE_R9M_PXX1`, `TYPE_R9M_LITE_PXX1` | `FCC`, `EU`, `EUPLUS`, `AUPLUS` | Up to 16, or 8 with `EU` and `power` 0 | Yes | 0 to 63 |
| `TYPE_R9M_PXX2`, `TYPE_R9M_LITE_PXX2`, `TYPE_R9M_LITE_PRO_PXX2` | `0` | Up to 16 | Yes | 0 to 63 |
| `TYPE_DSM2` | `LP45`, `DSM2`, `DSMX` | Up to 6 | No | 0 to 20 |
| `TYPE_CROSSFIRE` | `0` | Always 16 | No | 0 to 63 |
| `TYPE_GHOST` | `0` | Always 16 | No | None |
| `TYPE_SBUS` | `0` no telemetry, `1` S.Port telemetry | Always 16 | No | None |
| `TYPE_FLYSKY_AFHDS2A` | `AFHDS2A` | Up to 14 | Yes | None |
| `TYPE_FLYSKY_AFHDS3` | `AFHDS3` | Up to 18 | Yes | 0 to 19 |
| `TYPE_LEMON_DSMP` | `0` | 1 to 16 | No | 0 to 63 |
| `TYPE_MULTIMODULE` | `protocol,subtype`, see below | Up to 16 | Depends on the protocol | 0 to 63, with exceptions below |

- Where failsafe is allowed, the radio offers all five modes. Elsewhere leave `NOT_SET`.
- When the type changes, the radio starts at channel 1 with the most channels, except 8 for PPM and 12 for Lemon.
- PPM has a third choice on the radio, S.Port telemetry, but it has no name in the file. `SPORT` and `2` both came back as `NOTLM` (R), so don’t offer it.

**Settings under `mod`:**

| Type and section | Setting | Values |
| --- | --- | --- |
| PPM, `ppm` | `frameLength` | -20 to 35. The time is 22.5 ms plus half this. A new one gets 4 for each channel above 8. |
| PPM, `ppm` | `delay` | -4 to 10. The pulse is 300 µs plus 50 times this. |
| PPM, `ppm` | `pulsePol`, `outputType` | Pulse direction 0 or 1. No radio shows or uses outputType, so don’t offer it, and keep what is there (S). |
| SBUS, `sbus` | `refreshRate` | -33 to 20. The time is 22.5 ms plus half this. A new one has -31, which is 7 ms. |
| SBUS, `sbus` | `noninverted` | 0 normal, 1 not inverted |
| Ghost, `ghost` | `raw12bits` | 1 sends 12-bit values |
| Ghost, `ghost` | `telemetryBaudrate` | The number for 115k or 400k, see Module speeds. The numbers are the same as for `crsf` |
| Types ending in `PXX1`, `pxx` | `power` | R9M only, see below |
| Types ending in `PXX1`, `pxx` | `receiverTelemetryOff` | 1 turns the receiver’s telemetry off |
| Types ending in `PXX1`, `pxx` | `receiverHigherChannels` | 1 makes the receiver’s outputs channels 9 to 16 |
| Types ending in `PXX2`, `pxx2` | `racingMode` | 1 is racing mode |
| Types ending in `PXX2`, `pxx2` | `receivers`, `receiverName` | Set by registering and binding on the radio, so show them but don’t change them. `receivers` adds 1, 2 and 4 for the three receivers. `receiverName` has a `val` of up to 8 characters under 0 to 2. |
| AFHDS2A, `flysky` | `mode` | 0 PWM and iBUS, 1 PWM and SBUS, 2 PPM and iBUS, 3 PPM and SBUS |
| AFHDS2A, `flysky` | `rfPower` | 0 normal, 1 high |
| AFHDS3, `afhds3` | `phyMode` | 0 Classic 18 channels, 1 C-Fast 10, 2 Routine 18, 3 Fast 8, 4 Lora 12 |
| AFHDS3, `afhds3` | `emi` | 1 CE, 2 FCC |
| AFHDS3, `afhds3` | `rfPower` | 0 25 mW, 1 50, 2 100, 3 250, 4 500, 5 1 W, 6 2 W. For external modules, and up to 500 mW for the internal one of `pl18u` and `pa01`. |
| AFHDS3, `afhds3` | `telemetry` | 1 in a new one. Keep it. |
| Lemon, `dsmp` | `enableAETR` | 1 if the model’s channels are in the order AETR, 0 for TAER |
| Lemon, `dsmp` | `flags` | Not on the radio’s screen. Keep it. |

- The radio also writes `reserved` for AFHDS2A and AFHDS3, and an unused `ppm` section for DSM2 (R). Keep them.
- **R9M power:** with `FCC`, `EUPLUS` or `AUPLUS`, `power` is 0 for 10 mW, 1 for 100, 2 for 500 and 3 for 1 W. On an R9M Lite with `FCC` it can’t be changed. With `EU` it also sets the channels:

| `power` with `EU` | R9M | R9M Lite |
| --- | --- | --- |
| 0 | 25 mW, 8 channels | 25 mW, 8 channels |
| 1 | 25 mW, 16 channels | 25 mW, 16 channels |
| 2 | 200 mW, 16 channels, no telemetry | 100 mW, 16 channels, no telemetry |
| 3 | 500 mW, 16 channels, no telemetry | Not offered |

**R9M Lite with `FCC`, `EUPLUS` or `AUPLUS`:** bw128 radios show only 100 mW, for all three, and it can’t be changed (S). Show 100 mW there and keep the number in `power`.

The `gx10` and `pa01` don’t tell the R9M Lite from the R9M. They offer 10 mW, 100 mW, 500 mW and 1 W for these three, and all four R9M choices for `EU` (R on the `gx10`). The module itself may not reach those powers, so offering only the R9M Lite choices is safer.

### Multi-protocol modules

`subType` is two numbers with a comma, such as `28,1`. The first is the protocol, counted from 1 as in the module’s own documents. The second is its subtype, counted from 0 (stored R).

| Setting under `mod`, `multi` | Values |
| --- | --- |
| `optionValue` | Depends on the protocol, see below |
| `autoBindMode` | 1 turns on “bind on channel”. The radio hides it for DSM and for protocols that make the module a receiver. |
| `lowPowerMode` | 1 is low power |
| `disableTelemetry` | 1 turns telemetry off. Offered on x7access, x9d+2019, x9e, x10, x10express and x12s. Elsewhere show it only while it is 1, so it can be turned off. |
| `disableMapping` | 1 stops the module from changing the channel order. Only for protocols with Yes under Map. |
| `receiverTelemetryOff`, `receiverHigherChannels` | As for `pxx`, set when binding FrSky X and X2 |

All seven were kept, including a negative `optionValue` (R). The limits, meanings and list are S.

- When the protocol changes, reset the subtype, `optionValue`, `failsafeMode` and receiver number, as the radio does.
- **Receiver number:** 0 to 63, but 0 to 4 for OpenLRS and 0 to 15 for Bugs and BugMini.
- **Channels:** the module always gets 16, except with DSM, which gets `channelsCount`.
- **Fine tune, Video frequency, Fixed ID and Option:** -128 to 127.
- **Servo rate**, for FlSky2A: 0 to 70. The rate is 50 Hz plus 5 times this.
- **Telemetry**, for Bayang: 0 off, 1 on, 2 off with extra channels, 3 on with extra channels.
- **RF channel**, for XN297DU: -1 to 84.
- **DSM** adds up: 1 for the largest throw, 2 for 11 ms instead of 22 ms, and 4 for a cloned transmitter.

The list comes from Multi firmware 1.3.4.31, as known to the radio. “0 only” means there is no subtype to choose. An empty cell means no.

| Number | Protocol | Subtypes | Failsafe | Map | Option |
| --- | --- | --- | --- | --- | --- |
| 1 | FlySky | 0 Flysky, 1 V9x9, 2 V6x6, 3 V912, 4 CX20 |  | Yes |  |
| 2 | Hubsan | 0 H107, 1 H301, 2 H501 |  |  | Video frequency |
| 3 | FrSky D | 0 D8, 1 Cloned |  |  | Fine tune |
| 4 | Hisky | 0 Hisky, 1 HK310 | Yes | Yes |  |
| 5 | V2x2 | 0 Std, 1 JXD506, 2 MR101 |  |  |  |
| 6 | DSM | 0 DSM2\_1F, 1 DSM2\_2F, 2 DSMX\_1F, 3 DSMX\_2F, 4 AUTO, 5 DSMR\_1F, 6 DSMR, 7 DSM2\_SFC |  | Yes | See above |
| 7 | Devo | 0 8ch, 1 10ch, 2 12ch, 3 6ch, 4 7ch | Yes | Yes | Fixed ID |
| 8 | YD717 | 0 Std, 1 SkyWlkr, 2 Syma X4, 3 XINXUN, 4 NIHUI |  |  |  |
| 9 | KN | 0 WLtoys, 1 FeiLun |  |  |  |
| 10 | SymaX | 0 Std, 1 X5C |  |  |  |
| 11 | SLT | 0 SLT\_V1, 1 SLT\_V2, 2 Q100, 3 Q200, 4 MR100, 5 V1\_4CH, 6 RF\_SIM |  | Yes | Fine tune |
| 12 | CX10 | 0 Green, 1 Blue, 2 DM007, 3 -, 4 JC3015a, 5 JC3015b, 6 MK33041 |  |  |  |
| 13 | CG023 | 0 Std, 1 YD829 |  |  |  |
| 14 | Bayang | 0 Std, 1 H8S3D, 2 X16 AH, 3 IRDrone, 4 DHD D4, 5 QX100 |  |  | Telemetry |
| 15 | FrSky X | 0 CH\_16, 1 CH\_8, 2 EU\_16, 3 EU\_8, 4 Cloned, 5 Clon\_8 | Yes |  | Fine tune |
| 16 | ESky | 0 Std, 1 ET4 |  | Yes |  |
| 17 | MT99XX | 0 MT, 1 H7, 2 YZ, 3 LS, 4 FY805, 5 A180, 6 Dragon, 7 F949G |  |  |  |
| 18 | MJXq | 0 WLH08, 1 X600, 2 X800, 3 H26D, 4 E010, 5 H26WH, 6 PHOENIX |  |  |  |
| 19 | Shenqi | 0 only |  |  |  |
| 20 | FY326 | 0 FY326, 1 FY319 |  |  |  |
| 21 | Futaba | 0 SFHSS | Yes | Yes | Fine tune |
| 22 | J6 Pro | 0 only |  | Yes |  |
| 23 | FQ777 | 0 only |  |  |  |
| 24 | Assan | 0 only |  |  |  |
| 25 | FrSky V | 0 only |  |  | Fine tune |
| 26 | Hontai | 0 HONTAI, 1 JJRCX1, 2 X5C1, 3 FQ777\_951, 4 XKK170 |  |  |  |
| 28 | FlSky2A | 0 PWM\_IBUS, 1 PPM\_IBUS, 2 PWM\_SBUS, 3 PPM\_SBUS, 4 PWM\_IB16, 5 PPM\_IB16, 6 PWM\_SB16, 7 PPM\_SB16 | Yes | Yes | Servo rate |
| 29 | Q2x2 | 0 Q222, 1 Q242, 2 Q282 |  |  |  |
| 30 | Walkera | 0 WK2801, 1 WK2401, 2 W6\_5\_1, 3 W6\_6\_1, 4 W6\_HEL, 5 W6\_HEL\_I | Yes | Yes |  |
| 31 | Q303 | 0 Q303, 1 CX35, 2 CX10D, 3 CX10WD |  |  |  |
| 32 | GW008 | 0 only |  |  |  |
| 33 | DM002 | 0 only |  |  |  |
| 34 | Cabell | 0 CAB\_V3, 1 C\_TELEM, 2 -, 3 -, 4 -, 5 -, 6 F\_SAFE, 7 UNBIND |  |  | Option |
| 35 | Esky150 | 0 4ch, 1 7ch |  |  |  |
| 36 | H8 3D | 0 H8\_3D, 1 H20H, 2 H20Mini, 3 H30Mini |  |  |  |
| 37 | Corona | 0 COR\_V1, 1 COR\_V2, 2 FD\_V3 |  |  | Fine tune |
| 39 | Hitec | 0 OPT\_FW, 1 OPT\_HUB, 2 MINIMA |  |  | Fine tune |
| 40 | WFLY | 0 WFR0x | Yes |  |  |
| 41 | Bugs | 0 only |  |  |  |
| 42 | BugMini | 0 BUGSMINI, 1 BUGS3H |  |  |  |
| 43 | Traxxas | 0 TQ |  |  |  |
| 44 | NCC1701 | 0 only |  |  |  |
| 45 | E01X | 0 E012, 1 E015 |  |  |  |
| 46 | V911S | 0 V911S, 1 E119 |  |  | Fine tune |
| 47 | GD00X | 0 GD\_V1, 1 GD\_V2 |  |  | Fine tune |
| 48 | V761 | 0 3ch, 1 4ch, 2 TOPRC |  |  |  |
| 49 | KF606 | 0 KF606, 1 MIG320, 2 ZCZ50 |  |  | Fine tune |
| 50 | Redpine | 0 Fast, 1 Slow |  |  | Fine tune |
| 51 | Potensi | 0 A20 |  |  |  |
| 52 | ZSX | 0 280 |  |  |  |
| 53 | Height | 0 5ch, 1 8ch |  |  |  |
| 55 | FrSkyRX | 0 Multi, 1 CloneTX, 2 EraseTX, 3 CPPM |  |  | Fine tune |
| 56 | FS2A\_RX | 0 Multi, 1 CPPM |  |  |  |
| 57 | HoTT | 0 Sync, 1 No\_Sync | Yes |  | Fine tune |
| 58 | FX | 0 816, 1 620, 2 9630, 3 Q560 |  |  |  |
| 59 | BayanRX | 0 Multi, 1 CPPM |  |  |  |
| 60 | Pelikan | 0 Pro, 1 Lite, 2 SCX24 |  | Yes |  |
| 61 | EazyRC | 0 only |  |  |  |
| 62 | XK | 0 X450, 1 X420, 2 Cars |  |  | Fine tune |
| 63 | XN297DU | 0 250K, 1 1M, 2 2M, 3 AUTO |  |  | RF channel |
| 64 | FrSkyX2 | 0 CH\_16, 1 CH\_8, 2 EU\_16, 3 EU\_8, 4 Cloned | Yes |  | Fine tune |
| 65 | FrSkyR9 | 0 915MHz, 1 868MHz, 2 915\_8ch, 3 868\_8ch, 4 FCC, 5 --, 6 FCC\_8ch, 7 --\_8ch | Yes |  |  |
| 66 | Propel | 0 74-Z |  |  |  |
| 67 | FrSky L | 0 LR12, 1 LR12\_6ch |  |  | Fine tune |
| 68 | Skyartc | 0 only |  | Yes | Fine tune |
| 69 | ESkyV2 | 0 150V2 |  | Yes | Fine tune |
| 70 | DSM\_RX | 0 Multi, 1 CloneTX, 2 EraseTX, 3 CPPM |  | Yes |  |
| 71 | JJRC345 | 0 JJRC345, 1 SkyTmblr |  |  |  |
| 72 | Q90C | 0 only |  |  | Fine tune |
| 73 | Kyosho | 0 FHSS, 1 Hype |  | Yes |  |
| 74 | RadLink | 0 Surface, 1 Air, 2 DumboRC, 3 RC4G, 4 Dumbo\_P |  |  | Fine tune |
| 76 | Realacc | 0 R11 |  |  |  |
| 77 | OMP | 0 only |  |  | Fine tune |
| 78 | M-Link | 0 only | Yes |  |  |
| 79 | WFLY2 | 0 RF20x | Yes |  | Option |
| 80 | E016Hv2 | 0 E016Hv2 |  |  | Fine tune |
| 81 | E010r5 | 0 only |  |  |  |
| 82 | LOLI | 0 only | Yes |  |  |
| 83 | E129 | 0 STD, 1 C186 |  |  |  |
| 84 | JOYSWAY | 0 only |  |  |  |
| 85 | E016H | 0 only |  |  |  |
| 89 | Losi | 0 only |  |  |  |
| 90 | MouldKg | 0 Analog, 1 Digital |  |  | Option |
| 91 | Xerall | 0 only |  |  |  |
| 92 | MT99XX2 | 0 PA18, 1 SU35 |  |  |  |
| 93 | Kyosho2 | 0 KT-17 |  |  |  |
| 94 | Scorpio | 0 only |  | Yes |  |
| 95 | BlueFly | 0 only |  |  | Fine tune |
| 96 | BumbleB | 0 only |  |  | Fine tune |
| 97 | SGF22 | 0 F22, 1 F22S, 2 J20 |  |  |  |
| 98 | Kyosho3 | 0 only |  |  |  |
| 99 | XK2 | 0 X4, 1 P10 |  |  | Fine tune |
| 100 | YuXiang | 0 only |  |  |  |
| 102 | JIABAILE | 0 STD, 1 GYRO |  |  |  |
| 103 | H36 | 0 only |  |  |  |

- The radio’s own list leaves out 27 OpenLRS, 38 CFlie, 54 Scanner, 75 ExpLRS, 86 Config, 87 IKEA, 88 WILLIFM and 101 Pinecon. Show such a number if a file has it.
- 112 is FrSky ACCESS on newer modules. 104 to 113 are otherwise spare, for protocols the radio doesn’t know yet. It allows subtypes 0 to 7, failsafe, map and an option for them.
- With a real module connected, a colourlcd radio asks the module for its list. So a module with other firmware can have more or fewer protocols. Let people type a number that isn’t listed.

### Trainer

`trainerData` has a `mode`. An unknown word becomes `OFF` (R). The meanings are S.

| Mode | Meaning |
| --- | --- |
| `OFF` | No trainer |
| `MASTER_TRAINER_JACK` | This radio is the teacher, with a cable in the trainer socket |
| `SLAVE` | This radio is the student, with a cable |
| `MASTER_SBUS_EXT`, `MASTER_CPPM_EXT` | Teacher, with a receiver in the external module bay. The external module must be off. |
| `MASTER_SERIAL` | Teacher, over a serial port set to SBUS trainer in the radio’s settings. Older files call it `MASTER_BATT_COMP`. |
| `MASTER_BT`, `SLAVE_BT` | Teacher and student over Bluetooth. The T15 and MK3 don’t have it. |
| `MASTER_MULTI` | Teacher, through a multi-protocol module |
| `MASTER_CRSF` | Teacher, through an ExpressLRS or Crossfire module |

What two of the modes need:

- **`MASTER_BT` and `SLAVE_BT`** are offered on the `x7access`, `x9d+2019`, `x10`, `x10express` and `x12s`, and only while `bluetoothMode` in `radio.yml` is `TRAINER` (R on the `x12s`, the rest S). The other values are `OFF`, as in a new file, and `TELEMETRY`, which sends telemetry to a phone.
- The `x9e` has Bluetooth too, but only for telemetry. It never offers these two modes (S).
- The `x9e` also doesn’t offer `MASTER_SBUS_EXT` unless `bluetoothMode` is `OFF` (R). That is on purpose: Bluetooth and this mode share one serial port. No other radio has this rule (S).
- On a real `x9d+2019` without the Bluetooth part, the radio sets `bluetoothMode` back to `OFF` (S).
- **`MASTER_CRSF`** needs a connected ExpressLRS module, internal or external, that reports version 4.0 or later (S). The setting in the file isn’t enough. The simulator has no module, so it never offers the mode. The app can’t check this, so offer it when a module is `TYPE_CROSSFIRE`, with a note about the version.

* The radio offers only the modes that its parts and settings allow. The app can’t check everything, so keep a mode it wouldn’t offer.
* `channelsStart`, `channelsCount`, `frameLength`, `delay` and `pulsePol` matter only for `SLAVE`. Here `channelsCount` is the difference from 8, so `0` is 8 channels and `-4` is 4 (S). This isn’t how `moduleData` counts.

For `SLAVE`, the student radio sends its channels down the cable. The largest or smallest values of all five settings were kept by the radio (R). The meanings and limits are S.

| Setting | Values |
| --- | --- |
| `channelsStart` | First channel, counted from 0. The last channel must not pass 32, so start plus 8 plus `channelsCount` is at most 32. |
| `channelsCount` | -4 to 8, which is 4 to 16 channels |
| `frameLength` | -20 to 35, in steps of 0.5 ms. `0` is 22.5 ms, `-20` is 12.5 ms and `35` is 40 ms. |
| `delay` | -4 to 10, in steps of 50 µs. `0` is 300 µs, `-4` is 100 µs and `10` is 800 µs. |
| `pulsePol` | Direction of the pulses: `0` negative, `1` positive |

More channels need a longer frame. When the person changes the number of channels, the radio’s screen sets `frameLength` to 4 for each channel above 8, up to 35, and to 0 for 8 or fewer (S).

## Timers

A model has three timers in `timers`, by number from 0. A timer with only default values is left out of the file (R).

| Setting | Values | Source |
| --- | --- | --- |
| `mode` | See below | R |
| `swtch` | A switch name, or `NONE` for always | R |
| `start` | Seconds. `0` counts up, and any other number counts down from there. The radio offers up to 8388607, but don’t go above 4194303: larger numbers can come back wrong, and 9000000 did. | R, radio’s limit S |
| `value` | The saved time in seconds. The radio writes it when it saves the model, and only uses it when `persistent` isn’t `0`. | R |
| `persistent` | `0` starts again each time, `1` keeps its time until a flight reset, `2` until the timer itself is reset | Keeping R, resets S |
| `minuteBeep` | `1` announces every minute | S |
| `countdownBeep` | How the end of a countdown sounds: `0` silent, `1` beeps, `2` voice, `3` vibration only | S |
| `extraHaptic` | `1` adds vibration to beeps or voice | S |
| `countdownStart` | When that starts: `1` at 30 seconds, `0` at 20, `-1` at 10, `-2` at 5 | S |
| `showElapsed` | `0` shows the time left, `1` the time passed. Only matters when `start` isn’t `0`. | S |
| `name` | See “Names that people give” | R |

| `mode` | The timer runs |
| --- | --- |
| `OFF` | Never. An unknown word becomes `OFF`. |
| `ON` | While `swtch` is on |
| `START` | From the first time `swtch` comes on. It then keeps running. |
| `THR` | While the throttle is above idle |
| `THR_REL` | At a speed that follows the throttle, so half speed at half throttle |
| `THR_START` | From the first time the throttle passes about 10%. It then keeps running. |

The modes were tested in the simulator (R), except the exact 10% (S). For the three throttle modes, `swtch` must be on too (S). “Throttle” here is the control in `thrTraceSrc`, see Model setup.

- A countdown goes on below zero, as negative seconds (R).
- As a source, a timer is its seconds out of 1024, so 10 seconds is about 1%. A countdown gives the time left, also with `showElapsed: 1` (R).

## Model setup

These are at the top level of the model file.

### Trims and throttle

| Setting | Values | Source |
| --- | --- | --- |
| `trimInc` | Size of one trim click: `-1` is 1, `0` is 2, `1` is 4 and `2` is 8. With `-2` it starts at 1 and grows as the trim moves from the middle. | R |
| `displayTrims` | Trim values on the main screen: `0` never, `1` for a moment after a change, `2` always | S |
| `extendedTrims` | `1` lets trims go to 512 instead of 128 | S |
| `throttleReversed` | `1` turns the throttle stick around | R |
| `thrTraceSrc` | What counts as the throttle for timers and the throttle warning: `Thr`, a knob or slider such as `P1`, or a channel such as `ch(4)`. Anything else becomes `Thr`, also a name with `!` in front. | Names R, use S |
| `thrTrim` | `1` makes the throttle trim move only the idle end | R |
| `thrTrimSw` | Which stick’s trim moves only the idle end, when thrTrim is 1: `0` the throttle’s, `1` the elevator’s, `2` the rudder’s, `3` the aileron’s. The two trims don’t swap places, see below. | `R` |

With `thrTrim: 1`, idle is -100% with the trim at -128, -75% at 0 and -50% at 128. Full throttle stays at 100% (R). Each click of the throttle trim is then 4, whatever `trimInc` says (S).

**`thrTrimSw` alone doesn’t give the throttle another trim.** Every trim keeps its place, its value and its stick (R). With `thrTrim: 1` and `thrTrimSw: 1`, the elevator’s trim acts on the elevator in the idle-end way, and the throttle’s trim becomes a normal one. That is rarely what a person wants. To really use the elevator’s trim for the throttle’s idle, also change the inputs: `trimSource: -2` in the throttle’s line and `trimSource: -3` in the elevator’s. Then the elevator’s trim moved only the throttle’s idle, from -75% to -50%, and the throttle’s trim moved the elevator (R).

With `thrTrim: 0`, `thrTrimSw` changes nothing (R), except that with `throttleReversed: 1` the chosen trim is the one that is turned around (S). The steps of 4 also belong to the chosen trim (S).

### Checks before flight

The radio makes these checks when it starts or loads a model. It shows a warning until the control is moved to the right place or a key is pressed. The simulator does this too when the app starts it with the checks on.

| Setting | Values | Source |
| --- | --- | --- |
| `disableThrottleWarning` | `1` turns the throttle check off | R |
| `enableCustomThrottleWarning` | `1` checks for the next setting instead of idle | R |
| `customThrottleWarningPosition` | -100 to 100 percent | R for 0, limits S |
| `switchWarning` | By switch name, each with a `pos`: `none` for no check, `up`, `mid` or `down` | R |
| `potsWarnMode` | `WARN_OFF`, `WARN_MANUAL`, or `WARN_AUTO`, where the radio stores the positions itself when it saves the model | `WARN_MANUAL` R, rest S |
| `potsWarnEnabled` | Which knobs and sliders to check, as a sum: 1 for the first, 2 for the second, 4 for the third, and so on | R for 1, rest S |
| `potsWarnPosition` | By number from 0, each with a `val` from -64 to 64. 32 is 50%. | R |
| `displayChecklist` | `1` shows the model’s checklist | R |
| `checklistInteractive` | `1` turns each line that starts with `=` into a box to tick | R |

- Offer `mid` only for switches with three positions. The radio doesn’t check a switch that springs back (S).
- For the buttons SW1 to SW6, `up` is off and `down` is on (S).
- Older files have one text instead, `switchWarningState`, such as `AuB-Cd`. `u` is up, `-` is the middle and `d` is down (S). Keep it as it is, unless the person edits the checks.
- The checklist is a plain text file in `MODELS`. It is named after the model’s name, such as `MODEL01.txt`, or after its file, such as `model1.txt`. Both worked (R).
- All boxes must be ticked before the checklist closes (S).

### Other

| Setting | Values | Source |
| --- | --- | --- |
| `jitterFilter` | `GLOBAL` follows the radio’s own setting, `ON` and `OFF` replace it for this model | S |
| `beepANACenter` | Which controls beep as they pass the middle, as a sum: 1 rudder, 2 elevator, 4 throttle, 8 aileron, 16 the first knob, 32 the second, and so on | S |

**Sensors, functions and USB:**

| Setting | Values | Source |
| --- | --- | --- |
| `ignoreSensorIds` | `1` accepts a sensor’s values from any receiver, and not only from the one that it was found on. The radio calls this “Ignore instances”. | Stored R, meaning S |
| `showInstanceIds` | `1` shows each sensor’s receiver number on the radio’s telemetry page | Stored R, meaning S |
| `noGlobalFunctions` | Old. The radio changes `1` to `radioGFDisabled: OFF` and `noGlobalFunctions: 0`. Don’t offer it. | R |
| `usbMode` | What the radio does when plugged into a computer: `GLOBAL` follows `USBMode` in `radio.yml`, or `ASK`, `JOYSTICK`, `STORAGE` or `SERIAL` | `SERIAL` stored R, rest S |

### Pages and features

Each of these is `GLOBAL`, `ON` or `OFF`. `GLOBAL` follows the setting with the same name in `radio.yml`. The names are misleading: **`ON` shows the page and `OFF` hides it**, although the names end in `Disabled` (R for `modelHeliDisabled` and `modelSFDisabled`, rest S). In `radio.yml`, `1` hides the page.

| Setting | Page | What `OFF` also does |
| --- | --- | --- |
| `modelHeliDisabled` | Helicopter | `CYC1` to `CYC3` stay at 0 (R) |
| `modelSFDisabled` | Special functions | The model’s special functions stop working (R) |
| `radioGFDisabled` | Global functions | Global functions stop working for this model (S) |
| `modelLSDisabled` | Logical switches | Nothing. They keep working (R). |
| `modelFMDisabled`, `modelCurvesDisabled`, `modelGVDisabled` | Flight modes, curves, global variables | Nothing found (S) |
| `modelTelemetryDisabled`, `modelCustomScriptsDisabled` | Telemetry, scripts | Mixer scripts keep running, and mixes still get their outputs (R). The radio also stops offering telemetry sensors or script outputs in its lists of sources (S). Nothing else was found (S). |
| `radioThemesDisabled`, `radioTrainerDisabled` | The radio’s own themes and trainer pages | Nothing found (S) |

Some older files have `0` or `1` here. The radio reads `1` as `GLOBAL` (R for `modelGVDisabled`).

### Helicopter

`swashR` mixes three controls for a helicopter’s swashplate. The results are the sources `CYC1` to `CYC3`, which need mix lines to reach a channel.

**Where the radio shows it:** every radio has the page except the `mt12`.

- **Colourlcd:** it isn’t in the model menu. It is the **Heli Settings** button, the last one on the Model Settings page (R on the T15, rest S).
- **Bw128 and bw212:** it is a page of its own, right after the model setup page (S).
- **`mt12`:** `CYC1` to `CYC3` always stay at 0, whatever `swashR` and `modelHeliDisabled` say (R). That is on purpose, because this car radio has no helicopter feature. Don’t offer the page or these sources there, but keep them in a file that has them.

| Setting | Values | Source |
| --- | --- | --- |
| `type` | `TYPE_NONE`, `TYPE_120`, `TYPE_120X`, `TYPE_140` or `TYPE_90` | R |
| `value` | The ring, 0 to 100. It limits how far elevator and aileron can go together. `0` is no limit. | R, limits S |
| `elevatorSource`, `aileronSource`, `collectiveSource` | A source, or `NONE`. The radio offers sources up to the channels, so no timers or sensors. | R, limits S |
| `elevatorWeight`, `aileronWeight`, `collectiveWeight` | -100 to 100 percent. Negative turns the control around. | R, limits S |

**Highest channel for the three sources:** the radio keeps each of them as a number from 0 to 255 in its own list of sources. On 23 radios the last channels are above 255. The number then starts again from 0, so the first channel too high becomes `NONE`, the next `I0`, then `I1` and so on (R on the T15). It happens when the file is read, and the radio’s own page offers these channels too (S).

| Radio | Highest channel that works |
| --- | --- |
| `tx16smk3` | `CH23` |
| `gx10`, `gx15`, `st16`, `t15h7`, `t15pro`, `t22`, `tx15`, `v15` | `CH24` |
| `t15` | `CH26` |
| `c14`, `pa01`, `t18h7`, `v12`, `v16` | `CH27` |
| `f16`, `t16`, `t18`, `tx16s`, `x10`, `x10express`, `x12s` | `CH29` |
| `h17` | `CH30` |
| The other 26 | `CH32` |

The source and the simulators agree on all of these (R). Offer channels only up to the highest one, and warn about a file that goes above it. Of all the settings that take a source, only these three have this limit (S).

With E, A and C as the three controls after their weights, the results are as follows. All were tested (R).

| `type` | `CYC1` | `CYC2` | `CYC3` |
| --- | --- | --- | --- |
| `TYPE_120` | C - E | C + E/2 + 0.866 A | C + E/2 - 0.866 A |
| `TYPE_120X` | C - A | C + A/2 + 0.866 E | C + A/2 - 0.866 E |
| `TYPE_140` | C - E | C + E + A | C + E - A |
| `TYPE_90` | C - E | C + A | C - A |

The ring works on elevator and aileron before their weights. If the two together are longer than the ring, both shrink by the same share: with `value: 50` and both sticks full, each becomes 35.4% (R). With TYPE\_NONE and no ring, the radio leaves swashR out of the file, so the other values are lost (S).

### USB joystick

These matter when the radio is plugged into a computer as a joystick. The simulator has no USB, so only the stored values are R, and the meanings are S.

| Setting | Values |
| --- | --- |
| `usbJoystickExtMode` | `0` classic: channels 1 to 8 are axes and 9 to 32 are buttons. `1` advanced: the settings below are used. |
| `usbJoystickIfMode` | What the computer sees: `JOYSTICK`, `GAMEPAD` or `MULTIAXIS` |
| `usbJoystickCircularCut` | Keeps pairs of axes inside a circle: `0` none, `1` X-Y and Z-rotX, `2` X-Y and rotX-rotY, `3` X-Y and Z-rotZ |
| `usbJoystickCh` | By channel number from 0 to 25, see below |

| In `usbJoystickCh` | Values |
| --- | --- |
| `mode` | `CH_NONE`, `CH_BUTTON`, `CH_AXIS` or `CH_SIM` |
| `inversion` | `1` turns the channel around |
| `param` with `CH_AXIS` | `0` X, `1` Y, `2` Z, `3` rotX, `4` rotY, `5` rotZ, `6` slider, `7` dial, `8` wheel |
| `param` with `CH_SIM` | `0` aileron, `1` elevator, `2` rudder, `3` throttle, `4` accelerator, `5` brake, `6` steering, `7` direction pad |
| `param` with `CH_BUTTON` | How the buttons work, `0` to `4`, see below |
| `btn_num` | The first button, 0 to 31. Only for `CH_BUTTON`. |
| `switch_npos` | Number of positions minus one, 0 to 7. Only for `CH_BUTTON`. `0` is a single push button. |

| Button `param` | Radio’s name | Meaning |
| --- | --- | --- |
| `0` | Normal | With one position, the button is on while the channel is above the middle. With more, each position has its own button. |
| `1` | Pulse | The same, but the button is pressed for only 0.2 seconds |
| `2` | SWEmul | The button changes between on and off each time the channel goes above the middle. Uses `switch_npos: 0`. |
| `3` | Delta | Two buttons. The first is pressed briefly when the channel goes down, and the second when it goes up. Uses `switch_npos: 1`. |
| `4` | Companion | Like Normal, but two positions use one button, and three use two, with neither on in the middle |

- A channel uses the buttons from `btn_num` to `btn_num` plus `switch_npos`, or one fewer for two or three positions in Companion mode. Keep the last at 31 or below.
- Warn when two channels use the same button, axis or sim axis. The radio warns too, but allows it. It doesn’t warn about slider, dial and wheel, which can be used more than once.

**What the computer gets in classic mode.** The radio calls itself a game pad. Each report has 19 bytes, without a report number (S):

| Bytes | What |
| --- | --- |
| 0 to 2 | 24 buttons, one bit each. Channel 9 is button 1, the lowest bit of byte 0. Channel 32 is button 24. A button is on while its channel is above 0. |
| 3 and 4 | Channel 1: X |
| 5 and 6 | Channel 2: Y |
| 7 and 8 | Channel 3: Z |
| 9 and 10 | Channel 4: rotX |
| 11 and 12 | Channel 5: rotY |
| 13 and 14 | Channel 6: rotZ |
| 15 and 16 | Channel 7: slider |
| 17 and 18 | Channel 8: dial. In 2.8 a second slider. |

Each axis has 16 bits with the low byte first. -100% is 0, 0% is 1024 and 100% is the highest value. Anything beyond -100% or 100% is cut off. The highest value depends on the version and the radio:

| Firmware | Highest value | Battery |
| --- | --- | --- |
| Up to 2.10 | 2047 | No |
| 2.11.0 to 2.12.2 | 2048 | One more byte at the end, 0 to 100% |
| From 2.12.3, with 3.0 and 3.1 | 2047 | No |
| The nine radios below, from 2.11 | 2048 | No |

So the app should read the layout and the range from the radio’s own HID description.

**Nine radios have no advanced mode** from 2.11 on: `commando8`, `pocket`, `t20`, `tprov2`, `tx12mk2`, `x7access`, `x9dp2019`, `x9e` and `zorro` (S, and seen in the release files). They always use classic mode. The `x9dp2019` had none in 2.10 either. The settings stay in the model file (R for the `x9e`), but do nothing.

**Advanced mode** sends axes from 0 to 2048 from 2.11 on, and adds a battery byte (S).

**Serial number:** every radio sends one, but most send the same (S, and seen in the release files).

- Radios with a `.bin` file, such as the `t15` and `gx12`, all send `00000000001B`. It can’t tell two radios apart.
- Radios with a `.uf2` file, such as the `tx16smk3`, send 12 hex digits made from the number in their processor. It should differ for each radio, and stay the same for one radio.
- To know the type of radio, use the product name, such as `Jumper T15 Joystick` or `RadioMaster GX12 Joystick`. The manufacturer’s name is always `OpenTX`, and the USB number is `1209:4F54` for all.

**What the computer sees when two channels share one.** All of this is S, the same in 2.12.6 and 3.1. It was not tried with a real radio and computer.

| Shared | What the radio sends |
| --- | --- |
| Button | One button, and the latest change wins |
| Axis | Both, as two separate axes of the same kind |
| Sim axis, except direction pad | Both, as two separate sim axes of the same kind |
| Direction pad | Only the channel with the highest number. The others are ignored. |

- **Buttons:** a channel sets its buttons only when its own position changes, not all the time. So one channel can release a button that the other still holds down, and it stays released until one of them changes again. At the start every channel sets its buttons in order, so the highest number wins. SWEmul and Delta wait for their first change.
- **Several positions:** each change sets all of the channel’s buttons, so it also releases shared ones that it isn’t using. In Companion mode with two positions that is only one button.
- **Pulse and Delta** release their buttons after 0.2 seconds, even if another channel holds them. **SWEmul** switches the button to the opposite of what it is, whoever set it.
- **Axes and sim axes:** the radio never combines them, and sends them in the order of the channels. What happens next depends on the computer and the program: it may show both, or use only one. The app can’t predict that, so the warning should say so.
- **Slider, dial and wheel** are sent in the same way when used more than once.
- **An axis and a sim axis** are never the same one, even with the same `param`.
- **With `usbJoystickCircularCut`:** if two channels share an axis of a pair, only the one with the highest number is kept inside the circle.

## Screens and widgets

Colourlcd radios keep their main screens in `screenData` and the top bar in `topbarData`. Bw radios have `screens` instead, described at the end of this section.

### Limits

| What | Limit | Known by |
| --- | --- | --- |
| Main screens | 10 | S |
| Places in one layout | 10 in the file. No built-in layout has more. | S |
| Options of one layout | 10 in the file. Most built-in ones use 5, `Layout1x6` uses 7 and `Layout2x4` uses 9. | S |
| Options of one widget | 50 | S |
| `widgetName` | No fixed limit. A name of 300 characters came back whole. | R |
| Text in a `String` option | The radio’s editor takes 255 characters. A text of 300 in the file came back whole. Keep to 255. | S for 255, R for 300 |

- **A widget the radio doesn’t know** stays in the file with its name and options, and its place is empty on the screen (R).
- **Write every option.** This matters most for layouts and scripts. Layout options that are missing are read as off, so the top bar, trims and sliders disappear (R). Missing options of a script widget become 0, empty or `NONE`, not the script’s defaults (R).
- **Quotes in a text** are saved as `\x22` (R).
- The old layout name `Layout6x1` is read as `Layout1x6` (S).

### Option types in the file

| `type` | Key under `value` | What it holds | Known by |
| --- | --- | --- | --- |
| `Signed` | `signedValue` | A whole number, which can be negative | R |
| `Unsigned` | `unsignedValue` | A whole number from 0. It is also used for choices, see below. | R |
| `Bool` | `boolValue` | 0 or 1 | R |
| `String` | `stringValue` | A text in quotes, or the name of a file | R |
| `Source` | `source` | A source name, as in Names of sources | R |
| `Color` | `color` | `COLIDX` and a number, or `0xRRGGBB` | R |

Layout options use only `Bool` and `Color`. An unused one has the type `None` and is normally left out (S).

If the `type` isn’t the one the widget expects, the radio puts the option back to its default (R for a `Value` widget with `Signed` in place of `Source`).

What an `Unsigned` number means depends on the option, and the file doesn’t say which it is:

| Kind of option | Meaning of the number | Known by |
| --- | --- | --- |
| Text size | 0 STD, 1 BOLD, 2 XXS, 3 XS, 4 L, 5 XL, 6 XXL, 7 LXL, which is between XL and XXL | R for 3, rest S |
| Alignment | 0 left, 1 centre, 2 right | R for 2, rest S |
| Timer | 0 is timer 1, 1 is timer 2, 2 is timer 3 | R |
| Slider | The number itself | R |
| Choice from a list | Counted from 1: 1 is the first choice | S |
| Switch | The radio’s own switch number. See Script widgets. | R |

### Which screen is showing

On colourlcd radios `view` in the model file is the main screen that was showing last, counted from 0 (R). The radio opens the model on that screen, and changes `view` when the user swipes to another. If the number is too high, the radio shows the last screen and corrects it (R). When the app removes a screen, it should lower `view` to match.

The `x9d+2019` and `x9e` use the model’s `view` for which of their main pages is showing. Bw128 radios don’t use it. They keep their page in `view` in `radio.yml` (S).

### Widget colours

A colour is `0xRRGGBB` or `COLIDX` and a number. The radio keeps 5 bits of red, 6 of green and 5 of blue, so the lowest bits are lost: `0x123456` comes back as `0x103450` (R). To avoid needless changes, the app can clear them first: red and blue to a multiple of 8, green to a multiple of 4.

Numbers 0 to 13 follow the theme. The colours here are the built-in theme’s, which is named EdgeTX Default. All were seen in the T15 simulator, without their lowest bits (R).

| Number | Name in a theme file | Built-in colour |
| --- | --- | --- |
| 0 | `PRIMARY1` | `0x000000` |
| 1 | `PRIMARY2` | `0xFFFFFF` |
| 2 | `PRIMARY3` | `0x0C3F66` |
| 3 | `SECONDARY1` | `0x125E99` |
| 4 | `SECONDARY2` | `0xB6E0F2` |
| 5 | `SECONDARY3` | `0xE4EEF2` |
| 6 | `FOCUS` | `0x14A1E5` |
| 7 | `EDIT` | `0x009909` |
| 8 | `ACTIVE` | `0xFFDE00` |
| 9 | `WARNING` | `0xE00000` |
| 10 | `DISABLED` | `0x8C8C8C` |
| 11 | `QM_BG`, behind the quick menu | `0x000000` |
| 12 | `QM_FG`, text of the quick menu | `0xFFFFFF` |
| 13 | None. Scripts can change it. | `0xAA5500` |

**Where the radio itself uses them.** All but `DISABLED` were seen in the simulated T15, TX16S, TX16S MK3, EL18 and PA01, by swapping one colour at a time (R). The list has the main places, not every one.

- **`PRIMARY1`:** labels and the text of lists.
- **`PRIMARY2`:** fields, buttons and the text on the top bar.
- **`PRIMARY3`:** signal bars that are off.
- **`SECONDARY1`:** the top bar, the text in fields and buttons, and trims.
- **`SECONDARY2`:** edges.
- **`SECONDARY3`:** the page.
- **`FOCUS`:** the ring around the chosen item, and the page arrow.
- **`EDIT`:** the field being changed.
- **`ACTIVE`:** active lines, and switches that are on.
- **`WARNING`:** warnings.
- **`QM_BG` and `QM_FG`:** the quick menu.
- **`DISABLED`:** the background of the on-screen keyboard, unused logical switches on the page that shows them all, and the value widget when its sensor’s value is too old (S).

Numbers 14 to 33 are fixed and don’t change with the theme (R):

| Number | Colour | Number | Colour |
| --- | --- | --- | --- |
| 14 | `0x000000` black | 24 | `0x00A000` dark green |
| 15 | `0xFFFFFF` white | 25 | `0x00B43C` bright green |
| 16 | `0xEAEAEA` | 26 | `0x0000FF` blue |
| 17 | `0xC0C0C0` | 27 | `0x0000A0` dark blue |
| 18 | `0x404040` | 28 | `0x00FFFF` cyan |
| 19 | `0x606060` | 29 | `0xFFFF00` yellow |
| 20 | `0xFF0000` red | 30 | `0x9C6D20` light brown |
| 21 | `0xA00000` dark red | 31 | `0x6A4810` dark brown |
| 22 | `0xFF9999` light red | 32 | `0xE5641E` orange |
| 23 | `0x00FF00` green | 33 | `0xC000C0` magenta |

**What the radio offers:** its colour editor has four pages. Two set any colour, by red, green and blue or by hue. One offers the theme colours 0 to 12, and one the fixed colours 14 to 33. It never offers 13 (S). Higher numbers show as white (R for 34).

### Themes on the card

All S, except the example files, which come from the SD card downloads.

Each theme is a folder in `THEMES` with a file `theme.yml`. Folder names that start with a dot are skipped. The file looks like this:

```
---
summary:
  name: My theme
  author: Somebody
  info: A short description
colors:
  PRIMARY1: 0xA0A0A0
  PRIMARY2: 0x202020
```

- **Colours** use the names in the table above. A value is `0xRRGGBB` or `RGB(160,160,160)`. A name that is missing gets the built-in colour. A value that can’t be read becomes black (R). After 0x the radio reads up to the first character that isn’t hex, and only the lowest 24 bits count (R). If a name is there twice, the last one counts (R). The four themes in the SD card download have no `QM_BG` or `QM_FG`.
- **Lengths:** `name` up to 26 characters, `author` 50 and `info` 255.
- **Which theme is in use:** `selectedTheme` in `radio.yml` holds the theme’s `name`, not its folder. If no theme has that name, the radio uses the built-in one. The built-in theme has no `theme.yml`.
- **Background picture:** the theme’s `background_480x320.png` for a screen of that size, then its `background.png`, then the picture in `THEMES/EdgeTX`.
- **The picture in `THEMES/EdgeTX`:** for another theme that has no picture, the radio looks there only for `background.png`. When the built-in theme itself is in use, it takes `background_480x320.png` from that folder first. Both were seen in the simulated T15 (R).
- **Folder and theme names:** a folder name longer than 64 bytes isn’t found (R). The radio sorts themes by name. If two have the same name, the first in the folder’s own order counts (R).
- `logo.png` and `screenshot1.png` and so on are only previews.

### Script widgets

The radio looks in every folder of `WIDGETS` for `main.lua`, once, when it starts. It skips folders that start with a dot (S).

**The name in the model file comes from the script, not the folder** (R). A script in `WIDGETS/Folder` that gives the name `InShown` is saved as `widgetName: "InShown"`, and writing `Folder` shows nothing.

The script must return a table with these parts:

| Part | Meaning | Known by |
| --- | --- | --- |
| `name` | The name for the model file | R |
| `options` | The list of options. It must be there, but it can be empty. Without it the widget isn’t loaded. | R |
| `create` | A function. Without it the widget isn’t loaded. | S |
| `translate` | Optional function that gives other names to show for the widget and its options. The file keeps the original name. | S |
| `update`, `refresh`, `background`, `useLvgl` | Not needed by the app | S |

Each option is a list in this order: name, kind, default, then two more that depend on the kind. For example `{ "Size", VALUE, 5, -10, 2000 }`. Options are saved by position, from 0, and their names are not in the model file (R).

| Kind | Saved as | Default | Fourth and fifth items |
| --- | --- | --- | --- |
| `VALUE` | `Signed` | A number | Lowest and highest, -100 and 100 if missing |
| `SOURCE` | `Source` | A number, a name, or a list of names, where the first that exists is used | Not needed |
| `BOOL` | `Bool` | 0 or 1 | None |
| `STRING` | `String` | A text | None |
| `COLOR` | `Color` | A colour, such as `RED` or `COLOR_THEME_FOCUS` | None |
| `TEXT_SIZE` | `Unsigned` | A number, see above | None |
| `ALIGNMENT` | `Unsigned` | A number, see above | None |
| `TIMER` | `Unsigned` | A number from 0 | None |
| `SLIDER` | `Unsigned` | A number | Lowest and highest, 0 and 9 if missing |
| `CHOICE` | `Unsigned` | A number from 1 | The list of choices, as texts |
| `SWITCH` | `Unsigned` | A number, a name, or a list of names, where the first that exists is used | Not needed |
| `FILE` | `String` | A file name | The folder to choose from |

The column “Saved as” is R for all twelve kinds. The defaults and limits are S, but the defaults of a script with all twelve were also seen in the simulator.

- **How many:** 50. Later ones are ignored (S).
- **Switches** are saved as a number. `SA-` was saved as 2 (R), and each switch takes three numbers: up, middle, down, so `SA` is 1 to 3. The order of the others depends on the radio, and an inverted switch becomes a very large number (S). The safest way is to show the number, keep it, and let the user change it on the simulated radio.

**Reading a script without running it** works only for simple ones. A script is a program, so the name and options can be computed. Several widgets in the SD card download write `local app_name = "BattCheck"` and then `name = app_name`. The app can read plain texts, numbers and such simple variables, and should say when it couldn’t read the rest. It should not guess.

**The simulator can tell the app** (R). There is no function that lists the widgets, but the text passed to `simuTrace` has it. The wording is not a promise and could change between versions:

- `Loaded Lua widget InShown` for each script widget that loaded. The line `luaLoadFile(/WIDGETS/Folder/main.lua)` before it gives the folder.
- A line with `Error loading script`, the file and the reason, when a script is broken.
- `WidgetFactory::create() setting option 'Size'` for each option of a widget that is on a screen, in order.

To learn the options of a widget this way, start the simulator on a temporary card with a model that has the widget in one place, without any options. The trace gives the option names. Then press a trim, so that the radio saves the model: the file now has every option with its `type` (R). It doesn’t give the defaults, limits or choices, because the options are saved as 0 or empty. Those come from the script, or from the simulated radio: when the user picks the widget there, the radio fills in the script’s defaults, and saves them (R).

### Telemetry screens on bw128 and bw212

These radios have four screens in `screens`, numbered 0 to 3. `type` is `NONE`, `VALUES`, `BARS` or `SCRIPT`. Changing the type on the radio clears the screen’s settings (S). Tested on `boxer` and `x9d+2019`.

| Type | What it holds | Known by |
| --- | --- | --- |
| `VALUES` | 4 lines of 2 sources, or 3 on the `x9d+2019` and `x9e` | R |
| `BARS` | 4 bars, each with `source`, `barMin` and `barMax` | R |
| `SCRIPT` | `file`, the name of a script in `SCRIPTS/TELEMETRY`, without `.lua`. The limit is 6 characters, and a longer name is cut. | R |

**Sources:** any source the radio has, up to the last sensor, including each sensor’s lowest and highest value (S). A source can’t be inverted: `!ch(0)` became `NONE` (R). On the `boxer`, a third source in a line is dropped (R).

**`barMin` and `barMax`** are whole numbers. What they mean depends on the source:

| Source | Meaning | Lowest and highest | Known by |
| --- | --- | --- | --- |
| Inputs, sticks, knobs, switches, logical switches, trainer channels | Percent, as shown | -100 to 100 | S |
| Channels | Percent, as shown | -100 to 100, or -150 to 150 with `extendedLimits` | R for the meaning |
| Trims | Percent | -128 to 128, or -512 to 512 with `extendedTrims` | S |
| Global variables | The variable’s number, without its decimal point | The variable’s own limits | S |
| `TX_VOLTAGE` | Tenths of a volt: 84 is 8.4 V | 0 to 255 | R for the meaning |
| `TX_TIME` | Minutes since midnight | 0 to 1439 | S |
| Timers | Seconds: 90 is 1:30 | -32399 to 32399 | R for the meaning |
| Sensors | The value without its decimal point, by the sensor’s `prec`: with `prec: 1`, 84 is 8.4 | -30000 to 30000 | R for the meaning |

- **The file** takes -32768 to 32767. A higher number wraps round: 40000 became -25536 (R). The radio doesn’t correct a number outside the table’s limits until the user edits it.
- **Defaults:** choosing a source on the radio sets -100 and 100 up to the channels in the list of sources, and 0 and 0 for everything after them. Both at 0 gives a useless bar, so the app should ask for limits (S).
- **Reversed bars:** if `barMin` is higher than `barMax`, the bar fills the other way (S).

**Inputs of a script:** the file has room for `inputs`, 8 numbers, and the radio keeps them (R). But the radio has no page to set them and never passes them to the script (S). The app should keep them and not show them.

## Radio settings

The app shows the settings in `RADIO/radio.yml`, and can’t change them in the first version. The file uses the same format as models. Values were checked by changing the file and reading the T15’s own settings screens in the simulator, so R here means a colourlcd radio. “Screen types” lists the settings that only some types have.

- **In the first version, never write the real `radio.yml`.** If its `checksum` line doesn’t match the rest, the radio rejects the file, keeps it as `radio_error.yml` and starts with default settings (R).
- **The simulator does write it.** It adds its running time to `globalTimer` (R). Always run it on a temporary copy of the card, and copy back only the mixes the person saves.
- The simulator accepts a copy of the file without the `checksum` line (R).
- `ownerRegistrationID` and `bluetoothName` can identify a person. Don’t put them in logs or test files.
- Group settings much as below, with readable names and units. Show anything not listed here by its name and raw value. The settings vary with the firmware version (R).
- A setting whose name starts with `disable`, or ends in `Disabled`, is the opposite of what the radio’s screen shows. 1 means off (R).

### General

| Setting | Meaning | Known by |
| --- | --- | --- |
| `semver`, `board` | Firmware version that wrote the file, and the radio, `t15` | R |
| `ownerRegistrationID` | Owner’s ID, up to 8 characters | R, length S |
| `stickMode` | What the left stick controls. 0 is mode 1, rudder and elevator. 1 is mode 2, rudder and throttle. 2 is mode 3, aileron and elevator. 3 is mode 4, aileron and throttle. | R |
| `templateSetup` | Channel order for new models, 0 to 23. The orders are listed as in a dictionary whose alphabet is R, E, T, A: 0 is RETA, 1 is REAT, 17 is TAER, 20 is AERT, 23 is ATER. | R for 8 values, rest S |
| `imperial` | 0 metric, 1 imperial | R |
| `ppmunit` | How channel values are shown: 0 whole percent, 1 percent with one decimal, 2 microseconds | R |
| `ttsLanguage`, `uiLanguage` | Voice and text language, such as `en` | R |
| `countryCode` | 0 America, 1 Japan, 2 Europe | R |
| `timezone`, `timezoneMinutes` | Hours from UTC, plus quarters of an hour. -3 and -2 mean -3:30. | R |
| `adjustRTC`, `gpsFormat` | Set the clock from GPS. Coordinates as 0 degrees, minutes and seconds, or 1 NMEA. | R |
| `USBMode` | 0 ask, 1 joystick, 2 storage, 3 serial | R |
| `rotEncMode` | Scroll wheel: 0 normal, 1 inverted | R |
| `splashMode` | Start-up picture. From -4 to 3: 15, 10, 8, 6, 4, 3, 2 and 1 seconds. For the picture itself, see Start-up picture on bw radios. | R |
| `pwrOffSpeed` | How long to hold the power button to switch off. From -2 to 2: 0.5, 3, 2, 1 and 0 seconds. | R |
| `pwrOffIfInactive` | Switch off after this many idle minutes. 0 to 255, where 0 is never. | R, 0 S |
| `switchesDelay` | Wait before a switch’s middle position counts, for sounds. Add 15 and multiply by 10 for milliseconds. From -15 to 85, which is 0 to 1000 ms. | R |
| `dontPlayHello` | 1 turns off the start-up sound | R |
| `globalTimer` | Total running time in seconds | R |
| `selectedTheme`, `currModelFilename` | Screen theme, and the selected model’s file. Colourlcd only. | R |

**Changing `ownerRegistrationID`** doesn’t change existing models (S). Each model has its own copy, `modelRegistrationID`, and the radio uses only that one with ACCESS receivers.

- **Flying:** the radio doesn’t send the ID with the channels, only the model’s receiver number. So nothing the radio sends to a bound receiver changes.
- **Registering and binding again:** the radio sends the model’s copy. An existing model therefore still uses the old ID, with no need to type it in.
- **New models** copy the new ID. A receiver that was registered with the old one should then have to be registered again, or the model given the old ID. What the receiver does is in FrSky’s firmware, which we can’t read, so this is a conclusion and not a fact.
- **On the radio,** a model’s ID can be changed too. It is “Reg. ID” in the Register window of an ACCESS module (R on the Boxer and TX16S MK3, as TX Workshop saw). That changes only this model’s `modelRegistrationID`, not the owner’s ID (S).
- **A model without `modelRegistrationID`** gets the current owner’s ID when the radio loads it. So before changing the owner’s ID, look for ACCESS models without that line and write the old ID into them.
- **An empty owner’s ID** is replaced with one made from the radio’s own chip number.

Writing down the old ID is still wise, for new models with old receivers. None of this was tried with a real receiver. Like the owner’s ID, `modelRegistrationID` can identify a person.

### Sound, vibration and warnings

| Setting | Meaning | Known by |
| --- | --- | --- |
| `beepMode`, `hapticMode` | `mode_quiet`, `mode_alarms` (warnings only), `mode_nokeys` (all but key presses) or `mode_all` | R |
| `speakerVolume` | 0 to 23, or 0 to 20 on the `gx15`, `tx15` and `tx16smk3` | R, limits S |
| `beepVolume`, `wavVolume`, `backgroundVolume`, `varioVolume` | 0 to 4, where 2 is normal | R |
| `beepLength`, `hapticLength`, `hapticStrength` | 0 to 4, where 2 is normal | R |
| `speakerPitch` | Hz added to beeps, 0 to 300. The file holds the Hz itself, so 30 means 30 Hz. The radio rounds it down to a multiple of 15. | R |
| `varioPitch`, `varioRange` | Climb sound. The pitch at zero is 700 + `varioPitch` Hz, and at most 1700 + `varioPitch` + `varioRange` Hz. `varioPitch` goes from -400 to 400, so 300 to 1100 Hz. On colourlcd radios the highest pitch goes from 900 to 2500 Hz, so the limits of `varioRange` depend on `varioPitch`. On the others `varioRange` itself goes from -800 to 800 (S). Both go in steps of 10. | R |
| `varioRepeat` | Time between climb beeps at zero: 500 + 10 times this, in milliseconds. From -30 to 50, which is 200 to 1000 ms. | R |
| `volumeSrc`, `backlightSrc` | A control that sets the volume or brightness, named as in mixes. The `tx16smk3` also takes `LIGHT`, its light sensor. `NONE` for none. | R |
| `audioMuteEnable` | 1 mutes the speaker while nothing plays | R |
| `vBatWarn` | Low battery warning, in tenths of a volt. From 30 to 120, or from 40 on the `x9d+2019` and `x9e`. | R |
| `vBatMin`, `vBatMax` | Range of the battery meter, in tenths of a volt. From 30 to 160, with the lowest at least 1 below the highest. | R |
| `inactivityTimer` | Minutes before the radio warns that nobody is using it. 0 to 250, where 0 is never. | R, 0 S |
| `disableAlarmWarning` | The start-up warning that sound is off | R |
| `disableRssiPoweroffAlarm`, `disableTrainerPoweroffAlarm` | The warnings when switching off with a receiver or trainer still connected | R |
| `disableRtcWarning` | The warning about the clock battery | R |

### Screen and lights

| Setting | Meaning | Known by |
| --- | --- | --- |
| `backlightMode` | What wakes the screen: `backlight_mode_keys`, `backlight_mode_sticks`, `backlight_mode_all` (both) or `backlight_mode_on` (always on). Colourlcd radios change `backlight_mode_off` to keys. On bw radios it keeps the light off (S). | R |
| `lightAutoOff` | Idle time before the screen dims. The file counts steps of 5 seconds, so 2 means 10 seconds and 120, the most, means 600. Colourlcd radios treat 0 as 5 seconds. | R |
| `backlightBright` | Brightness when on, counted down: 100 minus this is the percentage, or 99 minus this on the `c14`. The lowest percentage on a colourlcd radio is 1, but 5 on the `x12s`, 35 on the `h17` and 46 on the `x10`. The highest is 100, or 99 on the `c14`. | R |
| `blOffBright` | Brightness when dimmed, as a percentage. This one isn’t counted down. Only colourlcd radios have it. When the radio reads the file, it raises the brightness when on to at least this one. | R |
| `alarmsFlash` | 1 flashes the screen for warnings | R |
| `statusLedError`, `statusLedReady`, `statusLedEmit` | Status light colours: `LED_COLOR_RED`, `LED_COLOR_GREEN`, `LED_COLOR_BLUE` or `LED_COLOR_DEFAULT`. The defaults are red, blue and green. | R for the first and the defaults, rest S |

### Controls, connections and menus

| Setting | Meaning | Known by |
| --- | --- | --- |
| `calib` | Calibration of `LH`, `LV`, `RV`, `RH` (sticks), `P1` and `P2` (knobs): `mid`, `spanNeg` and `spanPos` | R |
| `switchConfig` | Each switch’s `name` and `type`: `NONE`, `TOGGLE` (springs back), `2POS`, `3POS`. The buttons SW1 to SW6 also have a `start`: `START_ON`, `START_OFF` or `START_PREVIOUS`. | R for those in a real T15’s file, rest S |
| `potsConfig` | Each knob’s `name`, `inv` (1 is reversed) and `type`, such as `with_detent` or `without_detent` | R for `with_detent`, rest S |
| `noJitterFilter` | 1 turns off smoothing of the sticks and knobs | R |
| `internalModule` | The built-in transmitter, such as `TYPE_CROSSFIRE` | R |
| `internalModuleBaudrate` | Its speed. The numbers differ between radios, see Module speeds. On the T15, from 0 to 5: 400k, 921k, 1.87M, 3.75M, 5.25M and 115k. | R |
| `serialPort` | What each serial port does. See Serial ports below. | R |
| `trainer` | `mix` has an item for each control: 0 rudder, 1 elevator, 2 throttle, 3 aileron. `srcChn` is the trainer channel, counted from 0. `mode` is `OFF`, `ADD` or `REPL`, and `studWeight` is a percentage. | R, `OFF` and `ADD` S |
| `customFn` | Global functions, which work with every model. Each has a switch in `swtch`, an action in `func` and its details in `def`. See Global functions below. | R |
| `keyShortcuts` | The page that a key opens. 0 to 2 are a short press of MDL, SYS and TELE. 3 to 5 are a long press of the same keys. Most colourlcd radios have all six, the `c14` four (0, 1, 3 and 4) and the `pa01` two. Its only such key, MDL, opens entry 1 with a short press and entry 3 with a long press (R), so entry 0 does nothing there. The `nb4p`, `pl18u`, `st16` and bw radios have none. A key set to none gets its usual page back at the next start, because the radio doesn’t save “none”. The radio doesn’t offer a page that another key already opens. | R for 0 to 2, rest S |
| `qmFavorites` | Favourites in the quick menu | S |
| `radioThemesDisabled`, `radioGFDisabled`, `modelHeliDisabled` and others like them | Hides a page from the menus: themes, global functions, helicopter. The others end in `Disabled` too. Every bw128 radio turns `modelGVDisabled` off again when it reads the file. That is on purpose (S), because those radios have no way to change it, so don’t offer it there. | R for these three, rest S |
| `modelQuickSelect` | 1 turns on quick model selection | R |
| `labelSingleSelect`, `labelMultiMode`, `favMultiMode` | Colourlcd only. Model list: 1 allows only one label at a time. With several, 0 means match all and 1 any. For favourites, 0 means must match and 1 optional. | R |
| `oneLogPerDay` | 1 keeps one log file a day | R |

**Names and knobs** (R): names of switches, buttons, knobs and sticks are cut to 3 characters. A knob set to `NONE` disappears from `potsConfig` at the next save. If the whole of `potsConfig` is missing, the radio has no knobs, not its usual ones.

**Screen contrast:** `contrast` matters only on bw radios. It goes from 10 to 30, from 0 to 45 on the `x9d+2019` and `x9e`, and from 2 to 254 where the screen has no backlight.

**Backlight colour:** `backlightColor` works only on the `x9d+2019` and `x9e`, from 0 to 20. Their firmware drives two backlights and divides the brightness between them. 0 is only the first, 20 only the second, and 10 half of each (S). Which colours they have isn’t in the source, and we found it nowhere else. Companion just says “Color 1” and “Color 2”. The firmware can’t tell whether a radio really has two colours fitted. So show a slider between “Colour 1” and “Colour 2”, without naming them.

**Battery calibration:** `txVoltageCalibration` goes from -127 to 127, where 0 is no correction. Each step changes the measured voltage by a fixed share (S for 3.1, and the same shares in 2.12.6):

| Radios | One step | At 8 volts | Whole range |
| --- | --- | --- | --- |
| `commando8`, `x7access`, `x9d+2019`, `x9e` | 1/128, about 0.8% | About 0.06 V | Almost 0 to almost double |
| `v14`, `v14lcd`, `v16` | Nothing. They have a separate voltage sensor. | 0 | None |
| All others | 1/1000, or 0.1% | About 0.008 V | 12.7% down or up |

- A higher number gives a higher voltage. The corrected voltage is used everywhere, the low battery warning included.
- Some radios add a small fixed amount afterwards, which calibration doesn’t change. So the steps are not exact.
- The radio’s calibration page shows two decimals, so one step of 0.008 V may not show.
- The simulator leaves this setting out of its voltage, which is why nothing changes there.
- The app can show the share, such as +1.2%, but not the voltage, because the file doesn’t hold the measured one. This has to be set on the radio, next to a voltmeter.

### Global functions

The format and actions are those of Special functions, but without `OVERRIDE_CHANNEL`, `ADJUST_GVAR` and the action shown as Push CS. The radio doesn’t offer logical switches, flight modes, SW buttons or single sensors as the switch. It keeps `L1` and `FM1` if they are in the file (R). Don’t offer them, because they would follow whichever model is selected.

| On the radio | `swtch` in the file | On when |
| --- | --- | --- |
| ON | `ON` | Always |
| One | `ONE` | Only for a moment, once each time a model starts and after a flight reset. It suits things that should happen once (R). |
| Act | `RADIO_ACTIVITY` | The radio is in use. It goes off 1 to 2 seconds after the last key, stick, switch or touch (R for a stick, rest S). |
| Trn | `TRAINER_CONNECTED` | A trainer signal comes in (S) |
| Tele | `TELEMETRY_STREAMING` | Telemetry comes in |

All of them work in special functions too. A `!` in front means “not”, but the radio doesn’t offer that for `ON` and `ONE`.

### Settings without a page

The app can show these as they are. What they do is S.

| Setting | Meaning |
| --- | --- |
| `fai` | Competition mode, which hides most telemetry. It works only in firmware built with that choice, which the normal build isn’t. |
| `jackMode` | What to do when something is plugged into a socket that headphones and trainer share: 0 ask, 1 headphones, 2 trainer. Only the `xlites` uses it. |
| `PPM_Multiplier` | Makes the trainer signal stronger or weaker: add 10 and divide by 10. 0 is 1.0, and -10 to 40 is 0.0 to 5.0. The radio shows it on its trainer page only while the model’s trainer mode is `MASTER_TRAINER_JACK`. |
| `bluetoothBaudrate` | Not used |
| `imuMax`, `imuOffset` | Largest angle and offset of the tilt sensor, in degrees. `imuMax` is the difference from 30. Only the `xlites` shows them, and nothing uses them in the development version. |

### Writing radio settings

This is for a later version. The values in the tables above are the ones to write.

- **Remove the `checksum` line when saving.** The radio then accepts the file, and adds a new checksum when it next saves (R). The app doesn’t need to calculate one.
- **Or write a new, correct one, as TX Workshop does.** Do this only if the old checksum fitted. Otherwise leave the line out, because a new checksum would hide the damage. The radio and the app can then both notice a file that gets damaged later. Work it out last, from the exact bytes that will be in the file. TX Workshop tried this in all 49 simulators: they accepted such files, and refused them with another number (R).
- Never leave an old `checksum` line above changed settings. The radio then starts with default settings, and even creates and selects a new model (R).
- `manuallyEdited: 1` also makes the radio accept a wrong checksum. It sets it back to 0 afterwards (R). Removing the line is simpler.
- Keep a backup, and write to a temporary file first. Losing this file means losing the stick calibration.
- Preserve every setting the app doesn’t know, as for models.
- Don’t offer `calib`, `globalTimer`, `semver`, `board` or `manuallyEdited` for editing. Calibration has to be done on the radio.
- Warn before changing `internalModule`, `internalModuleBaudrate`, `serialPort` and the types in `switchConfig` and `potsConfig`. They must match the hardware.
- Write only while the radio is off or connected as USB storage. A running radio overwrites the file with what it has in memory (S).
- In the simulator, use the temporary copy as before. Don’t copy its `radio.yml` back, because it also contains the simulator’s own changes.

**Checking a file for damage.** The checksum is a CRC-16 with polynomial 0x1021, starting from 0xFFFF, written as a decimal number. It covers every byte after the `checksum` line and its line ending. Firmware 2.8 to 2.12, 3.0.0-rc1, 3.0.0-rc2 and the development version all make and check it this way (R for 3.1, and for one file from a real radio with 2.12.0. Files saved by Companion 2.10.5, 2.12.0, 2.12.3, 2.12.4 and 3.0.0 fit too. S for the rest).

- **An undamaged file can fail the check.** Up to 2.11.8 and 2.12.5, the radio works out the checksum before it sets `manuallyEdited` back to 0 (S). If that setting was still 1, the saved file has `manuallyEdited: 0` but a checksum made for `manuallyEdited: 1`. So if a file fails, try again as if it said `1`. If that fits, the file is whole.
- **This is rare.** It can happen only after someone wrote `manuallyEdited: 1` into the file, and the checksum was right or missing. It’s one more reason for the app not to write that setting.
- **No `checksum` line, or `checksum: 0`,** means the file can’t be checked, not that it is damaged.

**On a real card.** We haven’t tried any of this on a real radio, so test it with a backup before relying on it. The first two points are S.

- **USB storage:** when storage mode starts, the radio saves its settings and closes the card. While connected it writes nothing. When the cable is pulled, it reads `radio.yml` and the models again, so its old settings don’t replace the new ones. Switching the radio off while it is still connected doesn’t write the old ones either.
- **What needs a restart:** the serial ports are only set up when the radio starts. After changing `serialPort`, the user should switch the radio off and on.
- **Without `checksum`:** 2.8, 2.10, 2.11, 2.12 and the development version of 27 December 2026 all accept the file (S for the older ones, R for the last). They skip the check when the line is missing and the file is longer than 25 bytes. So nothing warns about a file that was cut short.
- **Finish the write.** Save under a temporary name, make sure everything is on the card, then rename. Tell the user to eject the card before pulling the cable. Don’t use the names `radio_new.yml` and `radio_error.yml`: the radio uses them itself, and loads `radio_new.yml` when `radio.yml` is missing or damaged (S).

## Companion’s .etx files

An `.etx` file holds a radio’s settings and all its models in one file. It is a plain zip with the same files as an SD card, in the same format. This section describes Companion 3.1. What a file contains was checked against 18 real files from 9 different radios, saved by Companion 2.10.5 to 3.0.0. They fit this section (R). How Companion reacts when it opens a file is S, because we didn’t run it. The zip rules were tested with the zip library that Companion uses. No file older than 2.10.5 was seen, and no app has yet written an `.etx` file from this section, so open a few of TX Workshop’s own in Companion before relying on it.

| File in the zip | What it is | Without it |
| --- | --- | --- |
| `RADIO/radio.yml` | The radio’s settings | Companion refuses the file |
| `MODELS/model1.yml` and so on | One file for each model | It opens with no models |
| `MODELS/labels.yml` | Labels, colourlcd only | It opens. Labels come from the models |
| `MODELS/` and a name with `.txt` | A model’s checklist, if it has one | It opens |
| `IMAGES/` and the picture’s name | The models’ pictures | It opens |

There is nothing else in it, not even a version file. The version is `semver` in `radio.yml` and in each model.

**Model files:**

- **Colour radios:** `model`, a number and `.yml`, as on the card. Gaps in the numbers are fine.
- **Bw radios:** Companion writes two digits, `model00.yml` to `model59.yml`. The number is the model’s place in the list. It also reads `model0.yml`. It skips a number above 59, and the second of two files with the same number, and shows a warning.
- **Selected model:** `currModelFilename` in `radio.yml` on colourlcd radios. It can name a model that isn’t in the file (R). On bw radios, Companion goes by `currModel`, which is the number in the file name.
- If one model file can’t be read, Companion refuses the whole `.etx` file.

**`labels.yml`:** Companion writes only `Labels` and `Sort`, without `Models`, and reads only those two. It writes none for bw radios.

**Checklist:** Companion makes the name from the model’s name: small letters, with `_` for each space. `My Plane` gives `my_plane.txt`. It doesn’t look for a checklist named after the model’s file. The two traps below are from the real files (R).

- **An empty checklist** can be a file with a single zero byte. Of the 111 checklists in five files, 100 were like that. Show those as no checklist.
- **Characters that Windows doesn’t allow** can be in the name. For example, a model named `Glider: Club` would have `glider:_club.txt`. Read the zip in memory, or change such names before unpacking it to a folder. That goes for simulator cards too.

**Pictures:**

- **Which:** only those that a model names in `bitmap`, each once. If Companion can’t find one, it saves without it and shows a warning.
- **Colour radios:** `bitmap` holds the full name with its ending, such as `plane.png`. The file is then `IMAGES/plane.png`. Companion offers `.bmp`, `.jpg` and `.png`. The radio also offers `.jpeg`.
- **`x9d+2019` and `x9e`:** `bitmap` has no ending, such as `plane`, and the file is `IMAGES/plane.bmp`.
- **Bw128 radios** show no model picture.
- **Capitals:** they don’t matter inside the zip or on the card, but they do on many Linux computers. Write the name exactly as in `bitmap`, and ignore capitals when looking for it.

* **Missing pictures are normal** (R). Fifteen of the 18 real files name pictures in `bitmap` but hold none, seven of them with `semver: 3.0.0`. The other eight are from 2.10 and 2.12, which never saved pictures. Pictures came to the development version of 3.0 on 7 June 2026 (S). Four of the seven were saved before that. The other three were saved later, probably by an older test version, or without access to the radio or a copy of its card. The file doesn’t say which. Keep the name in `bitmap`, and look for the picture on the card.
* **Names that differ only in capitals:** one file holds two pictures whose names differ only in that way, as in `IMAGES/PLANE.PNG` and `IMAGES/PLANE.png`, for two models (R). On Windows, macOS and SD cards, the second would replace the first. In that file both are the same picture. If they differ, warn, or give one a new name in the model too.

**Extra files** are ignored when opening, and are gone once Companion saves. Companion also writes every settings file anew, so settings that it doesn’t know are lost. TX Workshop should keep both.

**What Companion checks in `radio.yml`:**

- **`checksum`:** Companion writes one, worked out as in “Checking a file for damage”. If it is wrong, Companion shows an error message but still opens the file. If it is missing, Companion says nothing. So write a correct one or none.
- **`board`:** the radio’s name, such as `t15`. If it is missing, or isn’t the radio of the current Companion profile, Companion asks whether to go on. No refuses the file.
- **`semver`:** if it is newer than Companion, it asks whether to go on, for `radio.yml` and again for each model. So keep the `semver` that is there, and don’t raise it.

**Calibration:** `calib` and `txVoltageCalibration` in the `.etx` file belong to the radio it came from. When putting a file’s settings on a card, keep the card’s own values, as Companion does.

**A card without its own `calib`:**

- **`radio.yml` is there, but `calib` isn’t:** the radio quietly uses standard values, `mid: 1023` and `1008` for both spans, and saves them (R on the `boxer` and `x9d+2019`, and seen by TX Workshop on the T15 and GX12). A real radio does the same and never asks for calibration (S). Its sticks may then be off centre or not reach their full range, and a six-position knob may not work.
- **There is no `radio.yml` at all:** a real radio shows a storage warning, makes new settings and asks for calibration (S).
- **So** for a new card, leave `calib` and `txVoltageCalibration` out, and tell the user to calibrate the sticks and knobs on the radio before flying. Only if the user says that the file came from this same radio, offer to use its values.

**Older versions:**

| Companion | Difference |
| --- | --- |
| Before 2.8 | Could hold `.bin` files instead of `.yml`. Companion 3.1 can’t open those. |
| 2.8 to 2.10 | Finds model files only if the capitals are exactly `MODELS/model1.yml` |
| 2.8.5 | `labels.yml` has only `Labels`, without `Sort` |
| 2.8 to 2.11 | No checklists and no pictures |
| 2.12 | Checklists, but no pictures |
| 3.0.0-rc2 and 3.1 | Checklists and pictures. Test versions of 3.0.0 from before 7 June 2026 had no pictures (S). |

The `checksum` was there and worked the same in 2.8.0, 2.10.6, 2.11.5 and 2.12.6.

**Rules for the zip**, tested with the library:

- Compress with deflate, the usual way, or store without compression. LZMA, bzip2 and passwords don’t work.
- `RADIO`, `MODELS` and `IMAGES` must be at the top, with nothing before them. A folder around them, or `./` in front, makes the files impossible to find.
- Use `/` between folder and file, never a backslash.
- The order of the files doesn’t matter, and entries for folders are allowed but not needed.
- Use each name once. With two files of the same name, one was ignored. The library also treats names that differ only in capitals as the same.
- Capitals in `RADIO/radio.yml` and `MODELS/labels.yml` didn’t matter, but write them as here.
- A file damaged inside the zip counts as missing.

**What the 18 real files showed (R):**

- **Order:** `RADIO/radio.yml` first, then the models, each followed by its checklist, then pictures, and `labels.yml` last. There were no entries for folders.
- **Compression:** deflate, with only the one-byte checklists stored without compression. The sizes stand after each file’s data and not before it, so read the list at the end of the zip.
- **Checksum:** present and correct in all 18. `radio.yml` had no line ending after its last line, so count exactly the bytes that are there.
- **Line endings** were LF. A radio writes CRLF. Accept both.
- **YAML:** Companion’s files are indented by two spaces, leave out most quotes, and write `~` for an empty value, as in `Plane: ~` under `Labels`. It does that only for empty groups. In the 18 files, `~` stood after label names in `labels.yml`, and in models after `widgetData`, `layoutData`, a calculated sensor’s `sources`, and numbered lines and bars of telemetry screens. Empty texts such as `name`, `bitmap` and `labels` are always `""` there, so nothing needs changing before a file goes to a card. Real T15 models with `widgetData: ~` and `sources: ~` loaded well (R). When the app writes a file itself, it must write an empty text as `""`, never as `~`. Use a real YAML reader instead of matching lines.
- **Few or no models:** one file had none, and only `radio.yml` and `labels.yml`.
- **Zipped again on a Mac:** one file also had entries for folders and an extra `__MACOSX/MODELS/._model1.yml`. That is not a model. Take only files directly in `MODELS`.
- **One file from a bw radio**, saved by 2.10.5, had a `currModel` that fitted a model in it, but its `currModelFilename` gave another number. So on bw radios, trust `currModel`.

## Simulator module

**The app loads this module, but never includes it.** Offer to download it from https://sim.edgetx.org/edgetx-t15-simulator.wasm for the T15, about 5 MB, or the same address with another radio’s name, or let people choose a file on their computer. Without a module, the app must still open and edit models.

EdgeTX rebuilds that file every night from its development branch (S), so a new one can behave differently from this specification. Keep the downloaded module and replace it only when the person asks. Keep the previous one until the new one has started properly.

EdgeTX can be compiled to a WebAssembly module, which is the real firmware. The module is GPLv2. It must not be added to the new repository or its builds.

### What the module needs

- WebAssembly threads, with a shared memory imported as `env.memory`: at least 118 pages, at most 32,768, in the module of 27 December 2026. Read both numbers from the module, since they can change between builds (M)
- WASI preview 1, plus `wasi.thread-spawn` to start threads. Wasmtime doesn’t have that; WAMR does (M, R)
- WebAssembly exception handling, in its older form with try, catch and delegate (R). Some runtimes refuse that form.
- WebAssembly bulk memory and reference types (S)
- The SD card folder opened for it through WASI (R)
- Settings that worked with WAMR 2.4.4: an 8 MB native stack for the thread that calls the module, and an interpreter built with optimisation (R)

WAMR 2.4.4 on Windows needs clang rather than Microsoft’s compiler, and its file access can crash on arm64. Builders should find and report their own fixes to the WAMR project.

### Functions the app provides

All are in `env`, and all values are 32-bit integers (M).

| Function | Purpose | Known by |
| --- | --- | --- |
| `simuGetAnalog(input)` | Returns an input’s position from 0 to 4096, with 2048 as the middle | R |
| `simuLcdNotify()` | The screen has changed | R |
| `simuTrace(text)` | Debug text, ending in a zero byte | R |
| `simuQueueAudio(data, length)` | Sound to play. Can be ignored at first. See Sound below. | R |
| `simuAuxSerialStart(port, baud, encoding)`, `simuAuxSerialStop(port)`, `simuAuxSerialSetBaudrate(port, baud)`, `simuAuxSerialSendBuffer(port, data, length)` | The radio uses a serial port. Can be ignored at first. See Serial ports below. | R |

They are called from the firmware’s own threads. They must not call back into the module (S).

### Functions the app calls

| Function | Purpose | Known by |
| --- | --- | --- |
| `simuInit()` | Prepare the radio. Call once, first. | R |
| `simuFatfsSetPaths(card, settings)` | SD card and settings folders, as text ending in a zero byte. Both can be the same folder. | R |
| `simuCreateDefaults()` | Create default settings. Needed when the card has no `RADIO/radio.yml`. | R |
| `simuStart(checks, offset)` | Switch on. `checks` is 0 to skip the start-up warnings. `offset` is the local time zone in seconds east of UTC. This moves every switch up, so set the switches after it. The radio reads its settings and the selected model here, so files that the app changed need a stop and a start. | R, offset S |
| `simuStop()` | Save and switch off. Waits for the firmware’s threads. To switch on again, load a fresh copy of the module: starting the same copy again seems to work, but it soon hangs or fails. | R |
| `simuSetKey(key, down)` | Press (1) or release (0) a key. The radio samples keys, so hold for a moment. | R |
| `simuSetSwitch(switch, position)` | The numbers go by radio. On the T15 SA is 0 and SF is 5. Position is -1 up, 0 middle, 1 down. The buttons SW1 to SW6 are 6 to 11: send 1 to press and -1 to release. | R |
| `simuRotaryEncoderEvent(steps)` | Turn the scroll wheel | R |
| `simuTouchDown(x, y)`, `simuTouchUp()` | Touch the screen. Repeat the first while dragging. | R |
| `simuLcdGetWidth()`, `simuLcdGetHeight()`, `simuLcdGetDepth()` | The size, and the bits for each dot: 16 on colourlcd, 4 on bw212 and 1 on bw128. The T15 gives 480, 320 and 16. | R |
| `simuLcdCopy(buffer, size)` | Copy the screen. On colourlcd: 16-bit RGB565 pixels, little-endian, row by row. For bw128 and bw212 see “How other radios differ”. Returns the number of bytes copied, which is at most size. | R |
| `simuLcdFlushed()` | Tell the radio the screen has been copied. It waits for this before drawing again. | R |
| `simuCopyChannelOutputs(buffer, count)` | Copy channel outputs as signed 16-bit numbers. 1024 is 100%. Returns how many. | R |
| `malloc(size)`, `free(address)` | Memory inside the module for the buffers and text above | M, R |

**The V16 waits when it stops.** `simuStop()` on the `v16` saves everything, then shows a charging screen until the charger is unplugged. The simulator always reports a charger, so the call never returns (R, the reason S). `KEY_EXIT` closes that screen, so the app can press it:

1. Call `simuStop()` as usual.
2. While it waits, call `simuSetKey(1, 1)`, then `simuSetKey(1, 0)` about 150 ms later. Repeat until `simuStop()` returns.

- These calls can’t come from the thread that is waiting. Two ways worked: calling from a second thread, and calling from inside the app’s own `simuLcdNotify`, which the module keeps calling while it shows that screen (R). The second is safer, because it uses the module’s own thread.
- `simuStop()` then returned in about a second, and the module could be unloaded (R). The same key presses did no harm on the `tx16s` (R), so the app can do this for every radio.
- Keep a time limit as well, for example 5 seconds. If it passes, the card’s files are already saved, but the module’s threads are still running. Don’t unload the module then. If the simulator runs in a process of its own, end that process. Otherwise leave the module loaded until the app closes.

### Other functions the app can call

The first version doesn’t need these. They show what is possible, and trim buttons would be the most useful to add first.

| Function | Purpose | Known by |
| --- | --- | --- |
| `simuIsRunning()`, `simuIsBootComplete()` | 1 once switched on, and 1 once the screen is drawn and the radio takes input. The second took under a second. | R |
| `simuStartAsync(checks, offset)` | Like `simuStart`, but returns at once. Meant for callers that must never wait. | S |
| `simuSetTrim(button, down)` | Press or release a trim button. 0 and 1 are the trim for left stick across, 2 and 3 left stick up, 4 and 5 right stick up, 6 and 7 right stick across. The even number lowers the trim. Which control each one trims depends on the radio’s stick mode. | R, positions S |
| `simuGetTrimValue(trim)`, `simuSetTrimValue(trim, value)`, `simuGetTrimRange()` | Read or set a trim for the active flight mode: 0 left stick across, 1 left stick up, 2 right stick up, 3 right stick across. The range is 128, or 512 if the model has `extendedTrims`. Setting doesn’t enforce the range. | R, 512 S |
| `simuCopyMixOutputs(buffer, count)` | Like `simuCopyChannelOutputs`, but before the channel limits. A 200% mix gives 2048 here and 1024 there. | R |
| `simuGetNumChannels()`, `simuIsChannelUsed(channel)`, `simuGetChannelsUsed()`, `simuGetMixCount()` | 32 channels, whether one has a mix, how many do, and how many mixes the model has | R, third S |
| `simuCopyLogicalSwitches(buffer, count)`, `simuGetNumLogicalSwitches()` | One byte for each of the 64 logical switches, 1 when on | R |
| `simuGetFlightMode()`, `simuGetNumFlightModes()` | The active flight mode, from 0, and how many there are (9) | R |
| `simuGetGVar(variable, mode)`, `simuGetNumGVars()` | A global variable in a flight mode. Bits 0 to 15 are the signed value, 16 to 23 the mode, 24 and 25 the decimal places, 26 and 27 the unit. The T15 has 9. | R |
| `simuGetNumCustomSwitches()`, `simuGetCustomSwitchIndex(button)`, `simuGetCustomSwitchState(button)`, `simuGetCustomSwitchColor(button)` | The buttons SW1 to SW6, counted from 0: how many, their number for `simuSetSwitch`, whether the light is on, and its colour as red, green and blue bytes | R |
| `simuCopyTrainerInput(values, count)`, `simuSetTrainerTimeout(ms)`, `simuGetMaxTrainerChannels()` | Signal from a second radio: up to 16 signed 16-bit numbers, where 512 is 100%. It counts until the timeout ends, so keep sending both. | R |
| `simuSendTelemetry(module, protocol, data, length)` | Data from a receiver. Module 0 is internal, 1 external. Protocol 0 is FrSky S.PORT, 1 FrSky D, 2 Crossfire (also ExpressLRS), 3 a single FrSky D value. Send whole frames. A sensor must already be in the model, or the radio must be searching for sensors. | R for Crossfire, rest S |
| `simuSetTxVoltage(tenths)` | The radio’s battery, in tenths of a volt. A negative number goes back to normal. The reading takes several seconds to follow. | R, negative S |
| `simuGetHaptic()` | A counter that rises each time the radio would vibrate | R |
| `simuGetBacklightState()`, `simuAudioGetVolume()`, `simuLcdChanged()` | Backlight on or off, volume from 0 to 23, and whether the screen has changed | R, meaning S |
| `simuGetCapability(feature)` | 1 if the radio has a feature: 0 Lua, 2 scroll wheel, 3 FrSky telemetry, 4 serial port AUX1, 5 AUX2, 6 Crossfire. The T15 has all but AUX2. | R, numbers S |
| `simuUiTreeRequest(flags)`, `simuUiTreeReady()`, `simuUiTreeData()`, `simuUiTreeSize()` | Colourlcd only. A list of what is on the screen, as JSON with each item’s type, text and position. Ask, wait for ready, then read it. Flag 1 leaves out hidden items and flag 2 adds styles. Useful for automated tests. Colour screens only. | R, flags S |
| `simuAuxSerialReceive(port, data, length)` | Bytes arriving at a serial port. AUX1 is port 0. | R |
| `simuLuaReloadPermanentScripts()` | Reload Lua scripts | S |

### Sound

`simuQueueAudio` delivers signed 16-bit mono samples at 32,000 a second, normally 640 bytes (10 ms) at a time (R, rate S). They come in bursts, faster than they should be played, so the app needs a queue. Nothing comes while the radio is silent (R). The volume is already applied (S). Spoken messages also need EdgeTX’s sound files on the SD card (S).

**Waiting inside this call:** a queue isn’t enough, because background music arrives much faster than real time and never ends (R). So the app should make the call wait until its queue has room. That is safe on every radio while it runs. Only the firmware’s sound thread makes this call, and it holds no lock that another thread needs (S). With a wait of 50 ms, 13 simulated radios gave exactly one second of sound a second, and channels kept moving: `t15`, `boxer`, `gx12`, `mt12`, `x9d+2019`, `x9e`, `tx16s`, `tx16smk3`, `x12s`, `el18`, `gx10`, `nb4p` and `v12` (R).

**`simuStop()` does wait for the sound thread,** so two rules matter:

- **Stop waiting before calling `simuStop()`.** From then on, let every call return at once and throw the sound away. Otherwise stopping lasts until the music file ends: 13 to 14 seconds in a test with a 20-second file. Without waiting it took about 0.2 seconds (R).
- **Never wait without end.** If the sound device is paused, unplugged or missing, nothing makes room, and `simuStop()` then never returns (R). Give the wait a time limit, or work out the waiting time from a clock instead of the device.

Waiting also makes spoken messages last as long as on a real radio, so repeated ones don’t overlap (S).

**Voice files:** EdgeTX publishes its sound packs at https://github.com/EdgeTX/edgetx-sdcard-sounds/releases. The files go in a folder for the language under `SOUNDS` on the card, such as `SOUNDS/en`, which must match `ttsLanguage` in `radio.yml`. EdgeTX’s manual gives the format as mono PCM `.wav`, 8 or 16 bits, at 8, 16 or 32 kHz. A card from a working radio normally has them already, so include `SOUNDS` in the simulator’s temporary copy and offer the download only if the folder is missing. How the downloads are packed, their licence and how to choose one are under Sound packs below.

**8-bit files don’t play properly on a real radio either.** The manual is wrong here. The radio’s firmware reads every PCM file as 16-bit, so it takes two 8-bit samples as one. That gives double speed and noise, as TX Workshop heard in the simulated T15 (R there). The same code runs on real radios, and it was the same in 2.8.5, 2.10.6, 2.11.5 and 2.12.6 (S). No real radio was tested.

- **What works:** mono 16-bit PCM at 8, 16 or 32 kHz.
- **Other rates**, such as 11.025, 22.05, 44.1 and 48 kHz, are refused and stay silent (S).
- **Stereo** isn’t noticed, so it should play at half speed (S).
- **Compressed `.wav` files** stay silent (S).

On the real GX12 card, track files are directly in `SOUNDS/en`. The radio’s own messages are in `SOUNDS/en/SYSTEM`, and those for scripts in `SOUNDS/en/SCRIPTS`.

**Sound packs:** this was read from the releases on 27 December 2026.

- **Names:** `edgetx-sdcard-sounds-`, the voice, a dash, the version and `.zip`, such as `edgetx-sdcard-sounds-en_gb-libby-2.12.3.zip`.
- **Voices in 2.12.3:** `cn`, `cz`, `da`, `de`, `en`, `en_gb-glados`, `en_gb-libby`, `en_gb-ryan`, `en_us-guy`, `en_us-joshua-bardwell`, `en_us-michelle`, `en_us-sara`, `es`, `es_cl-catalina`, `fr`, `hk`, `it`, `jp`, `ko`, `pl`, `pt`, `ru`, `se`, `tw`, `ua-ostap` and `ua-polina`.
- **Folder:** the first two letters of the voice. So the eight English voices all use `SOUNDS/en`.
- **List:** each release since 2.8.0 has `sounds.json`, an array of items with `language` (such as `en-GB`), `name`, `description` and `directory`, which is the folder. It doesn’t give the zip’s name, and the one in 2.12.3 lacks `pl`. So take the voices from the names of the zips, and use this file only for descriptions.
- **Inside a zip:** `SOUNDS` is at the top, then the language folder. Unzip it into the top of the card. The six zips opened had only mono 16-bit `.wav` files, at 16 kHz, or 32 kHz for `pl`.
- **Size:** 6 to 51 MB.
- **Licence:** the project has GPL version 2. Download the packs for each user, as with the card.

**Links:** `releases/latest/download/` and `releases/download/latest/` both work, but they lead to different releases. The first is the newest numbered release, now v2.12.3. The second is a release named `latest`, which is older here: its zips are 2.11.3. Don’t use that one for sounds. The zip’s name has the version in it, so the app needs the version first. See “Which release fits” under A full card.

**Languages:** `ttsLanguage` can be `ar`, `cn`, `cz`, `da`, `de`, `en`, `es`, `fi`, `fr`, `he`, `hu`, `it`, `jp`, `ko`, `nl`, `pl`, `pt`, `ru`, `se`, `sk`, `tw` or `ua` (S). `ar` is new in 3.0.

- The folder is always `SOUNDS/` and that value. With any other value the radio uses `en` (S, and R for `xx` on the T15).
- `hk` isn’t in the radio’s list, so it plays `SOUNDS/en` instead of the `hk` pack (S). Don’t offer that pack.
- There is no pack yet for `ar`, `fi`, `he`, `hu`, `nl` and `sk`.
- Voices of one language share a folder, so a card holds one voice for each language. A new voice replaces files with the same name and leaves the rest. Before changing voice, offer to remove the old pack’s files, but keep files the user added.

### Serial ports

This is for later, not the first version.

- `serialPort` in `RADIO/radio.yml` gives each port a `mode`. When the radio opens a port it calls `simuAuxSerialStart` with the speed and the format: 0 is 8N1 and 1 is 8E2 (R, 8N1 and 8E2 S).
- With `LUA`, a script exchanged data with the app in both directions at 115,200 baud (R). The app could pass that to a USB serial port.
- With `SBUS_TRAINER` the port opens, but the simulator ignores what arrives (R). Use `simuCopyTrainerInput` instead.
- What the radio sends to its transmitter module never reaches the app (S). To show telemetry from a real module on USB, the app would read the module’s frames and pass them to `simuSendTelemetry`. To drive a real module, the app would have to build the packets from the channel outputs itself. That would transmit for real, so it needs its own safety design.

**Rules for the ports** (S unless marked). Real radios have the same rules as the simulator.

- **`VCP`** is the USB port. If it is `NONE` while `internalModule` is `TYPE_CROSSFIRE`, the radio changes it to `CLI` when it reads the file (R). `CLI` works only on this port. The trainer modes, `TELEMETRY_IN`, `GPS` and `SPACEMOUSE` don’t work on it.
- **`x12s`:** `AUX2` is wired to the built-in GPS, so the radio always sets it back to `GPS` (R).
- **One use each:** apart from `NONE`, two ports can’t have the same mode.
- **SBUS trainer:** a normal SBUS receiver sends an inverted signal.
  - `SBUS_TRAINER_INV`, shown as “SBUS Trainer”, turns the signal round inside the radio. It suits a normal receiver. It works only on `c14`, `gx10`, `gx15`, `h17`, `n14`, `pa01`, `st16`, `t15h7`, `t15pro`, `t18h7`, `t22`, `tx15`, `tx16smk3`, `v12` and `v15`.
  - `SBUS_TRAINER`, shown as “SBUS Trainer Inv.”, expects a signal that was already turned round, by an extra inverter or by a receiver with such an output. It is the only one that works on the other radios, the T15 included.
  - Some radios may have an inverter built into the port. That wasn’t checked, so the app should name both plainly and not promise that a receiver will work.

## Radio by radio

These sections cover what goes by radio and not by screen. For the rest, see “Screen types” near the top.

### How other radios differ

Six other modules were built from the same EdgeTX commit: the five below and the TX16S. None has a function that the T15 lacks (M). The table and notes are R.

| Radio | Screen | Global variables | First model file | AUX serial port |
| --- | --- | --- | --- | --- |
| Jumper T15 | 480 by 320, colour | 9 | `model1.yml` | Yes |
| RadioMaster TX16S MK3 | 800 by 480, colour | 15 | `model1.yml` | Yes, two |
| Flysky EL18 | 320 by 480, colour, upright | 9 | `model1.yml` | No |
| FrSky X9D+ 2019 | 212 by 64, 16 greys | 9 | `model00.yml` | No |
| RadioMaster Boxer | 128 by 64, black and white | 9 | `model00.yml` | Yes |
| RadioMaster MT12 (car radio) | 128 by 64, black and white | 9 | `model00.yml` | Yes |

- Never assume sizes or counts. Ask the module.
- Bw radios have no `labels.yml` and no JSON screen list. Radios without a serial port also lack its functions, so check that a function exists before calling it.
- On bw128, tested on the Boxer and MT12, each byte of the screen copy is 8 dots, one above the other, with the lowest bit at the top. A 1 is black. The first 128 bytes are the top 8 rows. On bw212, tested on the X9D+, each byte is 2 dots, one above the other, with the low half at the top. 15 is black.
- The MT12 has only two sticks: steering is input 0 and throttle is input 1.

### T15, GX12 and TX16S MK3 compared

Both modules were built from the same EdgeTX commit and tested the same way. Everything here is R unless marked. Model files have the same format as the T15’s.

|  | Jumper T15 | RadioMaster GX12 | RadioMaster TX16S MK3 |
| --- | --- | --- | --- |
| `board` | `t15` | `gx12` | `tx16smk3` |
| Screen | 480 by 320, colour | 128 by 64, black and white | 800 by 480, colour |
| Touch | Yes | No (S) | Yes (S) |
| Three-position switches | `SA` to `SD` | `SB`, `SC`, `SE`, `SF` | `SA` to `SE`, `SG` |
| Two-position switches | `SE`, `SF` | `SA`, `SD`, `SG`, `SH`, all spring back | `SF`, `SH` |
| Numbers for `simuSetSwitch` | 0 to 5, buttons 6 to 11 | 0 to 7, buttons 8 to 13 | 0 to 7, buttons 10 to 15 |
| Knobs and sliders, as `simuGetAnalog` 4 and up | `P1`, `P2` | `P1`, `P2`, `SL1`, `SL2` | `P1`, `P2`, `SL1`, `SL2`, `EXT1`, `EXT2` |
| Trims | 4 | 4 | 6, with buttons 0 to 11 |
| Global variables | 9 | 9 | 15 |
| First model file | `model1.yml` | `model00.yml` | `model1.yml` |
| Selected model in `radio.yml` | `currModelFilename` | `currModel`, a number: 0 is `model00.yml` | `currModelFilename` |
| `MODELS/labels.yml` | Yes | No | Yes |
| AUX serial ports | 1 | 1 | 2 |

The sticks are inputs 0 to 3 on all three. All have the six buttons `SW1` to `SW6`, 32 channels, 64 logical switches and 9 flight modes.

**TX16S MK3:** the closest to the T15, so the simpler one to add next.

- `SI` and `SJ` exist but are set to `NONE` in a new radio’s `switchConfig`, so they do nothing.
- The buttons have colours the user can choose. `customSwitches` and `switchConfig` add `onColor` and `offColor` with `r`, `g` and `b`, and `onColorLuaOverride` and `offColorLuaOverride`. The GX12 has these too.

**`FL1` and `FL2` on the MK3:** two extra switches, made from a knob, slider or extra input that is set up as a switch. The T15 and GX12 have none (S). They need three settings in `radio.yml` (R):

```yaml
potsConfig:
  EXT1:
    type: switch
switchConfig:
  FL1:
    type: 3POS
flexSwitches:
  FL1:
    channel: EXT1
```

- The type can be `3POS`, `2POS` or `TOGGLE`. `SL1` worked as well as `EXT1`.
- `flexSwitches` must come after `potsConfig` in the file. Before it, the radio ignored it and dropped it when saving.
- They then work like any switch: `FL1` as a source, and `FL10`, `FL11` and `FL12` as positions. `FL2` works the same way (S).
- In the simulator, move the input itself, as for a knob. At -100% the switch is up, at 0% in the middle, and at 100% down. With `2POS` or `TOGGLE`, 0% already counts as down.
- Offer `FL1` or `FL2` only when its type isn’t `NONE` and `flexSwitches` names its input. Otherwise ignoring them is right.

**GX12:** the screen and the model list work differently.

- **A mix with the source `NONE` stops the GX12, and every bw radio, from using any mix after it.** On colourlcd only that line is ignored. When opening a colourlcd model for a bw radio, remove such lines or put them last, and warn about sources that radio doesn’t have, because the radio turns those into `NONE`.
- `SA` and `SD` have lights and can also work like the six buttons. `simuGetNumCustomSwitches` returns 8: the six buttons, then `SD`, then `SA`. In a new model these two are `GLOBAL`.
- The screen copy uses one bit per dot, laid out as on every bw128 radio, see above (S). There is no JSON list of the screen’s contents.
- Its models have no `screenData` or `topbarData`, and its `radio.yml` has `contrast` and `invertLCD` but no `selectedTheme`.

Moving a model between radios needs a check of every switch, knob, trim and global variable name against this table. 20 real models from a GX12 were tested. For the MK3, 16 real models were available.

### Details for the GX12 and TX16S MK3

**Module downloads:** the addresses follow the T15’s pattern. They come from the site’s own list of radios (S), and both links opened fine when tried.

- TX16S MK3: https://sim.edgetx.org/edgetx-tx16smk3-simulator.wasm
- GX12: https://sim.edgetx.org/edgetx-gx12-simulator.wasm
- All radios, with their module file names: https://sim.edgetx.org/radios.json

**Is there a fuller list?** Yes. EdgeTX keeps a JSON file for each radio, and `radios.json` is a shortened copy made from them (S). But the fuller files wouldn’t replace the tables and rules here:

- **What they add** is mostly wiring, such as which pin each switch uses. The useful extras are the processor, which two keys lock the keys, and whether the radio has AUX ports, Bluetooth, GPS or a wheel.
- **What they leave out:** the module types a radio accepts, module settings, and how many global variables, sensors and models there are. How long names can be and which special functions are offered aren’t there either.
- **Where they are:** only in EdgeTX’s source code, and inside EdgeTX Companion. No separate download was found on 27 December 2026. The firmware downloads have a JSON file too, but it only lists radio names and the start of each file name (see Firmware downloads). EdgeTX also has a web page for people to read, with each radio’s processor and hardware: https://edgetx.org/Radio-hardware-specifications-for-EdgeTX/
- **Licence:** they have no licence of their own, so EdgeTX’s GPLv2 covers them. Don’t copy them into the app, and don’t read them from the source code.

So download `radios.json` for inputs, switches, trims, keys and screen, and use this specification for the rest.

The site has only nightly builds of the development version. EdgeTX’s releases don’t offer the modules as separate downloads (S). Let people choose a file as well, and show the module’s version.

**Keys:** both radios use the same numbers, and both have a scroll wheel. The T15 has only number 4 for paging.

| Key | Number | TX16S MK3 | GX12 |
| --- | --- | --- | --- |
| RTN, goes back | 1 | R | R |
| Enter, pressing the wheel | 2 | S | S |
| PAGE<, previous page | 3 | R | R |
| PAGE>, next page | 4 | R | R |
| MDL | 11 | R | R |
| TELE | 12 | R | R |
| SYS | 13 | R | R |

The letters say how the number is known. The key names are S.

**Knobs and sliders:** labels are S.

| Name in files | TX16S MK3 | GX12 |
| --- | --- | --- |
| `P1` | S1, a knob | P1 |
| `P2` | S2, a knob | P2 |
| `SL1` | LS, a slider on the back | S1 |
| `SL2` | RS, a slider on the back | S2 |
| `EXT1`, `EXT2` | EXT1, EXT2: extra inputs, off in a new radio | None |

What `EXT1` and `EXT2` connect to on the MK3 is not known. In the simulator they are off in a new radio, and its settings file doesn’t list them (R). They are probably unconfigured on a real radio too, but that wasn’t checked. Hide them unless `potsConfig` in `radio.yml` gives them a type other than `NONE`. On the GX12, a new radio sets `SL1` and `SL2` as sliders, but a real one had all four set as `with_detent`. Go by `potsConfig`, not by the name.

**Extra trims on the MK3:** all R. The GX12 has only the usual four, and its buttons 8 to 11 do nothing.

| Trim | Source | Down button | Up button | Switches |
| --- | --- | --- | --- | --- |
| T5 | `T5` | 8 | 9 | `TrimT5Down`, `TrimT5Up` |
| T6 | `T6` | 10 | 11 | `TrimT6Down`, `TrimT6Up` |

**Limits:** the T15 has the colourlcd limits with 60 sensors, the MK3 the same with 99, and the GX12 the bw128 limits. See “Limits by screen type”.

All three have 64 mixes, 64 input lines, 32 inputs, 64 logical switches and 64 special functions. Sensors past the limit are dropped when the radio saves.

**`SA` and `SD` on the GX12:** mixes use `SA`, `SA0` and `SA2` however the switch is set up, and the same for `SD`. `customSwitches` uses the names `SA` and `SD` too. In `simuSetSwitch` they stay 0 and 3, with 1 for pressed and -1 for released. Their type decides what a press does:

- `2POS`: each press changes the position.
- `TOGGLE`: on while held.
- `NONE`: always -100%.

**Radio settings:** settings with the same name mean the same as on the T15 (S). These are the differences:

| Setting | Radio | Meaning |
| --- | --- | --- |
| `statusLedDim` | MK3 | 100 minus this is the status light’s brightness in percent (S) |
| `statusLedSrc` | MK3 | A source that controls that brightness, or `NONE` (S) |
| `usbChargeDisabled` | MK3 | 1 stops charging over USB (S) |
| `contrast` | GX12 | Screen brightness, 2 to 254 (S). A new radio has 254 |
| `invertLCD` | GX12 | 1 swaps black and white (S) |
| `backlightColor` | GX12 | Not used (S) |
| `vBatMin`, `vBatMax`, `vBatWarn` | Both | A new T15 has 67, 83 and 66, an MK3 70, 86 and 74, and a GX12 60, 80 and 65 |
| `internalModuleBaudrate` | Both | A new T15 and GX12 have 1, an MK3 has 2 |

The MK3 has no `uartSampleMode`. The GX12 shows `contrast` on its setup screen in place of `backlightBright` (S). It has none of these: `blOffBright`, `favMultiMode`, `labelMultiMode`, `labelSingleSelect`, `modelSelectLayout`, `radioThemesDisabled`, `trainerTipOnly`, `keyShortcuts`, `imuInvert`, `imuMax` and `imuOffset`. Don’t add a setting that the radio’s own file doesn’t have.

**Real GX12 files:** a card with 20 models, from firmware 2.12.2 and 3.0.0, was copied and tested. Every model loaded, and every mix was read. Model numbers can have gaps, so list the files instead of counting up. Deleting a model on the GX12 removes the file, with no `DELETED` folder (S).

### Rules for all 49 radios

Everything here is S unless marked. “The tested radios” are `boxer`, `el18`, `gx12`, `mt12`, `nb4p`, `t15`, `tx16s`, `tx16smk3`, `x9d+2019`, `x9e` and `x12s`, tried in their simulators.

**Order of inputs and switches:** the order in `radios.json` is always the numbering for `simuGetAnalog` and `simuSetSwitch`, from 0. Trims follow the same rule: the first has buttons 0 and 1, the second 2 and 3, and so on.

- On every tested radio, each stick, knob, slider and switch that was turned on moved the right source (R).
- A switch or knob whose `default` is `NONE`, or that has no `default`, does nothing until `radio.yml` gives it a type.
- The module also asks `simuGetAnalog` for numbers past the end of the list, for the battery and similar. Return 2048.
- `type` for a switch is what the hardware can do, and `default` is its type in a new radio. The two can disagree: `x9e` lists `SH` with two positions and a default of three. Go by `switchConfig`.
- `label` is what is printed on the radio. Files use `name`, except for sticks: `LH`, `LV`, `RV` and `RH` are positions, and mixes use `Rud`, `Ele`, `Thr` and `Ail`.

**Keys** have the same numbers on every radio:

| Key | Number | Known by |
| --- | --- | --- |
| `KEY_MENU` | 0 | R on `x9d+2019`, `x9e` |
| `KEY_EXIT`, `KEY_ENTER` | 1, 2 | R on the T15 |
| `KEY_PAGEUP`, `KEY_PAGEDN` | 3, 4 | R on the GX12 and MK3 |
| `KEY_UP`, `KEY_DOWN` | 5, 6 | S |
| `KEY_LEFT`, `KEY_RIGHT` | 7, 8 | S |
| `KEY_PLUS`, `KEY_MINUS` | 9, 10 | S |
| `KEY_MODEL`, `KEY_TELE`, `KEY_SYS` | 11, 12, 13 | R on the T15, GX12 and MK3 |
| `KEY_SHIFT` | 14 | S |

- Go by `key` in `radios.json`, not by the order or the label.
- `commando8` labels `KEY_PLUS` and `KEY_MINUS` as Up and Down. `c14` has `KEY_UP` and `KEY_DOWN`.
- `pl18` and `pl18ev` have no keys, only the touch screen.
- `simuGetCapability(2)` tells whether there is a scroll wheel.

**Position knobs:** a knob with the type `multipos_switch` in `potsConfig` has six positions. It is both a source and a set of switches. This is `P2` on the `tx16s`:

| Position | Source `P2` | Switch | Value for `simuGetAnalog` |
| --- | --- | --- | --- |
| 1 | -100% | `6P10` | 0 to 682, use 341 |
| 2 | -60% | `6P11` | 683 to 1365, use 1024 |
| 3 | -20% | `6P12` | 1366 to 2047, use 1707 |
| 4 | 20% | `6P13` | 2048 to 2730, use 2390 |
| 5 | 60% | `6P14` | 2731 to 3413, use 3072 |
| 6 | 100% | `6P15` | 3414 to 4096, use 3755 |

- Tested with `P2` on the `tx16s` and `P3` on the `boxer` (R). The exact edges between positions are S.
- In `6P12`, the first number is the knob’s place among the knobs and sliders in `radios.json`, from 0. So it is 1 for `P2` and 2 for `P3` on the `boxer`. The last number is the position, from 0.
- A new radio has such a knob on `P2` for `f16`, `h17`, `t16`, `t18`, `tx16s`, `v16`, `x10`, `x10express` and `x12s`, on `P3` for `boxer`, `v14` and `v14lcd`, and on `EXT3` and `EXT4` for `pl18ev`. People can change the type, so go by `potsConfig`.
- A real knob is calibrated in `calib`, which can give it fewer positions. The simulator always has six.

**`JSx` and `JSy`** are the two directions of a small joystick on the `x12s`. They have the types `axis_x` and `axis_y` in `potsConfig`. As sources they are `JSx` and `JSy`, and they are inputs 11 and 12 (R). Older files call them `MOUSE1` and `MOUSE2`. No other radio has them.

### Car radios

The `mt12` and `nb4p` have a wheel and a trigger instead of sticks. This was tested on both unless marked (R).

- **Sources:** `ST` is steering, input 0, and `TH` is throttle, input 1. `Rud`, `Ele`, `Thr` and `Ail` don’t exist there. The `mt12` dropped mixes that used `Rud` and `Thr`. Offer to change them when moving a model between the two kinds of radio.
- **New model:** two inputs named `ST` and `TH`, with mixes to channels 1 and 2. `thrTraceSrc` is `TH`.
- **Trims:** `T1` belongs to steering and `T2` to throttle. The `mt12` also has `T3`, `T4` and `T5`.
- **Trim switches** keep the names from aircraft radios:

| Trim | Buttons for `simuSetTrim` | Switches |
| --- | --- | --- |
| `T1`, steering | 0, 1 | `TrimRudLeft`, `TrimRudRight` |
| `T2`, throttle | 2, 3 | `TrimEleDown`, `TrimEleUp` |
| `T3`, `mt12` only | 4, 5 | `TrimThrDown`, `TrimThrUp` |
| `T4`, `mt12` only | 6, 7 | `TrimAilLeft`, `TrimAilRight` |
| `T5`, `mt12` only | 8, 9 | `TrimT5Down`, `TrimT5Up` |

- The throttle trim has half the effect. A trim of 100 moved steering by 19.5% and throttle by 9.8%.
- `stickMode` does nothing. Setting it to 1 changed nothing. Leave it at 0 and hide it.
- `templateSetup` is only the order for a new model: 0 puts steering on channel 1 and throttle on 2, and 1 is the other way round (S). It doesn’t change existing models.
- `mix` under `trainer` has two items in a new `radio.yml`: 0 for steering and 1 for throttle. Their settings mean the same as for sticks (S).
- The special function `TRAINER` takes `ST` or `TH` for one control, besides `sticks` and `chans`. Tested on the `mt12` only.
- The throttle rests in the middle, not at the bottom. So the start-up throttle warning looks for the middle, and throttle timers count from the middle in both directions (S).

### T15: input and key numbers

| Input for `simuGetAnalog` | Number | Known by |
| --- | --- | --- |
| Left stick across, left stick up | 0, 1 | R |
| Right stick up, right stick across | 2, 3 | R |
| S1, S2 | 4, 5 | R |

| Key | Number | Known by |
| --- | --- | --- |
| EXIT, Enter | 1, 2 | R |
| PAGE | 4 | R |
| MDL, TELE, SYS | 11, 12, 13 | R |

## Firmware files, reading and writing

**Nothing here was tried on a real radio.** No radio was connected over DFU or USB for this section. A wrong write can leave a radio that doesn’t start, so test each step on the `gx12` first, reading before writing. This section uses two more letters:

- **F**: read from EdgeTX’s own release files: 2.8.5, 2.10.6, 2.11.0, 2.11.5, 2.12.0, 2.12.6, 3.0.0-rc2 and the nightly build of commit 55c0344. Every firmware file in those eight zips was checked by a script.
- **D**: from public documents or reports, linked where used

Radio names are used here because memory follows the processor, and not the screen.

### Which radio takes what

| Group | Radios | Processor | File | DFU | UF2 drive |
| --- | --- | --- | --- | --- | --- |
| F4, 1 MB | `gx12`, `boxer`, `bumblebee`, `mt12`, `t12max`, `t14`, `t20v2`, `tpros`, `v14`, `v14lcd` | STM32F407, 1 MB | `.bin` | Yes, the processor’s own | No |
| F4, 512 KB | `commando8`, `pocket`, `t20`, `tprov2`, `tx12mk2`, `x7access`, `x9d+2019`, `x9e`, `zorro` | STM32F407, 512 KB | `.bin` | Yes, the processor’s own | No |
| F4, 2 MB | `el18`, `f16`, `nb4p`, `nv14`, `pl18`, `pl18ev`, `pl18u`, `t15`, `t16`, `t18`, `tx16s`, `v16`, `x10`, `x10express`, `x12s` | STM32F429, 2 MB | `.bin` | Yes, the processor’s own | No |
| H5 | `n14` | STM32H562, 2 MB | `.bin` | Yes, the processor’s own | No |
| H7 | `c14`, `gx10`, `gx15`, `h17`, `pa01`, `st16`, `t15h7`, `t15pro`, `t18h7`, `t22`, `tx15`, `tx16smk3`, `v12`, `v15` | STM32H750, with the firmware in a separate memory chip | `.uf2` | Yes, in two stages | Yes |

Processors are S. File types are F.

- **From which version:** the processor’s own DFU is in the chip, so it doesn’t depend on EdgeTX’s version (D). The UF2 drive and EdgeTX’s own DFU have been in every EdgeTX `.uf2` file since the first one, `st16` in 2.11.0 (F).
- **First seen as `.uf2` (F):** `st16` in 2.11.0, `pa01` in 2.11.5, `t15pro`, `tx15` and `tx16smk3` in 2.12.0, and the other nine in 2.12.6. Releases between those eight were not checked. `gx12` is in 2.11.0 and not in 2.10.6. `n14` and `v14lcd` are first in 3.0.0-rc2.
- **Trap, `v12`:** up to 2.12.0’s source it was a radio with an STM32F407, and 2.11.0 and 2.11.5 have a `.bin` for it. In 2.12.6 it is an H7 radio with a `.uf2`. The two files have the same radio name but don’t fit the same hardware (S, F). Always check the file type and processor as well as the name.
- The other way to update a radio with a `.bin` is without DFU: copy the file to `FIRMWARE` on the SD card, and choose it in the radio’s bootloader menu. That leaves the bootloader as it is (S). It is the gentlest way to write a `gx12`.

### Memory

| Group | Bootloader | Firmware | Biggest whole `.bin` |
| --- | --- | --- | --- |
| F4, 1 MB (`gx12`) | `0x08000000`, 32 KB | `0x08008000`, up to 992 KB | 1,048,576 bytes |
| F4, 512 KB | `0x08000000`, 32 KB | `0x08008000`, up to 480 KB | 524,288 bytes |
| F4, 2 MB | `0x08000000`, 128 KB | `0x08020000`, up to 1,920 KB | 2,097,152 bytes |
| H5 | `0x08000000`, 64 KB | `0x08010000`, up to 1,984 KB | 2,097,152 bytes |
| H7 | `0x08000000`, 64 KB in the processor | `0x90000000` in the separate chip, up to 8,126 KB from a UF2 file | Not a `.bin` |

This is S. The start addresses match every release file (F). A `.bin` starts with the bootloader, so its first byte belongs at `0x08000000` on every group that has one. The `gx12` file of 3.0.0-rc2 is 552,080 bytes.

- **Erase blocks on F4:** four of 16 KB, one of 64 KB, then seven of 128 KB. The 512 KB chips stop after three of the 128 KB ones. The 2 MB chips have the whole 1 MB pattern twice. A block can only be erased whole.
- **The separate chip on H7** is set up as 8 MB on `c14`, `pa01`, `st16` and `v12`, and as 16 MB on the other ten (S). EdgeTX’s DFU offers only the first 8 MB, in blocks of 64 KB.
- **Models and settings are not in these areas.** They are on the SD card, or in another chip on radios without a card. A firmware write doesn’t touch them (S).

**The app must never:**

1. Send a mass erase, which is the DFU erase command without an address.
2. Send the “read unprotect” command (`0x92`). The chip then [erases all its memory](https://www.st.com/resource/en/application_note/an3156-how-to-use-the-usb-dfu-protocol-in-the-bootloader-on-stm32-mcus-stmicroelectronics.pdf) (D).
3. Write to any DFU memory other than the first one, “Internal Flash” or “External Flash”. The others hold option bytes and one-time memory, and a wrong value there may not be repairable.
4. Write outside the areas in the table, or a file bigger than the radio’s limit.
5. Write a `.bin` to an H7 radio, or the contents of a `.uf2` to any other.

### Which radio a file is for

Use the exact radio name, called the board name here. It is the name used in this document, such as `gx12`. The only difference in file names today is `x9d+2019`, whose file starts with `x9dp2019-`.

**A `.bin`** says it in three places (F). All three agreed in every file checked:

| Place | bw, such as `gx12` | colourlcd |
| --- | --- | --- |
| Within the first 1,024 bytes, in the bootloader | `edgetx-gx12-3.0.0 (651ae129)` | `edgetx-t15-v3.0.0-rc2 (651ae129)` |
| Within 1,024 bytes of the start of the firmware | The same text | The same text |
| Near the end of the file, once | `FW` + `1F 1B` + `: edgetx-gx12` | `FW` + `1F 1B` + `: edgetx-t15` |

- `1F 1B` are two bytes in hexadecimal. After them come a colon and a space.
- The first text ends with a zero byte. The board name is between the first and second `-`, and no board name has a `-` in it.
- In the `gx12` file of 3.0.0-rc2 the three are at `0x18E`, `0x8190` and `0x804F0`. The offsets move between versions, so search and don’t use fixed places.
- On colourlcd in the later releases, a web address starting `edgetx-user-manual/` is also in the file. Only accept `edgetx-` + name + `-` + version + space + `(` + 8 hexadecimal digits + `)`.
- `VERS` + `1F 1B` + `: v3.0.0-rc2` gives the full version. On bw the short text leaves out `-rc2`, so use `VERS`. On colourlcd, `VERS` also has the release’s nickname in quotes. `DATE`, and on colourlcd `TIME`, are written the same way. On bw the date and time are together in `DATE`.
- On bw these markers end with `1E` or a zero byte. On colourlcd each ends with a zero byte.
- **Same from 2.8 to 3.1?** Yes for all of the above, except that 2.8.5 has a second full text in each part, starting the same way and followed by a line break. The order of the colourlcd markers also changes.
- The six bytes `BOOT10` are also in the first 1,024 bytes. EdgeTX uses `BOOT` to recognise a file with a bootloader (S).
- Files built by a radio’s maker may have a suffix after the version, such as `-RM` (S). None was checked.

**A `.uf2`** says it in every block: see the next part. The name and version are also in the contents, as on colourlcd.

**Names that are not what they seem:**

- `x9e` and `x9e-hall` both say `x9e` inside. `x9e-hall` was a separate file until 2.12.6, for radios with hall sticks. An app can’t tell which of the two a radio needs, so it must ask (F).
- `x10-access` and `x7-access` are the older file names, up to 2.10, of `x10express` and `x7access`. The name inside was already the new one (F).
- `tx16s` is also for the Mark II. No other two radios share a file in 3.0.
- Compare the whole name. `t15`, `t15pro` and `t15h7` are three different radios, and so are `t20` and `t20v2`, `x9d+` and `x9d+2019`, and `pl18` and `pl18ev`.

**Refuse a file** if any of these is true: the names in it differ from each other or from the radio’s, a name is missing, the type is wrong for the group, it is too big, or a `.bin` has no `BOOT` in its first 1,024 bytes.

### Checksums, lengths and checks

- **There is no checksum and no signature** over a firmware file, in either type (S). So nothing has to be redone after changing the start-up picture.
- **A `.bin` has no length** in it either.
- **On H7** the firmware part starts with four 32-bit numbers: stack address, start address, length in bytes, and the address of the version text (F). The length was right in every file, and the file’s last block is filled up with `FF`.
- **The bootloader menu for `.bin` files** only checks that the first three numbers of the firmware part look like addresses. It doesn’t compare the radio name or the size. Each page is read back after writing (S).
- **The radio’s own file list** can write just the bootloader from a `.bin`. It checks the radio name and `BOOT` (S).
- **The UF2 drive** checks each block’s own markers and its address, but not the radio name (S).
- **At start-up nothing is checked.** The bootloader jumps to the firmware, even if it is damaged or missing, unless the bootloader keys are held (S).

So only the app can stop a file for another radio.

### What is in a UF2 file

This is the same in all 50 `.uf2` files checked (F). One file holds the bootloader and the firmware, in this order:

1. **Bootloader:** 256 blocks for `0x08000000` to `0x0800FFFF`
2. **One restart block:** address `0x2001FFFC`, 4 bytes of data, `BDFU` in ASCII
3. **Firmware:** from `0x90000000` on, without gaps

| Field | Value |
| --- | --- |
| Block size | 512 bytes, with 256 bytes of data |
| Flags | `0x8000`, which means that notes follow the data. The restart block has `0x8001`, which adds “not for flash memory”. |
| Family ID | None. The field is 0 and its flag is off. |
| Block numbers | From 0, in order, counting all three parts together |
| Note `0x650D9D` | Board name, such as `tx15` |
| Note `0x9FC7BC` | Version, such as `edgetx-v3.0.0-rc2 (651ae129)` |
| Note `0xE60835` | Only in the restart block: the 4-byte address to start from, `0x08000000` |

- Notes start right after the data. Each has one length byte, which counts the 4 bytes of length and type too, then three bytes of type, then the content. The next note starts at a multiple of 4. A zero length ends the list.
- In 2.11 the version note was written differently, for example `edgetx-2.11.0- (8369a2e2)`.
- The restart address was the same on all H7 radios and versions checked, but read it from the file.

### Telling which radio is connected over DFU

DFU itself never gives the radio’s name while the processor’s own DFU is running. Two kinds of DFU can appear, and both use USB vendor `0483` and product `DF11`:

|  | Processor’s own DFU | EdgeTX’s DFU, only on H7 |
| --- | --- | --- |
| Product name | `STM32 BOOTLOADER`, perhaps with extra spaces (D) | Radio name + `  DFU `, such as `RadioMaster TX15 DFU` (F) |
| Maker | `STMicroelectronics` (from memory, not checked) | `OpenTX` (S) |
| First memory text | See below | `@External Flash   /0x90000000/128*064Kg` (F) |

First memory text of the processor’s own DFU, from other boards with the same chips (D):

| Processor | Text |
| --- | --- |
| STM32F407 | `@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg` ([example](https://www.hackster.io/PsySc0rpi0n/stm32f407vet6-diymore-cc-board-programming-2af289)) |
| STM32F429 | The same list, but with the three parts given twice ([example](https://github.com/opentx/opentx/issues/7456)) |
| STM32H750 | `@Internal Flash   /0x08000000/16*128Kg` ([example](https://nuttx.apache.org/docs/latest/platforms/arm/stm32h7/boards/weact-stm32h750/index.html)) |
| STM32H562 | Not known |

- **The text gives the family, not the size.** The F407 example is a 512 KB chip that claims 1 MB, and the H750 has 128 KB but claims 2 MB. Take the size from the table under Memory.
- Spaces in these texts vary, so ignore them when comparing.
- **How to find the radio:** read the first 1,024 bytes at `0x08000000` and look for the `edgetx-` text. All groups have it there, H7 too (F). This reads only the bootloader, and takes a moment.
- If there is no such text, the radio has other firmware, has been wiped, or can’t be read. The app can’t know the radio then. It should say so, and ask the person to choose it and confirm.
- Don’t use EdgeTX’s USB product name to decide. In 2.8.5 the `nv14` called itself `Flysky EL18`, and in 2.11.0 the `v16` called itself `FrSky X10` (F).
- If more than one DFU device is connected, stop and ask for the others to be unplugged.

**Windows:** the processor’s DFU needs a driver there. An app that uses WinUSB needs the WinUSB driver, which people [often install with Zadig](https://ggmaniack.github.io/radio-dfu-reboot/) (D). EdgeTX’s DFU has nothing in it that makes Windows choose WinUSB by itself (S), so expect to need a driver for it too. It has the same numbers, so the same driver may be picked, but Windows may treat it as a new device. Not tested. macOS and Linux need no driver, though Linux may need a permission rule.

**Other USB numbers:** the SD card drive and the UF2 drive are `0483:5720`, the joystick is `1209:4F54`, and the serial port is `0483:5740` (S).

**How people start DFU** differs by radio. The [manual lists it](https://manual.edgetx.org/edgetx-how-to/access-dfu-and-bootloader-mode) (D):

- `gx12`: with the radio off, plug in USB, hold SG, press the power button briefly, then let go of SG.
- `gx10`, `gx15`, `tx15` and `tx16smk3`: with the radio off, plug in USB, then press SYS briefly.
- Many others have a DFU button to hold while plugging in, or go to DFU as soon as USB is plugged in while they are off. Link to the manual.

### Writing over DFU: `.bin` radios

1. Read the first 1,024 bytes and compare the radio with the file.
2. Read the whole memory and keep it as a backup.
3. Erase only the blocks that the file covers, one at a time by address.
4. Write the file from `0x08000000`. Fill the last part with `FF` up to the transfer size, and on the `n14` at least to a multiple of 16 bytes.
5. Read it all back and compare.
6. Ask the person to unplug the cable and start the radio.

- Companion does steps 3 and 4 and then sends the DFU “leave” command, which starts the program (S). EdgeTX’s own [recovery guide](https://edgetx.org/edgetx/latest/troubleshooting/unbrick/) says to verify and not to start the program afterwards (D).
- Use the transfer size that the device reports. An address must be set before “leave”.
- **If the cable is pulled out** in steps 3 to 5, the firmware is incomplete and the radio won’t start properly. The processor’s DFU isn’t affected, so start again from step 1. The name may be gone, so the app should remember which radio it was writing.

### Writing over DFU: H7 radios

The processor’s DFU can’t reach the separate chip. So a program that writes one file in one go can’t work, and that is what the manual means. EdgeTX’s bootloader has a DFU of its own for that chip. Companion does it in this order (S):

1. Find the processor’s DFU and read the old bootloader, 64 KB at `0x08000000`, as a backup. Get the radio’s name from it.
2. Erase and write the new bootloader there, from the first part of the `.uf2`.
3. Handle the restart block: write its 4 bytes, `BDFU`, to its address in RAM. Don’t erase anything for this. Then set the address to `0x08000000` and leave.
4. The new bootloader starts, sees `BDFU`, and starts EdgeTX’s DFU. The radio drops off USB and comes back. Companion waits 0.5 seconds, then looks every 0.2 seconds until it is there. Then it resets the DFU state, and tries that again if it fails.
5. Check that this device’s memory text is `@External Flash`. Then read the old firmware as a backup.
6. Erase and write the firmware at `0x90000000`, in blocks of 64 KB.
7. Read back and compare, then leave. The radio restarts.

| Cable pulled out during | State of the radio |
| --- | --- |
| Step 1 | Unchanged |
| Step 2 | No working bootloader, so the radio doesn’t start. The old firmware is still in the other chip. Only the processor’s DFU is left. |
| Step 3 or 4, or before 6 | New bootloader and old firmware. Whether that pair runs isn’t known. The bootloader and its UF2 drive should work. |
| Step 6 | New bootloader and incomplete firmware. The radio won’t start normally, but the bootloader keys, the UF2 drive and DFU should work. EdgeTX’s DFU restarts the radio when the cable is pulled out. |
| Step 7 | Everything is written |

These states follow from the source and were not tried. After any of them, start again from step 1 in the processor’s DFU.

[A public report](https://github.com/EdgeTX/edgetx/discussions/6964) describes a `tx15` that a program tried to write in one go. It got “outside of memory map”, and the radio was then left without firmware. EdgeTX’s developers answered that only Companion 2.12 or later could do both stages (D).

### Reading over DFU

- **`.bin` radios:** the processor’s DFU can read all its memory, unless reading is blocked. `gx12`: 1 MB from `0x08000000`.
- **Where it ends:** nothing in the memory says so. Keep the whole area. Cutting off the `FF` at the end isn’t reliable, because a shorter firmware can leave the end of an older, longer one in place. For the same reason a marker can be there twice. Use the first name text after the start of the firmware.
- A whole-area copy is a good backup, and can be written back as it is. It isn’t the same as the file that was written. To edit the start-up picture, prefer a file from a download.
- **H7:** two reads are needed. The processor’s DFU gives the bootloader. EdgeTX’s DFU gives the separate chip, but starting it over USB needs `BDFU` as in steps 3 and 4, which works only if the bootloader in the radio is EdgeTX’s own and new enough. Writing those 4 bytes to RAM changes nothing for good. The easier way is `CURRENT.UF2` on the UF2 drive.
- The third number of the H7 firmware gives its length. Trust it only if it is more than 16 and at most 8,126 KB, and the start address, with its lowest bit cleared, lies inside that length.
- **Reading blocked:** nothing in EdgeTX blocks reading (S). Whether any radio is sold that way isn’t known. With the block on, the chip refuses to read, write or erase, and answers with the DFU state error and the status “vendor” ([ST’s document](https://www.st.com/resource/en/application_note/an3156-how-to-use-the-usb-dfu-protocol-in-the-bootloader-on-stm32-mcus-stmicroelectronics.pdf), D). The app should then stop and explain. Lifting the block wipes the chip, so the app must not offer it.

### The UF2 drive

Only the 14 H7 radios have it. People start the bootloader by holding the bootloader keys while switching on, and then plug in USB. The keys are in the manual page linked above.

The drive is called `EDGETX_UF2` and holds three files (S):

| File | Contents |
| --- | --- |
| `INFO_UF2.TXT` | Three lines ending in CR LF: ` UF2 Bootloader  ` + version, ` Board-ID:  ` + board name, ` Date:  ` + date |
| `INDEX.HTM` | A page that opens edgetx.org |
| `CURRENT.UF2` | The bootloader, a restart block and the firmware, made while it is read |

- **Reading:** yes, copy `CURRENT.UF2`. It is built like a release file and carries the same notes. Its length comes from the third number of the firmware. If that number makes no sense, the file is about 16 MB and holds whatever is in the chip.
- **Another radio’s file is not refused.** The drive writes it. Before copying, the app must compare `Board-ID` with note `0x650D9D` in the file.
- `Board-ID` tells which bootloader is in the radio, not which hardware it is. If someone has already written the wrong bootloader, it is wrong too.
- **What it ignores:** blocks without the UF2 markers, and those with an address outside the bootloader or firmware. It gives no message for them.
- **Success:** the radio’s screen shows that it is done when every block number has arrived. The radio then restarts when the cable is unplugged. On the computer, nothing on the drive says so. The app can plug in again, read `CURRENT.UF2` and compare. An operating system can answer from its own copy of the drive, so eject and reconnect first.
- A finished copy on the computer doesn’t prove that the radio wrote it. Flush the file and eject the drive before saying that it is done.
- **Free space:** the drive claims about 32 MB in current versions and about 16 MB in 2.11.0. In the public report above, a `tx15` with broken firmware showed 15.8 MB with none free, so the computer refused to copy. DFU was the way out.
- **Cable pulled out while writing:** like steps 2 and 6 above, because the bootloader is written first. The bootloader that is running overwrites itself, so pulling out the cable early can leave only the processor’s DFU.

### Ways back after a bad write

| What is broken | `gx12` and other `.bin` radios | H7 radios |
| --- | --- | --- |
| Only the firmware | Bootloader keys, then choose a file from the SD card. Or DFU. | Bootloader keys, then the UF2 drive. Or DFU in two stages. |
| The bootloader | The processor’s DFU | The processor’s DFU, in two stages |
| Firmware for another radio | The same as above. The keys may not work, because its bootloader may look at the wrong pins. Then use DFU. | The same |

- `gx12` bootloader keys: both horizontal trims towards each other while switching on (S and D).
- **Can DFU always be reached?** EdgeTX’s guide says that the processor’s DFU can’t be erased (D). Nothing in EdgeTX’s source starts it, so it must be started by the radio’s hardware, whatever is in the memory (S). For the `gx12`’s SG method that is a conclusion, not a test. Before the first write, check that the radio can be put into DFU mode, unplugged and started again.
- Don’t connect a radio with firmware for another one longer than needed. Wrong firmware can switch pins in ways its hardware wasn’t made for. We don’t know of a case where that did harm.
- **What can be damaged for good:** the option bytes and the one-time memory, which are separate DFU memories. Writing only to the first memory doesn’t touch them. Option bytes can set a read block that can never be lifted.
- EdgeTX itself sets one option byte, the voltage below which the chip resets, on `.bin` radios with an F4 chip (S). The app needn’t.
- **Factory data:** none was found in the areas that a firmware write covers (S). Stick calibration is in the radio’s settings. Whether a maker keeps anything of its own there isn’t known, which is one more reason to read the whole area first.

### Firmware downloads

Each release has a zip such as `edgetx-firmware-v2.12.6.zip`. In it are one file for each radio, `fw.json` and `LICENSE`.

- A file is called board name + `-` + the first 7 characters of the commit + `.bin` or `.uf2`, such as `gx12-651ae12.bin` and `tx15-651ae12.uf2` in 3.0.0-rc2 (F). The only name that differs is `x9dp2019-` for `x9d+2019`. The 14 H7 radios have `.uf2` and the other 35 have `.bin`.
- **`fw.json`** has two things. `targets` is a list of pairs: the name to show and the start of the file name, such as `["RadioMaster GX12", "gx12-"]`. `changelog` is one text, `- Major initial bug fixes` in every release looked at. It has no version, size, processor, file type or checksum. Match the start of a file name with its `-`, or `t15-` and `t15pro-` get mixed up.
- **Checksum:** none in the zip. GitHub’s release API gives a `digest` for each download, `sha256:` and 64 characters. It was there for 2.11.5, 2.12.x, 3.0.0-rc2 and the nightly, and missing for 2.8.5 and 2.10.6. For 3.0.0-rc2 and the nightly it matched the downloaded zip. It covers the zip, not each file.

### Start-up picture on bw radios

This is the same on all 20 bw radios, `n14` included, and in all eight releases checked, for every bw file (F). The `gx12` and `x9d+2019` forms were also tested in the simulator: a random picture on the `gx12`, and one with all 16 greys on the `x9d+2019`, were put into the module. Both were shown dot for dot (R).

**Finding it:** it sits between two markers. There is no table with its address, and its place changes with every version.

| Part | bw128 | bw212 |
| --- | --- | --- |
| Start marker | `SPS` and a zero byte | The same |
| Width and height, one byte each | 128, 64 (`80 40`) | 212, 64 (`D4 40`) |
| Picture | 1,024 bytes, not compressed | 3,070 bytes: the compressed picture, then zero bytes |
| End marker | `SPE` and a zero byte | The same |

In the `gx12` file of 3.0.0-rc2 the start marker is at byte 537,777, and in 2.12.6 at 538,953. It needn’t be at an even address.

**Refuse the file** unless the start marker is there exactly once, the width and height fit the radio’s screen type, and the end marker is exactly 1,024 or 3,070 bytes after them. Every bw file passed this. Never change the length of the file, the markers, or the width and height.

**Dots on bw128:** each byte is 8 dots in a column, with the lowest bit at the top. The first 128 bytes are the top 8 rows from left to right, then come the next 8 rows, and so on. For the dot at `x`, `y`, use byte `(y / 8) * 128 + x`, rounded down, and bit `y % 8`. A 1 is a drawn dot, which is black on an ordinary screen.

**Dots on bw212:** each byte is two dots, one above the other. The low 4 bits are the upper dot. The first 212 bytes are the top 2 rows from left to right, and so on, 6,784 bytes in all. For the dot at `x`, `y`, use byte `(y / 2) * 212 + x`, rounded down, and the low half if `y` is even. 0 is white and 15 is black. All 16 greys work, though EdgeTX’s own picture uses only 0 and 15.

**Compression on bw212** is applied to those 6,784 bytes:

1. Write a byte. If the next one is different, go on with that.
2. If the next one is the same, write it too, and then one byte with how many more times it follows, from 0 to 255.
3. Then start again at step 1, even if the same value goes on.

So `07 07 07 07 09` becomes `07 07 02 09`, and two equal bytes become three bytes.

- The new picture may be shorter or longer than the old one, up to 3,070 bytes. Fill the rest with zero bytes. Nothing else has to change. EdgeTX’s picture takes 802.
- An all-white picture takes 81 bytes. A busy one with many greys can be too long. Refuse it, and suggest fewer greys or less detail.
- bw128 pictures always take exactly 1,024 bytes.

**Where it is used:** it is in the file once, in the firmware part and not in the bootloader (F). It is shown only at start-up, not when switching off or charging (S).

**On bw128 it is always black and white**, 128 by 64. On bw212 it is 212 by 64.

**Other radios:** no colourlcd file has these markers (F), so this doesn’t apply to them, whether `.bin` or `.uf2`.

## Rules for builders

- Use this specification, EdgeTX’s public user manual, files saved by a real radio, and what the running radio does.
- Don’t open EdgeTX, OpenTX or Companion source, or any other app made from that code. Don’t search the web for that code. Don’t read the chats, threads, files or memory of the project that wrote this specification.
- If Claude recalls EdgeTX code from training, it must not reproduce it. Work out the solution from the facts here.
- If something is missing or wrong, ask for the specification to be updated. Don’t guess or look it up in source.
- Record where every test file came from. The new code is licensed under GPL version 3 or later, so every dependency must be compatible with that.

## Not covered yet

- Editing inputs, outputs, curves, logical switches, special functions, flight modes, telemetry, timers and model setup: described above, for the next versions
- Creating and copying models, and changing the radio’s own settings: described above, for the next versions
- Voice files for the simulator’s spoken messages: where to get them is under Sound, but the simulated T15 plays them (R)
- Radios other than the Jumper T15, GX12 and TX16S MK3, in the same detail. The rules for all 49 are above, mostly from source only.
