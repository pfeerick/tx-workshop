// SPDX-License-Identifier: GPL-3.0-or-later

//! Plays what a special or global function would play, one at a time for the
//! whole app.

use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, EntityId, Global, SharedString, Task};
use tx_workshop_model::{Action, Card, FileKind, RadioSettings, Tone};
use tx_workshop_sound::{Preview, PreviewStatus, Volume};

use crate::document::Document;
use crate::simulator_panel::why_silent;

/// How often to look whether it is over.
const LOOK: Duration = Duration::from_millis(100);

/// What a button plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Listen {
    /// The track with this name.
    Track(String),
    Tones(Vec<Tone>),
}

impl Listen {
    /// What the radio plays for an action, if it is something to hear.
    pub fn to(action: &Action, settings: &RadioSettings) -> Option<Listen> {
        match action {
            Action::PlaySound { sound, .. } => Some(Listen::Tones(settings.tones(*sound))),
            _ => match action.file()? {
                (FileKind::Track, name) => Some(Listen::Track(name.to_owned())),
                _ => None,
            },
        }
    }

    /// Whether there is anything to play.
    pub fn is_there(&self, document: &Document) -> bool {
        match self {
            Listen::Track(name) => {
                let tracks = document.files().list(FileKind::Track);
                tracks.is_some_and(|list| list.find(name).is_some())
            }
            Listen::Tones(tones) => !tones.is_empty(),
        }
    }
}

struct Now {
    /// The form with the button.
    owner: EntityId,
    listen: Listen,
    /// `None` while the file is looked for. Dropping it stops the sound.
    sound: Option<Playing>,
    /// Why nothing was heard.
    problem: Option<SharedString>,
    _watch: Task<()>,
}

pub struct Previews {
    volume: Volume,
    now: Option<Now>,
    /// How the stand-in for the speakers is doing.
    #[cfg(test)]
    pub status: std::rc::Rc<std::cell::RefCell<PreviewStatus>>,
}

/// Tests don't make a noise.
#[cfg(test)]
type Playing = std::rc::Rc<std::cell::RefCell<PreviewStatus>>;
#[cfg(not(test))]
type Playing = Preview;

struct Shared(Entity<Previews>);

impl Global for Shared {}

impl Previews {
    /// Makes the one for the whole app, which is as loud as the simulator.
    pub fn set_up(volume: Volume, cx: &mut App) {
        let previews = cx.new(|_| Previews {
            volume,
            now: None,
            #[cfg(test)]
            status: std::rc::Rc::new(PreviewStatus::Playing.into()),
        });
        cx.set_global(Shared(previews));
    }

    pub fn of_app(cx: &App) -> Option<Entity<Previews>> {
        cx.try_global::<Shared>().map(|shared| shared.0.clone())
    }

    /// Stops whatever is playing.
    pub fn stop_all(cx: &mut App) {
        if let Some(previews) = Previews::of_app(cx) {
            previews.update(cx, |previews, cx| previews.stop(cx));
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.now.take().is_some() {
            cx.notify();
        }
    }

    /// Stops what this form plays, unless it is still this.
    pub fn keep_only(&mut self, owner: EntityId, listen: Option<&Listen>, cx: &mut Context<Self>) {
        let now = self.now.as_ref();
        if now.is_some_and(|now| now.owner == owner && Some(&now.listen) != listen) {
            self.stop(cx);
        }
    }

    #[cfg(test)]
    pub fn owner(&self) -> Option<EntityId> {
        self.now.as_ref().map(|now| now.owner)
    }

    pub fn is_playing(&self, owner: EntityId) -> bool {
        let now = self.now.as_ref();
        now.is_some_and(|now| now.owner == owner && now.problem.is_none())
    }

    pub fn problem(&self, owner: EntityId) -> Option<SharedString> {
        let now = self.now.as_ref().filter(|now| now.owner == owner)?;
        now.problem.clone()
    }

    /// Why a person hears nothing although it plays.
    pub fn is_silent(&self) -> bool {
        self.volume.percent() == 0
    }

    /// Plays this instead of what is playing now.
    pub fn play(
        &mut self,
        owner: EntityId,
        listen: Listen,
        card: Option<Card>,
        settings: &RadioSettings,
        cx: &mut Context<Self>,
    ) {
        let settings = settings.clone();
        let what = listen.clone();
        // Stops the other one first.
        self.now = None;
        let watch = cx.spawn(async move |this, cx| {
            let found = match what {
                Listen::Tones(tones) => Ok(tones),
                Listen::Track(name) => {
                    let find = move || card?.find_file(FileKind::Track, &name, &settings);
                    Err(cx.background_spawn(async move { find() }).await)
                }
            };
            let started = this.update(cx, |this, cx| {
                let sound = match found {
                    Ok(tones) => this.start(|volume| Preview::tones(tones, volume)),
                    Err(Some(file)) => this.start(|volume| Preview::track(file, volume)),
                    Err(None) => {
                        this.fail("The card doesn't have this file any more.".into(), cx);
                        return;
                    }
                };
                if let Some(now) = &mut this.now {
                    now.sound = Some(sound);
                }
            });
            if started.is_err() {
                return;
            }
            loop {
                cx.background_executor().timer(LOOK).await;
                let goes_on = this.update(cx, |this, cx| this.look(cx));
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        });
        self.now = Some(Now {
            owner,
            listen,
            sound: None,
            problem: None,
            _watch: watch,
        });
        cx.notify();
    }

    #[cfg(not(test))]
    fn start(&self, play: impl FnOnce(&Volume) -> Preview) -> Playing {
        play(&self.volume)
    }

    #[cfg(test)]
    fn start(&self, _: impl FnOnce(&Volume) -> Preview) -> Playing {
        self.status.clone()
    }

    fn fail(&mut self, problem: SharedString, cx: &mut Context<Self>) {
        if let Some(now) = &mut self.now {
            now.sound = None;
            now.problem = Some(problem);
            cx.notify();
        }
    }

    /// Returns whether it is still playing.
    fn look(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(sound) = self.now.as_ref().and_then(|now| now.sound.as_ref()) else {
            return false;
        };
        #[cfg(not(test))]
        let status = sound.status();
        #[cfg(test)]
        let status = sound.borrow().clone();
        match status {
            PreviewStatus::Starting | PreviewStatus::Playing => return true,
            PreviewStatus::Finished => self.stop(cx),
            PreviewStatus::BadTrack(problem) => self.fail(problem.to_string().into(), cx),
            PreviewStatus::NoSpeakers(status) => {
                let reason = why_silent(status);
                self.fail(reason.unwrap_or("The sound doesn't work".into()), cx);
            }
        }
        false
    }
}
