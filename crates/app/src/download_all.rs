// SPDX-License-Identifier: GPL-3.0-or-later

//! Gets everything of one kind that isn't on this computer yet, or that has a
//! newer version. It gets one after the other, so the servers have little to do.

use gpui::{AnyElement, App, Context, Entity, IntoElement, SharedString, Task, div, prelude::*};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    progress::Progress as Bar,
    v_flex,
};

use crate::form::hint;
use crate::job::{Counts, Job, Reporter, megabytes};
use crate::packs_view::{counted, notice};

/// One thing to get.
#[derive(Clone)]
pub struct Item<W> {
    pub what: W,
    pub name: SharedString,
    /// The size of the download, if known.
    pub bytes: Option<u64>,
}

/// What has downloads of one kind.
pub trait Everything: Sized + 'static {
    type What: Clone + 'static;
    /// What one of them is called.
    const ONE: &'static str;
    /// How large they are, for those whose size isn't known.
    const SIZE: &'static str;

    fn all(&self) -> &All<Self::What>;
    fn all_mut(&mut self) -> &mut All<Self::What>;
    /// Whether another download keeps this one from starting.
    fn is_working(&self) -> bool;
    /// Asks the servers what is missing here or has a newer version.
    fn find(
        &mut self,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<Item<Self::What>>, SharedString>>;
    fn get(
        &mut self,
        what: Self::What,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>>;
    /// Called after the last one, also if the person stopped it.
    fn finished(&mut self, _: &mut Context<Self>) {}
}

struct Run<W> {
    job: Job,
    items: Vec<Item<W>>,
    /// How many of the items are over, whether they worked or not.
    over: usize,
    failed: Vec<(Item<W>, SharedString)>,
}

impl<W> Run<W> {
    fn whole(&self) -> Option<u64> {
        whole(&self.items)
    }

    /// How much of the whole is done, from 0 to 1, and the bytes of that if all
    /// sizes are known.
    fn so_far(&self) -> (f32, Option<u64>) {
        let (done, total) = self.job.so_far();
        if let Some(whole) = self.whole().filter(|whole| *whole > 0) {
            let own = self.items.get(self.over).and_then(|item| item.bytes);
            let before: u64 = self.items[..self.over].iter().filter_map(|i| i.bytes).sum();
            let done = (before + done.min(own.unwrap_or(0))).min(whole);
            return (done as f32 / whole as f32, Some(done));
        }
        let part = match total {
            0 => 0.,
            total => (done as f32 / total as f32).min(1.),
        };
        let all = self.items.len().max(1) as f32;
        ((self.over as f32 + part) / all, None)
    }
}

/// `None` if one size isn't known.
fn whole<W>(items: &[Item<W>]) -> Option<u64> {
    items.iter().map(|item| item.bytes).sum()
}

enum State<W> {
    Idle,
    Looking(Job),
    CouldNotLook(SharedString),
    /// Found these, and waits for the person.
    Found(Vec<Item<W>>),
    Running(Run<W>),
    Over {
        worked: usize,
        /// Those that it didn't get to before the person stopped it.
        left: usize,
        failed: Vec<(Item<W>, SharedString)>,
    },
}

pub struct All<W>(State<W>);

impl<W> Default for All<W> {
    fn default() -> All<W> {
        All(State::Idle)
    }
}

impl<W> All<W> {
    pub fn is_busy(&self) -> bool {
        matches!(self.0, State::Looking(_) | State::Running(_))
    }

    fn job(&self) -> Option<&Job> {
        match &self.0 {
            State::Looking(job) | State::Running(Run { job, .. }) => Some(job),
            _ => None,
        }
    }
}

/// Finds what there is to get, and then waits for the person's yes.
pub fn look<T: Everything>(this: &mut T, cx: &mut Context<T>) {
    if this.is_working() || this.all().is_busy() {
        return;
    }
    let job = Job::new("Looking for what isn't here yet", Counts::Bytes, cx);
    let reporter = job.reporter();
    this.all_mut().0 = State::Looking(job);
    let work = this.find(reporter, cx);
    cx.notify();
    cx.spawn(async move |this, cx| {
        let found = work.await;
        let _ = this.update(cx, |this, cx| {
            let is_cancelled = this.all().job().is_none_or(Job::is_cancelled);
            this.all_mut().0 = match found {
                _ if is_cancelled => State::Idle,
                Ok(items) => State::Found(items),
                Err(error) => State::CouldNotLook(error),
            };
            cx.notify();
        });
    })
    .detach();
}

/// Gets what was found, or what failed before.
pub fn start<T: Everything>(this: &mut T, cx: &mut Context<T>) {
    if this.is_working() {
        return;
    }
    let all = this.all_mut();
    let items = match std::mem::replace(&mut all.0, State::Idle) {
        State::Found(items) => items,
        State::Over { failed, .. } => failed.into_iter().map(|(item, _)| item).collect(),
        other => {
            all.0 = other;
            return;
        }
    };
    if !items.is_empty() {
        let job = Job::new("", Counts::Bytes, cx);
        this.all_mut().0 = State::Running(Run {
            job,
            items,
            over: 0,
            failed: Vec::new(),
        });
        go_on(this, cx);
    }
    cx.notify();
}

fn go_on<T: Everything>(this: &mut T, cx: &mut Context<T>) {
    let State::Running(run) = &mut this.all_mut().0 else {
        return;
    };
    let next = run.items.get(run.over).cloned();
    let Some(item) = next.filter(|_| !run.job.is_cancelled()) else {
        let over = State::Over {
            worked: run.over - run.failed.len(),
            left: run.items.len() - run.over,
            failed: std::mem::take(&mut run.failed),
        };
        this.all_mut().0 = over;
        this.finished(cx);
        cx.notify();
        return;
    };
    let (number, count) = (run.over + 1, run.items.len());
    let what = format!("Downloading {number} of {count}: {}", item.name);
    run.job = Job::new(what, Counts::Bytes, cx);
    let reporter = run.job.reporter();
    let work = this.get(item.what.clone(), reporter, cx);
    cx.notify();
    cx.spawn(async move |this, cx| {
        let result = work.await;
        let _ = this.update(cx, |this, cx| {
            if let State::Running(run) = &mut this.all_mut().0 {
                match result {
                    Ok(()) => run.over += 1,
                    // It isn't a problem of this one, so it counts as left.
                    Err(_) if run.job.is_cancelled() => {}
                    Err(error) => {
                        run.failed.push((item, error));
                        run.over += 1;
                    }
                }
            }
            go_on(this, cx);
        });
    })
    .detach();
}

fn stop<T: Everything>(this: &mut T) {
    if let Some(job) = this.all().job() {
        job.cancel();
    }
}

fn put_away<T: Everything>(this: &mut T, cx: &mut Context<T>) {
    if !this.all().is_busy() {
        this.all_mut().0 = State::Idle;
        cx.notify();
    }
}

/// How far it is, for a page that has to wait for it.
pub fn progress<T: Everything>(all: &Entity<T>, cx: &mut App) -> Option<AnyElement> {
    let line = all.update(cx, |this, cx| Some(this.all().job()?.line(stop::<T>, cx)))?;
    let State::Running(run) = &all.read(cx).all().0 else {
        return Some(line);
    };
    let (part, done) = run.so_far();
    let bar = Bar::new("all-progress").accessibility_label("All downloads");
    let mut about = Vec::new();
    if let (Some(done), Some(whole)) = (done, run.whole()) {
        about.push(format!(
            "{} of {} in all.",
            megabytes(done),
            megabytes(whole)
        ));
    }
    if !run.failed.is_empty() {
        about.push(format!("{} didn't work so far.", run.failed.len()));
    }
    let part = v_flex()
        .gap_2()
        .child(line)
        .child(bar.value(part * 100.))
        .when(!about.is_empty(), |part| {
            part.child(hint(about.join(" "), cx))
        });
    Some(part.into_any_element())
}

/// A button to get everything, and then what comes of it. `before` runs when the
/// person presses it.
pub fn part<T: Everything>(
    all: &Entity<T>,
    label: &'static str,
    about: impl Into<SharedString>,
    before: impl Fn(&mut T, &App) + 'static,
    cx: &mut App,
) -> AnyElement {
    if let Some(progress) = progress(all, cx) {
        return progress;
    }
    let button = |id: &'static str, label: &'static str| {
        (Button::new(id).small().label(label)).debug_selector(move || id.into())
    };
    let act = |act: fn(&mut T, &mut Context<T>)| {
        let all = all.clone();
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut App| all.update(cx, act)
    };
    let this = all.read(cx);
    let is_working = this.is_working();
    let own = all.clone();
    let first = h_flex()
        .gap_3()
        .child(
            button("download-all", label)
                .outline()
                .disabled(is_working)
                .on_click(move |_, _, cx| {
                    own.update(cx, |this, cx| {
                        before(this, cx);
                        look(this, cx);
                    });
                }),
        )
        .child(div().flex_1().min_w_0().child(hint(about, cx)));
    let close = |label| button("close-all", label).outline().on_click(act(put_away));
    match &this.all().0 {
        State::Idle | State::Looking(_) | State::Running(_) => first.into_any_element(),
        State::CouldNotLook(error) => v_flex()
            .gap_3()
            .child(first)
            .child(notice(true, cx).child(format!("Couldn't look for what isn't here. {error}")))
            .into_any_element(),
        State::Found(items) if items.is_empty() => v_flex()
            .gap_3()
            .child(first)
            .child(notice(false, cx).child("Everything is here, and nothing has a newer version."))
            .into_any_element(),
        State::Found(items) => {
            let size = match whole(items) {
                Some(bytes) => megabytes(bytes),
                None => T::SIZE.to_owned(),
            };
            let names: Vec<_> = items.iter().map(|item| item.name.as_ref()).collect();
            notice(false, cx)
                .child(format!(
                    "{} to download, {size}. What you have already isn't downloaded again.",
                    counted(items.len(), T::ONE)
                ))
                .child(hint(names.join(", "), cx))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            button("start-all", "Download")
                                .primary()
                                .accessibility_label("Download all of these")
                                .disabled(is_working)
                                .on_click(act(start)),
                        )
                        .child(close("Not now")),
                )
                .into_any_element()
        }
        State::Over {
            worked,
            left,
            failed,
        } => {
            let whole = worked + left + failed.len();
            let mut text = match (left, failed.len()) {
                (0, 0) => format!("Downloaded {}.", counted(*worked, T::ONE)),
                (0, count) => format!("Downloaded {worked} of {whole}. {count} didn't work:"),
                (_, 0) => format!("Stopped after {worked} of {whole}."),
                (_, count) => {
                    format!("Stopped after {worked} of {whole}. {count} didn't work:")
                }
            };
            if *left > 0 && failed.is_empty() && *worked > 0 {
                text += " What was downloaded stays here.";
            }
            let problems = failed.iter().map(|(item, error)| {
                let line = div().child(format!("{}: {error}", item.name));
                line.text_xs()
            });
            let again = (!failed.is_empty()).then(|| {
                let label = match failed.len() {
                    1 => "Try it again",
                    _ => "Try these again",
                };
                button("try-again", label)
                    .primary()
                    .disabled(is_working)
                    .on_click(act(start))
            });
            v_flex()
                .gap_3()
                .child(first)
                .child(
                    notice(!failed.is_empty(), cx)
                        .child(text)
                        .children(problems)
                        .child(h_flex().gap_2().children(again).child(close("OK"))),
                )
                .into_any_element()
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;

    /// Stands in for a server with a few files.
    #[derive(Default)]
    struct MadeUp {
        all: All<u32>,
        broken: Rc<RefCell<Vec<u32>>>,
        /// Stops when it gets to this one.
        stop_at: Option<u32>,
        got: Vec<u32>,
        times_finished: usize,
    }

    impl Everything for MadeUp {
        type What = u32;
        const ONE: &'static str = "file";
        const SIZE: &'static str = "a few MB each";

        fn all(&self) -> &All<u32> {
            &self.all
        }

        fn all_mut(&mut self) -> &mut All<u32> {
            &mut self.all
        }

        fn is_working(&self) -> bool {
            false
        }

        fn find(
            &mut self,
            _: Reporter,
            _: &mut Context<Self>,
        ) -> Task<Result<Vec<Item<u32>>, SharedString>> {
            let missing = (1..=5).filter(|number| !self.got.contains(number));
            let item = |number: u32| Item {
                what: number,
                name: format!("File {number}").into(),
                bytes: Some(number.into()),
            };
            Task::ready(Ok(missing.map(item).collect()))
        }

        fn get(
            &mut self,
            number: u32,
            reporter: Reporter,
            _: &mut Context<Self>,
        ) -> Task<Result<(), SharedString>> {
            if self.stop_at == Some(number) {
                stop(self);
            }
            if reporter.report(1, None).is_break() {
                return Task::ready(Err("cancelled".into()));
            }
            if self.broken.borrow().contains(&number) {
                return Task::ready(Err("Not today.".into()));
            }
            self.got.push(number);
            Task::ready(Ok(()))
        }

        fn finished(&mut self, _: &mut Context<Self>) {
            self.times_finished += 1;
        }
    }

    fn over<T: Everything>(this: &T) -> (usize, usize, Vec<String>) {
        match &this.all().0 {
            State::Over {
                worked,
                left,
                failed,
            } => {
                let failed = failed.iter().map(|(item, _)| item.name.to_string());
                (*worked, *left, failed.collect())
            }
            _ => panic!("it isn't over"),
        }
    }

    #[gpui::test]
    async fn goes_on_after_a_problem_and_tries_only_that_again(cx: &mut TestAppContext) {
        let broken = Rc::new(RefCell::new(vec![2, 4]));
        let this = cx.new(|_| MadeUp {
            broken: broken.clone(),
            ..MadeUp::default()
        });
        this.update(cx, look);
        cx.run_until_parked();
        this.read_with(cx, |this, _| {
            let State::Found(items) = &this.all.0 else {
                panic!("it didn't look");
            };
            assert_eq!((items.len(), whole(items)), (5, Some(15)));
            assert_eq!(this.got, [0u32; 0]);
        });
        this.update(cx, start);
        cx.run_until_parked();
        this.read_with(cx, |this, _| {
            assert_eq!(over(this), (3, 0, vec!["File 2".into(), "File 4".into()]));
            assert_eq!(this.got, [1, 3, 5]);
        });
        broken.borrow_mut().retain(|number| *number == 4);
        this.update(cx, start);
        cx.run_until_parked();
        this.read_with(cx, |this, _| {
            assert_eq!(over(this), (1, 0, vec!["File 4".into()]));
            assert_eq!(
                (this.got.as_slice(), this.times_finished),
                (&[1, 3, 5, 2][..], 2)
            );
        });
    }

    #[gpui::test]
    async fn keeps_what_it_got_when_it_is_stopped(cx: &mut TestAppContext) {
        let this = cx.new(|_| MadeUp {
            stop_at: Some(3),
            ..MadeUp::default()
        });
        this.update(cx, look);
        cx.run_until_parked();
        this.update(cx, start);
        cx.run_until_parked();
        this.update(cx, |this, cx| {
            assert_eq!(over(this), (2, 3, Vec::new()));
            assert_eq!(this.got, [1, 2]);
            this.stop_at = None;
            // It only finds the others now.
            look(this, cx);
        });
        cx.run_until_parked();
        this.update(cx, start);
        cx.run_until_parked();
        this.read_with(cx, |this, _| {
            assert_eq!(over(this), (3, 0, Vec::new()));
            assert_eq!(this.got, [1, 2, 3, 4, 5]);
        });
    }

    #[gpui::test]
    async fn knows_how_far_the_whole_is(cx: &mut TestAppContext) {
        let this = cx.new(|_| MadeUp::default());
        let job = this.update(cx, |_, cx| Job::new("", Counts::Bytes, cx));
        let item = |bytes| Item {
            what: 0,
            name: "".into(),
            bytes,
        };
        let _ = job.reporter().report(20, Some(40));
        let mut run = Run {
            job,
            items: vec![item(Some(60)), item(Some(40))],
            over: 1,
            failed: Vec::new(),
        };
        assert_eq!(run.so_far(), (0.8, Some(80)));
        run.items[0].bytes = None;
        assert_eq!(run.so_far(), (0.75, None));
    }
}
