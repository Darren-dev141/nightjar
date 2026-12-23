//! The ports a device opens for a path, and which of them stands for which port of the PC.
//!
//! A path opens the PC's own port numbers on a loopback address of its own, so the client talks to
//! that address as if it were the PC. Another program can hold one of them on every address of this
//! device, as an installed Rubylight does on a Windows PC, and then the system refuses it on the
//! path's address too. The path then opens all its ports a fixed distance further down, and
//! [`local_end`] says where they are.
//!
//! The distance is fixed, not a free port each, so that a number that is refused at the path's own
//! address alone still means what it always did: another path has that address, perhaps one of a
//! second Nightjar process. The PC would drop that one for a second path of the same device.

use super::*;

/// How far one block of ports lies below the one before it.
const STEP: u32 = 1024;
/// How many blocks are tried, the PC's own numbers first.
const BLOCKS: u32 = 16;
/// The device's ends of paths are 127.78.x.y ([`loopback_for`]).
const DEVICE_NET: [u8; 2] = [127, 78];
/// No path uses 127.79.x.y: a port that is refused there as well is taken on every address.
const ELSEWHERE_NET: [u8; 2] = [127, 79];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Tcp,
    Udp,
}

/// An open path's address and the block of ports it uses. The newest entry of an address counts.
struct Open {
    address: IpAddr,
    block: u32,
    id: u64,
}

static OPEN: RwLock<Vec<Open>> = RwLock::new(Vec::new());

/// Keeps a path's entry until it is dropped.
pub(super) struct Registration(u64);

impl Registration {
    fn new(address: IpAddr, block: u32) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        OPEN.write().unwrap().push(Open { address, block, id });
        Self(id)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        OPEN.write().unwrap().retain(|open| open.id != self.0);
    }
}

/// Where a socket for `to` goes, `to` being a PC's address with the PC's own port number. Everything
/// that connects to a PC asks this and keeps the PC's number everywhere else: in what it saves,
/// sends and shows. Only the address of a path can give another port than `to`'s.
///
/// Without an open path in this process, a number that another program holds on every address is not
/// the path's either: that program would answer, on a Windows PC its own Rubylight in place of the
/// other PC.
pub fn local_end(to: SocketAddr, protocol: Protocol) -> SocketAddr {
    let IpAddr::V4(ip) = to.ip().to_canonical() else {
        return to;
    };
    if !ip.is_loopback() {
        return to;
    }
    let open = {
        let paths = OPEN.read().unwrap();
        let mut newest = paths.iter().rev();
        newest
            .find(|open| open.address == IpAddr::V4(ip))
            .map(|open| open.block)
    };
    let block = open.unwrap_or_else(|| {
        if ip.octets()[..2] != DEVICE_NET {
            return 0;
        }
        (0..BLOCKS)
            .find(|&block| !taken_everywhere(ip, moved(to.port(), block), protocol))
            .unwrap_or(BLOCKS)
    });
    let mut end = to;
    end.set_port(moved(to.port(), block));
    end
}

/// `port` of the PC in `block`: going round within the ports any program may open.
fn moved(port: u16, block: u32) -> u16 {
    const LOWEST: u32 = 1024;
    const COUNT: u32 = 65_536 - LOWEST;
    if block == 0 {
        return port;
    }
    let moved = (u32::from(port) + COUNT - LOWEST - block * STEP) % COUNT + LOWEST;
    u16::try_from(moved).expect("below 65536")
}

/// The sockets of a device's end of a path.
pub(super) struct Sockets {
    /// By channel, None for one the PC does not have.
    pub(super) media: Vec<Option<UdpSocket>>,
    /// Each with the stream target it stands for.
    pub(super) listeners: Vec<(TcpListener, u8)>,
    pub(super) registration: Registration,
}

/// Opens every port the PC has (`ports`) at `local`: with the PC's own numbers, or all of them in
/// the first block where no other program is in the way. [`io::ErrorKind::AddrInUse`] says that
/// another path has the address: its ports may be closing just now.
pub(super) fn open(local: IpAddr, ports: &Ports) -> io::Result<Sockets> {
    let mut block = 0;
    loop {
        match open_block(local, ports, block) {
            Ok((media, listeners)) => {
                return Ok(Sockets {
                    media,
                    listeners,
                    registration: Registration::new(local, block),
                });
            }
            Err((error, port, protocol)) => {
                let everywhere = refused(&error)
                    && matches!(local, IpAddr::V4(ip) if taken_everywhere(ip, port, protocol));
                if !everywhere {
                    return Err(error);
                }
                block += 1;
                if block == BLOCKS {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, error));
                }
            }
        }
    }
}

type Block = (Vec<Option<UdpSocket>>, Vec<(TcpListener, u8)>);

/// All ports of one block, or the one that did not open.
fn open_block(
    local: IpAddr,
    ports: &Ports,
    block: u32,
) -> Result<Block, (io::Error, u16, Protocol)> {
    let own = |port: Option<u16>| {
        port.filter(|port| *port != 0)
            .map(|port| moved(port, block))
    };
    let mut media = Vec::with_capacity(CHANNELS);
    for channel in 0..CHANNELS as u8 {
        media.push(match own(media_port(ports, channel)) {
            Some(port) => Some(
                node::bind_media_udp(SocketAddr::new(local, port))
                    .map_err(|error| (error, port, Protocol::Udp))?,
            ),
            None => None,
        });
    }
    let mut listeners = Vec::new();
    for target in [TARGET_HTTP, TARGET_HTTPS, TARGET_RTSP] {
        if let Some(port) = own(tcp_port(ports, target)) {
            let listener =
                TcpListener::bind((local, port)).map_err(|error| (error, port, Protocol::Tcp))?;
            listeners.push((listener, target));
        }
    }
    Ok((media, listeners))
}

/// Whether the system refused a port because of who has it. Windows says "forbidden" (10013) of one
/// that another user's program holds, as a service's, and of one it reserved.
fn refused(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
    )
}

/// Whether `port` is refused at an address no path uses, too. Never where the system knows
/// 127.0.0.1 alone (macOS, iOS): all paths share that one there. One caller at a time: asking takes
/// the port for a moment, and connections that open at once would take it from each other.
fn taken_everywhere(path: Ipv4Addr, port: u16, protocol: Protocol) -> bool {
    static ASKING: Mutex<()> = Mutex::new(());
    let _asking = ASKING.lock().unwrap();
    let [_, _, x, y] = path.octets();
    let elsewhere = (
        Ipv4Addr::new(ELSEWHERE_NET[0], ELSEWHERE_NET[1], x, y),
        port,
    );
    match protocol {
        Protocol::Tcp => TcpListener::bind(elsewhere).map(drop),
        Protocol::Udp => UdpSocket::bind(elsewhere).map(drop),
    }
    .is_err_and(|error| refused(&error))
}

#[cfg(test)]
mod tests;
