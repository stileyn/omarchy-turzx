// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::controller::Controller;
use crate::damage::{Damage, PixelBudget};
use crate::device::{Detection, Detector, Device};
use crate::error::Error;
use crate::events::{Event, Watchers};
use crate::gpu::{GpuMonitor, NvmlProbe};
use crate::image::RgbImage;
use crate::latest::Latest;
use crate::metrics::{HostSampler, LinuxSources};
use crate::omarchy::{Rotation, original_palette};
use crate::preview::render_omarchy;
use crate::transport::{Link, ReadOutcome, RevA, SerialLink, validate_brightness};

pub struct StreamOptions {
    pub resources: PathBuf,
    pub home: PathBuf,
    pub rotation: Rotation,
    pub brightness: u8,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Transfer {
    pub full: bool,
    pub pixels: u64,
    pub bytes: u64,
}

pub struct FrameSender<L: Link> {
    rev: RevA<L>,
    previous: Option<RgbImage>,
    failed: bool,
}

impl<L: Link> FrameSender<L> {
    #[doc = include_str!("../docs/frame-sender.md")]
    pub fn initialize(link: L, rotation: Rotation, brightness: u8) -> Result<Self, Error> {
        validate_brightness(brightness)?;
        let (width, height) = rotation.dimensions();
        let mut rev = RevA::new(link, width, height);
        rev.hello(true)?;
        rev.screen_on()?;
        rev.orientation(match rotation {
            Rotation::Deg0 => 0,
            Rotation::Deg180 => 1,
            Rotation::Deg90 => 2,
            Rotation::Deg270 => 3,
        })?;
        rev.brightness(brightness)?;
        Ok(Self {
            rev,
            previous: None,
            failed: false,
        })
    }

    #[doc = include_str!("../docs/send-update.md")]
    pub fn send(&mut self, image: RgbImage) -> Result<Transfer, Error> {
        self.send_with_timeout(image, Duration::from_secs(6))
    }

    fn send_with_timeout(&mut self, image: RgbImage, timeout: Duration) -> Result<Transfer, Error> {
        if self.failed {
            return Err(Error::new("transfer failed; a new connection is required"));
        }
        let plan = Damage::between(self.previous.as_ref(), &image)?;
        let deadline = Instant::now() + timeout;
        for rect in &plan.rectangles {
            if let Err(error) = self.rev.region_until(&image, *rect, deadline) {
                self.failed = true;
                self.previous = None;
                return Err(error);
            }
        }
        let bytes = u64::try_from(plan.rectangles.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(6)
            .saturating_add(plan.pixels.saturating_mul(2));
        self.previous = Some(image);
        Ok(Transfer {
            full: plan.full,
            pixels: plan.pixels,
            bytes,
        })
    }
}

#[derive(Debug, Default)]
pub struct StreamStats {
    pub full_frames: u64,
    pub changed_frames: u64,
    pub steady_bytes: u64,
    pub full_bytes: u64,
    pub replaced_frames: u64,
    pub maximum_latency: Duration,
    pub elapsed: Duration,
}

struct Frame {
    generation: u64,
    sampled: Instant,
    image: RgbImage,
}

enum Work {
    Disconnect,
    Connect { generation: u64, device: Device },
    Frame(Frame),
}

struct Guarded<L: Link> {
    link: L,
    generation: u64,
    current: Arc<AtomicU64>,
}

impl<L: Link> Guarded<L> {
    fn require_current(&self) -> Result<(), Error> {
        if self.generation == self.current.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(Error::new("connection generation changed"))
        }
    }
}

impl<L: Link> Link for Guarded<L> {
    fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
        self.require_current()?;
        self.link.write_all(bytes, deadline)
    }
    fn read_exact(
        &mut self,
        bytes: &mut [u8],
        first_byte: Instant,
        deadline: Instant,
    ) -> Result<ReadOutcome, Error> {
        self.require_current()?;
        self.link.read_exact(bytes, first_byte, deadline)
    }
    fn flush_input(&mut self) -> Result<(), Error> {
        self.require_current()?;
        self.link.flush_input()
    }
    fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
        self.require_current()?;
        self.link.drain(deadline)?;
        self.require_current()
    }
}

