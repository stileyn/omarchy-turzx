// SPDX-License-Identifier: GPL-3.0-only

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::thread;
use std::time::{Duration, Instant};

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::pty::openpty;
use omarchy_turzx::image::{Rgb, RgbImage};
use omarchy_turzx::omarchy::Rotation;
use omarchy_turzx::stream::FrameSender;
use omarchy_turzx::transport::SerialLink;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn receive(master: &mut File, size: usize) -> std::io::Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut bytes = vec![0; size];
    let mut offset = 0;
    while offset < size {
        if Instant::now() >= deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let mut fds = [PollFd::new(master.as_fd(), PollFlags::POLLIN)];
        poll(&mut fds, 50_u16)?;
        let remaining = bytes
            .get_mut(offset..)
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        match master.read(remaining) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => offset += count,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(bytes)
}

fn identify(master: &mut File) -> TestResult {
    assert_eq!(receive(master, 6)?, [69; 6]);
    master.write_all(&[1; 6])?;
    let commands = receive(master, 28)?;
    assert_eq!(commands.get(..6), Some([0, 0, 0, 0, 0, 109].as_slice()));
    assert_eq!(
        commands.get(6..17),
        Some([0, 0, 0, 0, 0, 121, 102, 1, 224, 1, 64].as_slice())
    );
    Ok(())
}

#[test]
fn an_interrupted_pty_connection_is_reidentified_and_replaced_by_a_full_newest_frame() -> TestResult
{
    let original = RgbImage::new(480, 320, Rgb::new(255, 0, 0))?;
    let newest = RgbImage::new(480, 320, Rgb::new(0, 0, 255))?;
    let pty = openpty(None, None)?;
    let mut master = File::from(pty.master);
    fcntl(&master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    let serial = SerialLink::from_file(File::from(pty.slave))?;
    let interrupted = thread::spawn(move || -> Result<(), String> {
        identify(&mut master).map_err(|error| error.to_string())?;
        let partial = receive(&mut master, 6 + 4096).map_err(|error| error.to_string())?;
        assert_eq!(partial.get(..6), Some([0, 0, 7, 125, 63, 197].as_slice()));
        Ok(())
    });
    let mut sender = FrameSender::initialize(serial, Rotation::Deg90, 50)?;
    let started = Instant::now();
    assert!(sender.send(original).is_err());
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(sender.send(newest.clone()).is_err());
    interrupted
        .join()
        .map_err(|_| "interruption peer panicked")?
        .map_err(|error| format!("interruption peer: {error}"))?;
    drop(sender);

    let reconnected = openpty(None, None)?;
    let mut master = File::from(reconnected.master);
    fcntl(&master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    let serial = SerialLink::from_file(File::from(reconnected.slave))?;
    let keep = master.try_clone()?;
    let reader = thread::spawn(move || -> Result<Vec<u8>, String> {
        identify(&mut master).map_err(|error| error.to_string())?;
        receive(&mut master, 6 + 480 * 320 * 2).map_err(|error| error.to_string())
    });
    let recovered_at = Instant::now();
    let mut sender = FrameSender::initialize(serial, Rotation::Deg90, 50)?;
    let transfer = sender.send(newest)?;
    assert!(transfer.full);
    assert_eq!(transfer.bytes, 307_206);
    assert!(recovered_at.elapsed() < Duration::from_secs(10));
    let bytes = reader
        .join()
        .map_err(|_| "reconnection peer panicked")?
        .map_err(|error| format!("reconnection peer: {error}"))?;
    assert_eq!(bytes.get(..6), Some([0, 0, 7, 125, 63, 197].as_slice()));
    assert!(
        bytes
            .get(6..)
            .ok_or("missing pixels")?
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pixel| *pixel == [31, 0])
    );
    drop(sender);
    drop(keep);
    Ok(())
}
