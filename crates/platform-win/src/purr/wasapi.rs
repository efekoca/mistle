//! A shared render stream. Windows converts the mono recording to the mix format.
use super::{Loop, RATE};
use effects_core::cat::purr::{Output, Player, Sample};
use std::{thread, time::Duration};
use windows::{
    Win32::{Media::Audio::*, System::Com::*},
    core::{Error, Result},
};

pub(crate) static OUTPUT: Output = Output::silent();

fn microphone_in_use(devices: &IMMDeviceEnumerator) -> Result<bool> {
    // SAFETY: These interfaces stay on the worker's COM apartment. Only session
    // metadata is queried, including on capture endpoints other than the default.
    unsafe {
        let inputs = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..inputs.GetCount()? {
            let manager: IAudioSessionManager2 = inputs.Item(i)?.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for j in 0..sessions.GetCount()? {
                if sessions.GetSession(j)?.GetState()? == AudioSessionStateActive {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
pub(crate) struct Windows {
    initialized: bool,
    device: Option<Vec<u16>>,
    stream: Option<Stream>,
}

impl Player for Windows {
    type Error = Error;
    const REFILL: Duration = Duration::from_millis(12);

    fn available(&mut self) -> Result<bool> {
        // SAFETY: This worker alone initializes the apartment, releases all its
        // interfaces before uninitializing, and frees the ID returned by GetId.
        unsafe {
            if !self.initialized {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                self.initialized = true;
            }
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            if microphone_in_use(&devices)? {
                return Ok(false);
            }
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let raw = device.GetId()?;
            let id = raw.as_wide().to_vec();
            CoTaskMemFree(Some(raw.0.cast()));
            if self.device.as_ref() != Some(&id) {
                self.stream = None;
                self.stream = Some(Stream::open(&device)?);
                self.device = Some(id);
            }
            Ok(true)
        }
    }

    fn play(&mut self, sample: Sample) -> Result<()> {
        if let Some(stream) = &mut self.stream {
            if stream.started {
                return stream.fill(sample.gain);
            }
            stream.voice = Loop::new(sample.position);
            stream.fill(sample.gain)?;
            // SAFETY: Initialize and the first buffer submission both succeeded.
            unsafe { stream.client.Start()? };
            stream.started = true;
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.stream = None;
        self.device = None;
        if std::mem::take(&mut self.initialized) {
            // SAFETY: Balances the successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct Stream {
    render: IAudioRenderClient,
    client: IAudioClient,
    frames: u32,
    voice: Loop,
    started: bool,
}

/// Long enough for a worker that a busy computer wakes late.
const CAPACITY: usize = RATE / 5;
fn buffer() -> Duration {
    let ms = std::env::var("MISTLE_BUFFER").ok().and_then(|s| s.parse().ok());
    Duration::from_millis(ms.unwrap_or(100))
}

impl Stream {
    fn open(device: &IMMDevice) -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: The format has no extension. GetService follows Initialize,
        // and the render client is released before its parent audio client.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                    | AUDCLNT_STREAMFLAGS_NOPERSIST,
                buffer().as_nanos() as i64 / 100,
                0,
                &format,
                None,
            )?;
            Ok(Self {
                render: client.GetService()?,
                frames: client.GetBufferSize()?.min(CAPACITY as u32),
                client,
                voice: Loop::default(),
                started: false,
            })
        }
    }

    fn fill(&mut self, gain: f32) -> Result<()> {
        // SAFETY: Each successful GetBuffer has room for n mono samples and
        // is paired with one ReleaseBuffer on this same thread.
        unsafe {
            let n = self.frames.saturating_sub(self.client.GetCurrentPadding()?);
            if n == 0 {
                return Ok(());
            }
            let mut data = [0_i16; CAPACITY];
            self.voice.fill(&mut data[..n as usize], gain);
            let ptr = self.render.GetBuffer(n)?;
            std::ptr::copy_nonoverlapping(data.as_ptr().cast(), ptr, n as usize * 2);
            self.render.ReleaseBuffer(n, 0)
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if !self.started {
            return;
        }
        // Only the audio worker waits for the short ramp to clear the endpoint.
        for _ in 0..8 {
            if self.voice.gain == 0. || self.fill(0.).is_err() {
                break;
            }
            if self.voice.gain == 0. {
                thread::sleep(buffer());
                break;
            }
            thread::sleep(Windows::REFILL);
        }
        // SAFETY: The stream is still valid and no buffer is outstanding.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
