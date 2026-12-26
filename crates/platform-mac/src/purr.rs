use std::{panic::AssertUnwindSafe, ptr::NonNull, thread, time::Duration};

use effects_core::cat::purr::{Output, Player, Sample, WAV};
use objc2::{
    AnyThread, exception,
    rc::{Retained, autoreleasepool},
};
use objc2_avf_audio::AVAudioPlayer;
use objc2_core_audio::*;
use objc2_foundation::NSData;

pub(crate) static OUTPUT: Output = Output::silent();
const SYSTEM: u32 = kAudioObjectSystemObject as u32;
const GLOBAL: u32 = kAudioObjectPropertyScopeGlobal;
type Result<T> = std::result::Result<T, &'static str>;

fn property(id: u32, selector: u32, scope: u32) -> Result<Vec<u32>> {
    let mut address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    };
    let addr = NonNull::from(&mut address);
    let mut size = 0;
    // SAFETY: These unqualified properties contain UInt32 values or AudioObjectIDs.
    // CoreAudio takes the buffer capacity in bytes and may return fewer devices.
    unsafe {
        if AudioObjectGetPropertyDataSize(id, addr, 0, std::ptr::null(), (&mut size).into()) != 0
            || size % 4 != 0
            || size > 1 << 20
        {
            return Err("CoreAudio property size");
        }
        let mut data = vec![0_u32; (size / 4) as usize];
        if !data.is_empty() {
            if AudioObjectGetPropertyData(
                id,
                addr,
                0,
                std::ptr::null(),
                (&mut size).into(),
                NonNull::from(data.as_mut_slice()).cast(),
            ) != 0
            {
                return Err("CoreAudio property read");
            }
            data.truncate((size / 4) as usize);
        }
        Ok(data)
    }
}

fn value(id: u32, selector: u32) -> Result<u32> {
    property(id, selector, GLOBAL)?
        .first()
        .copied()
        .ok_or("missing audio device")
}

fn microphone_in_use() -> Result<bool> {
    let mut duplex = false;
    for id in property(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)? {
        if property(
            id,
            kAudioDevicePropertyStreams,
            kAudioObjectPropertyScopeInput,
        )?
        .is_empty()
            || value(id, kAudioDevicePropertyDeviceIsRunningSomewhere)? == 0
        {
            continue;
        }
        if property(
            id,
            kAudioDevicePropertyStreams,
            kAudioObjectPropertyScopeOutput,
        )?
        .is_empty()
        {
            return Ok(true);
        }
        duplex = true;
    }
    if !duplex {
        return Ok(false);
    }
    // Playback alone can mark a duplex headset as running. On older systems
    // without per-process input status, err on the side of silence.
    let processes = property(SYSTEM, kAudioHardwarePropertyProcessObjectList, GLOBAL)?;
    if processes.is_empty() {
        return Ok(true);
    }
    for process in processes {
        if value(process, kAudioProcessPropertyIsRunningInput)? != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Default)]
pub(crate) struct Mac {
    device: u32,
    audio: Option<Retained<AVAudioPlayer>>,
    gain: Option<f32>,
}

fn audio<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    exception::catch(AssertUnwindSafe(|| autoreleasepool(|_| f())))
        .map_err(|_| "AVAudioPlayer exception")?
}

impl Player for Mac {
    type Error = &'static str;

    fn available(&mut self) -> Result<bool> {
        if microphone_in_use()? {
            return Ok(false);
        }
        let device = value(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice)?;
        if device != self.device {
            self.stop();
            self.device = device;
        }
        if device == kAudioObjectUnknown {
            return Err("no default output");
        }
        if self.audio.is_none() {
            // SAFETY: The worker exclusively owns the player and its fixed PCM data.
            // Prepare before choosing a pose, since opening the device can be slow.
            self.audio = Some(audio(|| unsafe {
                let data = NSData::with_bytes(WAV);
                let player = AVAudioPlayer::initWithData_error(AVAudioPlayer::alloc(), &data)
                    .map_err(|_| "invalid purr recording")?;
                player.setNumberOfLoops(-1);
                player.setVolume(0.);
                if !player.prepareToPlay() {
                    return Err("could not prepare playback");
                }
                Ok(player)
            })?);
        }
        Ok(true)
    }

    fn play(&mut self, sample: Sample) -> Result<()> {
        let player = self.audio.as_ref().ok_or("no player")?;
        // SAFETY: Only this worker can change the prepared player. The drawn
        // breath supplies a time within the recording.
        audio(|| unsafe {
            if self.gain.is_none() {
                player.setCurrentTime(sample.position);
                if !player.play() {
                    return Err("could not start playback");
                }
            } else if !player.isPlaying() {
                return Err("output stopped");
            }
            if self.gain != Some(sample.gain) {
                // As long as a frame, so that a fade has no steps.
                player.setVolume_fadeDuration(sample.gain, 0.033);
                self.gain = Some(sample.gain);
            }
            Ok(())
        })
    }

    fn stop(&mut self) {
        if let Some(player) = self.audio.take() {
            self.gain = None;
            // SAFETY: Final use of this worker's player before releasing it.
            let _ = audio(|| unsafe {
                player.setVolume_fadeDuration(0., 0.012);
                thread::sleep(Duration::from_millis(16));
                player.stop();
                Ok(())
            });
        }
    }
}
