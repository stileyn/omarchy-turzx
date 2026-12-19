// SPDX-License-Identifier: GPL-3.0-only

use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use dbus::blocking::Connection;
use dbus::blocking::stdintf::org_freedesktop_dbus::{Properties, PropertiesPropertiesChanged};
use dbus::message::MatchRule;
use nix::poll::{PollFd, PollFlags, poll};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};

use crate::error::Error;

#[derive(Clone, Debug)]
pub enum Event {
    Recheck,
    Usb {
        action: udev::EventType,
        tty: PathBuf,
    },
    Session(bool),
    Sleep(bool),
    Stop,
    Failure(String),
    TransferFailed {
        generation: u64,
        message: String,
        retry: bool,
    },
    Connected(u64),
    Completed(u64),
}

pub struct Watchers {
    stop: Arc<AtomicBool>,
    signals: Handle,
    threads: Vec<JoinHandle<()>>,
}

impl Watchers {
    pub fn start(session: String, sender: SyncSender<Event>) -> Result<Self, Error> {
        let stop = Arc::new(AtomicBool::new(false));
        let mut signals = Signals::new([SIGINT, SIGTERM])
            .map_err(|error| Error::new(format!("cannot subscribe to termination: {error}")))?;
        let handle = signals.handle();
        let signal_sender = sender.clone();
        let signal_stop = Arc::clone(&stop);
        let signals_thread = thread::spawn(move || {
            if signals.forever().next().is_some() {
                let _ = publish(&signal_sender, Event::Stop, &signal_stop);
                signal_stop.store(true, Ordering::Release);
            }
        });
        let usb_stop = Arc::clone(&stop);
        let usb_sender = sender.clone();
        let usb = thread::spawn(move || {
            if let Err(error) = usb_events(&usb_stop, &usb_sender) {
                let _ = publish(&usb_sender, Event::Failure(error.to_string()), &usb_stop);
            }
        });
        let logind_stop = Arc::clone(&stop);
        let logind = thread::spawn(move || {
            if let Err(error) = logind_events(&session, &logind_stop, &sender) {
                let _ = publish(&sender, Event::Failure(error.to_string()), &logind_stop);
            }
        });
        Ok(Self {
            stop,
            signals: handle,
            threads: vec![signals_thread, usb, logind],
        })
    }
}

