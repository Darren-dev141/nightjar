//! Surround through Windows' spatial sound: the stream's channels as the static bed of
//! `ISpatialAudioClient`, which the format the player picked in Windows' sound settings places
//! around them on headphones (Windows Sonic, Dolby Atmos, DTS) or sends on to a receiver. Windows
//! does the rendering with its own licensed parts, and needs no output with that many channels.
//!
//! A stream whose output changed never asks for sound again, so a missed wake ends it and the
//! caller opens another. While the player has Windows' spatial sound switched off there is
//! nothing to render with ([`Bed::open`] gives none) and the plain output plays the channels.

use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nightjar_policy::spatial_sound::{Device as Answer, Output as Kind};
use windows::Win32::Devices::Properties::DEVPKEY_Device_EnumeratorName;
use windows::Win32::Foundation::{E_UNEXPECTED, PROPERTYKEY, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AudioCategory_GameEffects, AudioObjectType, AudioObjectType_BackLeft,
    AudioObjectType_BackRight, AudioObjectType_FrontCenter, AudioObjectType_FrontLeft,
    AudioObjectType_FrontRight, AudioObjectType_LowFrequency, AudioObjectType_SideLeft,
    AudioObjectType_SideRight, AudioObjectType_TopBackLeft, AudioObjectType_TopBackRight,
    AudioObjectType_TopFrontLeft, AudioObjectType_TopFrontRight, DigitalAudioDisplayDevice,
    Headphones, Headset, IMMDevice, ISpatialAudioClient, ISpatialAudioObject,
    ISpatialAudioObjectRenderStream, PKEY_AudioEndpoint_FormFactor, RemoteNetworkDevice, SPDIF,
    SpatialAudioObjectRenderStreamActivationParams, Speakers, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{BLOB, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::Threading::WaitForMultipleObjects;
use windows::Win32::System::Variant::VT_BLOB;

use super::{Com, Event, RATE, WakeHandle, endpoint, lock, register_wake};
use crate::stream::pull_queue::{Queue, fill};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// How long Windows may stay silent before the stream counts as gone. It wakes every 10 ms.
const MISSED_WAKE_MS: u32 = 200;

/// The bed's places in the stream's order, FL FR FC LFE BL BR SL SR TFL TFR TBL TBR: 7.1 is the
/// first eight.
const PLACES: [AudioObjectType; super::CHANNELS] = [
    AudioObjectType_FrontLeft,
    AudioObjectType_FrontRight,
    AudioObjectType_FrontCenter,
    AudioObjectType_LowFrequency,
    AudioObjectType_BackLeft,
    AudioObjectType_BackRight,
    AudioObjectType_SideLeft,
    AudioObjectType_SideRight,
    AudioObjectType_TopFrontLeft,
    AudioObjectType_TopFrontRight,
    AudioObjectType_TopBackLeft,
    AudioObjectType_TopBackRight,
];

fn places(channels: usize) -> &'static [AudioObjectType] {
    &PLACES[..channels.min(PLACES.len())]
}

fn mask(channels: usize) -> AudioObjectType {
    AudioObjectType(
        places(channels)
            .iter()
            .fold(0, |mask, place| mask | place.0),
    )
}

/// One place's sound: mono float at the stream's rate, the format the documentation promises on
/// every endpoint.
fn mono() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Copies one channel out of interleaved frames; what the source lacks is silence.
fn one_channel(interleaved: &[f32], channels: usize, channel: usize, out: &mut [f32]) {
    let mut samples = interleaved.iter().skip(channel).step_by(channels.max(1));
    for sample in out {
        *sample = samples.next().copied().unwrap_or(0.0);
    }
}

pub(super) struct Bed {
    // Field drop order releases the objects and their stream before the event they signal.
    objects: Vec<ISpatialAudioObject>,
    stream: ISpatialAudioObjectRenderStream,
    pub(super) event: Event,
    /// The most frames Windows takes per wake.
    pub(super) period: u32,
    pub(super) target_id: Option<String>,
}

impl Bed {
    /// None while Windows' spatial sound is off for the output.
    pub(super) fn open(wanted: &str, channels: usize) -> windows::core::Result<Option<Self>> {
        let event = Event::new(false)?;
        let (device, target_id) = endpoint(wanted)?;
        let format = mono();
        // SAFETY: COM is initialised on this thread. `format` and `params` outlive the calls that
        // read them; the variant only borrows `params` and is never cleared.
        unsafe {
            let client: ISpatialAudioClient = device.Activate(CLSCTX_INPROC_SERVER, None)?;
            if client.GetMaxDynamicObjectCount()? == 0 {
                return Ok(None);
            }
            client.IsAudioObjectFormatSupported(&format)?;
            let period = client.GetMaxFrameCount(&format)?;
            if period == 0 {
                return Err(windows::core::Error::new(
                    E_UNEXPECTED,
                    "Windows' spatial sound takes no frames",
                ));
            }
            let params = SpatialAudioObjectRenderStreamActivationParams {
                ObjectFormat: &format,
                StaticObjectTypeMask: mask(channels),
                MinDynamicObjectCount: 0,
                MaxDynamicObjectCount: 0,
                Category: AudioCategory_GameEffects,
                EventHandle: event.raw(),
                NotifyObject: ManuallyDrop::new(None),
            };
            // Not dropped: clearing the variant would free `params`, which is on the stack.
            let activation = ManuallyDrop::new(PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                        vt: VT_BLOB,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: PROPVARIANT_0_0_0 {
                            blob: BLOB {
                                cbSize: size_of_val(&params) as u32,
                                pBlobData: (&raw const params).cast_mut().cast(),
                            },
                        },
                    }),
                },
            });
            let stream: ISpatialAudioObjectRenderStream =
                client.ActivateSpatialAudioStream(&*activation)?;
            let objects = places(channels)
                .iter()
                .map(|place| stream.ActivateSpatialAudioObject(*place))
                .collect::<windows::core::Result<Vec<_>>>()?;
            Ok(Some(Self {
                objects,
                stream,
                event,
                period,
                target_id,
            }))
        }
    }

    /// Plays until `stop`, `reopen` (true), or Windows ends the stream.
    pub(super) fn render(
        &self,
        queue: &Mutex<Queue>,
        stop: &AtomicBool,
        reopen: &AtomicBool,
        wake: &Mutex<WakeHandle>,
        stop_event: &Event,
    ) -> windows::core::Result<bool> {
        let channels = self.objects.len();
        let mut pcm = vec![0.0f32; self.period as usize * channels];
        let _wake_guard = register_wake(wake, self.event.raw());
        // SAFETY: the stream and its objects are this bed's and used on this thread alone.
        unsafe { self.stream.Start()? };
        let handles = [self.event.raw(), stop_event.raw()];
        let played = (|| {
            while !stop.load(Ordering::Acquire) {
                // SAFETY: both events outlive the wait.
                let waited = unsafe { WaitForMultipleObjects(&handles, false, MISSED_WAKE_MS) };
                if reopen.swap(false, Ordering::AcqRel) {
                    return Ok(true);
                }
                if stop.load(Ordering::Acquire) || waited == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                    break;
                }
                if waited != WAIT_OBJECT_0 {
                    return Err(windows::core::Error::new(
                        E_UNEXPECTED,
                        "Windows stopped asking for sound",
                    ));
                }
                self.pass(queue, &mut pcm)?;
            }
            Ok(false)
        })();
        // SAFETY: as above.
        let _ = unsafe { self.stream.Stop() };
        played
    }

    /// Hands every place its samples for one wake. Each needs a buffer in every pass, or Windows
    /// ends it for good.
    fn pass(&self, queue: &Mutex<Queue>, pcm: &mut Vec<f32>) -> windows::core::Result<()> {
        let channels = self.objects.len();
        let (mut spare, mut frames) = (0, 0);
        // SAFETY: valid out-pointers; every begin is paired with the end below.
        unsafe {
            self.stream
                .BeginUpdatingAudioObjects(&mut spare, &mut frames)?;
        }
        let samples = frames as usize * channels;
        if pcm.len() < samples {
            pcm.resize(samples, 0.0);
        }
        fill(&mut lock(queue), &mut pcm[..samples]);
        let filled = self
            .objects
            .iter()
            .enumerate()
            .try_for_each(|(channel, object)| {
                let (mut data, mut bytes) = (std::ptr::null_mut(), 0);
                // SAFETY: valid out-pointers; the buffer holds `bytes` bytes until the pass ends.
                unsafe { object.GetBuffer(&mut data, &mut bytes)? };
                if !data.is_null() {
                    // SAFETY: as above; the format is float, so the buffer is aligned for it.
                    let out = unsafe {
                        std::slice::from_raw_parts_mut(data.cast::<f32>(), bytes as usize / 4)
                    };
                    one_channel(&pcm[..samples], channels, channel, out);
                }
                Ok(())
            });
        // SAFETY: ends the pass begun above.
        let ended = unsafe { self.stream.EndUpdatingAudioObjects() };
        filled.and(ended)
    }
}

