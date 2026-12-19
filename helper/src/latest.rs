// SPDX-License-Identifier: GPL-3.0-only

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

struct State<T> {
    value: Option<T>,
    revision: u64,
    closed: bool,
}

pub struct Latest<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                value: None,
                revision: 0,
                closed: false,
            }),
            changed: Condvar::new(),
        }
    }
}

impl<T> Latest<T> {
    pub fn replace(&self, value: T) -> Option<T> {
        let mut state = self.lock();
        if state.closed {
            return Some(value);
        }
        let previous = state.value.replace(value);
        state.revision = state.revision.wrapping_add(1);
        drop(state);
        self.changed.notify_one();
        previous
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        state.value = None;
        state.revision = state.revision.wrapping_add(1);
        drop(state);
        self.changed.notify_all();
    }

    pub fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.value = None;
        drop(state);
        self.changed.notify_all();
    }

    pub fn take_timeout(&self, timeout: Duration) -> Option<T> {
        let (mut state, _) = {
            let initial = self.lock();
            let revision = initial.revision;
            self.changed
                .wait_timeout_while(initial, timeout, |state| {
                    state.value.is_none() && !state.closed && state.revision == revision
                })
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let value = state.value.take();
        drop(state);
        value
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
