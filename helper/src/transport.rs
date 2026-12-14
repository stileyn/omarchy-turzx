// SPDX-License-Identifier: GPL-3.0-only

//! Revision A CDC serial transport and control-frame commands.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use nix::fcntl::{FcntlArg, Flock, FlockArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::termios::{
    BaudRate, ControlFlags, InputFlags, LocalFlags, OutputFlags, SetArg, SpecialCharacterIndices,
    cfmakeraw, cfsetispeed, cfsetospeed, tcgetattr, tcsetattr,
};

use crate::error::Error;
use crate::image::RgbImage;

const COMMAND_HELLO: u8 = 69;
const COMMAND_SCREEN_OFF: u8 = 108;
const COMMAND_SCREEN_ON: u8 = 109;
const COMMAND_BRIGHTNESS: u8 = 110;
const COMMAND_ORIENTATION: u8 = 121;
const COMMAND_BITMAP: u8 = 197;
const READ_TIMEOUT: Duration = Duration::from_secs(1);
const WRITE_TIMEOUT: Duration = Duration::from_secs(6);

/// A byte link used by the protocol; tests provide an in-memory implementation.
pub trait Link {
    /// Writes all bytes, completing short writes or failing at the deadline.
    ///
    /// # Errors
    ///
    /// Returns an error on an I/O failure or timeout.
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Error>;

    /// Reads exactly the buffer length or reports a timeout.
    ///
    /// # Errors
    ///
    /// Returns an error on an I/O failure.
    fn read_exact(&mut self, bytes: &mut [u8]) -> Result<ReadOutcome, Error>;

    /// Discards pending input.
    ///
    /// # Errors
    ///
    /// Returns an error when the link cannot flush.
    fn flush_input(&mut self) -> Result<(), Error>;

    /// Waits until the output queue has been transmitted.
    ///
    /// # Errors
    ///
    /// Returns an error when draining fails.
    fn drain(&mut self) -> Result<(), Error>;
}

impl<T: Link + ?Sized> Link for &mut T {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Error> {
        (**self).write_all(bytes)
    }

    fn read_exact(&mut self, bytes: &mut [u8]) -> Result<ReadOutcome, Error> {
        (**self).read_exact(bytes)
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        (**self).flush_input()
    }

    fn drain(&mut self) -> Result<(), Error> {
        (**self).drain()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    Complete,
    Short,
    Timeout,
}

/// HELLO result for the selected panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hello {
    UsbMonitor35,
    TuringSilence,
}

/// A serial tty configured for Rev A.
pub struct SerialLink {
    locked: Flock<File>,
}

impl SerialLink {
    /// Opens a tty exclusively with 115200 8N1 and RTS/CTS.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is busy, cannot be opened, or terminal
    /// settings cannot be applied.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(
                OFlag::O_NOCTTY.bits() | OFlag::O_CLOEXEC.bits() | OFlag::O_NONBLOCK.bits(),
            )
            .open(path)
            .map_err(|error| Error::new(format!("cannot open {}: {error}", path.display())))?;
        let locked = Flock::lock(file, FlockArg::LockExclusiveNonblock)
            .map_err(|(_, error)| Error::new(format!("serial port is busy: {error}")))?;
        configure(&locked)?;
        Ok(Self { locked })
    }

    /// Checks that an opened descriptor still has the expected tty device number.
    ///
    /// # Errors
    ///
    /// Returns an error when the descriptor is not the detected device.
    pub fn verify_rdev(&self, expected: u64) -> Result<(), Error> {
        let stat = nix::sys::stat::fstat(self.locked.as_fd())
            .map_err(|error| Error::new(format!("cannot inspect serial descriptor: {error}")))?;
        if stat.st_rdev != expected {
            return Err(Error::new(
                "serial descriptor does not match the selected TURZX",
            ));
        }
        Ok(())
    }

    /// Wraps an already-open descriptor, used by pty tests.
    ///
    /// # Errors
    ///
    /// Returns an error when terminal settings cannot be applied.
    pub fn from_file(file: File) -> Result<Self, Error> {
        fcntl(&file, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))
            .map_err(|error| Error::new(format!("cannot make serial fd nonblocking: {error}")))?;
        let locked = Flock::lock(file, FlockArg::LockExclusiveNonblock)
            .map_err(|(_, error)| Error::new(format!("serial port is busy: {error}")))?;
        configure(&locked)?;
        Ok(Self { locked })
    }
}

