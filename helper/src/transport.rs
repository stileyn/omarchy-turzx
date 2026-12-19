// SPDX-License-Identifier: GPL-3.0-only

//! Revision A CDC serial transport and control-frame commands.

use std::cmp::min;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, Flock, FlockArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::termios::{
    BaudRate, ControlFlags, InputFlags, LocalFlags, OutputFlags, SetArg, SpecialCharacterIndices,
    cfmakeraw, cfsetispeed, cfsetospeed, tcgetattr, tcsetattr,
};
use nix::unistd::{read, write};
use rustix::termios::{ioctl_tiocexcl, ioctl_tiocnxcl};

use crate::error::Error;
use crate::image::{Rect, RgbImage};

const COMMAND_HELLO: u8 = 69;
const COMMAND_SCREEN_OFF: u8 = 108;
const COMMAND_SCREEN_ON: u8 = 109;
const COMMAND_BRIGHTNESS: u8 = 110;
const COMMAND_ORIENTATION: u8 = 121;
const COMMAND_BITMAP: u8 = 197;
const FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(1);
const PROGRESS_TIMEOUT: Duration = Duration::from_secs(1);
const OPERATION_TIMEOUT: Duration = Duration::from_secs(6);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);
const DRAIN_GRACE: Duration = Duration::from_millis(100);

/// A byte link used by the protocol; tests provide an in-memory implementation.
pub trait Link {
    /// Writes all bytes before the deadline, resetting the one-second
    /// no-progress limit after every successful write.
    ///
    /// # Errors
    ///
    /// Returns an error on an I/O failure, a stalled write or an expired
    /// operation deadline.
    fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error>;

    /// Reads exactly the buffer length or reports a timeout.
    ///
    /// The first byte must arrive before `first_byte`; after that, the remaining
    /// bytes must arrive before `deadline` with at most one second between
    /// successful reads.
    ///
    /// # Errors
    ///
    /// Returns an error on an I/O failure.
    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        first_byte: Instant,
        deadline: Instant,
    ) -> Result<ReadOutcome, Error>;

    /// Discards pending input.
    ///
    /// # Errors
    ///
    /// Returns an error when the link cannot flush.
    fn flush_input(&mut self) -> Result<(), Error>;

    /// Waits until the kernel output queue is empty or the deadline expires.
    ///
    /// # Errors
    ///
    /// Returns an error when draining fails or times out.
    fn drain(&mut self, deadline: Instant) -> Result<(), Error>;
}

impl<T: Link + ?Sized> Link for &mut T {
    fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        (**self).write_all(bytes, deadline)
    }

    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        first_byte: Instant,
        deadline: Instant,
    ) -> Result<ReadOutcome, Error> {
        (**self).read_exact(bytes, first_byte, deadline)
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        (**self).flush_input()
    }

    fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
        (**self).drain(deadline)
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
    locked: Arc<Flock<File>>,
}

