// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;
use std::time::Duration;

use omarchy_turzx::controller::Controller;
use omarchy_turzx::device::Device;

fn target(number: u8) -> Device {
    Device {
        tty: PathBuf::from(format!("/dev/ttyACM{number}")),
        serial: "USB35INCHIPSV2".into(),
        product: "UsbMonitor".into(),
        interface: "00".into(),
        driver: "cdc_acm".into(),
        rdev: u64::from(number),
    }
}

#[test]
fn no_sampling_without_a_device_and_confirmed_active_awake_session() {
    let mut state = Controller::default();
    assert!(!state.can_detect());
    state.session(true);
    assert!(!state.can_detect());
    state.sleep(false);
    assert!(state.can_detect());
    assert!(!state.can_sample());
    state.device(Some(target(0)));
    assert!(!state.can_sample());
    state.connected(state.generation());
    assert!(state.can_sample());
    state.device(None);
    assert!(!state.can_sample());
    assert_eq!(state.retry_at(), None);
}

#[test]
fn reconnect_session_switch_and_resume_discard_every_old_generation() {
    let mut state = Controller::default();
    state.session(true);
    state.sleep(false);
    state.device(Some(target(0)));
    let initial = state.generation();
    state.connected(initial);
    for number in [1, 2] {
        state.device(None);
        state.device(Some(target(number)));
        assert!(!state.can_sample());
        state.connected(initial);
        assert!(!state.can_sample());
        state.connected(state.generation());
        assert!(state.can_sample());
    }
    for number in [2, 3] {
        let old = state.generation();
        state.sleep(true);
        assert!(!state.can_detect());
        assert!(!state.can_sample());
        state.sleep(false);
        state.device(Some(target(number)));
        state.connected(old);
        assert!(!state.can_sample());
        state.connected(state.generation());
        assert!(state.can_sample());
    }
    state.session(false);
    assert!(!state.can_detect());
    assert!(!state.can_sample());
    state.session(true);
    state.device(Some(target(3)));
    assert!(!state.can_sample());
    state.connected(state.generation());
    assert!(state.can_sample());
}

#[test]
fn retries_are_bounded_and_permission_or_incompatibility_wait_for_an_event() {
    let mut state = Controller::default();
    state.session(true);
    state.sleep(false);
    let mut now = Duration::ZERO;
    for delay in [1, 2, 4, 8, 8] {
        state.device(Some(target(0)));
        let generation = state.generation();
        state.failed(generation, true, now);
        assert!(!state.can_sample());
        now += Duration::from_secs(delay);
        assert_eq!(state.retry_at(), Some(now));
    }
    state.device(Some(target(0)));
    state.failed(state.generation(), false, now);
    assert_eq!(state.retry_at(), None);
    state.device(Some(target(0)));
    state.connected(state.generation());
    state.completed(state.generation());
    state.failed(state.generation(), true, now);
    assert_eq!(state.retry_at(), Some(now + Duration::from_secs(1)));
}

#[test]
fn a_hello_success_does_not_reset_retry_backoff_until_a_complete_frame() {
    let mut state = Controller::default();
    state.session(true);
    state.sleep(false);
    let mut now = Duration::ZERO;
    for seconds in [1, 2, 4, 8] {
        state.device(Some(target(0)));
        let generation = state.generation();
        state.connected(generation);
        state.failed(generation, true, now);
        now += Duration::from_secs(seconds);
        assert_eq!(state.retry_at(), Some(now));
    }
    state.device(Some(target(0)));
    state.connected(state.generation());
    state.completed(state.generation());
    state.failed(state.generation(), true, now);
    assert_eq!(state.retry_at(), Some(now + Duration::from_secs(1)));
}

#[test]
fn a_removed_target_reused_with_the_same_name_requires_a_new_full_connection() {
    let mut state = Controller::default();
    state.session(true);
    state.sleep(false);
    state.device(Some(target(0)));
    let original = state.generation();
    state.connected(original);
    state.removed(&PathBuf::from("/dev/ttyACM1"));
    assert_eq!(state.generation(), original);
    assert!(state.can_sample());
    state.removed(&PathBuf::from("/dev/ttyACM0"));
    state.device(Some(target(0)));
    assert_ne!(state.generation(), original);
    assert!(!state.can_sample());
    state.connected(original);
    assert!(!state.can_sample());
    state.connected(state.generation());
    assert!(state.can_sample());
}

#[test]
fn a_resume_without_a_suspend_signal_still_discards_the_old_connection() {
    let mut state = Controller::default();
    state.session(true);
    state.sleep(false);
    state.device(Some(target(0)));
    let original = state.generation();
    state.connected(original);
    state.sleep(false);
    state.device(Some(target(0)));
    assert_ne!(state.generation(), original);
    assert!(!state.can_sample());
}
