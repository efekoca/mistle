//! Plays through PulseAudio's own library, which PipeWire answers too. It is opened only when it is
//! needed, as a desktop may lack it.

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use effects_core::cat::purr::{Output, Player, RATE, Sample};
use libloading::Library;

use super::Loop;

pub static OUTPUT: Output = Output::silent();

/// What waits in the server to be heard, in bytes.
const AHEAD: u32 = (RATE * 2 * 80 / 1000) as u32;
/// How long the server may take to answer.
const PATIENCE: Duration = Duration::from_secs(1);
/// The number of nothing.
const NONE: u32 = u32::MAX;
const S16LE: c_int = 3;
/// Doesn't start a server where none runs.
const NO_SPAWN: c_int = 1;

type Result<T> = std::result::Result<T, String>;

/// Its own types, only ever pointed at.
type Opaque = *mut c_void;

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct ChannelMap {
    channels: u8,
    map: [c_int; 32],
}

#[repr(C)]
struct Volume {
    channels: u8,
    values: [u32; 32],
}

/// How long the server's buffer is, in bytes.
#[repr(C)]
struct Attributes {
    most: u32,
    target: u32,
    before_start: u32,
    least_request: u32,
    fragment: u32,
}

/// The beginning of `pa_source_info`.
#[repr(C)]
struct Source {
    name: *const c_char,
    index: u32,
    description: *const c_char,
    spec: SampleSpec,
    map: ChannelMap,
    module: u32,
    volume: Volume,
    muted: c_int,
    /// The output it lets others listen to; `NONE` for a microphone.
    monitor_of: u32,
}

/// The beginning of `pa_source_output_info`: someone who records.
#[repr(C)]
struct Recorder {
    index: u32,
    name: *const c_char,
    module: u32,
    client: u32,
    source: u32,
    spec: SampleSpec,
    map: ChannelMap,
    buffered: u64,
    latency: u64,
    resampler: *const c_char,
    driver: *const c_char,
    properties: Opaque,
    paused: c_int,
}

type Told<T> = unsafe extern "C" fn(Opaque, *const T, c_int, *mut c_void);