impl SerialLink {
    /// Opens a tty exclusively with 115200 8N1 and RTS/CTS.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is busy, cannot be opened, or terminal
    /// settings cannot be applied.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::open_inner(path, None, || Ok(()))
    }

    /// Opens a tty, verifies its device number and runs `check` before
    /// applying terminal settings.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is busy, the descriptor is not the
    /// expected device, `check` fails, or terminal settings cannot be applied.
    pub fn open_checked<F>(path: &Path, expected_rdev: u64, check: F) -> Result<Self, Error>
    where
        F: FnOnce() -> Result<(), Error>,
    {
        Self::open_inner(path, Some(expected_rdev), check)
    }

    /// Opens a tty and verifies its device number before configuring it.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is busy, the descriptor is not the
    /// expected device, or terminal settings cannot be applied.
    pub fn open_verified(path: &Path, expected_rdev: u64) -> Result<Self, Error> {
        Self::open_inner(path, Some(expected_rdev), || Ok(()))
    }

    fn open_inner<F>(path: &Path, expected_rdev: Option<u64>, check: F) -> Result<Self, Error>
    where
        F: FnOnce() -> Result<(), Error>,
    {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(
                OFlag::O_NOCTTY.bits() | OFlag::O_CLOEXEC.bits() | OFlag::O_NONBLOCK.bits(),
            )
            .open(path)
            .map_err(|error| {
                Error::from_io(format!("cannot open {}: {error}", path.display()), &error)
            })?;
        let locked = Arc::new(
            Flock::lock(file, FlockArg::LockExclusiveNonblock)
                .map_err(|(_, error)| Error::new(format!("serial port is busy: {error}")))?,
        );
        if let Some(expected) = expected_rdev {
            verify_rdev(locked.as_ref(), expected)?;
        }
        ioctl_tiocexcl(locked.as_ref().as_fd())
            .map_err(|error| Error::new(format!("cannot make serial port exclusive: {error}")))?;
        if let Err(error) = check() {
            let _ = ioctl_tiocnxcl(locked.as_ref().as_fd());
            return Err(error);
        }
        if let Err(error) = configure(locked.as_ref()) {
            let _ = ioctl_tiocnxcl(locked.as_ref().as_fd());
            return Err(error);
        }
        Ok(Self { locked })
    }

    /// Checks that an opened descriptor still has the expected tty device number.
    ///
    /// # Errors
    ///
    /// Returns an error when the descriptor is not the detected device.
    pub fn verify_rdev(&self, expected: u64) -> Result<(), Error> {
        verify_rdev(self.locked.as_ref(), expected)
    }

    /// Wraps an already-open descriptor, used by pty tests.
    ///
    /// # Errors
    ///
    /// Returns an error when terminal settings cannot be applied.
    pub fn from_file(file: File) -> Result<Self, Error> {
        fcntl(&file, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))
            .map_err(|error| Error::new(format!("cannot make serial fd nonblocking: {error}")))?;
        let locked = Arc::new(
            Flock::lock(file, FlockArg::LockExclusiveNonblock)
                .map_err(|(_, error)| Error::new(format!("serial port is busy: {error}")))?,
        );
        ioctl_tiocexcl(locked.as_fd())
            .map_err(|error| Error::new(format!("cannot make serial port exclusive: {error}")))?;
        if let Err(error) = configure(&locked) {
            let _ = ioctl_tiocnxcl(locked.as_fd());
            return Err(error);
        }
        Ok(Self { locked })
    }
}

impl Drop for SerialLink {
    fn drop(&mut self) {
        let _ = ioctl_tiocnxcl(self.locked.as_ref().as_fd());
    }
}

impl Link for SerialLink {
    fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        let mut offset = 0;
        let mut last_progress = Instant::now();
        while offset < bytes.len() {
            let limit = min(deadline, last_progress + PROGRESS_TIMEOUT);
            if Instant::now() >= limit {
                return Err(if limit == deadline {
                    Error::new("serial write exceeded the operation deadline")
                } else {
                    Error::new("serial write made no progress for one second")
                });
            }
            let Some(remaining) = bytes.get(offset..) else {
                return Err(Error::new("serial write offset is invalid"));
            };
            match write(self.locked.as_ref().as_fd(), remaining) {
                Ok(0) => return Err(Error::new("serial write made no progress")),
                Ok(count) => {
                    offset += count;
                    last_progress = Instant::now();
                }
                Err(Errno::EAGAIN) => {
                    let _ = poll_until(self.locked.as_ref().as_fd(), PollFlags::POLLOUT, limit)?;
                }
                Err(error) => return Err(Error::new(format!("serial write failed: {error}"))),
            }
        }
        Ok(())
    }

    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        first_byte: Instant,
        deadline: Instant,
    ) -> Result<ReadOutcome, Error> {
        let mut offset = 0;
        let mut last_progress = Instant::now();
        loop {
            if offset >= bytes.len() {
                return Ok(ReadOutcome::Complete);
            }
            let now = Instant::now();
            if offset == 0 && now >= first_byte {
                return Ok(ReadOutcome::Timeout);
            }
            if offset > 0 && (now >= deadline || now >= last_progress + PROGRESS_TIMEOUT) {
                return Ok(ReadOutcome::Short);
            }
            let Some(remaining) = bytes.get_mut(offset..) else {
                return Err(Error::new("serial read offset is invalid"));
            };
            match read(self.locked.as_ref().as_fd(), remaining) {
                Ok(0) => {
                    return if offset == 0 {
                        Ok(ReadOutcome::Timeout)
                    } else {
                        Ok(ReadOutcome::Short)
                    };
                }
                Ok(count) => {
                    offset += count;
                    last_progress = Instant::now();
                }
                Err(Errno::EAGAIN) => {
                    let limit = if offset == 0 {
                        min(first_byte, deadline)
                    } else {
                        min(deadline, last_progress + PROGRESS_TIMEOUT)
                    };
                    let _ = poll_until(self.locked.as_ref().as_fd(), PollFlags::POLLIN, limit)?;
                }
                Err(error) => return Err(Error::new(format!("serial read failed: {error}"))),
            }
        }
    }

    fn flush_input(&mut self) -> Result<(), Error> {
        nix::sys::termios::tcflush(
            self.locked.as_ref().as_fd(),
            nix::sys::termios::FlushArg::TCIFLUSH,
        )
        .map_err(|error| Error::new(format!("cannot flush serial input: {error}")))
    }

    fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
        let drain_deadline = min(deadline, Instant::now() + DRAIN_TIMEOUT);
        let remaining = drain_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Error::new("serial output drain timed out"));
        }
        let locked = Arc::clone(&self.locked);
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || {
            let _ = sender.send(nix::sys::termios::tcdrain(locked.as_ref().as_fd()));
        });
        wait_for_drain(
            &receiver,
            worker,
            || {
                let _ = nix::sys::termios::tcflush(
                    self.locked.as_ref().as_fd(),
                    nix::sys::termios::FlushArg::TCOFLUSH,
                );
            },
            drain_deadline,
        )
    }
}

