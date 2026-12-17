//! Everything that makes noise lives here.
//!
//! This module is the only thing that talks to the sound device, through
//! cpal and rodio. All sounds are mixed into one output stream.
//!
//! Sounds play once via one of the play methods, call audio arrives frame
//! by frame through a frame player and microphones are recorded through
//! a microphone handle.
//!
//! Audio may not cross threads, so it lives on its own thread and is
//! reached through AudioThread, which forwards every request.
//!
//! Whatever happens to the sound devices, Audio never has to be built
//! again and the app never restarts. It works like this.
//!
//! Nothing is connected right away, the output device opens on the
//! first sound and reopens on the next one whenever it was lost. On the
//! idle polling between requests the thread watches for the system
//! default device changing and plugs or unplugs being yanked. An output
//! that nothing has used for a while is closed again too, so an idle app
//! does not sit on an open sound device and consumes 100% of a CPU core.
//!
//! Switching devices just rebuilds the streams inside Audio. Frame
//! players keep their sample buffers and microphones keep their handles,
//! both simply get rewired to the new device, so live calls survive a
//! switch with a blip instead of a dead call. Only detached one-shot
//! sounds stop forever, everything else carries on.
//!
//! Devices can also be chosen, through set_output_device and
//! set_input_device. The choice pins all future streams to that device,
//! the connection for it is opened right away and every later sound and
//! microphone uses it. Handing None over lets Audio follow the system
//! default again. A chosen device that vanished falls back to the
//! default until it returns.

use std::{
    collections::{HashMap, VecDeque},
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::RecvTimeoutError,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use livekit::webrtc::prelude::AudioFrame;
use rodio::mixer::Mixer;
use rodio::stream::play;
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, Player, SampleRate, Source};
use rtrb::{Consumer, Producer, RingBuffer};
use tokio::sync::oneshot;
use tokio::sync::watch;
use tracing::{Level, event};

use crate::Shared;
use crate::call::VolumeCell;

/// The sample rate LiveKit sends and the sound device wants
const OUTPUT_SAMPLE_RATE: u32 = 48_000;
/// Everything is mixed down to two channels
const OUTPUT_CHANNELS: u16 = 2;
/// How much audio may pile up before the oldest samples are dropped
const MAX_BUFFERED_SAMPLES: usize = 12_000;
/// The output asks for 10 ms of sound at a time, which keeps the delay
/// from microphone to speaker short.
const OUTPUT_BUFFER_FRAMES: u32 = OUTPUT_SAMPLE_RATE / 100;
/// How often the audio thread checks for device changes
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How long the output may go unused before its connection is closed
/// again, so nothing holds on to the sound device while idle. Any sound
/// request resets the timer, live call audio blocks closing entirely.
/// Let me try setting this to something low and we will see if we hate that.
const OUTPUT_IDLE_CLOSE_AFTER: Duration = Duration::from_secs(5);

/// The one connection to the sound system, replaceable because cpal never
/// connects again once the sound server drops it.
static HOST: Mutex<Option<cpal::Host>> = Mutex::new(None);

/// Runs a query on the connection, replacing it and asking again on error.
fn with_host<T>(query: impl Fn(&cpal::Host) -> Result<T, cpal::Error>) -> Result<T, cpal::Error> {
    let mut slot = HOST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let host = slot.get_or_insert_with(cpal::default_host);

    match query(host) {
        Ok(value) => Ok(value),
        Err(error) => {
            event!(
                Level::WARN,
                "Lost the connection to the sound server, connecting again: {error}"
            );
            *host = cpal::default_host();
            query(host)
        }
    }
}

/// [`with_host`] for queries that say "no device" instead of failing: a
/// `None` is only believed when listing the devices still works.
fn with_host_option<T>(query: impl Fn(&cpal::Host) -> Option<T>) -> Option<T> {
    let mut slot = HOST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let host = slot.get_or_insert_with(cpal::default_host);

    if let Some(value) = query(host) {
        return Some(value);
    }

    if host.devices().is_ok() {
        return None;
    }

    event!(
        Level::WARN,
        "Lost the connection to the sound server, connecting again"
    );
    *host = cpal::default_host();
    query(host)
}

/// The name the desktop shows for a device, the one a settings menu puts
/// on screen.
fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|_| "Unknown sound device".into())
}

/// Name of the current default output device, if there is one.
fn default_output_name() -> Option<String> {
    default_output_device().map(|device| device_name(&device))
}

/// The current default output device, if there is one.
fn default_output_device() -> Option<cpal::Device> {
    with_host_option(|host| host.default_output_device())
}

/// The current default input device, if there is one.
fn default_input_device() -> Option<cpal::Device> {
    with_host_option(|host| host.default_input_device())
}

/// Name of the current default input device, if there is one.
fn default_input_name() -> Option<String> {
    default_input_device().map(|device| device_name(&device))
}

/// The currently open output device, plus the mixer everything plays
/// through combined into a connection which is rebuilt whenever the device
/// is switched or lost, so nothing
/// else may hold on to it.
struct OutputConn {
    /// Dropping this closes the sound device again.
    device_sink: MixerDeviceSink,
}

impl OutputConn {
    /// The mixer every sound of this connection is played through.
    fn mixer(&self) -> &Mixer {
        self.device_sink.mixer()
    }
}

pub type SharedAudioDevices = Arc<Shared<Vec<AudioDeviceDescription>>>;

/// The device one direction is set to right now, named like the entries of
/// that direction's device list: the name of the device that was picked, or
/// the name of [`AudioDeviceDescription::default_choice`] while following
/// the system default. Whoever reads it always sees the entry to mark.
pub type SharedAudioChoice = Arc<Shared<String>>;

/// Connection to the sound device.
///
/// Create one `Audio` when the app starts and keep it alive until the app
/// closes. The output device is opened lazily and can be swapped
///  at any time, so device changes never require restarting
/// the app or recreating `Audio`.
pub struct Audio {
    /// The currently open output device, can be `None`, sound
    /// requests then try to open one before failing.
    output: Option<OutputConn>,
    /// The output device to use, or `None` to follow the system default.
    output_device: Option<cpal::Device>,
    /// When the output was last needed, so an unused connection can be
    /// closed after [`OUTPUT_IDLE_CLOSE_AFTER`].
    last_output_use: Instant,
    /// How many polls in a row the output took no audio at all, so a
    /// device that is only slow to start is not yanked back and forth.
    stalled_polls: u8,
    /// Name of the default output device last seen, to notice changes.
    last_default_output: Option<String>,
    /// Live frame players for call audio, so their sinks can be recreated
    /// after a device switch. Their sample buffers live on, so a switch
    /// is just a blip, not a dead call.
    frame_players: HashMap<u64, FramePlayerSlot>,
    /// Id the next frame player gets.
    next_player_id: u64,
    /// One capture stream per open microphone handle.
    mics: HashMap<u64, MicSlot>,
    /// The input device to use, or `None` to follow the system default.
    input_device: Option<cpal::Device>,
    /// Name of the default input device last seen, to notice changes.
    last_default_input: Option<String>,
    /// Id the next microphone gets.
    next_mic_id: u64,
    /// The output device list as of the last poll, for anyone to read
    /// synchronously. Always populated: [`AudioThread::start`] fetches the
    /// first list before the thread spawns.
    output_devices: SharedAudioDevices,
    /// Same as `output_devices`, for input.
    input_devices: SharedAudioDevices,
    /// The names last stored in `output_devices`, so an unchanged list
    /// costs a comparison and neither a store nor a ping.
    output_reported: Vec<String>,
    /// Same as `output_reported`, for input.
    input_reported: Vec<String>,
    /// The output device that is set right now, as a name out of
    /// `output_devices`.
    output_choice: SharedAudioChoice,
    /// Same as `output_choice`, for input.
    input_choice: SharedAudioChoice,
    /// Bumped whenever either device list or chosen device changes, so the
    /// frontend knows to come and read the fresh state instead of being
    /// handed it.
    devices_changed: watch::Sender<()>,
}

/// One live frame player, as the audio thread sees it.
struct FramePlayerSlot {
    /// The sink pumping the samples into the current output device.
    /// Recreated on every device switch, `None` only for the moment it
    /// takes to replace it, so nothing else can ever read the same buffer.
    sink: Option<Player>,
    /// The buffer frames from LiveKit land in. Kept across switches.
    samples: Arc<SharedSamples>,
    /// Overflows seen on the last poll, so a buffer that keeps overflowing
    /// while nobody reads it can be spotted.
    overflows: u64,
}