impl Link for SerialLink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let deadline = Instant::now() + WRITE_TIMEOUT;
        let mut offset = 0;
        while offset < bytes.len() {
            let Some(remaining) = bytes.get(offset..) else {
                return Err(Error::new("serial write offset is invalid"));
            };
            match self.locked.write(remaining) {
                Ok(0) => return Err(Error::new("serial write made no progress")),
                Ok(count) => offset += count,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    wait_fd(self.locked.as_fd(), PollFlags::POLLOUT, deadline)?;
                }
                Err(error) => return Err(Error::new(format!("serial write failed: {error}"))),
            }
            if Instant::now() >= deadline {
                return Err(Error::new("serial write timed out"));
            }
        }
        Ok(())
    }

    fn read_exact(&mut self, bytes: &mut [u8]) -> Result<ReadOutcome, Error> {
        let deadline = Instant::now() + READ_TIMEOUT;
        let mut offset = 0;
        while offset < bytes.len() {
            let Some(remaining) = bytes.get_mut(offset..) else {
                return Err(Error::new("serial read offset is invalid"));
            };
            match self.locked.read(remaining) {
                Ok(0) => {
                    return if offset == 0 {
                        Ok(ReadOutcome::Timeout)
                    } else {
                        Ok(ReadOutcome::Short)
                    };
                }
                Ok(count) => offset += count,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Ok(ReadOutcome::Timeout);
                    };
                    let timeout =
                        u16::try_from(remaining.as_millis().max(1).min(u128::from(u16::MAX)))
                            .unwrap_or(u16::MAX);
                    let mut fds = [PollFd::new(self.locked.as_fd(), PollFlags::POLLIN)];
                    poll(&mut fds, timeout)
                        .map_err(|error| Error::new(format!("poll failed: {error}")))?;
                    if fds[0].revents().is_none() {
                        return if offset == 0 {
                            Ok(ReadOutcome::Timeout)
                        } else {
                            Ok(ReadOutcome::Short)
                        };
                    }
                }
                Err(error) => return Err(Error::new(format!("serial read failed: {error}"))),
            }
        }
        Ok(ReadOutcome::Complete)
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        nix::sys::termios::tcflush(self.locked.as_fd(), nix::sys::termios::FlushArg::TCIFLUSH)
            .map_err(|error| Error::new(format!("cannot flush serial input: {error}")))
    }

    fn drain(&mut self) -> Result<(), Error> {
        nix::sys::termios::tcdrain(self.locked.as_fd())
            .map_err(|error| Error::new(format!("cannot drain serial output: {error}")))
    }
}

fn wait_fd(
    fd: std::os::fd::BorrowedFd<'_>,
    events: PollFlags,
    deadline: Instant,
) -> Result<(), Error> {
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return Err(Error::new("serial write timed out"));
    };
    let timeout =
        u16::try_from(remaining.as_millis().max(1).min(u128::from(u16::MAX))).unwrap_or(u16::MAX);
    let mut fds = [PollFd::new(fd, events)];
    poll(&mut fds, timeout).map_err(|error| Error::new(format!("poll failed: {error}")))?;
    if fds[0].revents().is_none() {
        return Err(Error::new("serial write timed out"));
    }
    Ok(())
}

