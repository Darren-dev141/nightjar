//! Phase 1: pair with a Moonlight host, launch an app, and run a counting session.
//!
//! Reads `<dir>/host.json`, keeps the client identity in `<dir>/identity.json` and the
//! pinned host certificate in `<dir>/host_cert.pem`. On the PS5 `<dir>` is
//! `/data/nightjar`; on a PC (`cargo run -p nightjar-ps5`) set `NIGHTJAR_PS5_DIR`.
//!
//! Everything here is platform-neutral, so the same code runs as the payload and as a
//! host-side binary. Output goes through `say`.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nightjar_core::http::{
    App, AppControl, HostClient, InfoPath, LaunchRequest, PairResult, random_ri_key,
};
use nightjar_core::sdp::*;
use nightjar_core::session::{
    AudioRenderer, AudioSetup, DecodeStatus, HostInfo, Interrupt, Listener, Location, Session,
    SessionConfig, Stage, VideoDecoder, VideoSetup,
};
use nightjar_core::video::{Frame, FrameType};
use serde::{Deserialize, Serialize};

pub type Say = Arc<dyn Fn(&str) + Send + Sync>;

const CONFIG_FILE: &str = "host.json";
const IDENTITY_FILE: &str = "identity.json";
const CERT_FILE: &str = "host_cert.pem";

/// `<dir>/host.json`. Every field has a default so a minimal file is just the address.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HostConfig {
    /// Host name or IP address.
    pub address: String,
    /// Plain-HTTP port (`DEFAULT_HTTP_PORT`, 47989).
    pub http_port: u16,
    /// PIN for the first pairing. The client chooses the PIN; enter the same one on the
    /// host's pairing dialog while the payload waits.
    pub pin: Option<String>,
    /// App name fragment to launch (case-insensitive). None picks the first app.
    pub app: Option<String>,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub bitrate_kbps: i32,
    /// How long the counting session runs before it stops.
    pub duration_s: u64,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            address: String::new(),
            http_port: 47989,
            pin: None,
            app: None,
            width: 1280,
            height: 720,
            fps: 30,
            bitrate_kbps: 4000,
            duration_s: 8,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    unique_id: String,
    certificate_pem: String,
    private_key_pem: String,
}

#[derive(Default)]
struct Counters {
    frames: AtomicU64,
    idr: AtomicU64,
    audio: AtomicU64,
    /// The termination code, or 0 while the stream runs.
    terminated: AtomicI32,
}

struct CountingDecoder {
    c: Arc<Counters>,
}

impl VideoDecoder for CountingDecoder {
    fn setup(&mut self, setup: &VideoSetup) -> Result<(), i32> {
        let _ = setup;
        Ok(())
    }

    fn submit(&mut self, frame: &Frame) -> DecodeStatus {
        self.c.frames.fetch_add(1, Ordering::Relaxed);
        if frame.frame_type == FrameType::Idr {
            self.c.idr.fetch_add(1, Ordering::Relaxed);
        }
        DecodeStatus::Ok
    }
}

struct CountingAudio {
    c: Arc<Counters>,
}

impl AudioRenderer for CountingAudio {
    fn init(&mut self, _setup: &AudioSetup) -> Result<(), i32> {
        Ok(())
    }

    fn play(&mut self, packet: Option<&[u8]>) {
        self.c.audio.fetch_add(1, Ordering::Relaxed);
        let _ = packet;
    }
}

struct Events {
    c: Arc<Counters>,
    say: Say,
}

impl Listener for Events {
    fn stage_complete(&self, stage: Stage) {
        (self.say)(&format!("stage ok: {}", stage.name()));
    }

    fn stage_failed(&self, stage: Stage, error: i32) {
        (self.say)(&format!("stage failed: {} ({error})", stage.name()));
    }

    fn connection_started(&self) {
        (self.say)("connected");
    }

    fn connection_terminated(&self, error: i32) {
        self.c.terminated.store(error, Ordering::Relaxed);
        (self.say)(&format!("terminated by host or network: {error}"));
    }

    fn warn(&self, message: &str) {
        (self.say)(&format!("warn: {message}"));
    }
}

