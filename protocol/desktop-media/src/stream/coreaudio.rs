//! Stereo to the default output on macOS, iOS and tvOS through an output AudioUnit. SDL plays
//! through an AudioQueue, which keeps 25 ms of filled buffers ahead of the device. Here the
//! device's own callback takes its period straight from the playout's queue, and nothing waits
//! but what the network needs. Surround, other rates and a chosen output stay on SDL, and so does
//! everything when this output does not open, stops asking, or a microphone opens (`direct_output`
//! in `pipeline/audio.rs`).
//!
//! On macOS the unit follows the default output by itself. On iOS and tvOS the audio session owns
//! the route, and the caller opens a new output when it changes.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nightjar_core::session::now_us;

use super::pipeline::lock;
use super::pull_queue::{Queue, fill};

pub const CHANNELS: usize = 2;
pub const RATE: u32 = 48_000;
/// What the device should take at once: 5 ms, the period the audio session asks for on iOS.
const PERIOD_FRAMES: u32 = 240;
/// The most the system may ask for at once (iOS does, with the screen locked).
const MOST_FRAMES: u32 = 4096;

type OSStatus = i32;
type AudioComponent = *mut c_void;
type AudioUnit = *mut c_void;

/// Apple's four-character codes.
const fn code(text: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*text)
}

const TYPE_OUTPUT: u32 = code(b"auou");
#[cfg(target_os = "macos")]
const SUBTYPE_OUTPUT: u32 = code(b"def ");
#[cfg(not(target_os = "macos"))]
const SUBTYPE_OUTPUT: u32 = code(b"rioc");
const MANUFACTURER_APPLE: u32 = code(b"appl");
const FORMAT_LINEAR_PCM: u32 = code(b"lpcm");
/// `kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked`.
const FLOAT_PACKED: u32 = 1 | 8;

const PROPERTY_STREAM_FORMAT: u32 = 8;
const PROPERTY_MAXIMUM_FRAMES_PER_SLICE: u32 = 14;
const PROPERTY_SET_RENDER_CALLBACK: u32 = 23;
/// `kAudioDevicePropertyBufferFrameSize`, which an output unit passes on to its device.
#[cfg(target_os = "macos")]
const PROPERTY_BUFFER_FRAME_SIZE: u32 = code(b"fsiz");
const SCOPE_GLOBAL: u32 = 0;
const SCOPE_INPUT: u32 = 1;

#[repr(C)]
struct AudioComponentDescription {
    component_type: u32,
    component_sub_type: u32,
    component_manufacturer: u32,
    component_flags: u32,
    component_flags_mask: u32,
}

#[repr(C)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

/// `AudioBufferList` with the one buffer an interleaved format has.
#[repr(C)]
struct AudioBufferList {
    number_buffers: u32,
    buffers: [AudioBuffer; 1],
}