fn configure(file: &File) -> Result<(), Error> {
    let mut settings = tcgetattr(file.as_fd())
        .map_err(|error| Error::new(format!("cannot read serial settings: {error}")))?;
    cfmakeraw(&mut settings);
    cfsetispeed(&mut settings, BaudRate::B115200)
        .map_err(|error| Error::new(format!("cannot set serial input speed: {error}")))?;
    cfsetospeed(&mut settings, BaudRate::B115200)
        .map_err(|error| Error::new(format!("cannot set serial output speed: {error}")))?;
    settings
        .control_flags
        .insert(ControlFlags::CREAD | ControlFlags::CLOCAL | ControlFlags::CRTSCTS);
    settings
        .input_flags
        .remove(InputFlags::IXON | InputFlags::IXOFF | InputFlags::IXANY);
    settings.output_flags.remove(OutputFlags::OPOST);
    settings
        .local_flags
        .remove(LocalFlags::ECHO | LocalFlags::ECHONL | LocalFlags::ICANON | LocalFlags::ISIG);
    if let Some(value) = settings
        .control_chars
        .get_mut(SpecialCharacterIndices::VMIN as usize)
    {
        *value = 0;
    }
    if let Some(value) = settings
        .control_chars
        .get_mut(SpecialCharacterIndices::VTIME as usize)
    {
        *value = 0;
    }
    tcsetattr(file.as_fd(), SetArg::TCSANOW, &settings)
        .map_err(|error| Error::new(format!("cannot apply serial settings: {error}")))
}

/// Revision A protocol over a byte link.
pub struct RevA<L: Link> {
    link: L,
    width: u32,
    height: u32,
}

impl<L: Link> RevA<L> {
    #[must_use]
    pub const fn new(link: L, width: u32, height: u32) -> Self {
        Self {
            link,
            width,
            height,
        }
    }

    /// Sends HELLO and identifies the panel.
    ///
    /// Silence is accepted only when the caller has already verified the exact
    /// D1 identity and passes `allow_silence`.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown, short or mismatched response, or for
    /// silence when it is not allowed.
    pub fn hello(&mut self, allow_silence: bool) -> Result<Hello, Error> {
        self.link.write_all(&[COMMAND_HELLO; 6])?;
        let mut response = [0_u8; 6];
        let outcome = self.link.read_exact(&mut response)?;
        self.link.flush_input()?;
        match outcome {
            ReadOutcome::Timeout if allow_silence => Ok(Hello::TuringSilence),
            ReadOutcome::Timeout => Err(Error::new("HELLO timed out without an exact D1 match")),
            ReadOutcome::Short => Err(Error::new("short HELLO response")),
            ReadOutcome::Complete if response == [0x01; 6] => Ok(Hello::UsbMonitor35),
            ReadOutcome::Complete if response == [0x02; 6] || response == [0x03; 6] => {
                Err(Error::new("TURZX reports a non-3.5-inch panel"))
            }
            ReadOutcome::Complete => Err(Error::new("unknown HELLO response")),
        }
    }

    /// Turns the panel on.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot be written.
    pub fn screen_on(&mut self) -> Result<(), Error> {
        self.command(COMMAND_SCREEN_ON, 0, 0, 0, 0)
    }

    /// Turns the panel off.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot be written.
    pub fn screen_off(&mut self) -> Result<(), Error> {
        self.command(COMMAND_SCREEN_OFF, 0, 0, 0, 0)
    }

    /// Sets brightness 0..=100 using the inverted display scale.
    ///
    /// # Errors
    ///
    /// Returns an error for a value outside 0..=100.
    pub fn brightness(&mut self, level: u8) -> Result<(), Error> {
        if level > 100 {
            return Err(Error::new("brightness must be between 0 and 100"));
        }
        let absolute = (25_500 - u16::from(level) * 255) / 100;
        self.command(COMMAND_BRIGHTNESS, absolute, 0, 0, 0)
    }

    /// Sends the orientation command with the panel dimensions.
    ///
    /// # Errors
    ///
    /// Returns an error when the orientation is outside 0..=3.
    pub fn orientation(&mut self, orientation: u8) -> Result<(), Error> {
        if orientation > 3 {
            return Err(Error::new("orientation must be between 0 and 3"));
        }
        let width =
            u16::try_from(self.width).map_err(|_| Error::new("panel width is too large"))?;
        let height =
            u16::try_from(self.height).map_err(|_| Error::new("panel height is too large"))?;
        let mut buffer = [0_u8; 16];
        buffer[5] = COMMAND_ORIENTATION;
        buffer[6] = orientation + 100;
        buffer[7] = u8::try_from(width >> 8).unwrap_or(0);
        buffer[8] = u8::try_from(width & 0xFF).unwrap_or(0);
        buffer[9] = u8::try_from(height >> 8).unwrap_or(0);
        buffer[10] = u8::try_from(height & 0xFF).unwrap_or(0);
        self.link.write_all(&buffer)
    }

