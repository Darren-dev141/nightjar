//! Which ports a path opens while a program holds the PC's numbers, and where they are then.

use super::super::held::Held;
use super::*;

/// Numbers that no program holds, for the PC's seven ports.
fn free_ports(place: u16) -> Ports {
    ports(&Held::a_pcs(place))
}

fn ports(held: &Held) -> Ports {
    let (tcp, udp) = (held.tcp_ports(), held.udp_ports());
    Ports {
        http: tcp[0],
        https: tcp[1],
        rtsp: tcp[2],
        video: udp[0],
        audio: udp[1],
        control: udp[2],
        mic: udp[3],
    }
}

/// An address of a test's own, None where the system knows only 127.0.0.1 (macOS).
fn path_address(name: &str) -> Option<IpAddr> {
    let wanted = loopback_for(78, name);
    (bindable_loopback(wanted) == wanted).then_some(wanted)
}

/// Every port of the PC with the one the path opened for it.
fn opened(sockets: &Sockets, ports: &Ports) -> Vec<(Protocol, u16, u16)> {
    let tcp = sockets.listeners.iter().map(|(listener, target)| {
        let own = listener.local_addr().unwrap().port();
        (Protocol::Tcp, tcp_port(ports, *target).unwrap(), own)
    });
    let udp = sockets.media.iter().zip(0..).map(|(socket, channel)| {
        let own = socket.as_ref().unwrap().local_addr().unwrap().port();
        (Protocol::Udp, media_port(ports, channel).unwrap(), own)
    });
    tcp.chain(udp).collect()
}

#[test]
fn free_ports_keep_the_pcs_own_numbers() {
    let Some(local) = path_address("own-ports-free") else {
        return;
    };
    let ports = free_ports(0);
    let sockets = open(local, &ports).unwrap();
    let pairs = opened(&sockets, &ports);
    assert_eq!(pairs.len(), 7);
    for (protocol, pc, own) in pairs {
        assert_eq!(own, pc, "{protocol:?}");
        let to = SocketAddr::new(local, pc);
        assert_eq!(local_end(to, protocol), to);
    }
}

#[test]
fn one_port_that_is_held_everywhere_moves_them_all_and_only_for_that_path() {
    let Some(local) = path_address("own-ports-moved") else {
        return;
    };
    // Each kind of port in turn: the refusal of one is enough.
    for held in 0..7 {
        let ports = free_ports(1);
        let tcp = [ports.http, ports.https, ports.rtsp];
        let udp = [ports.video, ports.audio, ports.control, ports.mic];
        let _held = if held < 3 {
            Held::take(&tcp[held..=held], &[])
        } else {
            Held::take(&[], &udp[held - 3..=held - 3])
        }
        .unwrap();
        let sockets = open(local, &ports).unwrap();
        let pairs = opened(&sockets, &ports);
        assert_eq!(pairs.len(), 7);
        for &(protocol, pc, own) in &pairs {
            assert_ne!(own, pc, "port {held} held: {protocol:?}");
            let here = local_end(SocketAddr::new(local, pc), protocol);
            assert_eq!(here, SocketAddr::new(local, own));
            for other in ["127.0.0.1", "192.0.2.7", "::1", "2001:db8::7"] {
                let other = SocketAddr::new(other.parse().unwrap(), pc);
                assert_eq!(local_end(other, protocol), other);
            }
            // The same address, written as IPv6.
            let IpAddr::V4(v4) = local else { panic!() };
            let mapped = SocketAddr::new(v4.to_ipv6_mapped().into(), pc);
            assert_eq!(local_end(mapped, protocol).port(), own);
        }
    }
}

/// The table ends with the path: its address never leads to the program that holds the PC's
/// numbers here, which on a Windows PC is its own Rubylight.
#[test]
fn a_closed_path_does_not_lead_to_the_program_that_holds_the_ports() {
    let Some(local) = path_address("own-ports-closed") else {
        return;
    };
    let held = Held::a_pcs(2);
    let ports = ports(&held);
    let asked = SocketAddr::new(local, ports.http);
    // A connection there is refused at once: nobody has that port.
    let to_nobody = |asked: SocketAddr| {
        let here = local_end(asked, Protocol::Tcp);
        here != asked && TcpListener::bind(here).is_ok()
    };
    assert!(!to_nobody(SocketAddr::new(
        "127.0.0.1".parse().unwrap(),
        ports.http
    )));
    let sockets = open(local, &ports).unwrap();
    assert!(!to_nobody(asked), "the path has it");
    drop(sockets);
    let paths = OPEN.read().unwrap();
    assert!(paths.iter().all(|open| open.address != local));
    drop(paths);
    assert!(to_nobody(asked));
    // Nor before the first path, as with a saved PC after a start.
    let never = path_address("own-ports-never").unwrap();
    assert!(to_nobody(SocketAddr::new(never, ports.http)));
    // Once that program is gone, the numbers are the PC's own again.
    drop(held);
    assert_eq!(local_end(asked, Protocol::Tcp), asked);
    let sockets = open(local, &ports).unwrap();
    assert!(
        opened(&sockets, &ports)
            .iter()
            .all(|(_, pc, own)| pc == own)
    );
}

/// A second Nightjar process, which has no path of its own, asks for each of its connections, and
/// opens several at once. A few answers may be off here: while a program looks through everybody's
/// open files (`ss -p`, `lsof`), a port that was just given back stays taken a moment longer.
#[test]
fn connections_that_open_at_once_all_get_the_same_port() {
    let Some(local) = path_address("own-ports-at-once") else {
        return;
    };
    let ports = free_ports(3);
    let off = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..200 {
                    for (port, protocol) in
                        [(ports.http, Protocol::Tcp), (ports.video, Protocol::Udp)]
                    {
                        let to = SocketAddr::new(local, port);
                        let moved = local_end(to, protocol) != to;
                        off.fetch_add(usize::from(moved), Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let off = off.into_inner();
    assert!(off < 64, "{off} of 3200");
}

/// Two paths at one address could not be told apart, and the second may be another Nightjar's to
/// the same PC. It is refused with moved ports as without.
#[test]
fn a_second_path_at_the_address_is_refused_with_moved_ports_too() {
    let Some(local) = path_address("own-ports-second") else {
        return;
    };
    for moved in [false, true] {
        let held = Held::a_pcs(4);
        let ports = ports(&held);
        let _held = moved.then_some(held);
        let first = open(local, &ports).unwrap();
        let used = opened(&first, &ports);
        assert_eq!(used.iter().any(|(_, pc, own)| pc != own), moved);
        let second = open(local, &ports).err().expect("refused");
        assert_eq!(second.kind(), io::ErrorKind::AddrInUse, "moved: {moved}");
        // Its successor, once it closed, has the same numbers.
        drop(first);
        let next = open(local, &ports).unwrap();
        assert_eq!(opened(&next, &ports), used);
    }
}

#[test]
fn blocks_differ_and_stay_among_the_ports_any_program_may_open() {
    for port in [80, 1023, 1024, 1025, 2000, 47_984, 47_989, 48_010, 65_535] {
        let mut seen: Vec<u16> = (0..=BLOCKS).map(|block| moved(port, block)).collect();
        assert_eq!(seen[0], port);
        assert!(seen[1..].iter().all(|&port| port >= 1024), "{seen:?}");
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), BLOCKS as usize + 1, "{port}");
    }
    assert_eq!(moved(47_989, 1), 46_965);
}
