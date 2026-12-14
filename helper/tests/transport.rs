#![allow(clippy::unwrap_used)]

// SPDX-License-Identifier: GPL-3.0-only

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use nix::pty::openpty;
use omarchy_turzx::transport::{Hello, RevA, SerialLink};

fn fd_path(fd: &OwnedFd) -> PathBuf {
    std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).unwrap()
}

fn responder(mut master: File, response: [u8; 6]) -> thread::JoinHandle<std::io::Result<()>> {
    thread::spawn(move || {
        let mut request = [0_u8; 6];
        master.read_exact(&mut request)?;
        assert_eq!(request, [69; 6]);
        master.write_all(&response)
    })
}

#[test]
fn two_successful_runs_reuse_the_port() {
    let pty = openpty(None, None).unwrap();
    let master = File::from(pty.master);
    let path = fd_path(&pty.slave);
    let expected = nix::sys::stat::stat(&path).unwrap().st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned().unwrap();

    for _ in 0..2 {
        let link = SerialLink::open_verified(&path, expected).unwrap();
        let reply = responder(master.try_clone().unwrap(), [0x01; 6]);
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true).unwrap(), Hello::UsbMonitor35);
        reply.join().unwrap().unwrap();
    }

    drop(keep);
}

#[test]
fn drop_clears_exclusive_mode_with_a_lingering_descriptor() {
    let pty = openpty(None, None).unwrap();
    let path = fd_path(&pty.slave);
    let expected = nix::sys::stat::stat(&path).unwrap().st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned().unwrap();

    let link = SerialLink::open_verified(&path, expected).unwrap();
    drop(link);

    let reopened = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    drop(reopened);
    drop(keep);
}

#[test]
fn hello_error_releases_the_port() {
    let pty = openpty(None, None).unwrap();
    let master = File::from(pty.master);
    let path = fd_path(&pty.slave);
    let expected = nix::sys::stat::stat(&path).unwrap().st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned().unwrap();

    let link = SerialLink::open_verified(&path, expected).unwrap();
    let reply = responder(master.try_clone().unwrap(), [0x02; 6]);
    let mut rev = RevA::new(link, 320, 480);
    assert!(rev.hello(true).is_err());
    drop(rev);
    reply.join().unwrap().unwrap();

    let reopened = SerialLink::open_verified(&path, expected).unwrap();
    drop(reopened);
    drop(keep);
}

#[test]
fn hello_timeout_releases_the_port() {
    let pty = openpty(None, None).unwrap();
    let _master = File::from(pty.master);
    let path = fd_path(&pty.slave);
    let expected = nix::sys::stat::stat(&path).unwrap().st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned().unwrap();

    let link = SerialLink::open_verified(&path, expected).unwrap();
    let mut rev = RevA::new(link, 320, 480);
    let started = Instant::now();
    assert!(rev.hello(false).is_err());
    assert!(started.elapsed() >= Duration::from_millis(900));
    drop(rev);

    let reopened = SerialLink::open_verified(&path, expected).unwrap();
    drop(reopened);
    drop(keep);
}
