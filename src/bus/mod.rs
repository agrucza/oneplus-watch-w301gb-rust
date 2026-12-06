//! The bus: the one way the firmware's parts tell each other things
//! (`docs/system-design.md`, section 3).
//!
//! Three kinds of message, each with one meaning:
//!
//! - `State`: the latest value of one thing. One part writes it; any
//!   may read it, and wait to be woken when it changes. A reader always
//!   gets the newest value; values in between may be skipped.
//! - Events: something happened; every listener gets every one, in
//!   order. Not here yet: this kind is added with its first user.
//! - `Commands`: requests to the one part that owns a thing, taken one
//!   after the other.
//!
//! Telling wakes: whoever waits for a message is woken by its sending,
//! so nobody has to look again to find out.
//!
//! This module holds the kinds themselves. What is said with them
//! is declared where the firmware's vocabulary is kept; while the tree
//! is being taken apart that is `bus::shared`.

pub mod bluetooth;
pub mod shared;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::watch::{Receiver, Watch};

/// Wake the main task, which may be waiting with the processor allowed
/// to stop: something was said that it should look at.
pub fn wake_main() {
    crate::hal::wake::nudge();
}

/// The latest value of one thing, for up to `READERS` parts that wait
/// for its changes (any number may just read it).
pub struct State<T: Clone + PartialEq, const READERS: usize>(Watch<CriticalSectionRawMutex, T, READERS>);

impl<T: Clone + PartialEq, const READERS: usize> State<T, READERS> {
    /// A state that holds `start` until it is first set.
    pub const fn new(start: T) -> Self {
        Self(Watch::new_with(start))
    }

    /// Set the value. Those who wait are woken only if it differs from
    /// the one before.
    pub fn set(&self, value: T) {
        self.0.sender().send_if_modified(|held| {
            let changed = held.as_ref() != Some(&value);
            if changed {
                *held = Some(value.clone());
            }
            changed
        });
    }

    /// The value as it is now.
    pub fn get(&self) -> T {
        // There is a value from `new` on, and nothing takes it away.
        self.0.try_get().unwrap()
    }

    /// A reader that can wait for changes. `None` if `READERS` of them
    /// exist already: who waits for a state is decided when the
    /// firmware is written, so that is a mistake in the source.
    pub fn watch(&'static self) -> Option<Watcher<T, READERS>> {
        self.0.receiver().map(Watcher)
    }
}

/// One part's view of a `State`: it remembers which value that part has
/// seen.
pub struct Watcher<T: Clone + PartialEq + 'static, const READERS: usize>(Receiver<'static, CriticalSectionRawMutex, T, READERS>);

impl<T: Clone + PartialEq + 'static, const READERS: usize> Watcher<T, READERS> {
    /// Wait until the value differs from the one this reader saw last,
    /// and return it. The first call returns at once, with the value
    /// that is there.
    pub async fn changed(&mut self) -> T {
        self.0.changed().await
    }
}

/// Requests to the one part that owns a thing; room for `ROOM` that
/// have not been taken yet.
pub struct Commands<T, const ROOM: usize>(Channel<CriticalSectionRawMutex, T, ROOM>);

impl<T, const ROOM: usize> Commands<T, ROOM> {
    pub const fn new() -> Self {
        Self(Channel::new())
    }

    /// Hand a request over. False if there was no room: the owner is
    /// not taking them, and the sender decides what that means.
    pub fn send(&self, command: T) -> bool {
        self.0.try_send(command).is_ok()
    }

    /// The owner: the next request if one waits.
    pub fn take(&self) -> Option<T> {
        self.0.try_receive().ok()
    }

    /// The owner: wait until a request is there, without taking it.
    pub async fn waiting(&self) {
        self.0.ready_to_receive().await
    }
}