type AURenderCallback = unsafe extern "C" fn(
    refcon: *mut c_void,
    flags: *mut u32,
    time_stamp: *const c_void,
    bus: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> OSStatus;

#[repr(C)]
struct AURenderCallbackStruct {
    input_proc: AURenderCallback,
    input_proc_ref_con: *mut c_void,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(
        component: AudioComponent,
        description: *const AudioComponentDescription,
    ) -> AudioComponent;
    fn AudioComponentInstanceNew(component: AudioComponent, unit: *mut AudioUnit) -> OSStatus;
    fn AudioComponentInstanceDispose(unit: AudioUnit) -> OSStatus;
    fn AudioUnitInitialize(unit: AudioUnit) -> OSStatus;
    fn AudioUnitUninitialize(unit: AudioUnit) -> OSStatus;
    fn AudioUnitSetProperty(
        unit: AudioUnit,
        property: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> OSStatus;
    fn AudioOutputUnitStart(unit: AudioUnit) -> OSStatus;
    fn AudioOutputUnitStop(unit: AudioUnit) -> OSStatus;
}

/// What the render callback reaches.
struct Render {
    queue: Mutex<Queue>,
    /// Samples per channel the device took last; 0 before the first time.
    period: AtomicUsize,
    /// When it took them.
    asked_us: AtomicU64,
}

pub struct Output {
    unit: AudioUnit,
    render: Arc<Render>,
    initialized: bool,
}

// SAFETY: an AudioUnit may be used from any thread; `Output` never uses it from two at once.
unsafe impl Send for Output {}

impl Output {
    /// Opens the default output and starts it. It plays silence until the queue has some.
    pub fn open() -> Result<Self, String> {
        let description = AudioComponentDescription {
            component_type: TYPE_OUTPUT,
            component_sub_type: SUBTYPE_OUTPUT,
            component_manufacturer: MANUFACTURER_APPLE,
            component_flags: 0,
            component_flags_mask: 0,
        };
        // SAFETY: the description outlives the call, and null starts the search.
        let component = unsafe { AudioComponentFindNext(std::ptr::null_mut(), &description) };
        if component.is_null() {
            return Err("no output AudioUnit".into());
        }
        let mut unit = std::ptr::null_mut();
        // SAFETY: `component` was found above; `unit` is a valid out-pointer.
        check("AudioComponentInstanceNew", unsafe {
            AudioComponentInstanceNew(component, &mut unit)
        })?;
        // From here on `Drop` disposes of the unit.
        let mut output = Self {
            unit,
            render: Arc::new(Render {
                queue: Mutex::new(Queue::new(CHANNELS)),
                period: AtomicUsize::new(0),
                asked_us: AtomicU64::new(now_us()),
            }),
            initialized: false,
        };
        let frame_bytes = (CHANNELS * size_of::<f32>()) as u32;
        output.set(
            "the stream format",
            PROPERTY_STREAM_FORMAT,
            SCOPE_INPUT,
            &AudioStreamBasicDescription {
                sample_rate: f64::from(RATE),
                format_id: FORMAT_LINEAR_PCM,
                format_flags: FLOAT_PACKED,
                bytes_per_packet: frame_bytes,
                frames_per_packet: 1,
                bytes_per_frame: frame_bytes,
                channels_per_frame: CHANNELS as u32,
                bits_per_channel: 32,
                reserved: 0,
            },
        )?;
        output.set(
            "the most frames at once",
            PROPERTY_MAXIMUM_FRAMES_PER_SLICE,
            SCOPE_GLOBAL,
            &MOST_FRAMES,
        )?;
        // A device that cannot go this low keeps its own period; the playout learns it.
        #[cfg(target_os = "macos")]
        if let Err(error) = output.set(
            "the period",
            PROPERTY_BUFFER_FRAME_SIZE,
            SCOPE_GLOBAL,
            &PERIOD_FRAMES,
        ) {
            eprintln!("nightjar: audio: {error}; keeping the output's own");
        }
        output.set(
            "the render callback",
            PROPERTY_SET_RENDER_CALLBACK,
            SCOPE_INPUT,
            &AURenderCallbackStruct {
                input_proc: render,
                // `Drop` stops the unit before `render` is released.
                input_proc_ref_con: Arc::as_ptr(&output.render).cast_mut().cast(),
            },
        )?;
        // SAFETY: a live unit, configured above.
        check("AudioUnitInitialize", unsafe { AudioUnitInitialize(unit) })?;
        output.initialized = true;
        // SAFETY: initialized above.
        check("AudioOutputUnitStart", unsafe {
            AudioOutputUnitStart(unit)
        })?;
        Ok(output)
    }

    fn set<T>(&self, what: &str, property: u32, scope: u32, value: &T) -> Result<(), String> {
        // SAFETY: a live unit; `value` is the property's own C type and outlives the call.
        let status = unsafe {
            AudioUnitSetProperty(
                self.unit,
                property,
                scope,
                0,
                (&raw const *value).cast(),
                size_of::<T>() as u32,
            )
        };
        check(what, status)
    }

    /// What `play` feeds, locked.
    pub fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        lock(&self.render.queue)
    }

    /// Samples per channel the device takes at once, as far as it is known.
    pub fn period_frames(&self) -> usize {
        match self.render.period.load(Ordering::Relaxed) {
            0 => PERIOD_FRAMES as usize,
            frames => frames,
        }
    }

    /// When the device last asked for sound, or the output opened.
    pub fn asked_us(&self) -> u64 {
        self.render.asked_us.load(Ordering::Relaxed)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: a live unit this `Output` owns, disposed of once. Stopping waits for a callback
        // that is running, so none can reach `render` afterwards; the caller holds no queue lock.
        unsafe {
            if self.initialized {
                AudioOutputUnitStop(self.unit);
                AudioUnitUninitialize(self.unit);
            }
            AudioComponentInstanceDispose(self.unit);
        }
    }
}

fn check(what: &str, status: OSStatus) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{what} failed ({status})"))
    }
}

