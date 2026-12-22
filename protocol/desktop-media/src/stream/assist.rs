//! What a running stream tells an AI assistant the player gave access to: its
//! measurements and the Stream Doctor's verdict, as JSON. Never the game, the PC
//! or an address.

use nightjar_policy::health::Report;
use serde_json::{Value, json};

use super::*;

/// A measured figure, or null where nobody measured it.
fn figure(value: f32) -> Value {
    if value >= 0.0 {
        json!((f64::from(value) * 10.0).round() / 10.0)
    } else {
        Value::Null
    }
}

/// The health report's figures, each the worst of the last 30 seconds.
fn figures(report: &Report) -> Value {
    let pc = if report.host_includes_send {
        "pc_with_sending_p95_ms"
    } else {
        "pc_p95_ms"
    };
    let mut value = json!({
        "loss_percent": figure(report.worst_loss_percent),
        "decode_ms": figure(report.worst_decode_ms),
        "display_wait_p95_ms": figure(report.worst_display_p95_ms),
        "seconds_counted": report.samples,
        "network_stalls_in_35_minutes": report.stalls,
        "figures_are": "the worst of the last 30 seconds, not an average",
    });
    value[pc] = figure(report.worst_host_p95_ms);
    if report.stalls > 1 {
        value["network_stall_every_ms"] = json!(report.stall_period_ms);
    }
    value
}

impl Streaming {
    /// One reading of this stream.
    pub fn assist_live(&mut self) -> Value {
        let report = self
            .doctor
            .report(self.started.elapsed().as_millis() as u64);
        let mut value = figures(&report);
        let facts = &self.facts;
        value["stream"] = json!("now");
        value["seconds"] = json!(self.started.elapsed().as_secs());
        value["width"] = json!(facts.width);
        value["height"] = json!(facts.height);
        value["asked_fps"] = json!(facts.fps);
        value["codec"] = json!(codec_name(facts.format));
        value["hdr"] = json!(present::hdr_negotiated(self.settings.hdr, facts.format));
        value["wireless"] = json!(facts.wireless);
        value["bitrate_kbps"] = json!(self.bitrate_kbps.max(facts.bitrate_kbps.max(0) as u32));
        value["round_trip_ms"] = self
            .session
            .stats()
            .rtt
            .map_or(Value::Null, |(rtt, _)| figure(rtt.as_secs_f32() * 1000.0));
        value
    }

    /// The Stream Doctor's verdict, as its card in the Control Center has it. The PC's part
    /// of the evidence arrives after the first look, so a second one a moment later knows more.
    pub fn assist_doctor(&mut self, screen: (u32, u32)) -> Value {
        let look = self.doctor_look(screen);
        json!({
            "verdict": look.diagnosis,
            "in_words": look.technical,
            "advice": look.extra_advice,
            "pc_reported": look.host.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            findings: Vec::new(),
            samples: 12,
            recent: true,
            worst_loss_percent: 1.26,
            worst_decode_ms: -1.0,
            worst_host_p95_ms: 7.0,
            worst_display_p95_ms: 0.0,
            stalls: 0,
            stall_period_ms: 0,
            host_includes_send: true,
            late_samples: 0,
            channel_scan: None,
        }
    }

    #[test]
    fn what_nobody_measured_is_null_and_not_zero() {
        let value = figures(&report());
        assert_eq!(value["loss_percent"], 1.3);
        assert_eq!(value["decode_ms"], Value::Null);
        assert_eq!(value["display_wait_p95_ms"], 0.0);
    }

    #[test]
    fn the_pc_time_says_whether_it_includes_sending() {
        let mut report = report();
        assert_eq!(figures(&report)["pc_with_sending_p95_ms"], 7.0);
        report.host_includes_send = false;
        let value = figures(&report);
        assert_eq!(value["pc_p95_ms"], 7.0);
        assert!(value.get("pc_with_sending_p95_ms").is_none());
    }
}