/// One microphone capture, as the audio thread sees it.
struct MicSlot {
    /// The capture stream, or None while it could not be opened.
    /// Polling keeps retrying to revive the microphone.
    stream: Option<cpal::Stream>,
    /// The buffer the microphone fills. Kept so the handle stays valid
    /// across device switches and retry gaps.
    samples: Arc<MicSamples>,
    /// True while the microphone is played back through the output, so the
    /// output stays open during a test.
    monitor: bool,
}

/// Opens the output the system default points at right now.
fn open_default_output() -> Result<MixerDeviceSink> {
    let device = default_output_device().context("There is no default sound output device")?;
    open_output(&device).context("Could not open the default sound output device")
}

/// Opens one output device, naming what got opened in the log, because a
/// sound that goes nowhere is blamed on the wrong device otherwise.
fn open_output(device: &cpal::Device) -> Result<MixerDeviceSink> {
    let device_sink = DeviceSinkBuilder::from_device(device.clone())
        .and_then(|builder| {
            builder
                .with_buffer_size(cpal::BufferSize::Fixed(OUTPUT_BUFFER_FRAMES))
                .open_stream()
        })
        .with_context(|| format!("Could not open the output device {}", device_name(device)))?;

    event!(
        Level::DEBUG,
        "The sound output runs on {}",
        device_name(device)
    );

    Ok(device_sink)
}

impl Audio {
    /// Does not connect yet, the output device opens on first use so the
    /// app can start with no sound device at all.
    fn new(
        output_devices: SharedAudioDevices,
        input_devices: SharedAudioDevices,
        output_choice: SharedAudioChoice,
        input_choice: SharedAudioChoice,
        devices_changed: watch::Sender<()>,
    ) -> Self {
        // Both cells already hold the first fetch, made before the thread
        // spawned; prime the dedup trackers from it so the first idle poll
        // doesn't mistake "the same list again" for a change.
        let output_reported = names_of(&output_devices.get());
        let input_reported = names_of(&input_devices.get());

        Self {
            output: None,
            output_device: None,
            last_output_use: Instant::now(),
            stalled_polls: 0,
            // Prime the names so the first idle poll doesn't reopen a
            // perfectly fine device just because there was nothing to
            // compare against yet.
            last_default_output: default_output_name(),
            frame_players: HashMap::new(),
            next_player_id: 0,
            mics: HashMap::new(),
            input_device: None,
            last_default_input: default_input_name(),
            next_mic_id: 0,
            output_devices,
            input_devices,
            output_reported,
            input_reported,
            output_choice,
            input_choice,
            devices_changed,
        }
    }

    /// Opens the output device if none is open. Every sound-making
    /// method goes through this, so a lost device is reconnected on the
    /// very next sound instead of killing anything.
    fn open(&mut self) -> Result<()> {
        // I hope this is performant enough
        self.last_output_use = Instant::now();
        if self.output.is_none() {
            let (conn, fell_back) = self.build_output()?;
            if fell_back {
                // Following the default is honest again, and what the
                // frontend shows now matches what is actually playing.
                self.output_device = None;
            }
            self.output = Some(conn);
            event!(Level::DEBUG, "Opened the sound output");
            self.report_choices();
        }
        Ok(())
    }

    /// Closes the output connection once nothing has needed the device
    /// for a while, so a silent app does not keep a sound device open
    /// and idles my fucking cpu core at 100% like what the fuck why?
    /// Actually now I need to look at this, how is pushing empty frames
    /// so hard on the cpu?
    fn close_output(&mut self) {
        if let Some(conn) = self.output.take() {
            drop(conn);
        }
    }

    /// Opens a connection, honoring the device choice, with a fallback
    /// to the default if the chosen one has vanished.
    /// The `bool` says a fallback to the default was needed, so the pinned
    /// choice can be dropped instead of pointing at a device that is gone.
    fn build_output(&self) -> Result<(OutputConn, bool)> {
        let Some(device) = &self.output_device else {
            let device_sink = open_default_output()?;
            return Ok((OutputConn { device_sink }, false));
        };

        match open_output(device) {
            Ok(device_sink) => Ok((OutputConn { device_sink }, false)),
            Err(first_err) => {
                event!(
                    Level::WARN,
                    "The chosen output device is gone, trying the default: {first_err:#}"
                );
                let device_sink = open_default_output()?;
                Ok((OutputConn { device_sink }, true))
            }
        }
    }

    /// Rebuilds the output connection. Live frame players keep their
    /// buffers and are rewired; detached one-shot sounds simply stop.
    fn rebuild_output(&mut self) {
        let (conn, fell_back) = match self.build_output() {
            Ok(built) => built,
            Err(error) => {
                event!(
                    Level::WARN,
                    "No output device available, will retry: {error:#}"
                );
                self.output = None;
                self.report_choices();
                return;
            }
        };

        if fell_back {
            self.output_device = None;
        }

        let had_old = self.output.is_some();
        self.output = Some(conn);

        if had_old {
            event!(Level::INFO, "Switched the sound output device");
        }

        // Rewire live call players to the new device. The old sink goes
        // first: two sinks on one buffer would eat each other's samples.
        let mixer = self.output.as_ref().expect("just set").mixer();
        for slot in self.frame_players.values_mut() {
            slot.sink = None;

            let player = Player::connect_new(mixer);
            player.append(FrameSource::new(Arc::clone(&slot.samples)));
            slot.sink = Some(player);
        }

        self.stalled_polls = 0;
        self.report_choices();
    }

    /// Whether the output stopped taking audio while frames keep coming,
    /// which is what a stream whose device vanished underneath it looks
    /// like: the buffer fills up and every new frame is dropped.
    fn output_stalled(&mut self) -> bool {
        let mut stalled = false;

        for slot in self.frame_players.values_mut() {
            // A paused player is supposed to sit on a full buffer.
            if slot.samples.paused.load(Ordering::Relaxed) {
                continue;
            }

            let overflows = slot.samples.overflows.load(Ordering::Relaxed);
            stalled |= overflows > slot.overflows;
            slot.overflows = overflows;
        }

        stalled
    }

    /// Changes the output device, or back to following the default.
    fn set_output_device(&mut self, device: Option<cpal::Device>) {
        self.output_device = device;
        self.rebuild_output();
    }

    /// Changes the input device, or back to following the default.
    /// Open microphones are rebuilt but keep their buffers and handles.
    fn set_input_device(&mut self, device: Option<cpal::Device>) {
        self.input_device = device;
        self.rebuild_mics();
    }

    /// Reopens every microphone capture stream, e.g. after the input
    /// device changed. Microphone handles keep working throughout.
    fn rebuild_mics(&mut self) {
        for slot in self.mics.values_mut() {
            let restored = || -> Result<cpal::Stream> {
                let device = match &self.input_device {
                    Some(device) => device.clone(),
                    None => default_input_device().context("There is no default microphone")?,
                };
                let config = device
                    .default_input_config()
                    .context("Could not read the microphone's format")?;
                let stream = build_mic_stream(&device, &config, Arc::clone(&slot.samples))?;
                stream.play().context("Could not start the microphone")?;
                Ok(stream)
            };

            match restored() {
                Ok(stream) => slot.stream = Some(stream),
                Err(error) => {
                    event!(
                        Level::WARN,
                        "Could not open the microphone, will retry: {error:#}"
                    );
                    slot.stream = None;
                }
            }
        }

        self.report_choices();
    }

    /// Whether the default output device changed since the last check.
    fn default_output_changed(&mut self) -> bool {
        if self.output_device.is_some() {
            // The user pinned a device, don't follow the default.
            return false;
        }

        let name = default_output_name();

        match (&self.last_default_output, &name) {
            (Some(old), Some(new)) if old == new => false,
            _ => {
                self.last_default_output = name;
                true
            }
        }
    }

    /// Whether the default input device changed since the last check.
    fn default_input_changed(&mut self) -> bool {
        if self.input_device.is_some() {
            return false;
        }

        let name = default_input_name();

        match (&self.last_default_input, &name) {
            (Some(old), Some(new)) if old == new => false,
            _ => {
                self.last_default_input = name;
                true
            }
        }
    }

