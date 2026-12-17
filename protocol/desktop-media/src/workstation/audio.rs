//! Work audio playback and microphone adapter bridging `nightjar_core::work_audio`
//! 5 ms PCM blocks (48 kHz stereo playback = 480 i16 samples; 48 kHz mono mic =
//! 240 i16 samples) with strict 8-block / 50 ms bounded buffering, a dedicated
//! SDL3 audio playback stream (`SdlWorkAudioSink`) isolated from GameStream audio,
//! and immediate sample wipe on teardown.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use nightjar_core::work_audio::{
    Block, Direction, Error as AudioError, MAX_PLAYBACK_BLOCKS, PLAYBACK_EXPIRY,
};
use sdl3_sys::everything::*;

/// Work audio sample rate (48 kHz).
pub const WORK_AUDIO_SAMPLE_RATE: u32 = 48_000;
/// Stereo channels for Work playback.
pub const WORK_PLAYBACK_CHANNELS: u8 = 2;
/// Mono channel for Work microphone capture.
pub const WORK_MIC_CHANNELS: u8 = 1;
/// Exact PCM samples per 5 ms stereo playback block (`48000 * 0.005 * 2 = 480`).
pub const WORK_PLAYBACK_BLOCK_SAMPLES: usize = 480;
/// Exact PCM samples per 5 ms mono microphone block (`48000 * 0.005 * 1 = 240`).
pub const WORK_MIC_BLOCK_SAMPLES: usize = 240;
/// Maximum queued bytes in SDL's playback stream (8 blocks * 480 samples * 2 bytes = 40 ms).
const MAX_SDL_QUEUED_BYTES: i32 = (MAX_PLAYBACK_BLOCKS * WORK_PLAYBACK_BLOCK_SAMPLES * 2) as i32;
/// Retry cooldown after an SDL audio open failure on headless/audio-less systems.
const AUDIO_OPEN_RETRY_COOLDOWN: Duration = Duration::from_secs(2);

/// Audio playback output sink receiving fresh 5 ms 48 kHz stereo `i16` PCM blocks
/// from [`WorkAudioAdapter`]. Never shared with GameStream audio pipelines.
pub trait WorkAudioSink {
    /// Opens/resumes the playback stream when `active` is true, or flushes and
    /// tears down immediately when `active` is false.
    fn set_active(&mut self, active: bool) -> Result<(), String>;

    /// Delivers one 5 ms stereo `i16` PCM block (480 samples) to the output stream.
    fn write_playback_pcm(&mut self, samples: &[i16]) -> Result<(), String>;

    /// Immediately clears all queued device audio and pauses/destroys the stream.
    fn flush_and_stop(&mut self);
}

/// Headless no-op audio sink for unit tests that do not inspect PCM delivery.
#[derive(Default)]
pub struct NoopWorkAudioSink {
    pub active: bool,
    pub blocks_written: u64,
    pub flush_count: u64,
}

impl WorkAudioSink for NoopWorkAudioSink {
    fn set_active(&mut self, active: bool) -> Result<(), String> {
        self.active = active;
        if !active {
            self.flush_count += 1;
        }
        Ok(())
    }

    fn write_playback_pcm(&mut self, samples: &[i16]) -> Result<(), String> {
        if !self.active || samples.len() != WORK_PLAYBACK_BLOCK_SAMPLES {
            return Err("inactive or invalid block".into());
        }
        self.blocks_written += 1;
        Ok(())
    }

    fn flush_and_stop(&mut self) {
        self.active = false;
        self.flush_count += 1;
    }
}

/// Dedicated SDL3 audio playback stream for Workstation Mode (`48 kHz`, stereo `S16`).
///
/// Created strictly when Work playback consent is active, bounded to 40 ms inside
/// SDL's stream buffer, and immediately cleared, paused, and destroyed on detach,
/// revocation, focus loss, `ReleaseInput`, or playback grant loss.
pub struct SdlWorkAudioSink {
    stream: *mut SDL_AudioStream,
    active: bool,
    retry_after: Option<Instant>,
}

impl Default for SdlWorkAudioSink {
    fn default() -> Self {
        Self::new()
    }
}

impl SdlWorkAudioSink {
    pub fn new() -> Self {
        Self {
            stream: std::ptr::null_mut(),
            active: false,
            retry_after: None,
        }
    }