macro_rules! library {
    ($($name:ident: fn($($of:ty),*) $(-> $gives:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($of),*) $(-> $gives)?,)*
            _library: Library,
        }

        impl Api {
            fn open() -> std::result::Result<Self, libloading::Error> {
                // SAFETY: the system's library, whose functions have had these types since 1.0;
                // it stays open as long as they can be called.
                unsafe {
                    let library = Library::new("libpulse.so.0")?;
                    Ok(Self {
                        $($name: *library.get(concat!("pa_", stringify!($name), "\0").as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

library! {
    mainloop_new: fn() -> Opaque;
    mainloop_free: fn(Opaque);
    mainloop_get_api: fn(Opaque) -> Opaque;
    mainloop_iterate: fn(Opaque, c_int, *mut c_int) -> c_int;
    proplist_new: fn() -> Opaque;
    proplist_free: fn(Opaque);
    proplist_sets: fn(Opaque, *const c_char, *const c_char) -> c_int;
    context_new_with_proplist: fn(Opaque, *const c_char, Opaque) -> Opaque;
    context_connect: fn(Opaque, *const c_char, c_int, *const c_void) -> c_int;
    context_get_state: fn(Opaque) -> c_int;
    context_errno: fn(Opaque) -> c_int;
    context_disconnect: fn(Opaque);
    context_unref: fn(Opaque);
    context_get_source_info_list: fn(Opaque, Told<Source>, *mut c_void) -> Opaque;
    context_get_source_output_info_list: fn(Opaque, Told<Recorder>, *mut c_void) -> Opaque;
    operation_get_state: fn(Opaque) -> c_int;
    operation_cancel: fn(Opaque);
    operation_unref: fn(Opaque);
    stream_new: fn(Opaque, *const c_char, *const SampleSpec, *const ChannelMap) -> Opaque;
    stream_connect_playback: fn(
        Opaque, *const c_char, *const Attributes, c_int, *const Volume, Opaque
    ) -> c_int;
    stream_get_state: fn(Opaque) -> c_int;
    stream_writable_size: fn(Opaque) -> usize;
    stream_write: fn(Opaque, *const c_void, usize, *const c_void, i64, c_int) -> c_int;
    stream_disconnect: fn(Opaque) -> c_int;
    stream_unref: fn(Opaque);
    strerror: fn(c_int) -> *const c_char;
}

static API: LazyLock<Option<Api>> = LazyLock::new(|| {
    Api::open()
        .inspect_err(|e| eprintln!("Kiri can't purr here: {e}"))
        .ok()
});

/// Whether this desktop has what the purr is played with.
pub fn available() -> bool {
    API.is_some()
}

/// Who records what.
#[derive(Default)]
struct Heard {
    monitors: Vec<u32>,
    recorded: Vec<u32>,
    failed: bool,
}

unsafe extern "C" fn hear_source(_: Opaque, source: *const Source, end: c_int, heard: *mut c_void) {
    // SAFETY: `ask` passes a `Heard` that outlives the operation, and the server's library a
    // whole `pa_source_info` or null.
    let (heard, source) = unsafe { (&*heard.cast::<RefCell<Heard>>(), source.as_ref()) };
    heard.borrow_mut().failed |= end < 0;
    if let Some(source) = source.filter(|s| end == 0 && s.monitor_of != NONE) {
        heard.borrow_mut().monitors.push(source.index);
    }
}

unsafe extern "C" fn hear_recorder(
    _: Opaque,
    recorder: *const Recorder,
    end: c_int,
    heard: *mut c_void,
) {
    // SAFETY: as above, with a whole `pa_source_output_info`.
    let (heard, recorder) = unsafe { (&*heard.cast::<RefCell<Heard>>(), recorder.as_ref()) };
    heard.borrow_mut().failed |= end < 0;
    // Without a client it is the server's own, such as one that takes the echo out all the time.
    let records = |r: &&Recorder| r.paused == 0 && r.client != NONE && r.source != NONE;
    if let Some(recorder) = recorder.filter(|_| end == 0).filter(records) {
        heard.borrow_mut().recorded.push(recorder.source);
    }
}

/// A connection to the server and, once there is one, the stream the purr goes through.
struct Speaker {
    api: &'static Api,
    turns: Opaque,
    context: Opaque,
    stream: Opaque,
    voice: Loop,
    started: bool,
}

impl Speaker {
    fn connect(api: &'static Api) -> Result<Self> {
        // SAFETY: plain calls; each null is seen before anything uses it, and `drop` takes back
        // what was made.
        unsafe {
            let turns = (api.mainloop_new)();
            if turns.is_null() {
                return Err("no loop for the sound".into());
            }
            let about = (api.proplist_new)();
            for (key, value) in [
                (c"application.id", c"app.getmistle.mistle"),
                (c"application.icon_name", c"app.getmistle.mistle"),
            ] {
                (api.proplist_sets)(about, key.as_ptr(), value.as_ptr());
            }
            let main = (api.mainloop_get_api)(turns);
            let context = (api.context_new_with_proplist)(main, c"Mistle".as_ptr(), about);
            (api.proplist_free)(about);
            let speaker = Self {
                api,
                turns,
                context,
                stream: null_mut(),
                voice: Loop::default(),
                started: false,
            };
            if context.is_null() || (api.context_connect)(context, null(), NO_SPAWN, null()) < 0 {
                return Err(speaker.error());
            }
            // 4 is ready; after that it has failed or ended.
            speaker.until(|| match (api.context_get_state)(context) {
                0..4 => None,
                state => Some(state == 4),
            })?;
            Ok(speaker)
        }
    }

    fn error(&self) -> String {
        if self.context.is_null() {
            return "no connection for the sound".into();
        }
        // SAFETY: the library's own text for any number, there for as long as it is open.
        let text = unsafe {
            let error = (self.api.context_errno)(self.context);
            CStr::from_ptr((self.api.strerror)(error))
        };
        format!("the sound server says: {}", text.to_string_lossy())
    }

    /// Handles what has come and sends what waits.
    fn turn(&self) -> Result<()> {
        // A bound, as something might always be ready.
        for _ in 0..100 {
            // SAFETY: only this thread has the loop.
            match unsafe { (self.api.mainloop_iterate)(self.turns, 0, null_mut()) } {
                0 => break,
                n if n < 0 => return Err(self.error()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Waits for `done` to say whether it went well.
    fn until(&self, done: impl Fn() -> Option<bool>) -> Result<()> {
        let since = Instant::now();
        loop {
            self.turn()?;
            match done() {
                Some(true) => return Ok(()),
                Some(false) => return Err(self.error()),
                None if since.elapsed() > PATIENCE => {
                    return Err("the sound server doesn't answer".into());
                }
                None => thread::sleep(Duration::from_millis(2)),
            }
        }
    }

    fn finish(&self, operation: Opaque) -> Result<()> {
        if operation.is_null() {
            return Err(self.error());
        }
        // 0 is under way and 1 done.
        // SAFETY: the operation is ours until it is given back; cancelled, it calls nothing more.
        unsafe {
            let done = self.until(|| match (self.api.operation_get_state)(operation) {
                0 => None,
                state => Some(state == 1),
            });
            if done.is_err() {
                (self.api.operation_cancel)(operation);
            }
            (self.api.operation_unref)(operation);
            done
        }
    }

    fn microphone_in_use(&self) -> Result<bool> {
        let heard = RefCell::new(Heard::default());
        let to = (&raw const heard).cast_mut().cast();
        // The recorders first: a source that comes between the two lists is then only one that
        // nobody has been seen to record.
        // SAFETY: `finish` ends each operation before `heard` goes.
        unsafe {
            let list = self.api.context_get_source_output_info_list;
            self.finish(list(self.context, hear_recorder, to))?;
            let list = self.api.context_get_source_info_list;
            self.finish(list(self.context, hear_source, to))?;
        }
        let heard = heard.into_inner();
        if heard.failed {
            return Err(self.error());
        }
        let microphone = |source| !heard.monitors.contains(source);
        Ok(heard.recorded.iter().any(microphone))
    }

    /// Makes the stream if there is none yet. It is silent until something is written.
    fn open(&mut self) -> Result<()> {
        if !self.stream.is_null() {
            return Ok(());
        }
        let spec = SampleSpec {
            format: S16LE,
            rate: RATE as u32,
            channels: 1,
        };
        let buffer = Attributes {
            most: NONE,
            target: AHEAD,
            // Until the buffer is full. A stream that runs without waiting leaves out as much of
            // the recording as time has passed, and its rise with it.
            before_start: NONE,
            least_request: AHEAD / 4,
            fragment: NONE,
        };
        let api = self.api;
        // SAFETY: the context is ready, and both structures are read during the calls only.
        unsafe {
            self.stream = (api.stream_new)(self.context, c"Purr".as_ptr(), &spec, null());
            let stream = self.stream;
            if stream.is_null()
                || (api.stream_connect_playback)(stream, null(), &buffer, 0, null(), null_mut()) < 0
            {
                return Err(self.error());
            }
            // 2 is ready; after that it has failed or ended.
            self.until(|| match (api.stream_get_state)(stream) {
                0..2 => None,
                state => Some(state == 2),
            })
        }
    }

    fn fill(&mut self, gain: f32) -> Result<()> {
        self.turn()?;
        let api = self.api;
        // SAFETY: the stream is there and ready, as is seen first; the samples are copied.
        unsafe {
            if (api.stream_get_state)(self.stream) != 2 {
                return Err(self.error());
            }
            let room = (api.stream_writable_size)(self.stream);
            if room == usize::MAX {
                return Err(self.error());
            }
            let mut samples = vec![0i16; room / 2];
            if samples.is_empty() {
                return Ok(());
            }
            self.voice.fill(&mut samples, gain);
            let data = samples.as_ptr().cast();
            if (api.stream_write)(self.stream, data, 2 * samples.len(), null(), 0, 0) < 0 {
                return Err(self.error());
            }
        }
        self.turn()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // Only the purr's own thread waits here, until its short fade has been heard.
        if self.started {
            for _ in 0..6 {
                if self.fill(0.0).is_err() || self.voice.gain == 0.0 {
                    break;
                }
                thread::sleep(Pulse::REFILL);
            }
            thread::sleep(Duration::from_millis(120));
        }
        let api = self.api;
        // SAFETY: nothing uses these any more, and each is let go before what it was made from.
        unsafe {
            if !self.stream.is_null() {
                (api.stream_disconnect)(self.stream);
                (api.stream_unref)(self.stream);
            }
            if !self.context.is_null() {
                (api.context_disconnect)(self.context);
                (api.context_unref)(self.context);
            }
            (api.mainloop_free)(self.turns);
        }
    }
}

#[derive(Default)]
pub struct Pulse(Option<Speaker>);

impl Player for Pulse {
    type Error = String;
    const REFILL: Duration = Duration::from_millis(20);

    fn available(&mut self) -> Result<bool> {
        let speaker = match &mut self.0 {
            Some(speaker) => speaker,
            none => {
                let api = API.as_ref().ok_or("libpulse is missing")?;
                none.insert(Speaker::connect(api)?)
            }
        };
        if speaker.microphone_in_use()? {
            return Ok(false);
        }
        speaker.open()?;
        Ok(true)
    }

    fn play(&mut self, sample: Sample) -> Result<()> {
        let speaker = self.0.as_mut().ok_or("nothing to play with")?;
        if !std::mem::replace(&mut speaker.started, true) {
            speaker.voice = Loop::new(sample.position);
        }
        speaker.fill(sample.gain)
    }

    fn stop(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    use super::*;

    /// Records from `source` until it is killed.
    fn record(source: &str) -> (Child, thread::JoinHandle<Vec<u8>>) {
        let format = ["--format=s16le", "--rate=24000", "--channels=1", "--raw"];
        let recorder = Command::new("parec")
            .arg(format!("--device={source}"))
            .args(format)
            .arg("--latency-msec=20")
            .stdout(Stdio::piped())
            .spawn();
        let mut recorder = recorder.expect("parec");
        let mut sound = recorder.stdout.take().unwrap();
        // It stops as soon as nobody takes what it has.
        let heard = thread::spawn(move || {
            let mut heard = Vec::new();
            sound.read_to_end(&mut heard).unwrap();
            heard
        });
        thread::sleep(Duration::from_millis(500));
        (recorder, heard)
    }

    /// Needs a server with an output called `out` and a microphone called `mic`.
    #[test]
    fn it_is_heard_at_its_own_loudness_and_never_during_a_call() {
        if std::env::var_os("MISTLE_REQUIRE_PULSE").is_none() {
            println!("SKIP: there may be no sound server");
            return;
        }
        let mut player = Pulse::default();
        assert_eq!(player.available(), Ok(true));
        // Listening to the output is not a call.
        let (mut listener, heard) = record("out.monitor");
        assert_eq!(player.available(), Ok(true));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            let position = 3.0 + start.elapsed().as_secs_f64();
            player
                .play(Sample {
                    gain: 1.0,
                    position,
                })
                .unwrap();
            thread::sleep(Pulse::REFILL);
        }
        player.stop();
        thread::sleep(Duration::from_millis(300));
        listener.kill().unwrap();
        listener.wait().unwrap();
        let heard = heard.join().unwrap();
        let heard: Vec<i16> = heard
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let first = heard
            .iter()
            .position(|&s| s != 0)
            .expect("something is heard");
        let last = heard.iter().rposition(|&s| s != 0).unwrap();
        let seconds = (last - first) as f64 / RATE as f64;
        println!("heard for {seconds:.2} s, from {first} of {}", heard.len());
        assert!((1.9..2.4).contains(&seconds));
        // What was heard is the recording from there on, without a gap or a repeat.
        let mut played = vec![0i16; 2 * RATE];
        let mut voice = Loop::new(3.0);
        voice.fill(&mut played, 1.0);
        let second = RATE..2 * RATE - RATE / 4;
        let error = |shift: isize| -> f64 {
            let pair = |i: usize| (heard[(i as isize + shift) as usize], played[i]);
            let off = |i| f64::from(pair(i).0) - f64::from(pair(i).1);
            second.clone().step_by(7).map(|i| off(i).powi(2)).sum()
        };
        let loud: f64 = second
            .clone()
            .step_by(7)
            .map(|i| f64::from(played[i]).powi(2))
            .sum();
        let best = (-600..600).map(|d| first as isize + d).map(error);
        let best = best.fold(f64::MAX, f64::min) / loud;
        println!("off by {best:.4} of its loudness");
        assert!(best < 0.05);

        assert_eq!(player.available(), Ok(true));
        let (mut call, _) = record("mic");
        assert_eq!(player.available(), Ok(false));
        call.kill().unwrap();
        call.wait().unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(player.available(), Ok(true));
    }
}
