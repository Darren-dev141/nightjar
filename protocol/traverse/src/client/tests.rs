//! A device's paths while another program holds the PC's port numbers on every address of the device.

use super::*;
use crate::tunnel::{Protocol, held::Held, local_end};

fn held() -> (Held, Ports) {
    let held = Held::take(&[0; 3], &[0; 4]).unwrap();
    let (tcp, udp) = (held.tcp_ports(), held.udp_ports());
    let ports = Ports {
        http: tcp[0],
        https: tcp[1],
        rtsp: tcp[2],
        video: udp[0],
        audio: udp[1],
        control: udp[2],
        mic: udp[3],
    };
    (held, ports)
}

fn config(slot: &str, ports: Ports) -> ClientConfig {
    ClientConfig {
        host_id: slot.into(),
        secret: [0x5a; 32],
        known: Some(HostInfo {
            session: Some([0x11; 16]),
            endpoints: vec!["127.0.0.1:9".parse().unwrap()],
            nat: Nat::None,
            ports,
        }),
        stun_servers: Vec::new(),
        bootstrap: Vec::new(),
        head_start: Duration::ZERO,
    }
}

/// The path's address, None where the system knows only 127.0.0.1 (macOS).
fn address(slot: &str) -> Option<IpAddr> {
    let wanted = ClientConfig::loopback_for(slot);
    (tunnel::bindable_loopback(wanted) == wanted).then_some(wanted)
}

fn started(path: &ClientTunnel) -> Status {
    let deadline = Instant::now() + Duration::from_secs(5);
    while path.status() == Status::LookingUp && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    path.status()
}

/// Another program's ports cost no wait, and a path that starts again has the numbers of the one
/// before it: a stream that waits for it still sends there.
#[test]
fn a_path_opens_at_once_beside_the_program_and_again_on_the_same_ports() {
    let slot = "moved-again";
    let Some(local) = address(slot) else {
        return;
    };
    let (_held, ports) = held();
    let video = SocketAddr::new(local, ports.video);
    let mut before = None;
    for _ in 0..3 {
        let began = Instant::now();
        let path = ClientTunnel::start(config(slot, ports));
        assert_eq!(started(&path), Status::Punching);
        assert!(began.elapsed() < Duration::from_millis(REPLACE_WAIT / 2));
        let here = local_end(video, Protocol::Udp);
        assert_ne!(here, video);
        assert_eq!(*before.get_or_insert(here), here);
        path.stop();
    }
}

/// The PC started again with other ports while its path was being opened, and those are free here:
/// how the old path's were moved no longer counts.
#[test]
fn a_replaced_path_leads_to_the_new_ports_and_no_longer_to_the_old() {
    let slot = "moved-replaced";
    let Some(local) = address(slot) else {
        return;
    };
    let node = Node::bind("127.0.0.1:0".parse().unwrap(), Vec::new()).unwrap();
    let keys = Keys::new([0x5a; 32]);
    let (path, _launch) = ClientTunnel::prepare();
    let target = |ports| Target::known(&config(slot, ports).known.unwrap()).unwrap();
    let ends = |ports: &Ports| {
        let tcp = [ports.http, ports.https, ports.rtsp].map(|port| (port, Protocol::Tcp));
        let udp = [ports.video, ports.audio, ports.control, ports.mic];
        tcp.into_iter()
            .chain(udp.map(|port| (port, Protocol::Udp)))
            .map(|(port, protocol)| local_end(SocketAddr::new(local, port), protocol).port())
            .collect::<Vec<_>>()
    };
    let free = |ports: &Ports| -> bool {
        // A path has its ports open where `local_end` says they are.
        ends(ports)[..3]
            .iter()
            .all(|&port| std::net::TcpListener::bind((local, port)).is_ok())
    };
    let (_held, before) = held();
    let after = held().1;
    let old = path
        .open_path_retrying(&node, &keys, [1; 16], local, target(before))
        .unwrap();
    assert_ne!(ends(&before)[0], before.http);
    assert!(!free(&before) && free(&after));
    let new = path
        .replace_path(&node, &keys, [1; 16], local, old, target(after))
        .unwrap();
    assert_eq!(ends(&after)[0], after.http);
    assert!(!free(&after));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !free(&before) {
        assert!(Instant::now() < deadline, "the old path keeps its ports");
        thread::sleep(Duration::from_millis(10));
    }
    new.tunnel.close("test over");
    node.stop();
}

/// Where no numbers are left, the words say what helps.
#[test]
fn a_device_without_ports_for_a_path_says_what_helps() {
    let slot = "moved-nowhere";
    let Some(local) = address(slot) else {
        return;
    };
    let blocks = |http: u16| -> Vec<u16> {
        // Where the path looks next once a block is taken.
        let (mut taken, mut held) = (Vec::new(), Vec::new());
        loop {
            let next = local_end(SocketAddr::new(local, http), Protocol::Tcp).port();
            if taken.contains(&next) {
                return taken;
            }
            let Some(one) = Held::take(&[next], &[]) else {
                return taken;
            };
            held.push(one);
            taken.push(next);
        }
    };
    let (_other, mut ports) = held();
    let taken = blocks(ports.http);
    assert!(taken.len() > 1, "{taken:?}");
    ports.http = taken[0];
    let _all = Held::take(&taken, &[]).unwrap();
    let path = ClientTunnel::start(config(slot, ports));
    let Status::Failed(words) = started(&path) else {
        panic!("{:?}", path.status());
    };
    assert!(words.starts_with(PORTS_TAKEN), "{words}");
}
