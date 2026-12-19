// SPDX-License-Identifier: GPL-3.0-only

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use nix::pty::openpty;
use omarchy_turzx::Error;
use omarchy_turzx::image::{Rgb, RgbImage};
use omarchy_turzx::transport::{Hello, Link, ReadOutcome, RevA, SerialLink, SimulatedLink};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct RecordedLink {
    inner: SimulatedLink,
    writes: Vec<Vec<u8>>,
}

impl Link for RecordedLink {
    fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        self.writes.push(bytes.to_vec());
        self.inner.write_all(bytes, deadline)
    }

    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        first_byte: Instant,
        deadline: Instant,
    ) -> Result<ReadOutcome, Error> {
        self.inner.read_exact(bytes, first_byte, deadline)
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        self.inner.flush_input()
    }

    fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
        self.inner.drain(deadline)
    }
}

#[test]
fn control_commands_match_the_pinned_rev_a_bytes() -> TestResult {
    let mut link = SimulatedLink::new([1; 6], 1);
    {
        let mut rev = RevA::new(&mut link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::UsbMonitor35);
        rev.screen_on()?;
        rev.screen_off()?;
        rev.brightness(0)?;
        rev.brightness(50)?;
        rev.brightness(100)?;
    }
    assert_eq!(
        link.written,
        [
            [69, 69, 69, 69, 69, 69],
            [0, 0, 0, 0, 0, 109],
            [0, 0, 0, 0, 0, 108],
            [63, 192, 0, 0, 0, 110],
            [31, 192, 0, 0, 0, 110],
            [0, 0, 0, 0, 0, 110],
        ]
        .concat()
    );
    Ok(())
}

#[test]
fn asymmetric_pixels_have_a_separate_header_and_short_final_block() -> TestResult {
    let mut image = RgbImage::new(3, 5, Rgb::BLACK)?;
    image.set_pixel(0, 0, Rgb::new(255, 0, 0));
    image.set_pixel(2, 0, Rgb::new(0, 255, 0));
    image.set_pixel(0, 4, Rgb::new(0, 0, 255));
    image.set_pixel(2, 4, Rgb::WHITE);
    image.set_pixel(1, 2, Rgb::new(171, 205, 239));
    let mut link = RecordedLink {
        inner: SimulatedLink::new([], 1),
        writes: Vec::new(),
    };
    RevA::new(&mut link, 3, 5).frame(&image)?;
    assert_eq!(
        link.writes,
        [
            vec![0, 0, 0, 8, 4, 197],
            vec![
                0, 248, 0, 0, 224, 7, 0, 0, 0, 0, 0, 0, 0, 0, 125, 174, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            vec![31, 0, 0, 0, 255, 255],
        ]
    );
    assert_eq!(link.inner.written, link.writes.concat());
    Ok(())
}

fn fd_path(fd: &OwnedFd) -> std::io::Result<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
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
fn two_successful_runs_reuse_the_port() -> TestResult {
    let pty = openpty(None, None)?;
    let master = File::from(pty.master);
    let path = fd_path(&pty.slave)?;
    let expected = nix::sys::stat::stat(&path)?.st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned()?;

    for _ in 0..2 {
        let link = SerialLink::open_verified(&path, expected)?;
        let reply = responder(master.try_clone()?, [0x01; 6]);
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::UsbMonitor35);
        reply.join().map_err(|_| "HELLO responder panicked")??;
    }

    drop(keep);
    Ok(())
}

#[test]
fn drop_clears_exclusive_mode_with_a_lingering_descriptor() -> TestResult {
    let pty = openpty(None, None)?;
    let path = fd_path(&pty.slave)?;
    let expected = nix::sys::stat::stat(&path)?.st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned()?;

    let link = SerialLink::open_verified(&path, expected)?;
    drop(link);

    let reopened = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)?;
    drop(reopened);
    drop(keep);
    Ok(())
}

#[test]
fn hello_error_releases_the_port() -> TestResult {
    let pty = openpty(None, None)?;
    let master = File::from(pty.master);
    let path = fd_path(&pty.slave)?;
    let expected = nix::sys::stat::stat(&path)?.st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned()?;

    let link = SerialLink::open_verified(&path, expected)?;
    let reply = responder(master.try_clone()?, [0x02; 6]);
    let mut rev = RevA::new(link, 320, 480);
    assert!(rev.hello(true).is_err());
    drop(rev);
    reply.join().map_err(|_| "HELLO responder panicked")??;

    let reopened = SerialLink::open_verified(&path, expected)?;
    drop(reopened);
    drop(keep);
    Ok(())
}

#[test]
fn hello_timeout_releases_the_port() -> TestResult {
    let pty = openpty(None, None)?;
    let _master = File::from(pty.master);
    let path = fd_path(&pty.slave)?;
    let expected = nix::sys::stat::stat(&path)?.st_rdev;
    let keep = pty.slave.as_fd().try_clone_to_owned()?;

    let link = SerialLink::open_verified(&path, expected)?;
    let mut rev = RevA::new(link, 320, 480);
    let started = Instant::now();
    assert!(rev.hello(false).is_err());
    assert!(started.elapsed() >= Duration::from_millis(900));
    drop(rev);

    let reopened = SerialLink::open_verified(&path, expected)?;
    drop(reopened);
    drop(keep);
    Ok(())
}
