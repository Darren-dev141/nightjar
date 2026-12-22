//! `nightjar --check-decoders <report file>` (Linux): whether the native VA-API decoder gets the
//! bundled clips right on this device, and how long it and FFmpeg's take for a picture, without a
//! window or a PC. Native decoding has to be at least as good as FFmpeg on two devices before it
//! becomes a platform's default (gate M4 in `docs/designs/30-r71-parity.md`).

use std::path::Path;
use std::time::{Duration, Instant};

use super::{native_check, vaapi_direct};
use crate::media::{self, Hardware, Pictures, Received, VideoDecoder};
use crate::native_decode::Codec;

/// The pace of a 60 FPS stream. Without the pauses the GPU's clocks would stay up.
const INTERVAL: Duration = Duration::from_micros(16_667);

/// Rounds in which FFmpeg, the native decoder twice and FFmpeg again pass over a clip, so that a
/// device that warms up or slows down does so for both.
const ROUNDS: usize = 10;

/// Decodes an access unit until the GPU has finished its picture.
type Decode = Box<dyn FnMut(&[u8]) -> Result<(), String>>;

fn ffmpeg(codec: media::Codec) -> Result<Decode, String> {
    let pictures = Pictures::default();
    let mut decoder = VideoDecoder::open_first(codec, pictures, Hardware::Vaapi, true, |_, _| {})?;
    // As in a stream, which waits for the GPU here and hands the picture on without a copy.
    decoder.export_dmabuf();
    Ok(Box::new(move |data| {
        let status = decoder.send(data, 0);
        let picture = decoder.receive();
        if status == 0 && matches!(picture, Received::Frame(_)) && !decoder.refused() {
            Ok(())
        } else {
            Err(format!("FFmpeg made no picture ({status})"))
        }
    }))
}

fn native(codec: Codec) -> Decode {
    let mut decoder = vaapi_direct::Standalone::new(None, codec);
    Box::new(move |data| {
        let shown = decoder.decode(data)?;
        shown.map(drop).ok_or_else(|| "it showed no picture".into())
    })
}

/// Decodes a clip once and adds the microseconds each picture took to `times`. The key frame is
/// left out, as a stream rarely has one.
fn pass(samples: &[Vec<u8>], decode: &mut Decode, times: &mut Vec<u64>) -> Result<(), String> {
    let mut due = Instant::now();
    for (index, data) in samples.iter().enumerate() {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        due += INTERVAL;
        let started = Instant::now();
        decode(data)?;
        if index > 0 {
            times.push(started.elapsed().as_micros() as u64);
        }
    }
    Ok(())
}

fn summary(times: &mut [u64]) -> String {
    times.sort_unstable();
    let count = times.len();
    let at = |percent: usize| times[(count * percent).div_ceil(100) - 1] as f64 / 1000.0;
    let (p50, p95, p99) = (at(50), at(95), at(99));
    format!("p50 {p50:.2}, p95 {p95:.2}, p99 {p99:.2} ms over {count} pictures")
}

/// How both decoders do with `codec`, or why the native one cannot take it over here.
fn compare(codec: Codec) -> Result<String, String> {
    if !vaapi_direct::device_decodes_right(None, codec) {
        return Err("it decoded the clip wrong".into());
    }
    let clip = crate::mp4::read(native_check::clip_of(codec).0)?;
    let ffmpeg = ffmpeg(crate::latency_bench::decoder_codec(clip.codec))?;
    let mut decoders = [ffmpeg, native(codec)];
    let mut times = [Vec::new(), Vec::new()];
    for decode in &mut decoders {
        pass(&clip.samples, decode, &mut Vec::new())?;
    }
    for _ in 0..ROUNDS {
        for which in [0, 1, 1, 0] {
            pass(&clip.samples, &mut decoders[which], &mut times[which])?;
        }
    }
    let [ffmpeg, native] = times.each_mut().map(|times| summary(times));
    Ok(format!("right; native {native}; FFmpeg {ffmpeg}"))
}

/// Writes the driver and a line for each codec to `report`. Returns the exit code: 0 if the native
/// decoder gets every codec right that the device decodes, 1 if not, 2 without a VA-API device.
pub fn check_decoders(report: &Path) -> i32 {
    let mut code = 0;
    let mut text = match media::vaapi_device(None) {
        Ok(device) => format!("driver: {}\n", device.vendor),
        Err(error) => {
            code = 2;
            format!("driver: none ({error})\n")
        }
    };
    if code == 0 {
        for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
            let result = if vaapi_direct::device_decodes(None, codec) {
                compare(codec).unwrap_or_else(|why| {
                    code = 1;
                    format!("the native decoder failed: {why}")
                })
            } else {
                "not decoded by this device".to_owned()
            };
            text += &format!("{codec:?}: {result}\n");
        }
    }
    if let Err(error) = std::fs::write(report, &text) {
        eprintln!("nightjar: cannot write {}: {error}", report.display());
    }
    eprint!("{text}");
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_leaves_the_key_frame_out_and_stops_at_a_failure() {
        let samples = vec![vec![0], vec![1], vec![2]];
        let mut times = Vec::new();
        let mut decode: Decode = Box::new(|_| Ok(()));
        pass(&samples, &mut decode, &mut times).unwrap();
        assert_eq!(times.len(), 2);
        let mut decode: Decode = Box::new(|data| {
            if data == [1] {
                Err("lost".into())
            } else {
                Ok(())
            }
        });
        assert!(pass(&samples, &mut decode, &mut times).is_err());
        assert_eq!(times.len(), 2);
    }

    #[test]
    fn the_summary_names_percentiles_that_were_measured() {
        let mut times: Vec<u64> = (1..=100).rev().map(|ms| ms * 1000).collect();
        assert_eq!(
            summary(&mut times),
            "p50 50.00, p95 95.00, p99 99.00 ms over 100 pictures"
        );
        assert_eq!(
            summary(&mut [1500]),
            "p50 1.50, p95 1.50, p99 1.50 ms over 1 pictures"
        );
    }
}