    pub fn is_open(&self) -> bool {
        !self.stream.is_null()
    }

    fn ensure_open(&mut self) -> Result<*mut SDL_AudioStream, String> {
        if !self.stream.is_null() {
            return Ok(self.stream);
        }
        let now = Instant::now();
        if self.retry_after.is_some_and(|until| now < until) {
            return Err("SDL audio open cooling down".into());
        }
        // SAFETY: lazily initializes SDL audio subsystem on the main thread if needed.
        unsafe {
            if SDL_WasInit(SDL_INIT_AUDIO) == 0 && !SDL_InitSubSystem(SDL_INIT_AUDIO) {
                self.retry_after = Some(now + AUDIO_OPEN_RETRY_COOLDOWN);
                return Err(crate::sdl::error());
            }
        }
        let spec = SDL_AudioSpec {
            format: SDL_AUDIO_S16,
            channels: i32::from(WORK_PLAYBACK_CHANNELS),
            freq: WORK_AUDIO_SAMPLE_RATE as i32,
        };
        // SAFETY: opens a dedicated push-only playback stream isolated from GameStream audio.
        let stream = unsafe {
            SDL_OpenAudioDeviceStream(
                SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
                &spec,
                None,
                std::ptr::null_mut(),
            )
        };
        if stream.is_null() {
            self.retry_after = Some(now + AUDIO_OPEN_RETRY_COOLDOWN);
            return Err(crate::sdl::error());
        }
        // SAFETY: `stream` is non-null and owned exclusively by `self`.
        unsafe {
            let _ = SDL_ResumeAudioStreamDevice(stream);
        }
        self.retry_after = None;
        self.stream = stream;
        Ok(stream)
    }
}

impl WorkAudioSink for SdlWorkAudioSink {
    fn set_active(&mut self, active: bool) -> Result<(), String> {
        if !active {
            self.flush_and_stop();
            return Ok(());
        }
        self.active = true;
        self.ensure_open().map(|_| ())
    }

    fn write_playback_pcm(&mut self, samples: &[i16]) -> Result<(), String> {
        if !self.active {
            return Err("Work audio playback is not active".into());
        }
        if samples.len() != WORK_PLAYBACK_BLOCK_SAMPLES {
            return Err("Work audio block length mismatch".into());
        }
        let stream = self.ensure_open()?;
        let byte_len = std::mem::size_of_val(samples) as i32;
        // SAFETY: `stream` is a live dedicated SDL3 audio stream owned by `self`.
        unsafe {
            if SDL_GetAudioStreamQueued(stream) > MAX_SDL_QUEUED_BYTES {
                let _ = SDL_ClearAudioStream(stream);
            }
            if !SDL_PutAudioStreamData(stream, samples.as_ptr().cast(), byte_len) {
                return Err(crate::sdl::error());
            }
        }
        Ok(())
    }

    fn flush_and_stop(&mut self) {
        self.active = false;
        self.retry_after = None;
        if !self.stream.is_null() {
            // SAFETY: `stream` is owned by `self`; clear queued PCM, pause, and destroy immediately.
            unsafe {
                let _ = SDL_ClearAudioStream(self.stream);
                let _ = SDL_PauseAudioStreamDevice(self.stream);
                SDL_DestroyAudioStream(self.stream);
            }
            self.stream = std::ptr::null_mut();
        }
    }
}

impl Drop for SdlWorkAudioSink {
    fn drop(&mut self) {
        self.flush_and_stop();
    }
}

struct BufferedBlock {
    received_at: Instant,
    samples: Vec<i16>,
}

impl Drop for BufferedBlock {
    fn drop(&mut self) {
        self.samples.fill(0);
    }
}

/// Bounded local playout and microphone capture bridge for Workstation Mode.
///
/// Enforces the exact `work_audio` 8-block / 50 ms freshness contract on the
/// desktop media boundary so stale audio never accumulates and `teardown()`
/// wipes all queued PCM immediately.
pub struct WorkAudioAdapter {
    playback_enabled: bool,
    mic_enabled: bool,
    playback_queue: VecDeque<BufferedBlock>,
    mic_staging: Vec<i16>,
    last_time: Option<Instant>,
    dropped_overflow: u64,
    dropped_expired: u64,
}