    /// Plays an audio file and returns a handle to it.
    pub fn play_file(&mut self, path: impl AsRef<Path>) -> Result<Sound> {
        self.open()?;
        let file = std::fs::File::open(path).context("Could not open the audio file")?;

        let sink = play(
            self.output.as_ref().expect("just opened").mixer(),
            BufReader::new(file),
        )
        .context("Could not decode/play the audio file")?;

        Ok(Sound { sink })
    }

    /// Plays audio data that is already in memory.
    pub fn play_data(&mut self, data: impl Into<Vec<u8>>) -> Result<Sound> {
        self.open()?;
        let sink = play(
            self.output.as_ref().expect("just opened").mixer(),
            Cursor::new(data.into()),
        )
        .context("Could not decode/play the audio data")?;

        Ok(Sound { sink })
    }

    /// Plays an already-decoded rodio source.
    pub fn play_source<S>(&mut self, source: S) -> Result<Sound>
    where
        S: Source<Item = f32> + Send + 'static,
    {
        self.open()?;
        let sink = Player::connect_new(self.output.as_ref().expect("just opened").mixer());
        sink.append(source);
        Ok(Sound { sink })
    }

    /// Creates a new player for live audio that arrives frame by frame
    /// Each player is mixed in with everything
    /// else and can be dropped to stop it.
    fn frame_player(&mut self, cmd_tx: &std::sync::mpsc::Sender<Command>) -> Result<FramePlayer> {
        self.open()?;
        let samples = Arc::new(SharedSamples::new(MAX_BUFFERED_SAMPLES));
        let sink = Player::connect_new(self.output.as_ref().expect("just opened").mixer());
        sink.append(FrameSource::new(Arc::clone(&samples)));

        let id = self.next_player_id;
        self.next_player_id += 1;
        self.frame_players.insert(
            id,
            FramePlayerSlot {
                sink: Some(sink),
                samples: Arc::clone(&samples),
                overflows: 0,
            },
        );

        Ok(FramePlayer {
            id,
            samples,
            cmd_tx: cmd_tx.clone(),
        })
    }

    /// Starts recording the default or chosen microphone, drop the
    /// handle to stop it.
    fn microphone(&mut self, cmd_tx: &std::sync::mpsc::Sender<Command>) -> Result<Microphone> {
        self.microphone_with(cmd_tx, None)
    }

    /// The same, but it can play the recording back while it records.
    fn microphone_with(
        &mut self,
        cmd_tx: &std::sync::mpsc::Sender<Command>,
        monitor: Option<MicMonitor>,
    ) -> Result<Microphone> {
        let device = match &self.input_device {
            Some(device) => device.clone(),
            None => default_input_device().context("There is no default microphone")?,
        };

        let config = device
            .default_input_config()
            .context("Could not read the microphone's format")?;

        let samples = Arc::new(MicSamples {
            monitor,
            ..Default::default()
        });
        let stream = build_mic_stream(&device, &config, Arc::clone(&samples))?;
        stream.play().context("Could not start the microphone")?;

        let id = self.next_mic_id;
        self.next_mic_id += 1;
        self.mics.insert(
            id,
            MicSlot {
                stream: Some(stream),
                samples: Arc::clone(&samples),
                monitor: false,
            },
        );

        Ok(Microphone {
            id,
            samples,
            cmd_tx: cmd_tx.clone(),
        })
    }

    /// Records the microphone and plays it back right away, and writes how
    /// loud it is into the level (0.0 for silence, 1.0 for full volume).
    fn microphone_monitor(
        &mut self,
        cmd_tx: &std::sync::mpsc::Sender<Command>,
        level: Arc<VolumeCell>,
    ) -> Result<MicrophoneMonitor> {
        // The recording goes into the same buffer the call players use, so
        // the test sounds like a call sounds.
        let playback = Arc::new(SharedSamples::with_target(
            MAX_BUFFERED_SAMPLES,
            jitter_target_for(MONITOR_JITTER_TARGET_MILLIS),
        ));
        let microphone = self.microphone_with(
            cmd_tx,
            Some(MicMonitor {
                playback: Arc::clone(&playback),
                level,
                gain: Mutex::new(MicGain::default()),
            }),
        )?;
        // The microphone runs now, so it counts as keeping the output busy
        // and the idle check leaves the output open during the test.
        if let Some(slot) = self.mics.get_mut(&microphone.id) {
            slot.monitor = true;
        }

        self.open()?;
        let sink = Player::connect_new(self.output.as_ref().expect("just opened").mixer());
        sink.append(FrameSource::new(playback));

        Ok(MicrophoneMonitor {
            _microphone: microphone,
            _sound: Sound { sink },
        })
    }

    /// True while a microphone test runs, so the output is not closed.
    fn monitor_open(&self) -> bool {
        self.mics.values().any(|slot| slot.monitor)
    }

    /// Whether live call players are waiting for a working device, so a
    /// lost output should be retried even without new requests coming in.
    fn frame_players_open(&self) -> bool {
        !self.frame_players.is_empty()
    }

    /// Stops the capture of a dropped microphone handle.
    fn stop_microphone(&mut self, id: u64) {
        self.mics.remove(&id);
    }

    /// Stops the frame player of a dropped handle.
    fn stop_frame_player(&mut self, id: u64) {
        self.frame_players.remove(&id);
    }

    /// Refreshes both device lists for synchronous readers, pinging
    /// `devices_changed` only if a device actually joined or left one of
    /// them, so a quiet system doesn't wake the frontend up every poll.
    fn report_devices(&mut self) {
        let output_changed = update_device_cell(
            &self.output_devices,
            &mut self.output_reported,
            devices(DeviceKind::Output),
        );
        let input_changed = update_device_cell(
            &self.input_devices,
            &mut self.input_reported,
            devices(DeviceKind::Input),
        );

        if output_changed || input_changed {
            self.devices_changed.send_replace(());
        }
    }

    /// Publishes which device each direction is set to, pinging
    /// `devices_changed` only when that actually changed. Cheap enough to
    /// run on every poll, so the frontend never has to ask.
    fn report_choices(&mut self) {
        let output = self
            .output_device
            .as_ref()
            .map(device_name)
            .unwrap_or_else(|| DEFAULT_CHOICE_NAME.into());
        let input = self
            .input_device
            .as_ref()
            .map(device_name)
            .unwrap_or_else(|| DEFAULT_CHOICE_NAME.into());

        let mut changed = false;

        if *self.output_choice.get() != output {
            self.output_choice.set(output);
            changed = true;
        }

        if *self.input_choice.get() != input {
            self.input_choice.set(input);
            changed = true;
        }

        if changed {
            self.devices_changed.send_replace(());
        }
    }
}

/// Stores `fresh` into `cell` and returns whether it differs (by name) from
/// what `reported` last held, updating `reported` either way. Pulled out of
/// [`Audio::report_devices`] so the dedup logic is testable without a real
/// sound device.
fn update_device_cell(
    cell: &Shared<Vec<AudioDeviceDescription>>,
    reported: &mut Vec<String>,
    fresh: Vec<AudioDeviceDescription>,
) -> bool {
    let names = names_of(&fresh);
    if *reported == names {
        return false;
    }

    *reported = names;
    cell.set(fresh);
    true
}

/// A sound that is playing right now. It keeps playing until the handle
/// is dropped or the sound ends.
pub struct Sound {
    sink: Player,
}

impl Sound {
    /// Sets how loud this sound is. 0.0 is silent, 1.0 is normal, anything
    /// above boosts it.
    pub fn set_volume(&self, volume: f32) {
        self.sink.set_volume(volume);
    }

    /// Pauses this sound until it is played again.
    pub fn pause(&self) {
        self.sink.pause();
    }

    /// Resumes a paused sound.
    pub fn play(&self) {
        self.sink.play();
    }

    /// Stops the sound immediately
    pub fn stop(self) {
        // Dropping the sink stops playback so we just drop self
        // I'm so proud of this
    }

    /// Lets the sound keep playing to the end even after this handle is
    /// dropped, for fire-and-forget playback where nothing holds onto the
    /// handle. Without this, dropping the handle stops the sound dead
    pub fn detach(self) {
        self.sink.detach();
    }
}