impl Drop for Watchers {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.signals.close();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn usb_events(stop: &AtomicBool, sender: &SyncSender<Event>) -> Result<(), Error> {
    let socket = udev::MonitorBuilder::new()
        .and_then(|builder| builder.match_subsystem("tty"))
        .and_then(udev::MonitorBuilder::listen)
        .map_err(|error| Error::new(format!("cannot subscribe to USB events: {error}")))?;
    publish(sender, Event::Recheck, stop)?;
    while !stop.load(Ordering::Acquire) {
        let mut fds = [PollFd::new(socket.as_fd(), PollFlags::POLLIN)];
        match poll(&mut fds, 500_u16) {
            Ok(_) => {}
            Err(nix::errno::Errno::EINTR) => continue,
            Err(error) => return Err(Error::new(format!("USB event poll failed: {error}"))),
        }
        for event in socket.iter() {
            let tty = event.devnode().map_or_else(
                || PathBuf::from("/dev").join(event.sysname()),
                PathBuf::from,
            );
            publish(
                sender,
                Event::Usb {
                    action: event.event_type(),
                    tty,
                },
                stop,
            )?;
        }
    }
    Ok(())
}

fn logind_events(
    session: &str,
    stop: &Arc<AtomicBool>,
    sender: &SyncSender<Event>,
) -> Result<(), Error> {
    let connection = Connection::new_system().map_err(|error| dbus_error(&error))?;
    let manager = connection.with_proxy(
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        Duration::from_secs(2),
    );
    let (path,): (dbus::Path<'static>,) = manager
        .method_call("org.freedesktop.login1.Manager", "GetSession", (session,))
        .map_err(|error| dbus_error(&error))?;
    let session_sender = sender.clone();
    let session_stop = Arc::clone(stop);
    let session_path = path.clone();
    connection
        .add_match(
            MatchRule::new_signal("org.freedesktop.DBus.Properties", "PropertiesChanged")
                .with_sender("org.freedesktop.login1")
                .with_path(path.clone()),
            move |changed: PropertiesPropertiesChanged, conn, _| {
                if changed.interface_name == "org.freedesktop.login1.Session"
                    && (changed.changed_properties.contains_key("Active")
                        || changed
                            .invalidated_properties
                            .iter()
                            .any(|name| name == "Active"))
                {
                    let proxy = conn.with_proxy(
                        "org.freedesktop.login1",
                        session_path.clone(),
                        Duration::from_secs(2),
                    );
                    let active = proxy
                        .get::<bool>("org.freedesktop.login1.Session", "Active")
                        .unwrap_or(false);
                    let _ = publish(&session_sender, Event::Session(active), &session_stop);
                }
                true
            },
        )
        .map_err(|error| dbus_error(&error))?;
    let sleep_sender = sender.clone();
    let sleep_stop = Arc::clone(stop);
    connection
        .add_match(
            MatchRule::new_signal("org.freedesktop.login1.Manager", "PrepareForSleep")
                .with_sender("org.freedesktop.login1")
                .with_path("/org/freedesktop/login1"),
            move |(sleeping,): (bool,), _, _| {
                let _ = publish(&sleep_sender, Event::Sleep(sleeping), &sleep_stop);
                true
            },
        )
        .map_err(|error| dbus_error(&error))?;
    let removed_sender = sender.clone();
    let removed_stop = Arc::clone(stop);
    let selected = session.to_owned();
    connection
        .add_match(
            MatchRule::new_signal("org.freedesktop.login1.Manager", "SessionRemoved")
                .with_sender("org.freedesktop.login1")
                .with_path("/org/freedesktop/login1"),
            move |(id, _): (String, dbus::Path<'static>), _, _| {
                if id == selected {
                    let _ = publish(&removed_sender, Event::Session(false), &removed_stop);
                }
                true
            },
        )
        .map_err(|error| dbus_error(&error))?;
    let proxy = connection.with_proxy("org.freedesktop.login1", path, Duration::from_secs(2));
    let active = proxy
        .get::<bool>("org.freedesktop.login1.Session", "Active")
        .map_err(|error| dbus_error(&error))?;
    let sleeping = manager
        .get::<bool>("org.freedesktop.login1.Manager", "PreparingForSleep")
        .map_err(|error| dbus_error(&error))?;
    publish(sender, Event::Sleep(sleeping), stop)
        .map_err(|_| Error::new("event receiver stopped"))?;
    publish(sender, Event::Session(active), stop)
        .map_err(|_| Error::new("event receiver stopped"))?;
    while !stop.load(Ordering::Acquire) {
        connection
            .process(Duration::from_millis(500))
            .map_err(|error| dbus_error(&error))?;
    }
    Ok(())
}

fn dbus_error(error: &dbus::Error) -> Error {
    Error::new(format!("logind event subscription failed: {error}"))
}

fn publish(sender: &SyncSender<Event>, mut event: Event, stop: &AtomicBool) -> Result<(), Error> {
    while !stop.load(Ordering::Acquire) {
        match sender.try_send(event) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Full(pending)) => event = pending,
            Err(TrySendError::Disconnected(_)) => return Err(Error::new("event receiver stopped")),
        }
        thread::sleep(Duration::from_millis(5));
    }
    Err(Error::new("event sources stopped"))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;

    #[test]
    fn shutdown_unblocks_a_full_event_queue_before_joining_sources()
    -> Result<(), Box<dyn std::error::Error>> {
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.send(Event::Recheck)?;
        let (ready, waiting) = mpsc::sync_channel(1);
        let source_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            let _ = ready.send(());
            let _ = publish(&sender, Event::Session(false), &source_stop);
        });
        waiting.recv_timeout(Duration::from_secs(1))?;
        let signals = Signals::new([SIGTERM])?;
        let watchers = Watchers {
            stop,
            signals: signals.handle(),
            threads: vec![worker],
        };
        let started = Instant::now();
        drop(watchers);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(1))?,
            Event::Recheck
        ));
        Ok(())
    }
}
