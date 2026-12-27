# TX Workshop

TX Workshop is a desktop app for people who fly with EdgeTX radios. It will open, edit and simulate the radio's models, and show the radio's settings read-only, starting with the Jumper T15. It runs on Windows, Linux and macOS, on x64 and arm64.

**This is an independent project. It is not part of EdgeTX, and the EdgeTX project does not endorse or support it.** It is written from scratch and contains no code from EdgeTX, OpenTX or Companion.

## Where it is now

Development has just started. The app opens a window, and can't open or edit models yet.

## Try a build

Every pull request and every change to `master` builds the app for all six targets:

1. Sign in to GitHub. It only offers these downloads to people who are signed in.
2. Open the latest run on the [Actions page](https://github.com/pfeerick/tx-workshop/actions/workflows/ci.yml).
3. Under **Artifacts**, download the file for your computer. They are kept for 30 days.

| Computer | File |
| --- | --- |
| Mac with Apple silicon | `tx-workshop-macos-arm64.zip` |
| Mac with an Intel processor | `tx-workshop-macos-x64.zip` |
| Windows, most PCs | `tx-workshop-windows-x64.zip` |
| Windows on Arm | `tx-workshop-windows-arm64.zip` |
| Linux, most PCs | `tx-workshop-linux-x64.tar.gz` |
| Linux on Arm | `tx-workshop-linux-arm64.tar.gz` |

Unpack it and start **TX Workshop** on a Mac, `tx-workshop.exe` on Windows or `tx-workshop` on Linux.

The builds aren't signed with a paid developer certificate, so your system may warn you the first time:

- **macOS:** try to open the app once, then go to **System Settings > Privacy & Security** and choose **Open Anyway**. If that isn't offered, run `xattr -dr com.apple.quarantine "TX Workshop.app"` in Terminal, in the folder that holds the app.
- **Windows:** choose **More info**, then **Run anyway**.

The Linux builds are made on Ubuntu 24.04 and need a system at least as new, with a Vulkan or OpenGL graphics driver.

## Contribute

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build, run and test the app. Please read its clean-room rule before you write any code.

## Licence

TX Workshop is free software under the GNU General Public License, version 3 or (at your option) any later version. See [LICENSE](LICENSE).

The ready-to-run apps list the libraries they contain, with their licences, in the `licences` folder.