/// Audio that is usable from async code.
///
/// Audio may not cross threads, so the real one sits on its own thread
/// and this handle forwards requests to it through a channel. From the
/// outside it looks just like the real thing.
///
/// Keep one alive as long as you want to make sounds.
#[derive(Clone)]
pub struct AudioThread {
    /// The end of the channel the audio thread listens to. As long as
    /// this lives, the thread lives.
    cmd_tx: std::sync::mpsc::Sender<Command>,
    /// The output device list as of the last poll. Read it synchronously
    /// with [`Self::output_devices`] instead of asking for it.
    output_devices: SharedAudioDevices,
    /// Same as `output_devices`, for input.
    input_devices: SharedAudioDevices,
    /// The output device that is set right now, read it synchronously with
    /// [`Self::output_choice`].
    output_choice: SharedAudioChoice,
    /// Same as `output_choice`, for input.
    input_choice: SharedAudioChoice,
    /// Ticks whenever a device list or a chosen device changed, so a
    /// long-idle UI knows to wake up and re-read them.
    devices_changed: watch::Receiver<()>,
}

impl std::fmt::Debug for AudioThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AudioThread")
    }
}

/// The requests that can be sent to the little audio thread.
enum Command {
    FramePlayer {
        reply: oneshot::Sender<Result<FramePlayer>>,
    },
    PlayFile {
        path: PathBuf,
        reply: oneshot::Sender<Result<Sound>>,
    },
    PlayData {
        data: Vec<u8>,
        reply: oneshot::Sender<Result<Sound>>,
    },
    PlaySource {
        source: Box<dyn Source<Item = f32> + Send + Sync>,
        reply: oneshot::Sender<Result<Sound>>,
    },
    Microphone {
        reply: oneshot::Sender<Result<Microphone>>,
    },
    /// Answers over a plain channel, so the caller can wait for it without
    /// a runtime.
    MicrophoneMonitor {
        level: Arc<VolumeCell>,
        reply: std::sync::mpsc::Sender<Result<MicrophoneMonitor>>,
    },
    StopMicrophone {
        id: u64,
    },
    StopFramePlayer {
        id: u64,
    },
    /// `None` for the device means "follow the system default" again.
    SetOutputDevice {
        device: Option<cpal::Device>,
    },
    SetInputDevice {
        device: Option<cpal::Device>,
    },
}

impl AudioThread {
    /// Starts the audio thread. Do this once and keep the handle around,
    /// clone it wherever needed.
    pub fn start() -> Result<Self> {
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        // Just used to find out whether the connection worked, the thread
        // answers actual requests through the oneshots in the commands.
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        // Cloned into every Microphone so it can announce its own death.
        let stop_tx = cmd_tx.clone();

        // Enumerating devices needs no open connection, so this runs here
        // on the caller's thread: by the time `start` returns, a reader
        // already has a real list instead of a placeholder.
        let output_devices = Arc::new(Shared::new(devices(DeviceKind::Output)));
        let input_devices = Arc::new(Shared::new(devices(DeviceKind::Input)));
        // Nothing is pinned yet, both directions follow the system default.
        let output_choice = Arc::new(Shared::new(DEFAULT_CHOICE_NAME.into()));
        let input_choice = Arc::new(Shared::new(DEFAULT_CHOICE_NAME.into()));
        let (devices_changed_tx, devices_changed_rx) = watch::channel(());

        let output_devices_bg = output_devices.clone();
        let input_devices_bg = input_devices.clone();
        let output_choice_bg = output_choice.clone();
        let input_choice_bg = input_choice.clone();

        std::thread::Builder::new()
            .name("deplace-audio".into())
            .spawn(move || {
                // No device is opened here: the audio thread always starts,
                // even on a machine with no sound device at all, and opens
                // (and reopens) the device lazily as sounds are requested.
                let mut audio = Audio::new(
                    output_devices_bg,
                    input_devices_bg,
                    output_choice_bg,
                    input_choice_bg,
                    devices_changed_tx,
                );

                drop(init_tx.send(Ok(())));

                // Answer requests until everyone is gone (last handle
                // dropped). Between requests, poll for device changes so
                // plugging/unplugging headphones or switching the system
                // default is picked up without restarting anything.
                // Nobody listening to the answer anymore is fine, the
                // sound happens either way. Or does it? I'm going crazy over here
                loop {
                    match cmd_rx.recv_timeout(POLL_INTERVAL) {
                        Ok(command) => match command {
                            Command::FramePlayer { reply } => {
                                drop(reply.send(audio.frame_player(&stop_tx)));
                            }
                            Command::PlayFile { path, reply } => {
                                drop(reply.send(audio.play_file(path)));
                            }
                            Command::PlayData { data, reply } => {
                                drop(reply.send(audio.play_data(data)));
                            }
                            Command::PlaySource { source, reply } => {
                                drop(reply.send(audio.play_source(source)));
                            }
                            Command::Microphone { reply } => {
                                drop(reply.send(audio.microphone(&stop_tx)));
                            }
                            Command::MicrophoneMonitor { level, reply } => {
                                drop(reply.send(audio.microphone_monitor(&stop_tx, level)));
                            }
                            Command::StopMicrophone { id } => {
                                audio.stop_microphone(id);
                            }
                            Command::StopFramePlayer { id } => {
                                audio.stop_frame_player(id);
                            }
                            Command::SetOutputDevice { device } => {
                                audio.set_output_device(device);
                            }
                            Command::SetInputDevice { device } => {
                                audio.set_input_device(device);
                            }
                        },
                        // Idle: check whether the world of sound changed.
                        Err(RecvTimeoutError::Timeout) => {
                            audio.report_devices();
                            audio.report_choices();
                            if audio.default_output_changed() {
                                audio.rebuild_output();
                            }
                            if audio.default_input_changed() {
                                audio.rebuild_mics();
                            }
                            // Revive microphones whose stream could not be
                            // opened before, and reopen a lost output.
                            if audio.mics.values().any(|slot| slot.stream.is_none()) {
                                audio.rebuild_mics();
                            }
                            if audio.output.is_none() && audio.frame_players_open() {
                                audio.rebuild_output();
                            }
                            // A stream can stay open and still play nothing
                            if audio.output.is_some() && audio.output_stalled() {
                                audio.stalled_polls += 1;

                                if audio.stalled_polls >= 2 {
                                    audio.stalled_polls = 0;
                                    event!(
                                        Level::WARN,
                                        "The sound output stopped playing, reopening it"
                                    );
                                    audio.rebuild_output();
                                }
                            } else {
                                audio.stalled_polls = 0;
                            }
                            // Sitting on a sound device while nothing is
                            // happening keeps its cpal worker thread around,
                            // and maybe it breaks during a system suspend
                            // spins on a single core forever. Kill it
                            if audio.output.is_some()
                                && !audio.frame_players_open()
                                && !audio.monitor_open()
                                && audio.last_output_use.elapsed() >= OUTPUT_IDLE_CLOSE_AFTER
                            {
                                event!(
                                    Level::DEBUG,
                                    "Closing the sound output after {}s idle",
                                    audio.last_output_use.elapsed().as_secs()
                                );
                                audio.close_output();
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .context("Could not spawn the audio thread")?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                cmd_tx,
                output_devices,
                input_devices,
                output_choice,
                input_choice,
                devices_changed: devices_changed_rx,
            }),
            Ok(Err(error)) => Err(anyhow!("Could not connect to the sound device: {error}")),
            Err(_) => Err(anyhow!("The audio thread died before it could start")),
        }
    }

    /// Like [`Self::frame_player`], but blocking, for the pump thread.
    pub fn frame_player_blocking(&self) -> Result<FramePlayer> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.cmd_tx
            .send(Command::FramePlayer { reply: reply_tx })
            .context("The audio thread is gone")?;
        reply_rx
            .blocking_recv()
            .context("The audio thread died mid-request")?
    }

    /// Creates a new player for live audio, like one call participant.
    pub async fn frame_player(&self) -> Result<FramePlayer> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.cmd_tx
            .send(Command::FramePlayer { reply: reply_tx })
            .context("The audio thread is gone")?;

        reply_rx
            .await
            .context("The audio thread died mid-request")?
    }

    /// Plays an audio file.
    pub async fn play_file(&self, path: impl Into<PathBuf>) -> Result<Sound> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.cmd_tx
            .send(Command::PlayFile {
                path: path.into(),
                reply: reply_tx,
            })
            .context("The audio thread is gone")?;

        reply_rx
            .await
            .context("The audio thread died mid-request")?
    }

    /// Plays audio data that is already in memory.
    pub async fn play_data(&self, data: impl Into<Vec<u8>>) -> Result<Sound> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.cmd_tx
            .send(Command::PlayData {
                data: data.into(),
                reply: reply_tx,
            })
            .context("The audio thread is gone")?;