fn wait_for_drain(
    receiver: &mpsc::Receiver<Result<(), Errno>>,
    worker: thread::JoinHandle<()>,
    flush: impl FnOnce(),
    deadline: Instant,
) -> Result<(), Error> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        flush();
        drop(worker);
        return Err(Error::new("serial output drain timed out"));
    }
    match receiver.recv_timeout(remaining) {
        Ok(result) => {
            let _ = worker.join();
            result.map_err(|error| Error::new(format!("cannot drain serial output: {error}")))
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            flush();
            if receiver.recv_timeout(DRAIN_GRACE).is_ok() {
                let _ = worker.join();
            } else {
                drop(worker);
            }
            Err(Error::new("serial output drain timed out"))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = worker.join();
            Err(Error::new("serial output drain worker stopped"))
        }
    }
}

fn poll_until(
    fd: std::os::fd::BorrowedFd<'_>,
    events: PollFlags,
    deadline: Instant,
) -> Result<bool, Error> {
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return Ok(false);
    };
    let timeout =
        u16::try_from(remaining.as_millis().max(1).min(u128::from(u16::MAX))).unwrap_or(u16::MAX);
    let mut fds = [PollFd::new(fd, events)];
    poll(&mut fds, timeout).map_err(|error| Error::new(format!("poll failed: {error}")))?;
    Ok(fds[0].revents().is_some())
}