impl Default for WorkAudioAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkAudioAdapter {
    pub fn new() -> Self {
        Self {
            playback_enabled: false,
            mic_enabled: false,
            playback_queue: VecDeque::with_capacity(MAX_PLAYBACK_BLOCKS),
            mic_staging: Vec::with_capacity(WORK_MIC_BLOCK_SAMPLES * 2),
            last_time: None,
            dropped_overflow: 0,
            dropped_expired: 0,
        }
    }

    pub fn playback_enabled(&self) -> bool {
        self.playback_enabled
    }

    pub fn mic_enabled(&self) -> bool {
        self.mic_enabled
    }

    pub fn set_playback_enabled(&mut self, enabled: bool) {
        self.playback_enabled = enabled;
        if !enabled {
            self.clear_playback();
        }
    }

    pub fn set_mic_enabled(&mut self, enabled: bool) {
        self.mic_enabled = enabled;
        if !enabled {
            self.clear_microphone();
        }
    }

    pub fn queued_playback_blocks(&self) -> usize {
        self.playback_queue.len()
    }

    pub fn dropped_overflow_blocks(&self) -> u64 {
        self.dropped_overflow
    }

    pub fn dropped_expired_blocks(&self) -> u64 {
        self.dropped_expired
    }

    fn advance_clock(&mut self, now: Instant) -> Result<(), AudioError> {
        if self.last_time.is_some_and(|prev| now < prev) {
            return Err(AudioError::Stale);
        }
        self.last_time = Some(now);
        self.purge_expired(now);
        Ok(())
    }

    fn purge_expired(&mut self, now: Instant) {
        while let Some(front) = self.playback_queue.front() {
            if now.saturating_duration_since(front.received_at) >= PLAYBACK_EXPIRY {
                self.playback_queue.pop_front();
                self.dropped_expired += 1;
            } else {
                break;
            }
        }
    }

    /// Pushes one 5 ms stereo playback PCM block (480 `i16` samples) into the
    /// bounded queue. Drops expired blocks (>= 50 ms old) and evicts the oldest
    /// block when already at `MAX_PLAYBACK_BLOCKS` (8).
    pub fn push_playback_block(
        &mut self,
        samples: &[i16],
        received_at: Instant,
        now: Instant,
    ) -> Result<(), AudioError> {
        if !self.playback_enabled {
            return Err(AudioError::Denied);
        }
        if samples.len() != WORK_PLAYBACK_BLOCK_SAMPLES {
            return Err(AudioError::Invalid);
        }
        if received_at > now {
            return Err(AudioError::Stale);
        }
        self.advance_clock(now)?;
        if now.duration_since(received_at) >= PLAYBACK_EXPIRY {
            self.dropped_expired += 1;
            return Ok(());
        }
        if self.playback_queue.len() >= MAX_PLAYBACK_BLOCKS {
            self.playback_queue.pop_front();
            self.dropped_overflow += 1;
        }
        self.playback_queue.push_back(BufferedBlock {
            received_at,
            samples: samples.to_vec(),
        });
        Ok(())
    }

    /// Pops the next fresh 5 ms playback PCM block for output delivery.
    /// Returns `Err(AudioError::Stale)` if blocks were discarded due to >= 50 ms
    /// expiry, or `Err(AudioError::Unavailable)` when empty.
    pub fn pop_playback_block(&mut self, now: Instant) -> Result<Vec<i16>, AudioError> {
        if !self.playback_enabled {
            return Err(AudioError::Denied);
        }
        let had_any = !self.playback_queue.is_empty();
        self.advance_clock(now)?;
        match self.playback_queue.pop_front() {
            Some(mut block) => Ok(std::mem::take(&mut block.samples)),
            None if had_any => Err(AudioError::Stale),
            None => Err(AudioError::Unavailable),
        }
    }