        reply_rx
            .await
            .context("The audio thread died mid-request")?
    }

    /// Plays an already-decoded source.
    pub async fn play_source<S>(&self, source: S) -> Result<Sound>
    where
        S: Source<Item = f32> + Send + Sync + 'static,
    {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.cmd_tx
            .send(Command::PlaySource {
                source: Box::new(source),
                reply: reply_tx,
            })
            .context("The audio thread is gone")?;

        reply_rx
            .await
            .context("The audio thread died mid-request")?
    }

    /// Starts recording the default microphone, drop the handle to stop it.
    pub async fn microphone(&self) -> Result<Microphone> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.cmd_tx
            .send(Command::Microphone { reply: reply_tx })
            .context("The audio thread is gone")?;

        reply_rx
            .await
            .context("The audio thread died mid-request")?
    }

    /// Records the microphone and plays it back right away, and writes how
    /// loud it is into the level. This waits for the sound device, so call it
    /// away from the UI thread.
    pub fn start_microphone_monitor(&self, level: Arc<VolumeCell>) -> Result<MicrophoneMonitor> {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();

        self.cmd_tx
            .send(Command::MicrophoneMonitor {
                level,
                reply: reply_tx,
            })
            .context("The audio thread is gone")?;

        reply_rx
            .recv()
            .context("The audio thread died mid-request")?
    }

    /// Switches the sounds to another output device, or back to the
    /// system default when `device` is `None`. Live call audio survives
    /// the switch, already playing one-shot sounds stop.
    ///
    /// Returns right away. Effects of the command can be seen through
    /// [`Self::output_choice`] and [`Self::devices_changed`].
    pub fn set_output_device(&self, device: Option<cpal::Device>) -> Result<()> {
        self.cmd_tx
            .send(Command::SetOutputDevice { device })
            .context("The audio thread is gone")
    }

    /// Switches recording to another input device, or back to the system
    /// default when `device` is `None`. Open microphones keep working.
    ///
    /// Returns right away, like [`Self::set_output_device`].
    pub fn set_input_device(&self, device: Option<cpal::Device>) -> Result<()> {
        self.cmd_tx
            .send(Command::SetInputDevice { device })
            .context("The audio thread is gone")
    }

    /// The cell holding the output device list, read synchronously with no
    /// request to the audio thread. Cheap to clone and keep around; reading
    /// it later always sees the latest list.
    pub fn output_devices(&self) -> SharedAudioDevices {
        self.output_devices.clone()
    }

    /// Same as [`Self::output_devices`], for input.
    pub fn input_devices(&self) -> SharedAudioDevices {
        self.input_devices.clone()
    }

    /// The output device that is set right now, named like the entries of
    /// [`Self::output_devices`], so the entry to mark can be looked up
    /// without asking the audio thread. Always holds a name that is in the
    /// list, [`DEFAULT_CHOICE_NAME`] while following the system default.
    pub fn output_choice(&self) -> SharedAudioChoice {
        self.output_choice.clone()
    }

    /// Same as [`Self::output_choice`], for input.
    pub fn input_choice(&self) -> SharedAudioChoice {
        self.input_choice.clone()
    }

    /// Ticks whenever a device list from [`Self::output_devices`] or
    /// [`Self::input_devices`] changed, or a chosen device from
    /// [`Self::output_choice`] or [`Self::input_choice`] did, so a UI that
    /// is otherwise idle knows to wake up and go read them again. Carries no
    /// payload; the point is to be cheap to ignore almost always and cheap
    /// to subscribe to more than once.
    pub fn devices_changed(&self) -> watch::Receiver<()> {
        self.devices_changed.clone()
    }
}

/// A sound device as a settings menu sees it. The name is shown, the
/// device is handed back when switching devices.
#[derive(Clone)]
pub struct AudioDeviceDescription {
    pub name: String,
    /// `None` means "use the system default".
    pub device: Option<cpal::Device>,
}

impl std::fmt::Debug for AudioDeviceDescription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceDescription")
            .field("name", &self.name)
            .finish()
    }
}

impl PartialEq for AudioDeviceDescription {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for AudioDeviceDescription {}

impl std::hash::Hash for AudioDeviceDescription {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

impl AudioDeviceDescription {
    /// The "follow the system default" choice for a device list.
    pub fn default_choice() -> Self {
        Self {
            name: DEFAULT_CHOICE_NAME.into(),
            device: None,
        }
    }
}

/// The entry name a device list uses for whatever the system picks, and
/// what [`SharedAudioChoice`] holds while following the system default.
pub const DEFAULT_CHOICE_NAME: &str = "System default";

/// Every output device that exists right now, plus the default choice.
pub fn output_devices() -> Vec<AudioDeviceDescription> {
    devices(DeviceKind::Output)
}

/// Every input device that exists right now, plus the default choice.
pub fn input_devices() -> Vec<AudioDeviceDescription> {
    devices(DeviceKind::Input)
}

/// How the sound server names the loopback that records whatever is being
/// played into a device, `Monitor of MOMENTUM 4` for instance.
const MONITOR_PREFIX: &str = "Monitor of ";
/// The PipeWire host's own devices for "whatever the system picked", one
/// per role.
const DEFAULT_DEVICE_NAMES: [&str; 3] = ["default_sink", "default_input", "default_output"];

/// Which direction a device list is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    /// The devices that make sound.
    Output,
    /// The devices that record it.
    Input,
}

/// The device list of one direction, as it is right now, under the names
/// the desktop shows.
fn devices(kind: DeviceKind) -> Vec<AudioDeviceDescription> {
    let output = kind == DeviceKind::Output;
    let mut list = vec![AudioDeviceDescription::default_choice()];

    // The host has to outlive the devices it hands out.
    let Ok(found) = with_host(|host| host.devices()) else {
        return list;
    };

    for device in found {
        let usable = match output {
            true => device.supports_output(),
            false => device.supports_input(),
        };
        if !usable {
            continue;
        }

        let name = device_name(&device);
        if name.starts_with(MONITOR_PREFIX)
            || DEFAULT_DEVICE_NAMES.contains(&name.as_str())
            || list.iter().any(|listed| listed.name == name)
        {
            continue;
        }

        list.push(AudioDeviceDescription {
            name,
            device: Some(device),
        });
    }

    list
}

/// The names of a device list, which is what a change is judged by.
fn names_of(devices: &[AudioDeviceDescription]) -> Vec<String> {
    devices.iter().map(|device| device.name.clone()).collect()
}

/// A running microphone recording, drop the handle to stop it.
pub struct Microphone {
    /// Which stream this handle belongs to.
    id: u64,
    samples: Arc<MicSamples>,
    /// To tell the audio thread this handle is gone.
    cmd_tx: std::sync::mpsc::Sender<Command>,
}

impl Drop for Microphone {
    /// Stops the recording when the last handle goes away.
    fn drop(&mut self) {
        drop(self.cmd_tx.send(Command::StopMicrophone { id: self.id }));
    }
}

impl Microphone {
    /// Takes everything recorded since the last call, empty if nothing is new.
    pub fn pop(&self) -> Vec<f32> {
        let mut queue = self
            .samples
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        queue.drain(..).collect()
    }

