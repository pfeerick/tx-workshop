// SPDX-License-Identifier: GPL-3.0-or-later

//! Work in the background that a person can follow and cancel.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Task, div};
use gpui_component::{Disableable, Sizable, button::Button, h_flex, spinner::Spinner};

const REFRESH: Duration = Duration::from_millis(200);

/// What a [`Job`] counts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Counts {
    Bytes,
    Files,
}

#[derive(Default)]
struct State {
    is_cancelled: AtomicBool,
    done: AtomicU64,
    /// 0 if it isn't known.
    total: AtomicU64,
}

/// For the thread that does the work.
#[derive(Clone)]
pub struct Reporter(Arc<State>);

impl Reporter {
    /// Says how far the work is, and whether it should stop.
    pub fn report(&self, done: u64, total: Option<u64>) -> ControlFlow<()> {
        self.0.done.store(done, Ordering::Relaxed);
        self.0.total.store(total.unwrap_or(0), Ordering::Relaxed);
        match self.0.is_cancelled.load(Ordering::Relaxed) {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        }
    }
}

/// Dropping it cancels the work.
pub struct Job {
    what: SharedString,
    counts: Counts,
    state: Arc<State>,
    _refresh: Task<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Job {
    /// Draws `T` again and again until the job is dropped.
    pub fn new<T: 'static>(
        what: impl Into<SharedString>,
        counts: Counts,
        cx: &mut Context<T>,
    ) -> Job {
        Job {
            what: what.into(),
            counts,
            state: Arc::default(),
            _refresh: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(REFRESH).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        }
    }

    pub fn reporter(&self) -> Reporter {
        Reporter(self.state.clone())
    }

    pub fn cancel(&self) {
        self.state.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// What is done, and the total or 0.
    pub fn so_far(&self) -> (u64, u64) {
        let State { done, total, .. } = &*self.state;
        (done.load(Ordering::Relaxed), total.load(Ordering::Relaxed))
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.is_cancelled.load(Ordering::Relaxed)
    }

    fn text(&self) -> String {
        if self.is_cancelled() {
            // A download only notices when the server answers.
            return "Cancelling. This can take half a minute…".into();
        }
        let (done, total) = self.so_far();
        let how_far = match (self.counts, done, total) {
            (_, 0, _) => String::new(),
            (Counts::Bytes, _, 0) => format!(" {}", megabytes(done)),
            (Counts::Bytes, _, _) => format!(" {} of {}", megabytes(done), megabytes(total)),
            (Counts::Files, _, 0) => format!(" {done} files"),
            (Counts::Files, _, _) => format!(" {done} of {total} files"),
        };
        format!("{}…{how_far}", self.what)
    }

    /// A line that says how far it is, with a button to cancel it.
    pub fn line<T: 'static>(&self, cancel: fn(&mut T), cx: &mut Context<T>) -> AnyElement {
        h_flex()
            .gap_3()
            .child(Spinner::new().small())
            .child(div().flex_1().min_w_0().child(self.text()))
            .child(
                Button::new("cancel-job")
                    .small()
                    .outline()
                    .label("Cancel")
                    .disabled(self.is_cancelled())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cancel(this);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

pub fn megabytes(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    match bytes {
        0..100_000 => format!("{} KB", bytes.div_ceil(1000)),
        100_000..10_000_000 => format!("{megabytes:.1} MB"),
        10_000_000..1_000_000_000 => format!("{megabytes:.0} MB"),
        _ => format!("{:.1} GB", megabytes / 1000.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        let sizes = [0, 1, 420_000, 51_234_567, 3_140_000_000].map(megabytes);
        assert_eq!(sizes, ["0 KB", "1 KB", "0.4 MB", "51 MB", "3.1 GB"]);
    }
}