/// What an endpoint is, from its form factor and the bus it is on. Many drivers call every analog
/// output "speakers", a USB headset's too, so only what can't be headphones counts as speakers.
fn kind(form: i32, bus: &str) -> Kind {
    if form == Headphones.0 || form == Headset.0 {
        Kind::Headphones
    } else if [DigitalAudioDisplayDevice.0, SPDIF.0, RemoteNetworkDevice.0].contains(&form)
        || (form == Speakers.0 && !bus.eq_ignore_ascii_case("USB"))
    {
        Kind::Speakers
    } else {
        Kind::Unknown
    }
}

fn endpoint_kind(device: &IMMDevice) -> windows::core::Result<Kind> {
    let bus = PROPERTYKEY {
        fmtid: DEVPKEY_Device_EnumeratorName.fmtid,
        pid: DEVPKEY_Device_EnumeratorName.pid,
    };
    // SAFETY: COM is initialised on this thread; the keys outlive the calls.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let form = i32::try_from(&store.GetValue(&PKEY_AudioEndpoint_FormFactor)?)?;
        let bus = store.GetValue(&bus).map(|bus| bus.to_string());
        Ok(kind(form, &bus.unwrap_or_default()))
    }
}

fn read(wanted: &str) -> windows::core::Result<Answer> {
    let _com = Com::init();
    let (device, _) = endpoint(wanted)?;
    let output = endpoint_kind(&device).unwrap_or_default();
    // SAFETY: COM is initialised on this thread.
    let places_sound = unsafe {
        device
            .Activate::<ISpatialAudioClient>(CLSCTX_INPROC_SERVER, None)
            .and_then(|client| client.GetMaxDynamicObjectCount())
    }
    .is_ok_and(|objects| objects > 0);
    Ok(Answer {
        output,
        renders: places_sound,
        height: places_sound,
        // Windows has no public word on it; a format that follows the head does so by itself.
        head_tracking: false,
    })
}