    /// Throws away everything recorded but not yet read.
    pub fn clear(&self) {
        self.samples
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// Stops buffering new audio until this is called with false.
    pub fn set_muted(&self, muted: bool) {
        self.samples.muted.store(muted, Ordering::Relaxed);
        if muted {
            self.clear();
        }
    }

    /// Whether audio is currently being ignored instead of buffered.
    pub fn is_muted(&self) -> bool {
        self.samples.muted.load(Ordering::Relaxed)
    }

    /// How often incoming sound had to be thrown away because it was not read fast enough.
    pub fn overflows(&self) -> u64 {
        self.samples.overflows.load(Ordering::Relaxed)
    }
}

/// A microphone that is played back on the output while it records, so you
/// can hear yourself. Dropping it stops both.
pub struct MicrophoneMonitor {
    /// Dropping the sound stops the playback.
    _sound: Sound,
    /// Dropping the microphone stops the recording.
    _microphone: Microphone,
}

/// The average volume of a chunk of sound, 0.0 for silence.
fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Turns an average volume into 0.0 for silence and 1.0 for full volume,
/// spread over the 60 dB between the noise floor and the top of the scale.
fn loudness(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-4).log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// The buffer cpal fills and the microphone handle reads from.
#[derive(Default)]
struct MicSamples {
    queue: Mutex<VecDeque<f32>>,
    /// True while recording is paused and incoming sound is thrown away.
    muted: AtomicBool,
    overflows: AtomicU64,
    /// Set while the recording is played back, as in the microphone test.
    monitor: Option<MicMonitor>,
}

/// Where a tested microphone plays back, and where its volume is reported.
struct MicMonitor {
    playback: Arc<SharedSamples>,
    level: Arc<VolumeCell>,
    /// The same evening-out the call applies, so the test sounds like the call.
    gain: Mutex<MicGain>,
}

impl MicMonitor {
    /// Adds one recorded chunk to the playback buffer and reports how loud
    /// it is.
    fn push(&self, mono: &[f32]) {
        let mut stereo: Vec<f32> = mono.iter().flat_map(|&sample| [sample, sample]).collect();

        // Every sample is doubled, so the average volume is the microphone's.
        self.gain
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .apply(&mut stereo);

        self.level.set(loudness(rms(&stereo)));

        let mut producer = self
            .playback
            .producer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (pushed, _remainder) = producer.push_partial_slice(&stereo);
        if pushed.len() < stereo.len() {
            self.playback.overflows.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// How much the microphone buffers before it hands samples over, 10 ms of
/// 48 kHz, which is also the frame size the call sends in.
const MIC_BUFFER_FRAMES: u32 = 480;

/// Builds the cpal capture stream that fills the buffer with whatever the device says.
fn build_mic_stream(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    samples: Arc<MicSamples>,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels()).max(1);
    let sample_rate = config.sample_rate();
    let mut stream_config = config.config();
    stream_config.buffer_size = cpal::BufferSize::Fixed(MIC_BUFFER_FRAMES);

    // One arm per sample format, all ending up in the same mono f32 queue.
    // Microphones report anything from 8 bit integers to 32 bit float.
    let stream = match config.sample_format() {
        cpal::SampleFormat::I8 => {
            mic_stream::<i8>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::I16 => {
            mic_stream::<i16>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::I24 => {
            mic_stream::<cpal::I24>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::I32 => {
            mic_stream::<i32>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::I64 => {
            mic_stream::<i64>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::U8 => {
            mic_stream::<u8>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::U16 => {
            mic_stream::<u16>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::U24 => {
            mic_stream::<cpal::U24>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::U32 => {
            mic_stream::<u32>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::U64 => {
            mic_stream::<u64>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::F32 => {
            mic_stream::<f32>(device, &stream_config, channels, sample_rate, &samples)
        }
        cpal::SampleFormat::F64 => {
            mic_stream::<f64>(device, &stream_config, channels, sample_rate, &samples)
        }
        other => {
            return Err(anyhow!(
                "The microphone speaks an unsupported format: {other:?}"
            ));
        }
    }
    .context("Could not open the microphone")?;

    Ok(stream)
}

/// Opens the microphone for one sample format, turning its samples into the
/// f32 the rest of the app works with.
fn mic_stream<T>(
    device: &cpal::Device,
    stream_config: &cpal::StreamConfig,
    channels: usize,
    sample_rate: u32,
    samples: &Arc<MicSamples>,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + 'static,
    f32: cpal::FromSample<T>,
{
    let samples = Arc::clone(samples);

    device
        .build_input_stream(
            stream_config.clone(),
            move |data: &[T], _| {
                let chunk: Vec<f32> = data
                    .iter()
                    .map(|&sample| cpal::Sample::from_sample(sample))
                    .collect();
                push_mic_chunk(&chunk, channels, sample_rate, &samples);
            },
            move |error| event!(Level::WARN, "The microphone misbehaved: {error}"),
            None,
        )
        .context("Could not open the microphone")
}

/// Mixes one captured chunk down to mono 48 kHz and buffers it.
fn push_mic_chunk(chunk: &[f32], channels: usize, sample_rate: u32, samples: &Arc<MicSamples>) {
    if samples.muted.load(Ordering::Relaxed) || chunk.is_empty() {
        return;
    }

    let mono: Vec<f32> = chunk
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();

    let converted = resample(&mono, sample_rate);

    if let Some(monitor) = &samples.monitor {
        monitor.push(&converted);
    }

    let mut queue = samples
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    // Drop the oldest samples if too much piles up, so a microphone nobody
    // reads from cannot eat all the memory.
    if queue.len() + converted.len() > MAX_BUFFERED_SAMPLES {
        let excess = (queue.len() + converted.len()).saturating_sub(MAX_BUFFERED_SAMPLES);
        let to_drop = excess.min(queue.len());
        queue.drain(..to_drop);
        samples.overflows.fetch_add(1, Ordering::Relaxed);
    }

    queue.extend(converted);
}

/// A player for live audio, like one participant in a call.
///
/// Push received frames into it and the player handles the rest. Frames
/// are mixed down to stereo and resampled to 48 kHz.
pub struct FramePlayer {
    /// Which sink-slots this handle belongs to, on the audio thread.
    id: u64,
    samples: Arc<SharedSamples>,
    /// To tell the audio thread this handle is gone.
    cmd_tx: std::sync::mpsc::Sender<Command>,
}

impl Drop for FramePlayer {
    /// Stops the call audio when the last handle goes away.
    fn drop(&mut self) {
        drop(self.cmd_tx.send(Command::StopFramePlayer { id: self.id }));
    }
}

/// The loudness our microphone is brought to, on the scale the meter uses.
const MIC_TARGET_LOUDNESS: f32 = 0.8;
/// How much of the way the gain moves per frame, slow enough to stay unheard.
const MIC_GAIN_STEP: f32 = 0.05;
/// The gain range we allow on our own input, 12 dB quieter to 12 dB louder.
const MIN_MIC_GAIN: f32 = 0.25;
const MAX_MIC_GAIN: f32 = 4.0;

/// Evens out our own microphone, so we sound about as loud as everyone else
/// whatever device and system gain we happen to record with.
pub struct MicGain {
    /// The gain the last frame was given.
    gain: f32,
}

impl Default for MicGain {
    /// Starts at full level, the first frames move it to where it belongs.
    fn default() -> Self {
        Self { gain: 1.0 }
    }
}

impl MicGain {
    /// Turns one chunk of recorded sound towards the target loudness, in
    /// place. The gain moves slowly, so nobody hears it change.
    pub fn apply(&mut self, samples: &mut [f32]) {
        let level = loudness(rms(samples));
        if level <= 0.0 {
            // Silence says nothing about how loud we are, keep the gain.
            return;
        }

        // The loudness scale spreads 60 dB over its whole range and 20 dB is a
        // factor of ten, so one step of the scale is three steps on the gain
        // in powers of ten.
        let wanted = 10.0_f32
            .powf((MIC_TARGET_LOUDNESS - level) * 3.0)
            .clamp(MIN_MIC_GAIN, MAX_MIC_GAIN);
        self.gain += (wanted - self.gain) * MIC_GAIN_STEP;

        for sample in samples.iter_mut() {
            *sample = (*sample * self.gain).clamp(-1.0, 1.0);
        }
    }
}

impl FramePlayer {
    /// Hands one received frame to the player. That is all you ever have to
    /// do, the player takes care of the rest. Cheap and never blocks, so
    /// call it the moment a frame arrives.
    pub fn push(&self, frame: &AudioFrame<'_>) {
        let converted = frame_to_stereo_48k(frame);
        if converted.is_empty() {
            return;
        }

        // The ring is shared with the sound device's callback thread, so
        // this never locks anything the callback touches: producers only
        // coordinate among themselves.
        let mut producer = self
            .samples
            .producer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // Whatever does not fit is dropped: the buffer is full, meaning
        // the listener is already `MAX_BUFFERED_SAMPLES` behind the call,
        // and adding more only grows the delay. Count it so problems are
        // visible through `overflows()`.
        let (pushed, _remainder) = producer.push_partial_slice(&converted);
        if pushed.len() < converted.len() {
            self.samples.overflows.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Throws away buffered audio; the player refills to the jitter target.
    pub fn clear(&self) {
        let mut consumer = self
            .samples
            .consumer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while consumer.pop().is_ok() {}
        self.samples.filling.store(true, Ordering::Relaxed);
    }

    /// How many milliseconds of audio sit in the buffer, how far the
    /// played sound lags behind what was received. Handy for debugging.
    pub fn buffered_millis(&self) -> u64 {
        // The consumer side is the sound callback; take the count from the
        // producer side instead, where `slots()` (free space) is available:
        // occupied = capacity - free. A debug helper, so a slightly racy
        // reading is fine.
        let len = {
            let producer = self
                .samples
                .producer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            producer.buffer().capacity() - producer.slots()
        };

        len as u64 * 1000 / (OUTPUT_SAMPLE_RATE as u64 * OUTPUT_CHANNELS as u64)
    }

    /// How often the sound device wanted samples and the buffer was empty.
    pub fn underruns(&self) -> u64 {
        self.samples.underruns.load(Ordering::Relaxed)
    }

    /// How often incoming frames had to be thrown away because the buffer
    /// was full.
    pub fn overflows(&self) -> u64 {
        self.samples.overflows.load(Ordering::Relaxed)
    }

    /// Sets the playback volume; survives sink swaps, never locks.
    pub fn set_volume(&self, volume: f32) {
        self.samples
            .volume
            .store(volume.to_bits(), Ordering::Relaxed);
    }

    /// Pauses this player until it is played again.
    pub fn pause(&self) {
        self.samples.paused.store(true, Ordering::Relaxed);
    }

    /// Resumes a paused player.
    pub fn play(&self) {
        self.samples.paused.store(false, Ordering::Relaxed);
    }
}

/// Ring buffer between the call pumps and the callback; lock-free to read.
struct SharedSamples {
    /// Producer half, shared by the call pump and `clear`.
    producer: Mutex<Producer<f32>>,
    /// Consumer half, read only by the sound device's callback.
    consumer: Mutex<Consumer<f32>>,
    /// Samples to buffer before playback starts or resumes, smoothing jitter.
    jitter_target: AtomicU32,
    /// True while refilling to `jitter_target`; the callback plays silence then.
    filling: AtomicBool,
    /// True while the buffer ran dry mid-playback.
    underrunning: AtomicBool,
    underruns: AtomicU64,
    overflows: AtomicU64,
    /// Playback volume, atomic so the callback never locks; survives sink swaps.
    volume: AtomicU32,
    /// True while playback is paused and silence is played instead.
    paused: AtomicBool,
}

impl SharedSamples {
    /// An empty buffer that fits `capacity` samples (stereo-interleaved),
    /// refilling to `jitter_target` samples before it starts playing.
    fn with_target(capacity: usize, jitter_target: usize) -> Self {
        let (producer, consumer) = RingBuffer::new(capacity.max(2).max(jitter_target + 1));
        Self {
            producer: Mutex::new(producer),
            consumer: Mutex::new(consumer),
            jitter_target: AtomicU32::new(jitter_target as u32),
            filling: AtomicBool::new(true),
            underrunning: AtomicBool::new(false),
            underruns: AtomicU64::new(0),
            overflows: AtomicU64::new(0),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            paused: AtomicBool::new(false),
        }
    }

    /// An empty buffer that fits `capacity` samples (stereo-interleaved)
    /// with the default jitter target of [`JITTER_TARGET_MILLIS`].
    fn new(capacity: usize) -> Self {
        Self::with_target(capacity, jitter_target_for(JITTER_TARGET_MILLIS))
    }
}

/// How much audio to buffer before playback starts (or resumes).
const JITTER_TARGET_MILLIS: u64 = 80;

/// The same for the microphone test. Nothing travels over a network there,
/// so a short buffer is enough and you hear yourself sooner.
const MONITOR_JITTER_TARGET_MILLIS: u64 = 20;

/// Turns a length in milliseconds into that many stereo samples at 48 kHz.
const fn jitter_target_for(millis: u64) -> usize {
    (millis * OUTPUT_SAMPLE_RATE as u64 * OUTPUT_CHANNELS as u64 / 1000) as usize
}

/// Turns a LiveKit frame into the f32 stereo 48 kHz samples the device wants.
fn frame_to_stereo_48k(frame: &AudioFrame<'_>) -> Vec<f32> {
    let channels = frame.num_channels.max(1) as usize;
    let samples: Vec<f32> = frame
        .data
        .iter()
        .map(|&sample| f32::from(sample) / f32::from(i16::MAX))
        .collect();

    if samples.len() != channels * frame.samples_per_channel.max(1) as usize {
        // Malformed frame, skipping it keeps a 10 ms hole instead
        event!(
            Level::WARN,
            "Skipping audio frame with wrong size: {} samples, {channels} channels",
            samples.len()
        );
        return Vec::new();
    }

    // To stereo: mono is played on both ears, more than two channels keep
    // the first two.
    let stereo: Vec<f32> = match channels {
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples,
        _ => samples
            .as_chunks::<2>()
            .0
            .iter()
            .flatten()
            .copied()
            .collect(),
    };

    resample(&stereo, frame.sample_rate)
}

/// Stretches or squeezes samples to exactly 48 kHz. Frames normally are
/// 48 kHz already, so this is almost always just a copy for the rare
/// source that sends something else.
fn resample(samples: &[f32], from_rate: u32) -> Vec<f32> {
    if from_rate == OUTPUT_SAMPLE_RATE || samples.is_empty() {
        return samples.to_vec();
    }

    let ratio = f64::from(OUTPUT_SAMPLE_RATE) / f64::from(from_rate);
    let out_len = (samples.len() as f64 * ratio) as usize;
    let step = f64::from(from_rate) / f64::from(OUTPUT_SAMPLE_RATE);

    (0..out_len)
        .map(|out_index| {
            // Mix the position between two neighboring samples to guess the
            // value at the new rate from the old ones.
            let position = out_index as f64 * step;
            let left = (position.floor() as usize).min(samples.len() - 1);
            let right = (left + 1).min(samples.len() - 1);
            let blend = position.fract() as f32;

            samples[left] * (1.0 - blend) + samples[right] * blend
        })
        .collect()
}

/// Feeds the sound device, jitter-buffering and bending its rate to keep level.
struct FrameSource {
    samples: Arc<SharedSamples>,
    /// Read position in input samples; advances by the adapted rate.
    read_pos: f64,
    /// How many input samples have been taken out of the ring so far.
    next_input: u64,
    /// The two input samples the output interpolates between.
    prev: f32,
    cur: Option<f32>,
}

impl FrameSource {
    fn new(samples: Arc<SharedSamples>) -> Self {
        Self {
            samples,
            read_pos: 0.0,
            next_input: 0,
            prev: 0.0,
            cur: None,
        }
    }

    /// Forgets the reading position, so a resumed player starts sampling
    /// at 1:1 again instead of carrying an old, wrong offset.
    fn reset_reader(&mut self) {
        self.read_pos = 0.0;
        self.next_input = 0;
        self.prev = 0.0;
        self.cur = None;
    }
}

/// How far the reading rate may bend from 1:1 (±5%), inaudible but enough
/// to walk a drifted buffer back to the target.
const MAX_RATE_ADJUST: f64 = 0.05;

impl Iterator for FrameSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.samples.paused.load(Ordering::Relaxed) {
            return Some(0.0);
        }

        // Atomic loads only: nothing in this path can be held up by
        // whoever pushes frames, which is the whole point. The Arc is
        // cloned out first, so the lock below never borrows `self` and
        // the reader state can be reset mid-method.
        let samples = std::sync::Arc::clone(&self.samples);
        let volume = f32::from_bits(samples.volume.load(Ordering::Relaxed));
        let mut consumer = samples
            .consumer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // Jitter buffer: while the ring has less than the target depth,
        // play silence WITHOUT consuming, so the buffer can actually
        // reach the target. The first delivery after that is smooth
        // instead of crackling through every delivery gap.
        let target = samples.jitter_target.load(Ordering::Relaxed) as f64;
        if samples.filling.load(Ordering::Relaxed) && (consumer.slots() as f64) < target {
            return Some(0.0);
        }
        samples.filling.store(false, Ordering::Relaxed);

        // Adapt the reading speed to the buffer level: fuller than the
        // target, catch up gently; emptier, hold back gently. A plain
        // proportional controller is enough — it settles just around the
        // target and never oscillates.
        let available = consumer.slots() as f64;
        let error = if target > 0.0 {
            ((available - target) / target).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let rate = 1.0 + (error * MAX_RATE_ADJUST).clamp(-MAX_RATE_ADJUST, MAX_RATE_ADJUST);

        // This output samples the input stream at `position`; the next
        // one samples at `position + rate`.
        let position = self.read_pos;
        self.read_pos += rate;

        // Have the two samples the position interpolates between: the
        // ones at floor(position) and floor(position) + 1.
        let whole = position.floor() as u64;
        while self.next_input <= whole + 1 {
            match consumer.pop() {
                Ok(sample) => {
                    self.prev = self.cur.take().unwrap_or(sample);
                    self.cur = Some(sample);
                    self.next_input += 1;
                }
                // Ran dry mid-frame: play silence, count it once, and go
                // back to refilling to the target. The reader resets, so
                // the position it never reached cannot skew later reads.
                Err(_) => {
                    samples.filling.store(true, Ordering::Relaxed);
                    if !samples.underrunning.swap(true, Ordering::Relaxed) {
                        samples.underruns.fetch_add(1, Ordering::Relaxed);
                    }
                    self.reset_reader();
                    return Some(0.0);
                }
            }
        }

        let t = position.fract() as f32;
        let previous = self.prev;
        let current = self.cur.unwrap_or(previous);
        samples.underrunning.store(false, Ordering::Relaxed);
        Some((previous * (1.0 - t) + current * t) * volume)
    }
}

impl Source for FrameSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        ChannelCount::new(OUTPUT_CHANNELS).expect("the output channel count is never zero")
    }

    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(OUTPUT_SAMPLE_RATE).expect("the output sample rate is never zero")
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

// Tests
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::let_underscore_must_use)]
mod tests {
    use super::*;

    /// A full ring drops the newest samples instead of growing.
    #[test]
    fn pushing_into_a_full_buffer_drops_and_counts() {
        let samples = SharedSamples::with_target(8, 4);

        let mut producer = samples.producer.lock().unwrap();
        assert_eq!(producer.push_partial_slice(&[1.0; 6]).0.len(), 6);
        // Only 2 of the 6 new samples fit.
        let (pushed, _rest) = producer.push_partial_slice(&[2.0; 6]);
        assert_eq!(pushed.len(), 2);
        drop(producer);

        let mut consumer = samples.consumer.lock().unwrap();
        let drained: Vec<f32> = std::iter::from_fn(|| consumer.pop().ok()).collect();
        assert_eq!(
            drained,
            vec![1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0],
            "old samples stay intact, overflow drops the newest"
        );
    }

    /// Clear empties the ring in one go.
    #[test]
    fn clear_empties_the_ring() {
        let samples = SharedSamples::new(64);

        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[0.5; 50]);
        }

        let player = FramePlayer {
            id: 0,
            samples: Arc::new(samples),
            cmd_tx: panic_command_channel(),
        };
        player.clear();

        let producer = player.samples.producer.lock().unwrap();
        assert_eq!(
            producer.slots(),
            producer.buffer().capacity(),
            "the ring is empty again"
        );
    }

    /// Volume rides along as an atomic, so the callback never locks.
    #[test]
    fn volume_round_trips_through_bits() {
        let samples = SharedSamples::with_target(16, 0);
        assert_eq!(f32::from_bits(samples.volume.load(Ordering::Relaxed)), 1.0);

        samples.volume.store(0.25_f32.to_bits(), Ordering::Relaxed);
        assert_eq!(f32::from_bits(samples.volume.load(Ordering::Relaxed)), 0.25);
    }

    /// Playback stays silent until the jitter target is reached, then reads.
    #[test]
    fn the_source_waits_for_the_jitter_target_then_underruns_once() {
        let samples = Arc::new(SharedSamples::with_target(16, 4));
        let mut source = FrameSource::new(std::sync::Arc::clone(&samples));

        // Below the target: silence, and nothing is consumed.
        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[0.75, 0.25]);
        }
        assert_eq!(source.next(), Some(0.0), "still filling");
        {
            let consumer = samples.consumer.lock().unwrap();
            assert_eq!(consumer.slots(), 2, "the filling silence consumed nothing");
        }

        // Reached the target: playback starts, consuming the pushed values
        // in order. The reader bends its rate a little (see
        // `MAX_RATE_ADJUST`), so exact equality is checked only where the
        // position sits on an integer.
        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[0.5, 1.0]);
        }
        let player_samples = vec![0.75f32, 0.25, 0.5, 1.0];
        for (n, expected) in player_samples.into_iter().enumerate() {
            let got = source.next().expect("playing");
            assert!(
                (got - expected).abs() < 0.06,
                "read {n}: {got} is not {expected}"
            );
        }

        // Dry: silence, and the underrun is counted exactly once per run.
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(samples.underruns.load(Ordering::Relaxed), 1);

        // One refilled sample is below the target: still waiting, and the
        // sample stays in the ring for when it can play.
        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[0.75]);
        }
        assert_eq!(source.next(), Some(0.0));
        {
            let consumer = samples.consumer.lock().unwrap();
            assert_eq!(consumer.slots(), 1, "kept for the resume");
        }

        // Refilled to the target: the underrun is over. Again tolerance
        // based, the rate bends away from 1:1 between pushes.
        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[1.0, -1.0, 2.0]);
        }
        let first = source.next().expect("playing again");
        assert!(
            (first - 0.75).abs() < 0.06,
            "the resumed read follows the fresh audio: {first}"
        );
        assert_eq!(samples.underruns.load(Ordering::Relaxed), 1);
        assert!(!samples.underrunning.load(Ordering::Relaxed));
    }

    /// Clearing the player does not just empty the ring: the jitter target
    /// applies again, so old audio is thrown away instead of replayed.
    #[test]
    fn clear_rearms_the_jitter_target() {
        let samples = SharedSamples::with_target(64, 4);
        {
            let mut producer = samples.producer.lock().unwrap();
            let _ = producer.push_partial_slice(&[0.5; 50]);
        }

        let player = FramePlayer {
            id: 0,
            samples: Arc::new(samples),
            cmd_tx: panic_command_channel(),
        };
        player.clear();

        assert!(player.samples.filling.load(Ordering::Relaxed));
        let mut source = FrameSource::new(std::sync::Arc::clone(&player.samples));
        assert_eq!(source.next(), Some(0.0), "nothing left to play");
        {
            let producer = player.samples.producer.lock().unwrap();
            assert_eq!(
                producer.slots(),
                producer.buffer().capacity(),
                "the ring is empty again"
            );
        }
    }

    /// A helper the tests should never trip: a FramePlayer whose command
    /// channel dies silently (nothing reads it).
    fn panic_command_channel() -> std::sync::mpsc::Sender<Command> {
        let (tx, _rx) = std::sync::mpsc::channel();
        tx
    }

    /// A device list as the frontend would see it, without needing hardware.
    fn fake_devices(names: &[&str]) -> Vec<AudioDeviceDescription> {
        names
            .iter()
            .map(|name| AudioDeviceDescription {
                name: (*name).into(),
                device: None,
            })
            .collect()
    }

    /// The very first update always counts as a change, since there is
    /// nothing to compare it against yet.
    #[test]
    fn the_first_update_fills_the_cell_and_counts_as_a_change() {
        let cell = Shared::new(Vec::new());
        let mut reported = Vec::new();

        let changed = update_device_cell(
            &cell,
            &mut reported,
            fake_devices(&["System default", "MOMENTUM 4"]),
        );

        assert!(changed);
        let list = cell.get();
        let names: Vec<&str> = list.iter().map(|device| device.name.as_str()).collect();
        assert_eq!(names, ["System default", "MOMENTUM 4"]);
    }

    /// An update only counts as a change when a name actually joined or
    /// left the list, so a quiet system doesn't ping the frontend every
    /// poll for no reason.
    #[test]
    fn an_update_only_changes_when_a_device_actually_changed() {
        let cell = Shared::new(Vec::new());
        let mut reported = Vec::new();
        update_device_cell(
            &cell,
            &mut reported,
            fake_devices(&["System default", "MOMENTUM 4"]),
        );

        let changed = update_device_cell(
            &cell,
            &mut reported,
            fake_devices(&["System default", "MOMENTUM 4"]),
        );
        assert!(!changed, "the same list again is not a change");

        let changed = update_device_cell(
            &cell,
            &mut reported,
            fake_devices(&["System default", "MOMENTUM 4", "Navi HDMI"]),
        );
        assert!(changed, "a new device is a change");

        let list = cell.get();
        let names: Vec<&str> = list.iter().map(|device| device.name.as_str()).collect();
        assert_eq!(names, ["System default", "MOMENTUM 4", "Navi HDMI"]);
    }
}