pub fn run(dir: &Path, say: &Say) {
    match run_inner(dir, say) {
        Ok(()) => (say)("phase 1 done"),
        Err(e) => (say)(&format!("phase 1 failed: {e}")),
    }
}

fn run_inner(dir: &Path, say: &Say) -> Result<(), String> {
    let cfg_path = dir.join(CONFIG_FILE);
    let text = fs::read_to_string(&cfg_path).map_err(|e| format!("{}: {e}", cfg_path.display()))?;
    let cfg: HostConfig = serde_json::from_str(&text).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
    if cfg.address.is_empty() {
        return Err(format!("{}: no address", cfg_path.display()));
    }

    let identity = load_or_create_identity(dir, say)?;
    let mut client = HostClient::new(&cfg.address, cfg.http_port, Arc::new(identity))
        .map_err(|e| format!("host client: {e}"))?
        .with_device_name("Nightjar PS5");
    let cert_path = dir.join(CERT_FILE);
    if let Ok(pem) = fs::read_to_string(&cert_path) {
        client = client
            .with_server_certificate_pem(&pem)
            .map_err(|e| format!("{CERT_FILE}: {e}"))?;
    }

    let (info, path) = client
        .server_info_with_cert_check(true)
        .map_err(|e| format!("serverinfo: {e}"))?;
    (say)(&format!(
        "host {} ({}) app {} https {} via {path:?} paired {}",
        info.hostname,
        info.unique_id,
        info.app_version.as_deref().unwrap_or("?"),
        info.https_port,
        info.paired
    ));

    let mut info = info;
    if path != InfoPath::Pinned || !info.paired {
        let Some(pin) = cfg.pin.as_deref() else {
            return Err("host is not paired: set \"pin\" in host.json and enter it on the host".into());
        };
        (say)(&format!("pairing: enter PIN {pin} on the host now"));
        match client.pair(&info, pin).map_err(|e| format!("pair: {e}"))? {
            PairResult::Paired { server_certificate_pem } => {
                fs::write(&cert_path, &server_certificate_pem)
                    .map_err(|e| format!("{}: {e}", cert_path.display()))?;
                (say)("paired: host certificate saved");
            }
            other => return Err(format!("pairing did not complete: {other:?}")),
        }
        let (checked, path) = client
            .server_info_checked(true)
            .map_err(|e| format!("serverinfo after pairing: {e}"))?;
        (say)(&format!("host verified via {path:?} paired {}", checked.paired));
        if path != InfoPath::Pinned || !checked.paired {
            return Err("host did not confirm the pairing".into());
        }
        info = checked;
    }

    let apps = client
        .app_list(&info.capabilities)
        .map_err(|e| format!("applist: {e}"))?;
    let names: Vec<String> = apps.iter().map(|a| format!("{} [{}]", a.name, a.id)).collect();
    (say)(&format!("apps: {}", names.join(", ")));
    let app = pick_app(&apps, cfg.app.as_deref())?;
    (say)(&format!("launching {} [{}]", app.name, app.id));

    let ri_key = random_ri_key();
    let mut id_bytes = [0u8; 4];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id_bytes)
        .map_err(|_| "random key id failed".to_string())?;
    let ri_key_id = i32::from_be_bytes(id_bytes) & 0x7FFF_FFFF;
    let mut iv = [0u8; 16];
    iv[..4].copy_from_slice(&ri_key_id.to_be_bytes());
    let request = LaunchRequest {
        app_id: app.id,
        app_uuid: app.uuid.clone(),
        width: cfg.width as u32,
        height: cfg.height as u32,
        fps: cfg.fps as u32,
        ri_key,
        ri_key_id,
        ..Default::default()
    };
    let launched = client
        .launch(&request, &info)
        .map_err(|e| format!("launch: {e}"))?
        .ok_or_else(|| "host declined the launch".to_string())?;
    if let Some(warning) = &launched.warning {
        (say)(&format!("launch warning: {warning:?}"));
    }

    let stream = StreamConfig {
        width: cfg.width,
        height: cfg.height,
        fps: cfg.fps,
        bitrate_kbps: cfg.bitrate_kbps,
        packet_size: 1024,
        location: StreamLocation::Local,
        audio: AudioConfiguration::STEREO,
        supported_video_formats: VIDEO_FORMAT_H264,
        color_space: COLORSPACE_REC_709,
        color_range: COLOR_RANGE_LIMITED,
        encryption_flags: ENCFLG_ALL,
        // The launch's rikey/rikeyid; the engine uses them for the encrypted RTSP
        // handshake (the IV is the key id, big-endian, then zeros).
        remote_input_aes_key: ri_key,
        remote_input_aes_iv: iv,
        ..Default::default()
    };
    let host = HostInfo {
        address: cfg.address.clone(),
        app_version: info
            .app_version
            .clone()
            .unwrap_or_else(|| "7.1.431.-1".into()),
        rtsp_session_url: launched.rtsp_session_url,
        server_codec_mode_support: if info.server_codec_mode_support != 0 {
            info.server_codec_mode_support
        } else {
            SCM_H264
        },
    };

    let counters = Arc::new(Counters::default());
    let session = Session::start(
        &host,
        SessionConfig {
            stream,
            location: Location::Local,
            receive_decode_priority: true,
            receive_coalescing: true,
            ..Default::default()
        },
        Box::new(CountingDecoder { c: Arc::clone(&counters) }),
        Box::new(CountingAudio { c: Arc::clone(&counters) }),
        Arc::new(Events { c: Arc::clone(&counters), say: Arc::clone(say) }),
        &Interrupt::default(),
    )
    .map_err(|e| format!("session: {e}"))?;
    (say)(&format!(
        "session started: {}x{}x{} {} kbps, {}s",
        cfg.width, cfg.height, cfg.fps, cfg.bitrate_kbps, cfg.duration_s
    ));

    let start = Instant::now();
    let mut next_tick = Duration::from_secs(1);
    while start.elapsed() < Duration::from_secs(cfg.duration_s) {
        std::thread::sleep(Duration::from_millis(100));
        if start.elapsed() >= next_tick {
            (say)(&format!(
                "t={}s frames={} idr={} audio={}",
                next_tick.as_secs(),
                counters.frames.load(Ordering::Relaxed),
                counters.idr.load(Ordering::Relaxed),
                counters.audio.load(Ordering::Relaxed)
            ));
            next_tick += Duration::from_secs(1);
        }
        if counters.terminated.load(Ordering::Relaxed) != 0 {
            break;
        }
    }

    let stats = session.stats();
    let rtt_ms = stats.rtt.map(|(rtt, _)| rtt.as_secs_f64() * 1000.0);
    (say)(&format!(
        "session stats: frames {} idr {} audio {} need_idr {} rtt_ms {:.1} {:?}",
        stats.frames_submitted,
        counters.idr.load(Ordering::Relaxed),
        stats.audio_packets,
        stats.frames_need_idr,
        rtt_ms.unwrap_or(-1.0),
        stats.connection_status
    ));
    session.stop();
    Ok(())
}

