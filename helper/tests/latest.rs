// SPDX-License-Identifier: GPL-3.0-only

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use omarchy_turzx::latest::Latest;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_slow_consumer_gets_the_current_frame_then_only_the_latest_waiting_frame() -> TestResult {
    let pending = Arc::new(Latest::default());
    pending.replace(1);
    let (started, transmitting) = mpsc::sync_channel(1);
    let (release, unblock) = mpsc::sync_channel(1);
    let consumer = Arc::clone(&pending);
    let worker = thread::spawn(move || {
        let first = consumer.take_timeout(Duration::from_secs(1));
        let _ = started.send(());
        if unblock.recv_timeout(Duration::from_secs(2)).is_err() {
            return (first, None);
        }
        (first, consumer.take_timeout(Duration::from_secs(1)))
    });
    transmitting.recv_timeout(Duration::from_secs(1))?;
    for value in 2..=100 {
        pending.replace(value);
    }
    release.send(())?;
    assert_eq!(
        worker.join().map_err(|_| "consumer panicked")?,
        (Some(1), Some(100))
    );
    assert!(pending.take_timeout(Duration::ZERO).is_none());
    Ok(())
}

#[test]
fn clear_and_close_wake_a_waiting_consumer_without_delivering_obsolete_frames() -> TestResult {
    let pending = Arc::new(Latest::default());
    pending.replace(1);
    pending.clear();
    assert!(pending.take_timeout(Duration::ZERO).is_none());
    let consumer = Arc::clone(&pending);
    let (ready, waiting) = mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = ready.send(());
        consumer.take_timeout(Duration::from_secs(5))
    });
    waiting.recv_timeout(Duration::from_secs(1))?;
    let start = Instant::now();
    pending.close();
    assert_eq!(worker.join().map_err(|_| "consumer panicked")?, None);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(pending.is_closed());
    assert_eq!(pending.replace(2), Some(2));
    assert_eq!(pending.take_timeout(Duration::ZERO), None);
    Ok(())
}
