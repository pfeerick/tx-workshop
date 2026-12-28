// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes the reports of a model and of the radio's settings:
//!
//!     cargo run -p tx-workshop-report --example make_report -- radio.yml model.yml FOLDER
//!
//! It writes `radio.pdf` and `model.pdf` to the folder.

use std::error::Error;
use std::path::PathBuf;

use tx_workshop_describe::Described;
use tx_workshop_model::{Model, RadioFile};
use tx_workshop_report::{Paper, model_report, radio_report};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [radio, model, folder] = arguments.as_slice() else {
        return Err("give the radio's file, the model's file and a folder".into());
    };
    let file = RadioFile::open(radio)?;
    let settings = file.settings();
    let model = Model::open(model)?;
    let described = Described::new(&model, settings.names(), settings.hardware());
    let today = jiff::ZonedDateTime::now().date();
    for (name, report) in [
        ("radio.pdf", radio_report(&file, today)),
        (
            "model.pdf",
            model_report(&model, &described, settings.board(), today),
        ),
    ] {
        let path = folder.join(name);
        std::fs::write(&path, report.to_pdf(Paper::A4)?)?;
        println!("{}", path.display());
    }
    Ok(())
}
