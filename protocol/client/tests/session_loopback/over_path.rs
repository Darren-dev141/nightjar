//! A whole stream over a direct path ("Play over the internet") on a device where another program
//! may hold the PC's port numbers on every address, as on a Windows PC that runs Rubylight itself.

use std::net::{IpAddr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nightjar_core::roaming::RoamEvent;
use rubylight_traverse::client::{ClientConfig, ClientTunnel, HostInfo, Status};
use rubylight_traverse::host::{Device, HostConfig, HostService};
use rubylight_traverse::record::{Nat, Ports};
use rubylight_traverse::tunnel::{bindable_loopback, local_end, Protocol};

use crate::held::Held;
use crate::host::{start_host_behind_a_path, FakeHost, Media};
use crate::media::{audio_stream, h264_idr, Packetizer};
use crate::recorder::{
    await_mic_from, input_arrives, loopback_addresses, roam_events, roaming_config,
    send_initial_audio, start_session_at, until, Record,
};

const SECRET: [u8; 32] = [7; 32];

/// The PC's end, which leads to the ports `host` listens on.
fn pcs_end(host: &FakeHost) -> HostService {
    let port = |socket: &std::net::UdpSocket| socket.local_addr().unwrap().port();
    let service = HostService::start(HostConfig {
        ports: Ports {
            http: 0,
            https: 0,
            rtsp: host.rtsp_port,
            video: port(&host.video),
            audio: port(&host.audio),
            control: host.control_port,
            mic: port(&host.mic),
        },
        service: "127.0.0.1".parse().unwrap(),
        per_device_source: false,
        bind: "127.0.0.1:0".parse().unwrap(),
        local_ipv6: Vec::new(),
        stun_servers: Vec::new(),
        bootstrap: Vec::new(),
    })
    .unwrap();
    service.set_devices(vec![Device {
        id: "a".into(),
        name: "Laptop".into(),
        secret: SECRET,
    }]);
    service
}

/// This device's end, open with the numbers the PC names for its ports, and its address.
fn devices_end(slot: &str, pc: &HostService, named: Ports) -> (ClientTunnel, IpAddr) {
    let tunnel = ClientTunnel::start(ClientConfig {
        host_id: slot.into(),
        secret: SECRET,
        known: Some(HostInfo {
            session: Some(pc.session()),
            endpoints: vec![pc.local_addr().unwrap()],
            nat: Nat::None,
            ports: named,
        }),
        stun_servers: Vec::new(),
        bootstrap: Vec::new(),
        head_start: Duration::ZERO,
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match tunnel.status() {
            Status::Connected { address, .. } => return (tunnel, address),
            Status::LookingUp | Status::Punching if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            status => panic!("no path: {status:?}"),
        }
    }
}

/// RTSP, control, video, audio and the microphone all reach the PC behind the path, also after the
/// stream roamed. `beside` says whether another program has some of the numbers `named`.
fn streams_over_a_path(slot: &str, named: Ports, beside: bool) {
    let wanted = ClientConfig::loopback_for(slot);
    if bindable_loopback(wanted) != wanted {
        // macOS: every path is at 127.0.0.1.
        eprintln!("skipped: {wanted} cannot be bound here");
        return;
    }
    let host = start_host_behind_a_path([named.video, named.audio, named.control, named.mic]);
    let pc = pcs_end(&host);
    let (tunnel, address) = devices_end(slot, &pc, named);
    assert_eq!(address, wanted);

    let rtsp = SocketAddr::new(address, named.rtsp);
    let here = local_end(rtsp, Protocol::Tcp);
    assert_eq!(here != rtsp, beside, "{rtsp} is at {here} on this device");
    assert!(TcpListener::bind(here).is_err());

    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session_at(rtsp, roaming_config(), &record);
    assert!(session.microphone_available());
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    let client = host.peer(Media::Video);
    let mut sent = 0u64;
    for packet in packetizer.frame(&h264_idr(), 2) {
        sent += host.video.send_to(&packet, client).unwrap() as u64;
    }
    until("a frame", || record.lock().unwrap().frames.len() == 1);
    let client = host.peer(Media::Audio);
    send_initial_audio(&host, client, &session, &record, sent, &audio_stream(200));
    let from_the_path = host.media.lock().unwrap().client_ip.unwrap();
    assert_eq!(
        await_mic_from(&host.mic, from_the_path, || {
            session.send_microphone(b"over the path").unwrap()
        }),
        b"over the path"
    );
    input_arrives(&session, &host);

    if let Some((_, new)) = loopback_addresses() {
        session.roam_to(Some(new)).unwrap();
        until("the roam", || {
            let events = roam_events(&record);
            events.iter().any(|e| matches!(e, RoamEvent::Roamed { .. }))
        });
        let played = record.lock().unwrap().audio.len();
        let audio = audio_stream(1300);
        let mut packets = audio[300..].iter();
        until("audio after the roam", || {
            if let Some(packet) = packets.next() {
                host.audio.send_to(packet, client).unwrap();
            }
            record.lock().unwrap().audio.len() >= played + 50
        });
        let client = host.peer(Media::Video);
        for packet in packetizer.frame(&h264_idr(), 2) {
            host.video.send_to(&packet, client).unwrap();
        }
        until("a frame after the roam", || {
            record.lock().unwrap().frames.len() == 2
        });
        input_arrives(&session, &host);
    }
    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    let said = record.lock().unwrap().logs.join("\n");
    assert_eq!(said.contains("have other numbers"), beside, "{said}");
    tunnel.stop();
    pc.stop();
}

#[test]
fn a_stream_runs_over_a_path_beside_a_program_that_holds_the_pcs_port_numbers() {
    let held = Held::a_pcs(9);
    let (tcp, udp) = (held.tcp_ports(), held.udp_ports());
    let named = Ports {
        http: tcp[0],
        https: tcp[1],
        rtsp: tcp[2],
        video: udp[0],
        audio: udp[1],
        control: udp[2],
        mic: udp[3],
    };
    streams_over_a_path("path-beside-rubylight", named, true);
}

/// The numbers every Rubylight has unless it is told otherwise. On a computer that runs Rubylight
/// they are taken, elsewhere the path has them itself.
#[test]
fn a_stream_runs_over_a_path_with_the_usual_port_numbers() {
    let named = Ports {
        http: 47989,
        https: 47984,
        rtsp: 48010,
        video: 47998,
        audio: 48000,
        control: 47999,
        mic: 48002,
    };
    // Asked at an address no path has: at the path's own, connections of a run just before this one
    // may linger, which stop no path.
    let taken = |bound: std::io::Result<()>| {
        bound.is_err_and(|error| {
            use std::io::ErrorKind::{AddrInUse, PermissionDenied};
            matches!(error.kind(), AddrInUse | PermissionDenied)
        })
    };
    let at = |port| SocketAddr::from(([127, 79, 200, 200], port));
    let beside = [named.http, named.https, named.rtsp]
        .into_iter()
        .any(|port| taken(TcpListener::bind(at(port)).map(drop)))
        || [named.video, named.audio, named.control, named.mic]
            .into_iter()
            .any(|port| taken(UdpSocket::bind(at(port)).map(drop)));
    eprintln!("usual ports free here: {}", !beside);
    streams_over_a_path("path-usual-ports", named, beside);
}