    /// Stages captured 48 kHz mono microphone samples and yields sealed 5 ms
    /// [`Block`]s (240 samples each) ready for `Channels::microphone`.
    /// Never retains more than `MAX_PLAYBACK_BLOCKS` worth of mic audio.
    pub fn push_mic_samples(&mut self, samples: &[i16]) -> Result<Vec<Block>, AudioError> {
        if !self.mic_enabled {
            return Err(AudioError::Denied);
        }
        let max_staging = WORK_MIC_BLOCK_SAMPLES * MAX_PLAYBACK_BLOCKS;
        self.mic_staging.extend_from_slice(samples);
        if self.mic_staging.len() > max_staging {
            let excess = self.mic_staging.len() - max_staging;
            self.mic_staging.drain(..excess);
        }
        let mut blocks = Vec::new();
        while self.mic_staging.len() >= WORK_MIC_BLOCK_SAMPLES {
            let chunk: Vec<i16> = self.mic_staging.drain(..WORK_MIC_BLOCK_SAMPLES).collect();
            blocks.push(Block::new(Direction::Microphone, &chunk)?);
        }
        Ok(blocks)
    }

    /// Wipes and drops all queued playback PCM blocks immediately.
    pub fn clear_playback(&mut self) {
        self.playback_queue.clear();
    }

    /// Wipes and drops all staged microphone samples immediately.
    pub fn clear_microphone(&mut self) {
        self.mic_staging.fill(0);
        self.mic_staging.clear();
    }

    /// Immediately stops both playback and microphone capture and wipes all
    /// buffered samples (used on focus loss, ReleaseInput, disconnect, handoff,
    /// or revocation).
    pub fn teardown(&mut self) {
        self.playback_enabled = false;
        self.mic_enabled = false;
        self.clear_playback();
        self.clear_microphone();
        self.last_time = None;
    }

    /// Tears down local audio state and immediately flushes/destroys the output `sink`.
    pub fn teardown_with_sink<S: WorkAudioSink + ?Sized>(&mut self, sink: &mut S) {
        self.teardown();
        sink.flush_and_stop();
    }

    /// Drains all currently queued fresh 5 ms playback PCM blocks into `sink`.
    ///
    /// Strictly gated by `playback_enabled`: whenever playback consent is off,
    /// immediately flushes and stops `sink` and delivers zero blocks. Temporary
    /// PCM buffers are zeroed immediately after handoff to `sink`.
    pub fn drain_playback_to_sink<S: WorkAudioSink + ?Sized>(
        &mut self,
        now: Instant,
        sink: &mut S,
    ) -> usize {
        if !self.playback_enabled {
            sink.flush_and_stop();
            return 0;
        }
        if sink.set_active(true).is_err() {
            // Still advance clock/purge expired blocks so stale audio never accumulates
            // while waiting for an audio device.
            let _ = self.advance_clock(now);
            return 0;
        }
        let mut delivered = 0;
        while let Ok(mut block) = self.pop_playback_block(now) {
            let wrote = sink.write_playback_pcm(&block).is_ok();
            block.fill(0);
            if wrote {
                delivered += 1;
            } else {
                break;
            }
        }
        delivered
    }