#[doc = include_str!("../docs/stream.md")]
pub fn run(options: &StreamOptions) -> Result<StreamStats, Error> {
    validate_brightness(options.brightness)?;
    render_omarchy(
        &options.resources,
        options.rotation.render_rotation(),
        original_palette(),
        &crate::Metrics::demo(),
    )?;
    let session =
        std::env::var("XDG_SESSION_ID").map_err(|_| Error::new("XDG_SESSION_ID is required"))?;
    if session.is_empty() || !session.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(Error::new("invalid logind session identifier"));
    }
    let started = Instant::now();
    let (events, receiver) = mpsc::sync_channel(32);
    let watchers = Watchers::start(session, events.clone())?;
    let pending = Arc::new(Latest::default());
    let current = Arc::new(AtomicU64::new(0));
    let output_queue = Arc::clone(&pending);
    let output_generation = Arc::clone(&current);
    let rotation = options.rotation;
    let brightness = options.brightness;
    let worker = thread::spawn(move || {
        output_worker(
            &output_queue,
            &output_generation,
            &events,
            started,
            |device, generation| {
                connect(device, generation, &output_generation, rotation, brightness)
            },
        )
    });
    let result = run_loop(options, &receiver, &pending, &current, started);
    current.fetch_add(1, Ordering::AcqRel);
    pending.close();
    drop(receiver);
    let stats = worker
        .join()
        .map_err(|_| Error::new("output worker panicked"));
    drop(watchers);
    let replaced_frames = result?;
    let mut stats = stats?;
    stats.replaced_frames = replaced_frames;
    stats.elapsed = started.elapsed();
    Ok(stats)
}

struct LoopState {
    controller: Controller,
    host: HostSampler<LinuxSources>,
    gpu: GpuMonitor<NvmlProbe>,
    replaced: u64,
}

impl LoopState {
    fn new(home: PathBuf) -> Self {
        Self {
            controller: Controller::default(),
            host: HostSampler::new(LinuxSources::new(home)),
            gpu: GpuMonitor::new("/sys", NvmlProbe),
            replaced: 0,
        }
    }

    fn reconcile(&mut self) {
        if !self.controller.can_detect() {
            return;
        }
        match Detector::new().detect() {
            Ok(Detection::One(device)) => self.controller.device(Some(device)),
            Ok(Detection::None) => self.controller.device(None),
            Ok(Detection::Ambiguous(_)) => {
                eprintln!("stream waiting: ambiguous TURZX selection");
                self.controller.device(None);
            }
            Err(error) => {
                eprintln!("stream waiting: {error}");
                self.controller.device(None);
            }
        }
    }

    fn handle(&mut self, event: Event, now: Duration) -> Result<bool, Error> {
        match event {
            Event::Recheck => self.reconcile(),
            Event::Usb { action, tty } => {
                if action == udev::EventType::Remove {
                    self.controller.removed(&tty);
                }
                self.reconcile();
            }
            Event::Session(active) => {
                self.controller.session(active);
                self.reconcile();
            }
            Event::Sleep(sleeping) => {
                self.controller.sleep(sleeping);
                self.reconcile();
            }
            Event::Connected(generation) => self.controller.connected(generation),
            Event::Completed(generation) => self.controller.completed(generation),
            Event::TransferFailed {
                generation,
                message,
                retry,
            } => {
                if generation == self.controller.generation() {
                    eprintln!("stream waiting: {message}");
                    self.controller.failed(generation, retry, now);
                }
            }
            Event::Failure(message) => return Err(Error::new(message)),
            Event::Stop => return Ok(false),
        }
        Ok(true)
    }

    fn publish_generation(&mut self, previous: u64, pending: &Latest<Work>, current: &AtomicU64) {
        if previous == self.controller.generation() {
            return;
        }
        current.store(self.controller.generation(), Ordering::Release);
        pending.clear();
        self.host.reset();
        self.gpu.reset();
        if let Some(device) = self.controller.target() {
            pending.replace(Work::Connect {
                generation: self.controller.generation(),
                device: device.clone(),
            });
        } else {
            pending.replace(Work::Disconnect);
        }
    }
}

fn run_loop(
    options: &StreamOptions,
    receiver: &Receiver<Event>,
    pending: &Latest<Work>,
    current: &AtomicU64,
    started: Instant,
) -> Result<u64, Error> {
    let mut state = LoopState::new(options.home.clone());
    loop {
        let now = started.elapsed();
        let generation = state.controller.generation();
        if state
            .controller
            .retry_at()
            .is_some_and(|deadline| now >= deadline)
        {
            state.reconcile();
        }
        state.publish_generation(generation, pending, current);
        if state.controller.can_sample() {
            let sampled = Instant::now();
            if let Some(mut metrics) = state.host.sample(now, SystemTime::now()) {
                state.gpu.sample(now).apply_to(&mut metrics);
                let image = render_omarchy(
                    &options.resources,
                    options.rotation.render_rotation(),
                    original_palette(),
                    &metrics,
                )?
                .image;
                if pending
                    .replace(Work::Frame(Frame {
                        generation: state.controller.generation(),
                        sampled,
                        image,
                    }))
                    .is_some()
                {
                    state.replaced = state.replaced.saturating_add(1);
                }
            }
        }
        let now = started.elapsed();
        let wait = if state.controller.can_sample() {
            Some(state.host.time_until_sample(now))
        } else {
            state
                .controller
                .retry_at()
                .map(|deadline| deadline.saturating_sub(now))
        };
        let event = match wait {
            Some(wait) => match receiver.recv_timeout(wait) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::new("event sources disconnected"));
                }
            },
            None => receiver
                .recv()
                .map_err(|_| Error::new("event sources disconnected"))?,
        };
        let generation = state.controller.generation();
        if !state.handle(event, started.elapsed())? {
            return Ok(state.replaced);
        }
        state.publish_generation(generation, pending, current);
    }
}

