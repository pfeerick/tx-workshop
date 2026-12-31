// SPDX-License-Identifier: GPL-3.0-or-later

//! Shows the joysticks that are connected to this computer, and what is moved on
//! them, until it is stopped with Ctrl+C:
//!
//!     cargo run -p tx-workshop-joystick --example try_joystick
//!
//! Move everything as far as it goes: axes should reach about -1024 and 1024, and
//! rest near 0. Plug the joystick out and in, and start this again: its id should
//! stay the same.

use std::collections::HashMap;
use std::thread::sleep;
use std::time::Duration;

use tx_workshop_joystick::{Joysticks, State};

fn main() {
    let joysticks = Joysticks::watch();
    let mut shown: HashMap<String, Option<State>> = HashMap::new();
    let mut refused = Vec::new();
    println!("Looking for joysticks");
    loop {
        sleep(Duration::from_millis(30));
        if refused != joysticks.refused() {
            refused = joysticks.refused();
            for joystick in &refused {
                println!("{} can't be read: {}", joystick.name, joystick.reason);
            }
        }
        let connected = joysticks.connected();
        shown.retain(|id, _| {
            let is_there = connected.iter().any(|joystick| joystick.id == *id);
            if !is_there {
                println!("{id} is gone");
            }
            is_there
        });
        for joystick in connected {
            let id = &joystick.id;
            let last = shown.entry(id.clone()).or_insert_with(|| {
                let axes: Vec<_> = joystick.axes.iter().map(|axis| axis.to_string()).collect();
                let buttons = joystick.buttons.iter().map(|button| button.to_string());
                println!("{} ({id}, {:?})", joystick.name, joystick.kind);
                println!("  Axes: {}", axes.join(", "));
                if joystick.hidden_axes > 0 {
                    println!("  Axes that need a rule: {}", joystick.hidden_axes);
                }
                println!("  Buttons: {}", buttons.collect::<Vec<_>>().join(", "));
                None
            });
            let Some(state) = joysticks.state(id) else {
                continue;
            };
            let Some(last) = last else {
                println!("  Now at {:?}", state.axes);
                *last = Some(state);
                continue;
            };
            for (index, axis) in joystick.axes.iter().enumerate() {
                // Not every tremble.
                if (state.axes[index] - last.axes[index]).abs() > 20 {
                    println!("  {axis}: {}", state.axes[index]);
                    last.axes[index] = state.axes[index];
                }
            }
            for (index, button) in joystick.buttons.iter().enumerate() {
                if state.buttons[index] != last.buttons[index] {
                    let way = if state.buttons[index] { "down" } else { "up" };
                    println!("  {button}: {way}");
                    last.buttons[index] = state.buttons[index];
                }
            }
        }
    }
}
