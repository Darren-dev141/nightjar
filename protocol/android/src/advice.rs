//! Stream tips for the app's `com.limelight.tips` package: the shared book and meter of
//! `nightjar_policy::advice` through `com.limelight.nvstream.jni.NightjarAdviceJni`. Everything is
//! JSON in and JSON out. `advice_contract.json` holds both sides of the calls.

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{jlong, jstring};
use nightjar_core::http::native_api::advice::{Record, Setup, ShownAt, mark};
use nightjar_policy::advice::{Extra, LargePictures, Meter};
use nightjar_policy::stats::Stats;
use serde::Deserialize;

use crate::native_api;
use crate::slab::MutexSlab;

/// A stream's meter, and the running totals of its large pictures.
#[derive(Default)]
struct StreamMeter {
    meter: Meter,
    large: LargePictures,
}

static METER_SLAB: MutexSlab<StreamMeter> = MutexSlab::new();

/// One second of a stream. What was not measured is left out.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tick {
    now_ms: u64,
    recent_video: bool,
    fps: u32,
    loss_percent: Option<f32>,
    decode_ms: Option<f32>,
    received_fps: Option<f32>,
    shown_fps: Option<f32>,
    /// Absent on a device that does not report its temperature.
    thermal: Option<u32>,
    shown_ms: Option<f32>,
    #[serde(default)]
    shown_at: ShownAt,
    /// Totals since the stream started.
    large_bytes: u64,
    large_us: u64,
    /// The router keeps leaving its Wi-Fi channel, once in so many milliseconds.
    router_scan_ms: Option<u32>,
    setup: Setup,
}

impl StreamMeter {
    fn tick(&mut self, tick: &Tick) {
        let stats = Stats {
            now_ms: tick.now_ms,
            recent_video: tick.recent_video,
            fps: tick.fps,
            loss_percent: tick.loss_percent,
            decode_ms: tick.decode_ms,
            received_fps: tick.received_fps,
            shown_fps: tick.shown_fps,
            thermal_level: tick.thermal.unwrap_or(0),
            ..Stats::default()
        };
        let extra = Extra {
            shown_ms: tick.shown_ms,
            shown_at: tick.shown_at,
            large_kbps: self.large.tick(tick.large_bytes, tick.large_us),
            thermal: tick.thermal.is_some(),
            router_scan_ms: tick.router_scan_ms,
        };
        self.meter.tick(&stats, &extra, tick.setup);
    }
}

/// Whether the tick could be read.
fn meter_tick(handle: i64, tick: &str) -> bool {
    serde_json::from_str(tick)
        .is_ok_and(|tick| METER_SLAB.with(handle, |meter| meter.tick(&tick)).is_some())
}

/// The stream's record, which the app completes. The meter starts over.
fn meter_finish(handle: i64) -> Option<Record> {
    METER_SLAB
        .with(handle, std::mem::take)
        .and_then(|stream| stream.meter.finish())
}

pub fn call(request: Option<&str>) -> String {
    match request {
        Some(request) => nightjar_policy::advice::call(request),
        None => serde_json::json!({"error": "invalid", "detail": "the request is not a string"})
            .to_string(),
    }
}

/// The shared mark for a JSON list of texts, empty for anything else.
fn mark_of(parts: &str) -> String {
    let parts: Vec<String> = serde_json::from_str(parts).unwrap_or_default();
    if parts.is_empty() {
        return String::new();
    }
    mark(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

fn answer(env: &JNIEnv, text: &str) -> jstring {
    env.new_string(text)
        .map_or(std::ptr::null_mut(), |text| text.into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_adviceCall(
    mut env: JNIEnv,
    _: JClass,
    request: JString,
) -> jstring {
    let request = native_api::string(&mut env, &request);
    answer(&env, &call(request.as_deref()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_adviceMark(
    mut env: JNIEnv,
    _: JClass,
    parts: JString,
) -> jstring {
    let parts = native_api::string(&mut env, &parts).unwrap_or_default();
    answer(&env, &mark_of(&parts))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_meterCreate(
    _: JNIEnv,
    _: JClass,
) -> jlong {
    METER_SLAB.insert(StreamMeter::default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_meterDestroy(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    METER_SLAB.remove(handle);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_meterTick(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    tick: JString,
) {
    if let Some(tick) = native_api::string(&mut env, &tick) {
        meter_tick(handle, &tick);
    }
}

/// The record as JSON, null for a stream too short to say anything.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarAdviceJni_meterFinish(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    match meter_finish(handle).and_then(|record| serde_json::to_string(&record).ok()) {
        Some(record) => answer(&env, &record),
        None => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn contract() -> Value {
        serde_json::from_str(include_str!("advice_contract.json")).unwrap()
    }

    /// The wire contract with the app: the calls as `TipCalls.java` sends them, one after the other
    /// with the book of the one before, and their answers. The app's `TipCallsTest` reads the same file.
    #[test]
    fn answers_the_shared_contract_step_by_step() {
        let mut book = Value::Null;
        for step in contract()["calls"].as_array().unwrap() {
            let mut request = step["request"].clone();
            request["book"] = book.take();
            let mut answer: Value =
                serde_json::from_str(&call(Some(&request.to_string()))).unwrap();
            book = answer["book"].take();
            assert!(book.is_string(), "{}", step["name"]);
            answer.as_object_mut().unwrap().remove("book");
            assert_eq!(answer, step["response"], "{}", step["name"]);
        }
    }

    #[test]
    fn a_stream_of_the_contracts_ticks_gives_its_record() {
        let contract = contract();
        let handle = METER_SLAB.insert(StreamMeter::default());
        assert!(!meter_tick(handle, "{}"));
        for second in 1..=620u64 {
            let mut tick = contract["tick"].clone();
            tick["now_ms"] = json!(second * 1_000);
            tick["large_bytes"] = json!(second * 100_000);
            tick["large_us"] = json!(second * 10_000);
            tick["router_scan_ms"] = json!(5_000);
            assert!(meter_tick(handle, &tick.to_string()));
        }
        let record = meter_finish(handle).unwrap();
        assert_eq!(json!(record.setup), contract["tick"]["setup"]);
        assert!(record.seconds >= 600);
        assert_eq!(
            (record.shown_ms, record.shown_at),
            (Some(12.5), ShownAt::Screen)
        );
        assert_eq!((record.lossy, record.uneven), (Some(0), Some(0)));
        assert_eq!(record.room_kbps, Some(80_000));
        assert!(record.heat.is_some());
        assert_eq!(record.router_scan_ms, Some(5_000));
        assert!(!record.own_settings);
        assert!(meter_finish(handle).is_none(), "it starts over");
        METER_SLAB.remove(handle);
        assert!(!meter_tick(handle, &contract["tick"].to_string()));
    }

    #[test]
    fn marks_are_the_shared_ones() {
        assert_eq!(mark_of(r#"["a","b"]"#), mark(&["a", "b"]));
        assert_eq!(mark_of("nonsense"), "");
        let answer: Value = serde_json::from_str(&call(None)).unwrap();
        assert_eq!(answer["error"], "invalid");
    }
}
