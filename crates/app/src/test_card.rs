// SPDX-License-Identifier: GPL-3.0-or-later

//! An SD card folder for tests. Its files were written by hand for this
//! project. Nothing in them comes from a radio.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use tx_workshop_model::{Model, RadioSettings};

const RADIO: &str = "\
semver: 3.1.0
board: t15
currModelFilename: model1.yml
stickMode: 1
lightAutoOff: 2
somethingNew: 7
potsConfig:
   P1:
      type: without_detent
   P2:
      type: with_detent
switchConfig:
   SA:
      type: 3POS
      name: Flaps
   SE:
      type: TOGGLE
   SF:
      type: 2POS
";

const MODEL: &str = "\
semver: 3.1.0
header:
   name: \"Glider\"
expoData:
 -
   chn: 0
inputNames:
   0:
      val: \"Roll\"
mixData:
 -
   destCh: 0
   srcRaw: I0
   weight: 100
   mltpx: ADD
   swtch: NONE
   flightModes: \"000000000\"
 -
   destCh: 0
   srcRaw: SA
   weight: 50
   mltpx: ADD
   swtch: SB2
   flightModes: \"000000000\"
 -
   destCh: 2
   srcRaw: Thr
   weight: 100
   mltpx: REPL
   swtch: NONE
   flightModes: \"000000000\"
somethingElse: kept
";

const TRIMS: &str = "\
flightModeData:
   0:
      trim:
         0:
            value: 0
            mode: 0
         1:
            value: 12
            mode: 0
   1:
      name: \"Land\"
      swtch: \"SA2\"
      trim:
         0:
            value: 30
            mode: 2
         2:
            mode: 31
logicalSw:
   0:
      func: FUNC_VPOS
      def: \"Thr,0\"
   1:
      func: FUNC_AND
      def: \"SA0,SB2\"
gvars:
   0:
      name: \"Rat\"
";

/// The first model of a radio without colour.
const NUMBERED: &str = "MODELS/model00.yml";

/// Deletes its folder when dropped.
pub struct TestCard {
    pub folder: PathBuf,
}

impl TestCard {
    pub fn new() -> TestCard {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("tx-workshop-app-{}-{number}", std::process::id()));
        fs::create_dir_all(folder.join("RADIO")).unwrap();
        fs::create_dir_all(folder.join("MODELS")).unwrap();
        fs::write(folder.join("RADIO/radio.yml"), RADIO).unwrap();
        let card = TestCard { folder };
        card.write(MODEL);
        card
    }

    fn path(&self) -> PathBuf {
        let numbered = self.folder.join(NUMBERED);
        match numbered.exists() {
            true => numbered,
            false => self.folder.join("MODELS/model1.yml"),
        }
    }

    pub fn read(&self) -> String {
        fs::read_to_string(self.path()).unwrap()
    }

    /// Gives the model two flight modes with trims, of which the second doesn't
    /// use the throttle's, with two logical switches and a named variable.
    pub fn add_trims(&self) {
        self.write(&format!("{}{TRIMS}", self.read()));
    }

    /// Puts two mixer scripts on the card and has the model run them. Only
    /// running the second would tell what it asks for.
    pub fn add_scripts(&self) {
        let folder = self.folder.join("SCRIPTS/MIXES");
        fs::create_dir_all(&folder).unwrap();
        let gain = "local inputs = { { \"Src\", SOURCE }, { \"Gain\", VALUE, 0, 200, 100 } }\n\
                    return { input = inputs, output = { \"OutA\" }, run = run }\n";
        fs::write(folder.join("gain.lua"), gain).unwrap();
        fs::write(folder.join("odd.lua"), "return make()\n").unwrap();
        let scripts = "scriptsData:\n   0:\n      file: \"gain\"\n      name: \"Tail\"\n   1:\n      \
                       file: \"odd\"\n      name: \"\"\n";
        self.write(&format!("{}{scripts}", self.read()));
    }

    /// Puts a widget with every kind of setting on the card, one that only
    /// running it would explain, and a script for telemetry screens.
    pub fn add_widgets(&self) {
        let write = |path: &str, text: &str| {
            let path = self.folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let all = r#"
            local options = {
              { "Volts", SOURCE, 1 }, { "Cells", VALUE, 3, 1, 12 }, { "Big", BOOL, 1 },
              { "Text", STRING, "Hi" }, { "Shade", COLOR, RED }, { "Size", TEXT_SIZE, 0 },
              { "Side", ALIGNMENT, 0 }, { "Lap", TIMER, 0 }, { "Steps", SLIDER, 4, 1, 8 },
              { "Pick", CHOICE, 2, { "One", "Two" } }, { "Look", FILE, "", "/IMAGES" },
              { "When", SWITCH, 0 }
            }
            return { name = "Cells", options = options }
        "#;
        write("WIDGETS/Cells/main.lua", all);
        write("WIDGETS/Odd/main.lua", "return make()\n");
        write("IMAGES/plane.png", "");
        write("SCRIPTS/TELEMETRY/gps.lua", "");
    }

    /// Changes the radio's settings. With a radio without colour, the card also
    /// gets a number for the selected model, as such a radio has it.
    pub fn change_radio(&self, from: &str, to: &str) {
        let path = self.folder.join("RADIO/radio.yml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        let mut text = text.replace(from, to);
        let settings = RadioSettings::from_bytes(text.as_bytes());
        if settings
            .radio()
            .is_some_and(|radio| !radio.has_colour_screen)
        {
            fs::rename(self.path(), self.folder.join(NUMBERED)).unwrap();
            text = text.replace("currModelFilename: model1.yml", "currModel: 0");
        }
        fs::write(path, text).unwrap();
    }

    pub fn write(&self, text: &str) {
        fs::write(self.path(), text).unwrap();
    }

    pub fn model_text(&self, name: &str) -> String {
        MODEL.replace("Glider", name)
    }

    /// Adds a model that isn't the selected one.
    pub fn add_model(&self, file: &str, name: &str) {
        let text = self.model_text(name);
        fs::write(self.folder.join("MODELS").join(file), text).unwrap();
    }

    pub fn model(&self) -> Model {
        Model::from_bytes(self.path(), self.read().into_bytes())
    }
}

impl Drop for TestCard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}
