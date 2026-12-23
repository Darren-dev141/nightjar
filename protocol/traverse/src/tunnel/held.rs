//! For tests here and in the client: ports that a program holds on every address of this PC, as an
//! installed Rubylight does.

use socket2::{Domain, SockAddr, Socket, Type};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::atomic::{AtomicU16, Ordering},
};

/// The ports stay taken until this is dropped. On Windows nothing listens on them: taken is taken
/// there, and a listener for every network would have it ask about its firewall.
pub struct Held {
    tcp: Vec<Socket>,
    udp: Vec<Socket>,
}

impl Held {
    /// Takes three TCP and four UDP ports, as many as a PC has. Every test has a `place` of its own,
    /// below 16, and takes numbers no other test does. They lie below those that systems give out by
    /// themselves, so none is gone for a moment to somebody's connection, and within one block of
    /// ports, so a path that moves its own never meets another test's.
    pub fn a_pcs(place: u16) -> Self {
        const FIRST: u16 = 31_744;
        const EACH: u16 = 64;
        static NEXT: AtomicU16 = AtomicU16::new(0);
        assert!(place < 16);
        (0..EACH / 7)
            .find_map(|_| {
                let group = NEXT.fetch_add(1, Ordering::Relaxed) % (EACH / 7);
                let first = FIRST + place * EACH + group * 7;
                let ports: Vec<u16> = (first..first + 7).collect();
                Self::take(&ports[..3], &ports[3..])
            })
            .expect("seven free ports")
    }

    /// Takes the ports `tcp` and `udp`. None if one of them is taken already.
    pub fn take(tcp: &[u16], udp: &[u16]) -> Option<Self> {
        let tcp = tcp.iter().map(|&port| everywhere(port, Type::STREAM));
        let udp = udp.iter().map(|&port| everywhere(port, Type::DGRAM));
        Some(Self {
            tcp: tcp.collect::<Option<_>>()?,
            udp: udp.collect::<Option<_>>()?,
        })
    }

    pub fn tcp_ports(&self) -> Vec<u16> {
        ports(&self.tcp)
    }

    pub fn udp_ports(&self) -> Vec<u16> {
        ports(&self.udp)
    }
}

fn ports(held: &[Socket]) -> Vec<u16> {
    let at = held.iter().map(|socket| socket.local_addr().unwrap());
    at.map(|at| at.as_socket().unwrap().port()).collect()
}

fn everywhere(port: u16, kind: Type) -> Option<Socket> {
    let socket = Socket::new(Domain::IPV4, kind, None).ok()?;
    #[cfg(windows)]
    refuse_to_share(&socket);
    // As every listener here: connections that closed a moment ago don't count. Two such sockets may
    // share a port until one listens.
    #[cfg(unix)]
    socket.set_reuse_address(kind == Type::STREAM).ok()?;
    let every: SocketAddr = (Ipv4Addr::UNSPECIFIED, port).into();
    socket.bind(&SockAddr::from(every)).ok()?;
    #[cfg(unix)]
    if kind == Type::STREAM {
        socket.listen(1).ok()?;
    }
    Some(socket)
}

/// Windows lets programs of one user share a port between an address and every address, and refuses
/// it to another user's: Rubylight's service runs as the system, a test's sockets all as one user.
/// SO_EXCLUSIVEADDRUSE refuses it to all.
#[cfg(windows)]
fn refuse_to_share(socket: &Socket) {
    use std::os::windows::io::AsRawSocket;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_EXCLUSIVEADDRUSE: i32 = !4;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(s: usize, level: i32, name: i32, value: *const i32, length: i32) -> i32;
    }
    let on = 1i32;
    // SAFETY: `socket` is open, and `on` is the four bytes that the option takes.
    let result = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            &on,
            4,
        )
    };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
}