/// The device wants `frames` samples per channel. Runs on CoreAudio's real-time thread; the
/// queue's lock is held elsewhere only while one packet is decoded.
unsafe extern "C" fn render(
    refcon: *mut c_void,
    _flags: *mut u32,
    _time_stamp: *const c_void,
    _bus: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> OSStatus {
    // SAFETY: `refcon` is the `Render` of the `Output`, which stops this callback before it goes;
    // `data` is CoreAudio's list for this call, with one buffer for an interleaved format.
    let (render, buffer) = unsafe { (&*refcon.cast::<Render>(), &mut (*data).buffers[0]) };
    if buffer.data.is_null() {
        return 0;
    }
    let samples =
        (buffer.data_byte_size as usize / size_of::<f32>()).min(frames as usize * CHANNELS);
    // SAFETY: CoreAudio's buffer holds `data_byte_size` bytes of our float format.
    let out = unsafe { std::slice::from_raw_parts_mut(buffer.data.cast::<f32>(), samples) };
    let mut queue = lock(&render.queue);
    let frames = samples / CHANNELS;
    if render.period.swap(frames, Ordering::Relaxed) != frames
        && let Some(playout) = &queue.playout
    {
        lock(playout).set_device_frames(frames);
    }
    fill(&mut queue, out);
    render.asked_us.store(now_us(), Ordering::Relaxed);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_structs_are_as_long_as_apples() {
        assert_eq!(size_of::<AudioComponentDescription>(), 20);
        assert_eq!(size_of::<AudioStreamBasicDescription>(), 40);
        assert_eq!(size_of::<AudioBufferList>(), 24);
        assert_eq!(size_of::<AURenderCallbackStruct>(), 16);
        assert_eq!(code(b"auou"), 0x6175_6f75);
    }

    /// The callback without a device: queued sound comes out in order, and silence after it.
    #[test]
    fn the_callback_plays_the_queue_and_then_silence() {
        let shared = Render {
            queue: Mutex::new(Queue::new(CHANNELS)),
            period: AtomicUsize::new(0),
            asked_us: AtomicU64::new(0),
        };
        lock(&shared.queue).pcm.extend([0.1, 0.2, 0.3, 0.4]);
        let mut out = [9.0f32; 8];
        let mut list = AudioBufferList {
            number_buffers: 1,
            buffers: [AudioBuffer {
                number_channels: CHANNELS as u32,
                data_byte_size: size_of_val(&out) as u32,
                data: out.as_mut_ptr().cast(),
            }],
        };
        // SAFETY: `shared` and `list` outlive the call, as CoreAudio's do.
        let status = unsafe {
            render(
                (&raw const shared).cast_mut().cast(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                4,
                &mut list,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(out, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(shared.period.load(Ordering::Relaxed), 4);
    }

    /// Opens the machine's default output where there is one; CI machines may have none.
    #[test]
    fn a_default_output_opens_and_closes() {
        match Output::open() {
            Ok(output) => assert!(output.period_frames() > 0),
            Err(error) => eprintln!("no default output here: {error}"),
        }
    }
}