    /// Returns the freshness limit enforced by this adapter (`50 ms`).
    pub const fn expiry() -> Duration {
        PLAYBACK_EXPIRY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_playback_to_sink_enforces_grant_lifecycle_and_flush_on_loss() {
        let mut audio = WorkAudioAdapter::new();
        let mut sink = NoopWorkAudioSink::default();
        let t0 = Instant::now();
        let block = vec![11i16; WORK_PLAYBACK_BLOCK_SAMPLES];

        // Playback disabled: drain immediately flushes/stops sink and writes nothing.
        assert_eq!(audio.drain_playback_to_sink(t0, &mut sink), 0);
        assert!(!sink.active);
        assert_eq!(sink.blocks_written, 0);
        assert_eq!(sink.flush_count, 1);

        // Enable playback grant and enqueue two fresh 5 ms blocks.
        audio.set_playback_enabled(true);
        audio.push_playback_block(&block, t0, t0).unwrap();
        audio.push_playback_block(&block, t0, t0 + Duration::from_millis(5)).unwrap();
        assert_eq!(
            audio.drain_playback_to_sink(t0 + Duration::from_millis(10), &mut sink),
            2
        );
        assert!(sink.active);
        assert_eq!(sink.blocks_written, 2);
        assert_eq!(audio.queued_playback_blocks(), 0);

        // Revoking playback grant immediately clears queued audio and flushes/stops sink.
        audio
            .push_playback_block(
                &block,
                t0 + Duration::from_millis(15),
                t0 + Duration::from_millis(15),
            )
            .unwrap();
        assert_eq!(audio.queued_playback_blocks(), 1);
        audio.set_playback_enabled(false);
        assert_eq!(audio.queued_playback_blocks(), 0);
        assert_eq!(
            audio.drain_playback_to_sink(t0 + Duration::from_millis(20), &mut sink),
            0
        );
        assert!(!sink.active);
        assert_eq!(sink.flush_count, 2);

        // Re-enable, queue, then teardown_with_sink flushes immediately.
        audio.set_playback_enabled(true);
        audio
            .push_playback_block(
                &block,
                t0 + Duration::from_millis(25),
                t0 + Duration::from_millis(25),
            )
            .unwrap();
        assert_eq!(
            audio.drain_playback_to_sink(t0 + Duration::from_millis(25), &mut sink),
            1
        );
        assert!(sink.active);
        audio.teardown_with_sink(&mut sink);
        assert!(!audio.playback_enabled());
        assert!(!sink.active);
        assert_eq!(sink.flush_count, 3);
    }

    #[test]
    fn playback_queue_enforces_8_block_bound_and_50ms_expiry() {
        let mut audio = WorkAudioAdapter::new();
        let t0 = Instant::now();
        let block = vec![42i16; WORK_PLAYBACK_BLOCK_SAMPLES];

        // Denied until playback consent is active.
        assert_eq!(audio.push_playback_block(&block, t0, t0), Err(AudioError::Denied));

        audio.set_playback_enabled(true);
        // Wrong sample length rejected.
        assert_eq!(
            audio.push_playback_block(&[1, 2, 3], t0, t0),
            Err(AudioError::Invalid)
        );

        // Push 11 blocks (3 over MAX_PLAYBACK_BLOCKS=8): oldest 3 dropped.
        for i in 1..=(MAX_PLAYBACK_BLOCKS + 3) {
            let mut b = vec![0i16; WORK_PLAYBACK_BLOCK_SAMPLES];
            b[0] = i as i16;
            audio.push_playback_block(&b, t0, t0).unwrap();
            assert!(audio.queued_playback_blocks() <= MAX_PLAYBACK_BLOCKS);
        }
        assert_eq!(audio.queued_playback_blocks(), MAX_PLAYBACK_BLOCKS);
        assert_eq!(audio.dropped_overflow_blocks(), 3);

        // First popped block is #4 (1, 2, 3 were evicted).
        let first = audio.pop_playback_block(t0 + Duration::from_millis(10)).unwrap();
        assert_eq!(first[0], 4);

        // At 50 ms expiry, all remaining blocks stamped at t0 are dropped.
        let t_expired = t0 + PLAYBACK_EXPIRY;
        assert_eq!(audio.pop_playback_block(t_expired), Err(AudioError::Stale));
        assert_eq!(audio.queued_playback_blocks(), 0);
        assert_eq!(audio.dropped_expired_blocks(), 7);

        // Already-expired incoming block is dropped without entering queue.
        audio.push_playback_block(&block, t0, t_expired).unwrap();
        assert_eq!(audio.queued_playback_blocks(), 0);
    }

    #[test]
    fn microphone_and_teardown_clear_all_state() {
        let mut audio = WorkAudioAdapter::new();
        let samples = vec![123i16; WORK_MIC_BLOCK_SAMPLES * 2 + 10];
        assert_eq!(audio.push_mic_samples(&samples).err(), Some(AudioError::Denied));

        audio.set_mic_enabled(true);
        let blocks = audio.push_mic_samples(&samples).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].samples().len(), WORK_MIC_BLOCK_SAMPLES);
        assert_eq!(blocks[0].direction(), Direction::Microphone);

        audio.set_playback_enabled(true);
        let t0 = Instant::now();
        audio
            .push_playback_block(&vec![7i16; WORK_PLAYBACK_BLOCK_SAMPLES], t0, t0)
            .unwrap();
        assert_eq!(audio.queued_playback_blocks(), 1);

        audio.teardown();
        assert!(!audio.playback_enabled());
        assert!(!audio.mic_enabled());
        assert_eq!(audio.queued_playback_blocks(), 0);
        assert_eq!(audio.push_mic_samples(&[0; 240]).err(), Some(AudioError::Denied));
    }
}