fn connect(
    device: &Device,
    generation: u64,
    current: &Arc<AtomicU64>,
    rotation: Rotation,
    brightness: u8,
) -> Result<FrameSender<Guarded<SerialLink>>, (Error, bool)> {
    let detector = Detector::new();
    let require_selected = || match detector.detect()? {
        Detection::One(selected) if selected == *device => detector.verify(device),
        _ => Err(Error::new("TURZX selection changed before opening")),
    };
    require_selected().map_err(|error| (error, false))?;
    let link =
        SerialLink::open_checked(&device.tty, device.rdev, require_selected).map_err(|error| {
            let retry = error.io_kind() != Some(std::io::ErrorKind::PermissionDenied);
            (error, retry)
        })?;
    FrameSender::initialize(
        Guarded {
            link,
            generation,
            current: Arc::clone(current),
        },
        rotation,
        brightness,
    )
    .map_err(|error| {
        let retry = !error.is_incompatible();
        (error, retry)
    })
}

fn output_worker<L: Link, C>(
    pending: &Latest<Work>,
    current: &Arc<AtomicU64>,
    events: &SyncSender<Event>,
    started: Instant,
    mut connector: C,
) -> StreamStats
where
    C: FnMut(&Device, u64) -> Result<FrameSender<L>, (Error, bool)>,
{
    let mut connection = None;
    let mut generation = 0;
    let mut waiting = None;
    let mut budget = PixelBudget::default();
    let mut stats = StreamStats::default();
    while !pending.is_closed() {
        if generation != current.load(Ordering::Acquire) {
            connection = None;
            waiting = None;
            budget.reset();
        }
        let wait = if waiting.is_some() {
            budget.wait(started.elapsed())
        } else {
            Duration::from_secs(3600)
        };
        match pending.take_timeout(wait) {
            Some(Work::Connect {
                generation: selected,
                device,
            }) if selected == current.load(Ordering::Acquire) => {
                connection = None;
                waiting = None;
                budget.reset();
                generation = selected;
                match connector(&device, generation) {
                    Ok(sender) => {
                        connection = Some(sender);
                        let _ = events.send(Event::Connected(generation));
                    }
                    Err((error, retry)) => {
                        let _ = events.send(Event::TransferFailed {
                            generation,
                            message: error.to_string(),
                            retry,
                        });
                    }
                }
            }
            Some(Work::Frame(frame)) if frame.generation == generation => waiting = Some(frame),
            Some(Work::Disconnect) => {
                connection = None;
                waiting = None;
                budget.reset();
            }
            _ => {}
        }
        if !budget.wait(started.elapsed()).is_zero() {
            continue;
        }
        if let Some(frame) = waiting.take() {
            if frame.generation != current.load(Ordering::Acquire) {
                continue;
            }
            if let Some(sender) = connection.as_mut() {
                match sender.send(frame.image) {
                    Ok(transfer) => {
                        if transfer.bytes > 0 {
                            stats.maximum_latency =
                                stats.maximum_latency.max(frame.sampled.elapsed());
                            if transfer.full {
                                let _ = events.send(Event::Completed(generation));
                                stats.full_frames += 1;
                                stats.full_bytes += transfer.bytes;
                            } else {
                                stats.changed_frames += 1;
                                stats.steady_bytes += transfer.bytes;
                            }
                            budget.record(transfer.pixels, started.elapsed(), transfer.full);
                        }
                    }
                    Err(error) => {
                        connection = None;
                        let _ = events.send(Event::TransferFailed {
                            generation,
                            message: error.to_string(),
                            retry: true,
                        });
                    }
                }
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::image::Rgb;
    use crate::transport::SimulatedLink;

    struct SlowDrain {
        link: SimulatedLink,
        delay: Arc<AtomicU64>,
        deadlines: Arc<Mutex<Vec<Instant>>>,
    }

    impl Link for SlowDrain {
        fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
            self.deadlines
                .lock()
                .map_err(|_| Error::new("poisoned deadlines"))?
                .push(deadline);
            if Instant::now() >= deadline {
                return Err(Error::new("write deadline expired"));
            }
            self.link.write_all(bytes, deadline)
        }
        fn read_exact(
            &mut self,
            bytes: &mut [u8],
            first_byte: Instant,
            deadline: Instant,
        ) -> Result<ReadOutcome, Error> {
            self.link.read_exact(bytes, first_byte, deadline)
        }
        fn flush_input(&mut self) -> Result<(), Error> {
            self.link.flush_input()
        }
        fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
            thread::sleep(Duration::from_millis(self.delay.load(Ordering::Acquire)));
            if Instant::now() >= deadline {
                return Err(Error::new("drain deadline expired"));
            }
            Ok(())
        }
    }

    #[test]
    fn multiple_regions_share_one_frame_deadline_including_all_drains()
    -> Result<(), Box<dyn std::error::Error>> {
        let delay = Arc::new(AtomicU64::new(0));
        let deadlines = Arc::new(Mutex::new(Vec::new()));
        let link = SlowDrain {
            link: SimulatedLink::new([1; 6], 1),
            delay: Arc::clone(&delay),
            deadlines: Arc::clone(&deadlines),
        };
        let mut sender = FrameSender::initialize(link, Rotation::Deg90, 50)?;
        let mut frame = RgbImage::new(480, 320, Rgb::BLACK)?;
        sender.send(frame.clone())?;
        deadlines.lock().map_err(|_| "poisoned deadlines")?.clear();
        frame.set_pixel(1, 1, Rgb::WHITE);
        frame.set_pixel(470, 310, Rgb::WHITE);
        delay.store(30, Ordering::Release);
        let started = Instant::now();
        assert!(
            sender
                .send_with_timeout(frame, Duration::from_millis(50))
                .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        let values = deadlines.lock().map_err(|_| "poisoned deadlines")?;
        assert!(values.len() >= 4);
        assert!(values.windows(2).all(|pair| pair.first() == pair.get(1)));
        drop(values);
        Ok(())
    }

    struct DropLink {
        link: SimulatedLink,
        dropped: Arc<AtomicUsize>,
    }

    impl Drop for DropLink {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::Release);
        }
    }

    impl Link for DropLink {
        fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Error> {
            self.link.write_all(bytes, deadline)
        }
        fn read_exact(
            &mut self,
            bytes: &mut [u8],
            first_byte: Instant,
            deadline: Instant,
        ) -> Result<ReadOutcome, Error> {
            self.link.read_exact(bytes, first_byte, deadline)
        }
        fn flush_input(&mut self) -> Result<(), Error> {
            self.link.flush_input()
        }
        fn drain(&mut self, deadline: Instant) -> Result<(), Error> {
            self.link.drain(deadline)
        }
    }

    #[test]
    fn cancellation_published_before_wait_is_retained_and_releases_the_connection()
    -> Result<(), Box<dyn std::error::Error>> {
        let pending = Arc::new(Latest::default());
        let current = Arc::new(AtomicU64::new(1));
        let dropped = Arc::new(AtomicUsize::new(0));
        let (events, receiver) = mpsc::sync_channel(4);
        let queue = Arc::clone(&pending);
        let generation = Arc::clone(&current);
        let drop_count = Arc::clone(&dropped);
        let worker = thread::spawn(move || {
            output_worker(&queue, &generation, &events, Instant::now(), |_, _| {
                FrameSender::initialize(
                    DropLink {
                        link: SimulatedLink::new([1; 6], 1),
                        dropped: Arc::clone(&drop_count),
                    },
                    Rotation::Deg90,
                    50,
                )
                .map_err(|error| (error, false))
            })
        });
        let device = Device {
            tty: PathBuf::from("/dev/ttyACM0"),
            serial: "USB35INCHIPSV2".into(),
            product: "UsbMonitor".into(),
            interface: "00".into(),
            driver: "cdc_acm".into(),
            rdev: 0,
        };
        pending.replace(Work::Connect {
            generation: 1,
            device,
        });
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(1))?,
            Event::Connected(1)
        ));
        current.store(2, Ordering::Release);
        pending.replace(Work::Disconnect);
        let limit = Instant::now() + Duration::from_secs(1);
        while dropped.load(Ordering::Acquire) == 0 && Instant::now() < limit {
            thread::sleep(Duration::from_millis(1));
        }
        let count = dropped.load(Ordering::Acquire);
        pending.close();
        drop(receiver);
        worker.join().map_err(|_| "worker panicked")?;
        assert_eq!(count, 1);
        let sticky = Latest::default();
        sticky.replace(Work::Disconnect);
        assert!(matches!(
            sticky.take_timeout(Duration::from_secs(3600)),
            Some(Work::Disconnect)
        ));
        Ok(())
    }
}