/// `Content-Length` of an HTTP request head, if present.
pub fn content_length(head: &str) -> Option<usize> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

/// Load `<dir>/identity.json` or generate a client identity (RSA-2048, one time).
fn load_or_create_identity(dir: &Path, say: &Say) -> Result<nightjar_core::http::ClientIdentity, String> {
    let path = dir.join(IDENTITY_FILE);
    if let Ok(text) = fs::read_to_string(&path) {
        let f: IdentityFile = serde_json::from_str(&text).map_err(|e| format!("{IDENTITY_FILE}: {e}"))?;
        return nightjar_core::http::ClientIdentity::from_pem(
            f.unique_id,
            &f.certificate_pem,
            &f.private_key_pem,
        )
        .map_err(|e| format!("{IDENTITY_FILE}: {e}"));
    }
    let id = nightjar_core::http::ClientIdentity::generate()
        .map_err(|e| format!("client identity: {e}"))?;
    let file = IdentityFile {
        unique_id: id.unique_id().to_owned(),
        certificate_pem: id.certificate_pem().to_owned(),
        private_key_pem: id.private_key_pem().to_owned(),
    };
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::write(&path, serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    (say)(&format!("generated client identity {file}", file = id.unique_id()));
    Ok(id)
}

/// Pick the app whose name contains `want` (case-insensitive), or the first app when
/// `want` is None. Reserved control tiles are skipped unless named explicitly.
fn pick_app(apps: &[App], want: Option<&str>) -> Result<App, String> {
    if apps.is_empty() {
        return Err("host listed no apps".into());
    }
    if let Some(want) = want {
        let want = want.to_lowercase();
        return apps
            .iter()
            .find(|a| a.name.to_lowercase().contains(&want))
            .cloned()
            .ok_or_else(|| {
                let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
                format!("no app matches {want:?}; host lists: {}", names.join(", "))
            });
    }
    apps.iter()
        .find(|a| a.control == AppControl::None)
        .or_else(|| apps.first())
        .cloned()
        .ok_or_else(|| "host listed no launchable app".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_length_reads_the_header_case_insensitively() {
        let head = "POST /config HTTP/1.1\r\nHost: ps5\r\ncontent-length: 74\r\n\r\n";
        assert_eq!(content_length(head), Some(74));
        assert_eq!(content_length("GET / HTTP/1.0\r\n\r\n"), None);
    }

    fn app(name: &str, id: i32, control: AppControl) -> App {
        App {
            name: name.into(),
            id,
            hdr_supported: false,
            uuid: String::new(),
            host_index: None,
            art_version: String::new(),
            control,
            monitor_resume: false,
        }
    }

    #[test]
    fn config_defaults_fill_a_minimal_file() {
        let cfg: HostConfig = serde_json::from_str(r#"{"address":"192.168.1.10"}"#).unwrap();
        assert_eq!(cfg.address, "192.168.1.10");
        assert_eq!(cfg.http_port, 47989);
        assert_eq!((cfg.width, cfg.height, cfg.fps), (1280, 720, 30));
        assert_eq!(cfg.bitrate_kbps, 4000);
        assert_eq!(cfg.duration_s, 8);
        assert!(cfg.pin.is_none() && cfg.app.is_none());
    }

    #[test]
    fn config_reads_overrides() {
        let cfg: HostConfig = serde_json::from_str(
            r#"{"address":"pc","http_port":47990,"pin":"1234","app":"desk","width":1920,"height":1080,"fps":60,"bitrate_kbps":12000,"duration_s":3}"#,
        )
        .unwrap();
        assert_eq!(cfg.http_port, 47990);
        assert_eq!(cfg.pin.as_deref(), Some("1234"));
        assert_eq!(cfg.app.as_deref(), Some("desk"));
        assert_eq!((cfg.width, cfg.height, cfg.fps, cfg.bitrate_kbps, cfg.duration_s), (1920, 1080, 60, 12000, 3));
    }

    #[test]
    fn pick_app_takes_the_first_plain_app_by_default() {
        let apps = vec![
            app("Terminate", 10, AppControl::Terminate),
            app("Desktop", 1, AppControl::None),
            app("Steam", 2, AppControl::None),
        ];
        assert_eq!(pick_app(&apps, None).unwrap().name, "Desktop");
    }

    #[test]
    fn pick_app_matches_a_case_insensitive_fragment() {
        let apps = vec![app("Desktop", 1, AppControl::None), app("Steam Big Picture", 2, AppControl::None)];
        assert_eq!(pick_app(&apps, Some("STEAM")).unwrap().id, 2);
        let err = pick_app(&apps, Some("minecraft")).unwrap_err();
        assert!(err.contains("Desktop") && err.contains("Steam Big Picture"), "{err}");
    }

    #[test]
    fn pick_app_reports_an_empty_list() {
        assert!(pick_app(&[], None).is_err());
    }

    #[test]
    fn identity_file_round_trips() {
        let id = nightjar_core::http::ClientIdentity::generate().unwrap();
        let file = IdentityFile {
            unique_id: id.unique_id().to_owned(),
            certificate_pem: id.certificate_pem().to_owned(),
            private_key_pem: id.private_key_pem().to_owned(),
        };
        let text = serde_json::to_string(&file).unwrap();
        let back: IdentityFile = serde_json::from_str(&text).unwrap();
        let same = nightjar_core::http::ClientIdentity::from_pem(
            back.unique_id,
            &back.certificate_pem,
            &back.private_key_pem,
        )
        .unwrap();
        assert_eq!(same.unique_id(), id.unique_id());
    }
}
