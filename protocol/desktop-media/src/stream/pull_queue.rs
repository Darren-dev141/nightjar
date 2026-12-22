//! The queue behind an output that takes its sound itself, a device period at a time: WASAPI's
//! 7.1.4 thread and CoreAudio's render callback. SDL keeps the same for its own streams.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nightjar_core::session::now_us;

use super::pipeline::lock;
use super::playout::Playout;

/// What the device takes, under the lock `play` holds while it feeds it.
pub struct Queue {
    pub channels: usize,
    /// Interleaved samples waiting for the device.
    pub pcm: VecDeque<f32>,
    /// What runs dry is concealed from (`Playout::starve`); none before playback starts.
    pub playout: Option<Arc<Mutex<Playout>>>,
    /// Local stream playback gain as `f32::to_bits()` (`0.0..=1.0`, default `1.0`).
    pub stream_gain: Arc<AtomicU32>,
    /// Local stream quick-mute toggle.
    pub stream_muted: Arc<AtomicBool>,
}

impl Queue {
    pub fn new(channels: usize) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            // More than ever waits, so the device's own thread does not allocate.
            pcm: VecDeque::with_capacity(48 * 200 * channels),
            playout: None,
            stream_gain: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            stream_muted: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Fills `out` (interleaved) from the queue, concealing what it lacks
/// first, and silence after that. Applies local stream gain/mute with zero extra work when
/// unmuted at unity (`1.0`).
pub fn fill(queue: &mut Queue, out: &mut [f32]) {
    let needed = out.len() / queue.channels;
    let queued = queue.pcm.len() / queue.channels;
    if let Some(playout) = queue.playout.clone() {
        let mut playout = lock(&playout);
        let now = now_us();
        playout.taken(now);
        if queued < needed {
            queue.pcm.extend(playout.starve(needed - queued, now));
        }
    }
    let gain = super::pipeline::effective_stream_gain(
        queue.stream_gain.load(Ordering::Relaxed),
        queue.stream_muted.load(Ordering::Relaxed),
    );
    let n = out.len().min(queue.pcm.len());
    if gain <= 0.0 {
        // Keep draining queued samples while muted so latency never accumulates.
        if n > 0 {
            queue.pcm.drain(..n);
        }
        out.fill(0.0);
        return;
    }
    if n > 0 {
        let (front, back) = queue.pcm.as_slices();
        let first = n.min(front.len());
        out[..first].copy_from_slice(&front[..first]);
        let rest = n - first;
        if rest > 0 {
            out[first..n].copy_from_slice(&back[..rest]);
        }
        queue.pcm.drain(..n);
        if (gain - 1.0).abs() > f32::EPSILON {
            for sample in &mut out[..n] {
                *sample *= gain;
            }
        }
    }
    out[n..].fill(0.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7.1.4, the most there is.
    const CHANNELS: usize = 12;

    #[test]
    fn fill_keeps_the_interleaving_and_pads_with_silence() {
        let mut queue = Queue::new(CHANNELS);
        // Two frames, each channel numbered by its place.
        queue
            .pcm
            .extend((0..2 * CHANNELS).map(|i| (i % CHANNELS) as f32 + 1.0));
        let mut out = vec![-1.0; 3 * CHANNELS];
        fill(&mut queue, &mut out);
        for (i, sample) in out[..2 * CHANNELS].iter().enumerate() {
            assert_eq!(*sample, (i % CHANNELS) as f32 + 1.0, "sample {i}");
        }
        assert!(
            out[2 * CHANNELS..].iter().all(|s| *s == 0.0),
            "nothing to conceal from: silence"
        );
        assert!(queue.pcm.is_empty());
        // What the device does not take yet stays queued, in order.
        queue.pcm.extend((0..3 * CHANNELS).map(|i| i as f32));
        let mut one = vec![0.0; CHANNELS];
        fill(&mut queue, &mut one);
        assert_eq!(one, (0..CHANNELS).map(|i| i as f32).collect::<Vec<_>>());
        assert_eq!(queue.pcm.front(), Some(&(CHANNELS as f32)));
        // Wrapped VecDeque (both front and back slices non-empty) copies in exact order.
        let mut wrapped = Queue {
            pcm: VecDeque::with_capacity(4 * CHANNELS),
            ..Queue::new(CHANNELS)
        };
        wrapped.pcm.extend((0..3 * CHANNELS).map(|i| i as f32));
        wrapped.pcm.drain(..2 * CHANNELS);
        wrapped
            .pcm
            .extend((100..100 + 3 * CHANNELS).map(|i| i as f32));
        let mut buf = vec![-1.0; 4 * CHANNELS];
        fill(&mut wrapped, &mut buf);
        let expected: Vec<f32> = (2 * CHANNELS..3 * CHANNELS)
            .chain(100..100 + 3 * CHANNELS)
            .map(|i| i as f32)
            .collect();
        assert_eq!(buf, expected);
        assert!(wrapped.pcm.is_empty());

        // Local stream volume scales samples in place and mute drains the queue into silence.
        let mut scaled = Queue::new(CHANNELS);
        scaled
            .stream_gain
            .store(0.25_f32.to_bits(), Ordering::Relaxed);
        scaled.pcm.extend((0..CHANNELS).map(|_| 0.8_f32));
        let mut out_scaled = vec![-1.0; CHANNELS];
        fill(&mut scaled, &mut out_scaled);
        assert!(out_scaled.iter().all(|s| (*s - 0.2).abs() < 1e-6));
        assert!(scaled.pcm.is_empty());

        let mut muted = Queue::new(CHANNELS);
        muted.stream_muted.store(true, Ordering::Relaxed);
        muted.pcm.extend((0..2 * CHANNELS).map(|_| 0.75_f32));
        let mut out_muted = vec![1.0; CHANNELS];
        fill(&mut muted, &mut out_muted);
        assert!(out_muted.iter().all(|s| *s == 0.0));
        assert_eq!(
            muted.pcm.len(),
            CHANNELS,
            "muted fill drains played frames without accumulating lag"
        );
    }

    #[test]
    fn a_short_queue_is_concealed_from_the_playout_first() {
        use super::super::pipeline::AudioDecoder;
        let playout = Arc::new(Mutex::new(Playout::new(
            AudioDecoder::Pcm { channels: CHANNELS },
            5,
            480,
        )));
        let packet = vec![0x40u8; 2 * CHANNELS * 240];
        assert!(matches!(
            lock(&playout).packet(Some(&packet), 0, 0),
            super::super::playout::Fed::Play { .. }
        ));
        let mut queue = Queue {
            pcm: VecDeque::new(),
            playout: Some(playout.clone()),
            ..Queue::new(CHANNELS)
        };
        let mut out = vec![1.0; 480 * CHANNELS];
        fill(&mut queue, &mut out);
        // PCM conceals with silence, but as whole packets the playout counts.
        assert_eq!(lock(&playout).take_concealed(), 2);
        assert!(out.iter().all(|s| *s == 0.0));
    }
}