    /// Sends one full RGB565 frame and waits for all writes to complete.
    ///
    /// # Errors
    ///
    /// Returns an error when the image does not match the panel size or a write
    /// fails.
    pub fn frame(&mut self, image: &RgbImage) -> Result<(), Error> {
        if image.width() != self.width || image.height() != self.height {
            return Err(Error::new("control image does not match panel dimensions"));
        }
        let x1 =
            u16::try_from(self.width - 1).map_err(|_| Error::new("panel width is too large"))?;
        let y1 =
            u16::try_from(self.height - 1).map_err(|_| Error::new("panel height is too large"))?;
        let deadline = Instant::now() + WRITE_TIMEOUT;
        self.command(COMMAND_BITMAP, 0, 0, x1, y1)?;
        let payload = crate::preview::encode_rgb565(image);
        let chunk_size = usize::try_from(self.width)
            .ok()
            .and_then(|width| width.checked_mul(8))
            .unwrap_or(0);
        if chunk_size == 0 {
            return Err(Error::new("panel width is invalid"));
        }
        for chunk in payload.chunks(chunk_size) {
            if Instant::now() >= deadline {
                return Err(Error::new("full frame write timed out"));
            }
            self.link.write_all(chunk)?;
        }
        self.link.drain()?;
        if Instant::now() >= deadline {
            return Err(Error::new("full frame write timed out"));
        }
        Ok(())
    }

    fn command(&mut self, command: u8, x: u16, y: u16, ex: u16, ey: u16) -> Result<(), Error> {
        let buffer = [
            u8::try_from((x >> 2) & 0xFF).unwrap_or(0),
            u8::try_from((((x & 3) << 6) + (y >> 4)) & 0xFF).unwrap_or(0),
            u8::try_from((((y & 15) << 4) + (ex >> 6)) & 0xFF).unwrap_or(0),
            u8::try_from((((ex & 63) << 2) + (ey >> 8)) & 0xFF).unwrap_or(0),
            u8::try_from(ey & 0xFF).unwrap_or(0),
            command,
        ];
        self.link.write_all(&buffer)
    }
}

/// In-memory link used by protocol tests.
pub struct SimulatedLink {
    pub written: Vec<u8>,
    response: VecDeque<u8>,
    max_write: usize,
    timeout: bool,
    drained: bool,
}

impl SimulatedLink {
    #[must_use]
    pub fn new(response: impl IntoIterator<Item = u8>, max_write: usize) -> Self {
        Self {
            written: Vec::new(),
            response: response.into_iter().collect(),
            max_write,
            timeout: false,
            drained: false,
        }
    }

    #[must_use]
    pub const fn timeout() -> Self {
        Self {
            written: Vec::new(),
            response: VecDeque::new(),
            max_write: usize::MAX,
            timeout: true,
            drained: false,
        }
    }
}