fn verify_rdev(file: &File, expected: u64) -> Result<(), Error> {
    let stat = nix::sys::stat::fstat(file.as_fd())
        .map_err(|error| Error::new(format!("cannot inspect serial descriptor: {error}")))?;
    if stat.st_rdev != expected {
        return Err(Error::new(
            "serial descriptor does not match the selected TURZX",
        ));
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
        .remove(ControlFlags::CSIZE | ControlFlags::PARENB | ControlFlags::CSTOPB);
    settings.control_flags.insert(
        ControlFlags::CREAD | ControlFlags::CLOCAL | ControlFlags::CRTSCTS | ControlFlags::CS8,
    );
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
        *value = 1;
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

/// Validates brightness before any device command is prepared.
///
/// # Errors
///
/// Returns an error when the level is above 100.
pub fn validate_brightness(level: u8) -> Result<(), Error> {
    if level > 100 {
        Err(Error::new("brightness must be between 0 and 100"))
    } else {
        Ok(())
    }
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
    /// Stale input is discarded first. Silence is accepted only when the caller
    /// has already verified the exact D1 identity and passes `allow_silence`.
    /// The first response byte must arrive within one second; a started
    /// response may complete within the six-second operation deadline as long
    /// as it makes progress every second.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown, short or mismatched response, or for
    /// silence when it is not allowed.
    pub fn hello(&mut self, allow_silence: bool) -> Result<Hello, Error> {
        self.link.flush_input()?;
        let deadline = Instant::now() + OPERATION_TIMEOUT;
        self.link.write_all(&[COMMAND_HELLO; 6], deadline)?;
        let first_byte = min(Instant::now() + FIRST_BYTE_TIMEOUT, deadline);
        let mut response = [0_u8; 6];
        let outcome = self.link.read_exact(&mut response, first_byte, deadline)?;
        self.link.flush_input()?;
        match outcome {
            ReadOutcome::Timeout if allow_silence => Ok(Hello::TuringSilence),
            ReadOutcome::Timeout => Err(Error::new("HELLO timed out without an exact D1 match")),
            ReadOutcome::Short => Err(Error::new("short HELLO response")),
            ReadOutcome::Complete if response == [0x01; 6] => Ok(Hello::UsbMonitor35),
            ReadOutcome::Complete if response == [0x02; 6] || response == [0x03; 6] => {
                Err(Error::incompatible("TURZX reports a non-3.5-inch panel"))
            }
            ReadOutcome::Complete => Err(Error::incompatible("unknown HELLO response")),
        }
    }

    /// Turns the panel on.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot be written.
    pub fn screen_on(&mut self) -> Result<(), Error> {
        let deadline = Instant::now() + OPERATION_TIMEOUT;
        self.command(COMMAND_SCREEN_ON, 0, 0, 0, 0, deadline)
    }

    /// Turns the panel off.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot be written.
    pub fn screen_off(&mut self) -> Result<(), Error> {
        let deadline = Instant::now() + OPERATION_TIMEOUT;
        self.command(COMMAND_SCREEN_OFF, 0, 0, 0, 0, deadline)
    }

    /// Sets brightness 0..=100 using the inverted display scale.
    ///
    /// # Errors
    ///
    /// Returns an error for a value outside 0..=100.
    pub fn brightness(&mut self, level: u8) -> Result<(), Error> {
        validate_brightness(level)?;
        let deadline = Instant::now() + OPERATION_TIMEOUT;
        let absolute = (25_500 - u16::from(level) * 255) / 100;
        self.command(COMMAND_BRIGHTNESS, absolute, 0, 0, 0, deadline)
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
        let deadline = Instant::now() + OPERATION_TIMEOUT;
        self.link.write_all(&buffer, deadline)
    }

    /// Sends one full RGB565 frame and waits for all writes to complete.
    ///
    /// # Errors
    ///
    /// Returns an error when the image does not match the panel size, a write
    /// stalls or the six-second operation deadline expires.
    pub fn frame(&mut self, image: &RgbImage) -> Result<(), Error> {
        self.frame_with_deadline(image, OPERATION_TIMEOUT)
    }

    fn frame_with_deadline(&mut self, image: &RgbImage, timeout: Duration) -> Result<(), Error> {
        let width =
            i32::try_from(self.width).map_err(|_| Error::new("panel width is too large"))?;
        let height =
            i32::try_from(self.height).map_err(|_| Error::new("panel height is too large"))?;
        self.region_until(
            image,
            Rect::new(0, 0, width, height),
            Instant::now() + timeout,
        )
    }

    #[doc = include_str!("../docs/region.md")]
    pub fn region(&mut self, image: &RgbImage, rect: Rect) -> Result<(), Error> {
        self.region_until(image, rect, Instant::now() + OPERATION_TIMEOUT)
    }

    pub(crate) fn region_until(
        &mut self,
        image: &RgbImage,
        rect: Rect,
        deadline: Instant,
    ) -> Result<(), Error> {
        if image.width() != self.width || image.height() != self.height {
            return Err(Error::new("control image does not match panel dimensions"));
        }
        let right = rect.x.checked_add(rect.width);
        let bottom = rect.y.checked_add(rect.height);
        if rect.x < 0
            || rect.y < 0
            || rect.width <= 0
            || rect.height <= 0
            || right
                .and_then(|right| u32::try_from(right).ok())
                .is_none_or(|right| right > self.width || right > 1024)
            || bottom
                .and_then(|bottom| u32::try_from(bottom).ok())
                .is_none_or(|bottom| bottom > self.height || bottom > 1024)
        {
            return Err(Error::new("bitmap region is outside the panel"));
        }
        let cropped = image.crop(rect.x, rect.y, rect.width, rect.height)?;
        let x0 = u16::try_from(rect.x).map_err(|_| Error::new("invalid bitmap x"))?;
        let y0 = u16::try_from(rect.y).map_err(|_| Error::new("invalid bitmap y"))?;
        let x1 =
            u16::try_from(rect.right() - 1).map_err(|_| Error::new("invalid bitmap right edge"))?;
        let y1 = u16::try_from(rect.bottom() - 1)
            .map_err(|_| Error::new("invalid bitmap bottom edge"))?;
        self.command(COMMAND_BITMAP, x0, y0, x1, y1, deadline)?;
        let payload = crate::preview::encode_rgb565(&cropped);
        let chunk_size = usize::try_from(self.width)
            .ok()
            .and_then(|width| width.checked_mul(8))
            .unwrap_or(0);
        if chunk_size == 0 {
            return Err(Error::new("panel width is invalid"));
        }
        for chunk in payload.chunks(chunk_size) {
            self.link.write_all(chunk, deadline)?;
        }
        self.link.drain(deadline)
    }

    fn command(
        &mut self,
        command: u8,
        x: u16,
        y: u16,
        ex: u16,
        ey: u16,
        deadline: Instant,
    ) -> Result<(), Error> {
        let buffer = [
            u8::try_from((x >> 2) & 0xFF).unwrap_or(0),
            u8::try_from((((x & 3) << 6) + (y >> 4)) & 0xFF).unwrap_or(0),
            u8::try_from((((y & 15) << 4) + (ex >> 6)) & 0xFF).unwrap_or(0),
            u8::try_from((((ex & 63) << 2) + (ey >> 8)) & 0xFF).unwrap_or(0),
            u8::try_from(ey & 0xFF).unwrap_or(0),
            command,
        ];
        self.link.write_all(&buffer, deadline)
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
    fn write_all(&mut self, bytes: &[u8], _deadline: Instant) -> Result<(), Error> {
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

    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        _first_byte: Instant,
        _deadline: Instant,
    ) -> Result<ReadOutcome, Error> {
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

    fn drain(&mut self, _deadline: Instant) -> Result<(), Error> {
        self.drained = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::os::fd::AsRawFd;
    use std::thread;

    fn pty_slave_path(slave: &std::os::fd::OwnedFd) -> std::io::Result<std::path::PathBuf> {
        std::fs::read_link(format!("/proc/self/fd/{}", slave.as_raw_fd()))
    }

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
    fn hello_flushes_a_stale_response_before_the_request() -> Result<(), Box<dyn std::error::Error>>
    {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        master.write_all(&[0x02; 6])?;
        let keep = master.try_clone()?;
        let responder = thread::spawn(move || -> std::io::Result<()> {
            let mut request = [0_u8; 6];
            master.read_exact(&mut request)?;
            assert_eq!(request, [COMMAND_HELLO; 6]);
            master.write_all(&[0x01; 6])
        });
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::UsbMonitor35);
        drop(keep);
        responder.join().map_err(|_| "HELLO responder panicked")??;
        Ok(())
    }

    #[test]
    fn hello_does_not_trust_a_stale_valid_response() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        master.write_all(&[0x01; 6])?;
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::TuringSilence);
        Ok(())
    }

    #[test]
    fn hello_waits_for_a_response_delayed_by_fifty_milliseconds()
    -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let keep = master.try_clone()?;
        let responder = thread::spawn(move || -> std::io::Result<()> {
            let mut request = [0_u8; 6];
            master.read_exact(&mut request)?;
            thread::sleep(Duration::from_millis(50));
            master.write_all(&[0x01; 6])
        });
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::UsbMonitor35);
        drop(keep);
        responder.join().map_err(|_| "HELLO responder panicked")??;
        Ok(())
    }

    #[test]
    fn hello_completes_a_started_response_after_the_first_second()
    -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let keep = master.try_clone()?;
        let responder = thread::spawn(move || -> std::io::Result<()> {
            let mut request = [0_u8; 6];
            master.read_exact(&mut request)?;
            for _ in 0..6 {
                master.write_all(&[0x01])?;
                thread::sleep(Duration::from_millis(300));
            }
            Ok(())
        });
        let started = Instant::now();
        let mut rev = RevA::new(link, 320, 480);
        assert_eq!(rev.hello(true)?, Hello::UsbMonitor35);
        assert!(started.elapsed() >= Duration::from_secs(1));
        drop(keep);
        responder.join().map_err(|_| "HELLO responder panicked")??;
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
        let pty = nix::pty::openpty(None, None)?;
        let slave_path = pty_slave_path(&pty.slave)?;
        let expected = nix::sys::stat::stat(&slave_path)?.st_rdev;
        let link = SerialLink::from_file(File::from(pty.slave))?;
        link.verify_rdev(expected)?;
        assert!(link.verify_rdev(expected ^ 1).is_err());
        Ok(())
    }

    #[test]
    fn rejects_a_second_open_of_the_same_port() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let path = pty_slave_path(&pty.master)?;
        let first = SerialLink::open(&path)?;
        assert!(SerialLink::open(&path).is_err());
        drop(first);
        Ok(())
    }

    #[test]
    fn exclusive_mode_refuses_a_second_open() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let path = pty_slave_path(&pty.slave)?;
        let _link = SerialLink::from_file(File::from(pty.slave))?;
        let Err(error) = OpenOptions::new().read(true).write(true).open(&path) else {
            return Err("exclusive tty unexpectedly allowed a second open".into());
        };
        assert_eq!(error.raw_os_error(), Some(nix::errno::Errno::EBUSY as i32));
        Ok(())
    }

    #[test]
    fn configures_explicit_8n1() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let slave = File::from(pty.slave);
        let mut hostile = tcgetattr(slave.as_fd())?;
        hostile
            .control_flags
            .remove(ControlFlags::CSIZE | ControlFlags::PARENB | ControlFlags::CSTOPB);
        hostile
            .control_flags
            .insert(ControlFlags::CS7 | ControlFlags::PARENB | ControlFlags::CSTOPB);
        tcsetattr(slave.as_fd(), SetArg::TCSANOW, &hostile)?;
        let link = SerialLink::from_file(slave)?;
        let settings = tcgetattr(link.locked.as_fd())?;
        assert_eq!(
            settings.control_flags & ControlFlags::CSIZE,
            ControlFlags::CS8
        );
        assert!(!settings.control_flags.contains(ControlFlags::PARENB));
        assert!(!settings.control_flags.contains(ControlFlags::CSTOPB));
        Ok(())
    }

    #[test]
    fn checked_open_runs_the_identity_check_before_settings()
    -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let slave = File::from(pty.slave);
        let path = std::fs::read_link(format!("/proc/self/fd/{}", slave.as_raw_fd()))?;
        let expected = nix::sys::stat::stat(&path)?.st_rdev;
        let mut hostile = tcgetattr(slave.as_fd())?;
        hostile
            .control_flags
            .remove(ControlFlags::CSIZE | ControlFlags::PARENB | ControlFlags::CSTOPB);
        hostile
            .control_flags
            .insert(ControlFlags::CS7 | ControlFlags::PARENB | ControlFlags::CSTOPB);
        hostile
            .local_flags
            .insert(LocalFlags::ECHO | LocalFlags::ICANON);
        tcsetattr(slave.as_fd(), SetArg::TCSANOW, &hostile)?;

        let mut checked = false;
        let link = SerialLink::open_checked(&path, expected, || {
            let settings = tcgetattr(slave.as_fd())
                .map_err(|error| Error::new(format!("cannot read settings: {error}")))?;
            assert!(settings.local_flags.contains(LocalFlags::ECHO));
            checked = true;
            Ok(())
        })?;
        assert!(checked);
        let settings = tcgetattr(link.locked.as_fd())?;
        assert_eq!(
            settings.control_flags & ControlFlags::CSIZE,
            ControlFlags::CS8
        );
        assert!(!settings.control_flags.contains(ControlFlags::PARENB));
        assert!(!settings.control_flags.contains(ControlFlags::CSTOPB));
        assert!(!settings.local_flags.contains(LocalFlags::ECHO));
        Ok(())
    }

    #[test]
    fn open_verified_rejects_a_wrong_device_before_configuring()
    -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let path = pty_slave_path(&pty.slave)?;
        let expected = nix::sys::stat::stat(&path)?.st_rdev;
        let before = tcgetattr(pty.slave.as_fd())?;
        assert!(SerialLink::open_verified(&path, expected ^ 1).is_err());
        let after = tcgetattr(pty.slave.as_fd())?;
        assert_eq!(before, after);
        Ok(())
    }

    #[test]
    fn invalid_brightness_writes_no_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        fcntl(&master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let mut rev = RevA::new(link, 320, 480);
        assert!(rev.brightness(101).is_err());
        let mut bytes = [0_u8; 1];
        let Err(error) = master.read(&mut bytes) else {
            return Err("invalid brightness unexpectedly wrote bytes".into());
        };
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        Ok(())
    }

    #[test]
    fn tcdrain_stops_after_one_second_even_with_a_hung_worker() {
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            let _ = sender.send(Ok(()));
        });
        let started = Instant::now();
        let result = wait_for_drain(&receiver, worker, || {}, Instant::now() + DRAIN_TIMEOUT);
        let elapsed = started.elapsed();
        assert!(result.is_err());
        assert!(elapsed >= Duration::from_secs(1), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    }

    #[test]
    fn drain_returns_for_an_empty_pty() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut link = SerialLink::from_file(File::from(pty.slave))?;
        link.drain(Instant::now() + Duration::from_secs(1))?;
        Ok(())
    }

    #[test]
    fn drain_with_an_expired_deadline_fails() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut link = SerialLink::from_file(File::from(pty.slave))?;
        assert!(link.drain(Instant::now()).is_err());
        Ok(())
    }

    #[test]
    fn frame_reports_no_progress_without_a_reader() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let _master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let image = RgbImage::new(320, 480, crate::image::Rgb::WHITE)?;
        let started = Instant::now();
        let mut rev = RevA::new(link, 320, 480);
        assert!(rev.frame(&image).is_err());
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(900), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        Ok(())
    }

    #[test]
    fn frame_honours_an_overall_deadline() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let _master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let image = RgbImage::new(320, 480, crate::image::Rgb::WHITE)?;
        let started = Instant::now();
        let mut rev = RevA::new(link, 320, 480);
        assert!(
            rev.frame_with_deadline(&image, Duration::from_millis(1))
                .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn frame_allows_progress_past_one_second_until_the_operation_deadline()
    -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let reader = thread::spawn(move || {
            let mut buffer = [0_u8; 2048];
            loop {
                match master.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        let image = RgbImage::new(320, 480, crate::image::Rgb::WHITE)?;
        let started = Instant::now();
        let mut rev = RevA::new(link, 320, 480);
        let result = rev.frame_with_deadline(&image, Duration::from_secs(2));
        let elapsed = started.elapsed();
        drop(rev);
        reader.join().map_err(|_| "frame reader panicked")?;
        assert!(result.is_err());
        assert!(elapsed >= Duration::from_millis(1500), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
        Ok(())
    }

    #[test]
    fn pty_round_trip_reads_and_writes() -> Result<(), Box<dyn std::error::Error>> {
        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        let slave = File::from(pty.slave);
        let mut link = SerialLink::from_file(slave)?;
        let deadline = Instant::now() + Duration::from_secs(1);
        master.write_all(&[0x01; 6])?;
        let mut input = [0_u8; 6];
        assert_eq!(
            link.read_exact(&mut input, deadline, deadline)?,
            ReadOutcome::Complete
        );
        assert_eq!(input, [0x01; 6]);
        link.write_all(&[0x02; 6], deadline)?;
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
