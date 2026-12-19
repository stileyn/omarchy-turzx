// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;
use std::time::Duration;

use crate::device::Device;

#[derive(Default)]
pub struct Controller {
    active: Option<bool>,
    sleeping: Option<bool>,
    target: Option<Device>,
    generation: u64,
    connected: bool,
    retry_at: Option<Duration>,
    attempts: u32,
}

impl Controller {
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub const fn can_detect(&self) -> bool {
        matches!(self.active, Some(true)) && matches!(self.sleeping, Some(false))
    }

    #[must_use]
    pub const fn target(&self) -> Option<&Device> {
        self.target.as_ref()
    }

    #[must_use]
    pub const fn can_sample(&self) -> bool {
        self.connected && self.can_detect()
    }

    #[must_use]
    pub const fn retry_at(&self) -> Option<Duration> {
        self.retry_at
    }

    pub fn session(&mut self, active: bool) {
        if self.active != Some(active) {
            self.invalidate();
            self.active = Some(active);
            self.attempts = 0;
        }
    }

    pub fn sleep(&mut self, sleeping: bool) {
        if !sleeping || self.sleeping != Some(sleeping) {
            self.invalidate();
            self.sleeping = Some(sleeping);
            self.attempts = 0;
        }
    }

    pub fn device(&mut self, target: Option<Device>) {
        if self.target != target {
            self.invalidate();
            self.target = target;
        }
        self.retry_at = None;
    }

    pub fn removed(&mut self, tty: &Path) {
        if self.target.as_ref().is_some_and(|target| target.tty == tty) {
            self.invalidate();
        }
    }

    pub const fn connected(&mut self, generation: u64) {
        if generation == self.generation && self.target.is_some() && self.can_detect() {
            self.connected = true;
        }
    }

    pub const fn completed(&mut self, generation: u64) {
        if generation == self.generation {
            self.attempts = 0;
        }
    }

    pub fn failed(&mut self, generation: u64, retry: bool, now: Duration) {
        if generation != self.generation {
            return;
        }
        self.invalidate();
        if retry && self.can_detect() {
            self.retry_at =
                Some(now.saturating_add(Duration::from_secs(1_u64 << self.attempts.min(3))));
            self.attempts = self.attempts.saturating_add(1);
        }
    }

    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.target = None;
        self.connected = false;
        self.retry_at = None;
    }
}