impl Link for SimulatedLink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let mut offset = 0;
        while offset < bytes.len() {
            let count = (bytes.len() - offset).min(self.max_write.max(1));
            let Some(chunk) = bytes.get(offset..offset + count) else {
                return Err(Error::new("simulated short write failed"));
            };
            self.written.extend_from_slice(chunk);
            offset += count;
        }
        Ok(())
    }

    fn read_exact(&mut self, bytes: &mut [u8]) -> Result<ReadOutcome, Error> {
        if self.timeout || self.response.is_empty() {
            return Ok(ReadOutcome::Timeout);
        }
        if self.response.len() < bytes.len() {
            return Ok(ReadOutcome::Short);
        }
        for slot in bytes {
            let Some(value) = self.response.pop_front() else {
                return Ok(ReadOutcome::Short);
            };
            *slot = value;
        }
        Ok(ReadOutcome::Complete)
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn drain(&mut self) -> Result<(), Error> {
        self.drained = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_accepts_only_the_3_5_response_or_silence() -> Result<(), Box<dyn std::error::Error>> {
        let link = SimulatedLink::new([0x01; 6], usize::MAX);
        assert_eq!(RevA::new(link, 320, 480).hello(true)?, Hello::UsbMonitor35);
        let link = SimulatedLink::timeout();
        assert_eq!(RevA::new(link, 320, 480).hello(true)?, Hello::TuringSilence);
        let link = SimulatedLink::new([0x02; 6], usize::MAX);
        assert!(RevA::new(link, 320, 480).hello(false).is_err());
        let link = SimulatedLink::new([0x03; 6], usize::MAX);
        assert!(RevA::new(link, 320, 480).hello(false).is_err());
        let link = SimulatedLink::timeout();
        assert!(RevA::new(link, 320, 480).hello(false).is_err());
        let link = SimulatedLink::new([0x01; 5], usize::MAX);
        assert!(RevA::new(link, 320, 480).hello(false).is_err());
        Ok(())
    }

    #[test]
    fn brightness_is_inverted_and_bounded() -> Result<(), Box<dyn std::error::Error>> {
        let mut link = SimulatedLink::new([], usize::MAX);
        let mut rev = RevA::new(&mut link, 320, 480);
        rev.brightness(0)?;
        rev.brightness(50)?;
        rev.brightness(100)?;
        assert!(rev.brightness(101).is_err());
        assert_eq!(
            link.written.get(..6),
            Some(&[63, 192, 0, 0, 0, COMMAND_BRIGHTNESS][..])
        );
        assert_eq!(
            link.written.get(6..12),
            Some(&[31, 192, 0, 0, 0, COMMAND_BRIGHTNESS][..])
        );
        assert_eq!(
            link.written.get(12..18),
            Some(&[0, 0, 0, 0, 0, COMMAND_BRIGHTNESS][..])
        );
        Ok(())
    }

    #[test]
    fn verifies_the_opened_descriptor_device_number() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::fd::AsRawFd;
        let pty = nix::pty::openpty(None, None)?;
        let slave_path = std::fs::read_link(format!("/proc/self/fd/{}", pty.slave.as_raw_fd()))?;
        let expected = nix::sys::stat::stat(&slave_path)?.st_rdev;
        let link = SerialLink::from_file(File::from(pty.slave))?;
        link.verify_rdev(expected)?;
        assert!(link.verify_rdev(expected ^ 1).is_err());
        Ok(())
    }

    #[test]
    fn rejects_a_second_open_of_the_same_port() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::fd::AsRawFd;
        let pty = nix::pty::openpty(None, None)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{}", pty.master.as_raw_fd()))?;
        let first = SerialLink::open(&path)?;
        assert!(SerialLink::open(&path).is_err());
        drop(first);
        Ok(())
    }

    #[test]
    fn pty_round_trip_reads_and_writes() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let slave = File::from(pty.slave);
        let mut link = SerialLink::from_file(slave)?;
        master.write_all(&[0x01; 6])?;
        let mut input = [0_u8; 6];
        assert_eq!(link.read_exact(&mut input)?, ReadOutcome::Complete);
        assert_eq!(input, [0x01; 6]);
        link.write_all(&[0x02; 6])?;
        let mut output = [0_u8; 6];
        master.read_exact(&mut output)?;
        assert_eq!(output, [0x02; 6]);
        Ok(())
    }

    #[test]
    fn frame_is_header_then_rgb565_chunks() -> Result<(), Box<dyn std::error::Error>> {
        let image = RgbImage::new(320, 480, crate::image::Rgb::WHITE)?;
        let mut link = SimulatedLink::new([], 7);
        {
            let mut rev = RevA::new(&mut link, 320, 480);
            rev.frame(&image)?;
        }
        assert_eq!(
            link.written.get(..6),
            Some(&[0, 0, 4, 0xFD, 0xDF, COMMAND_BITMAP][..])
        );
        assert_eq!(link.written.len(), 6 + 320 * 480 * 2);
        assert!(link.drained);
        Ok(())
    }
}