/// What Windows says about the output named `wanted` (empty is the default one). On a thread of
/// its own, so the caller's COM apartment is never touched.
pub fn probe(wanted: &str) -> Answer {
    let wanted = wanted.to_owned();
    let thread = std::thread::Builder::new()
        .name("wasapi-spatial".into())
        .spawn(move || {
            read(&wanted).unwrap_or_else(|error| {
                eprintln!("nightjar: audio: Windows doesn't say what the output can do ({error})");
                Answer::default()
            })
        });
    thread
        .ok()
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default()
}

/// How often beds may end before the stream is left to the plain output: each end is a gap in the
/// sound, so not for a third time right after opening, nor for a fourth within a minute.
#[derive(Default)]
pub(super) struct Patience {
    quick: u8,
    /// When the last beds ended, the latest first.
    ends: [Option<Instant>; 3],
}

impl Patience {
    const QUICK: Duration = Duration::from_secs(3);
    const LATELY: Duration = Duration::from_secs(60);

    /// A bed failed at `now` after playing for `played`. False when it isn't worth another try.
    pub(super) fn failed_after(&mut self, played: Duration, now: Instant) -> bool {
        self.quick = if played < Self::QUICK {
            self.quick + 1
        } else {
            1
        };
        let [last, before, first] = self.ends;
        self.ends = [Some(now), last, before];
        self.quick < 3 && first.is_none_or(|at| now.duration_since(at) >= Self::LATELY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn every_channel_goes_to_its_own_place() {
        assert_eq!(places(8).len(), 8);
        assert_eq!(places(12).len(), 12);
        assert_eq!(mask(12).0.count_ones(), 12);
        assert_eq!(
            mask(8).0,
            2 | 4 | 8 | 16 | 32 | 64 | 128 | 256,
            "7.1 has no height"
        );
        // Two frames of 7.1, each sample numbered by frame and channel.
        let pcm: Vec<f32> = (0..16).map(|i| (i / 8 * 100 + i % 8) as f32).collect();
        let mut out = [9.0; 3];
        one_channel(&pcm, 8, 4, &mut out);
        assert_eq!(out, [4.0, 104.0, 0.0], "back left, then silence");
        assert_eq!(places(8)[4], AudioObjectType_BackLeft);
        assert_eq!(places(8)[6], AudioObjectType_SideLeft);
    }

    #[test]
    fn the_activation_block_is_packed_as_windows_reads_it() {
        assert_eq!(
            size_of::<SpatialAudioObjectRenderStreamActivationParams>(),
            40
        );
    }

    #[test]
    fn only_what_cannot_be_headphones_counts_as_speakers() {
        assert_eq!(kind(Headphones.0, "HDAUDIO"), Kind::Headphones);
        assert_eq!(kind(Headset.0, "BTHENUM"), Kind::Headphones);
        assert_eq!(kind(Speakers.0, "HDAUDIO"), Kind::Speakers);
        assert_eq!(
            kind(Speakers.0, "USB"),
            Kind::Unknown,
            "a USB headset or DAC"
        );
        assert_eq!(kind(DigitalAudioDisplayDevice.0, "HDAUDIO"), Kind::Speakers);
        assert_eq!(kind(2, "HDAUDIO"), Kind::Unknown, "line out");
    }

    #[test]
    fn a_bed_that_keeps_ending_is_given_up() {
        let start = Instant::now();
        // Each entry is how long a bed played before it ended; the answers, one by one.
        let answers = |played: &[u64]| -> Vec<bool> {
            let (mut patience, mut now) = (Patience::default(), start);
            played
                .iter()
                .map(|&played| {
                    let played = Duration::from_secs(played);
                    now += played;
                    patience.failed_after(played, now)
                })
                .collect()
        };
        assert_eq!(answers(&[60, 1, 1]), [true, true, false]);
        // A driver that drops it every five seconds: a gap each time, so not all game long.
        assert_eq!(answers(&[5, 5, 5, 5]), [true, true, true, false]);
        // Far apart, a changed output is no reason.
        assert_eq!(answers(&[600; 10]), [true; 10]);
        assert_eq!(answers(&[25; 10]), [true; 10]);
    }

    /// Asks this PC's default output, and plays silence on it where Windows' spatial sound is on.
    #[test]
    #[ignore = "needs an audio output"]
    fn the_default_output_takes_the_bed() {
        let answer = probe("");
        eprintln!("default output: {answer:?}");
        let _com = Com::init();
        for channels in [8, 12] {
            match Bed::open("", channels).expect("the output answers") {
                Some(bed) => {
                    eprintln!("{channels} channels: up to {} frames a wake", bed.period);
                    assert!(answer.renders);
                }
                None => assert!(!answer.renders, "off for this output"),
            }
        }
    }
}
