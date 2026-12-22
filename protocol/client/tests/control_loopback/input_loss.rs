//! Numbered input from the real queue, driver and ENet against the host's own receiver: over a link
//! that loses every fifth packet, and over a good one.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aes_gcm::aead::generic_array::GenericArray;
use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::aes::cipher::BlockEncrypt;
use nightjar_core::control::driver::{ControlHandle, DriverConfig, Outcome, connect};
use nightjar_core::control::{HostCapabilities, SessionOptions};
use nightjar_core::input::packets::mouse_button;
use rubylight_protocol::direct_input::{DatagramRef, KEY_BLOCK, is_direct_input};
use rubylight_protocol::input_repeat::{
    Confirm, INPUT_REPEAT_MESSAGE_TYPE, Receiver, encode_confirmed,
};
use rubylight_wire::input::{Input, decode};
use rusty_enet::{MTU_MAX, PacketReceived};

use super::host::{CONNECT_DATA, KEY, TestHost, caps};

/// Passes datagrams on, but loses some in each direction once `lossy` is set.
struct Relay {
    address: SocketAddr,
    lossy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Relay {
    fn new(host: SocketAddr) -> Self {
        let bind = || {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket
                .set_read_timeout(Some(Duration::from_millis(20)))
                .unwrap();
            Arc::new(socket)
        };
        let (front, back) = (bind(), bind());
        let address = front.local_addr().unwrap();
        let client = Arc::new(Mutex::new(None));
        let lossy = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        for up in [true, false] {
            let (front, back) = (front.clone(), back.clone());
            let (client, lossy, stop) = (client.clone(), lossy.clone(), stop.clone());
            threads.push(thread::spawn(move || {
                let mut buffer = [0; 2048];
                let mut random = 0x9E37_79B9_u32 + u32::from(up);
                while !stop.load(Ordering::Relaxed) {
                    let from = if up { &front } else { &back };
                    let Ok((length, sender)) = from.recv_from(&mut buffer) else {
                        continue;
                    };
                    random ^= random << 13;
                    random ^= random >> 17;
                    random ^= random << 5;
                    if lossy.load(Ordering::Relaxed) && random.is_multiple_of(5) {
                        continue;
                    }
                    if up {
                        *client.lock().unwrap() = Some(sender);
                        let _ = back.send_to(&buffer[..length], host);
                    } else if let Some(client) = *client.lock().unwrap() {
                        let _ = front.send_to(&buffer[..length], client);
                    }
                }
            }));
        }
        Self {
            address,
            lossy,
            stop,
            threads,
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// The host's control socket: direct input is taken before ENet sees it.
struct Intercept {
    socket: UdpSocket,
    direct: Vec<Vec<u8>>,
}

impl rusty_enet::Socket for Intercept {
    type Address = SocketAddr;
    type Error = io::Error;

    fn init(&mut self, _: rusty_enet::SocketOptions) -> io::Result<()> {
        self.socket.set_nonblocking(true)
    }

    fn send(&mut self, address: SocketAddr, buffer: &[u8]) -> io::Result<usize> {
        self.socket.send_to(buffer, address)
    }

    fn receive(
        &mut self,
        buffer: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(SocketAddr, PacketReceived)>> {
        loop {
            match self.socket.recv_from(buffer) {
                Ok((length, _)) if is_direct_input(&buffer[..length]) => {
                    self.direct.push(buffer[..length].to_vec());
                }
                Ok((length, from)) => return Ok(Some((from, PacketReceived::Complete(length)))),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// What the game sees, or what the player did.
#[derive(Debug, Default, PartialEq)]
struct Seen {
    /// Each change of the buttons, in order.
    buttons: Vec<u32>,
    stick: i16,
    keys: Vec<(u16, bool)>,
    /// The mouse, and where it was at each click.
    mouse: (i32, i32),
    clicks: Vec<(i32, i32)>,
}

impl Seen {
    fn take(&mut self, input: Input) {
        match input {
            Input::Controller {
                buttons, sticks, ..
            } => {
                if self.buttons.last().copied().unwrap_or(0) != buttons {
                    self.buttons.push(buttons);
                }
                self.stick = sticks[0];
            }
            Input::Keyboard { key, down, .. } => self.keys.push((key, down)),
            Input::Relative { x, y } => {
                self.mouse.0 += i32::from(x);
                self.mouse.1 += i32::from(y);
            }
            Input::MouseButton { down: true, .. } => self.clicks.push(self.mouse),
            Input::MouseButton { .. } | Input::Haptics(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}

fn direct_cipher() -> aes_gcm::Aes128Gcm {
    let mut key = GenericArray::from(KEY_BLOCK);
    aes_gcm::aes::Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(&mut key);
    aes_gcm::Aes128Gcm::new(&key)
}

/// The number of a direct datagram and what it carries.
fn open(cipher: &aes_gcm::Aes128Gcm, wire: &[u8]) -> (u32, Vec<u8>) {
    let datagram = DatagramRef::parse(wire).unwrap();
    assert!(datagram.header.is_repeat());
    let mut plain = datagram.ciphertext.to_vec();
    cipher
        .decrypt_in_place_detached(
            GenericArray::from_slice(&datagram.header.nonce()),
            &datagram.header.aad(),
            &mut plain,
            GenericArray::from_slice(&datagram.gcm_tag),
        )
        .unwrap();
    (datagram.header.seq, plain)
}

fn listening() -> TestHost<Intercept> {
    TestHost::on(Intercept {
        socket: UdpSocket::bind("127.0.0.1:0").unwrap(),
        direct: Vec::new(),
    })
}

/// A client with numbered input, connected to `host` through `address`.
fn connected(
    host: &mut TestHost<Intercept>,
    address: SocketAddr,
) -> (ControlHandle, thread::JoinHandle<Outcome>) {
    let caps = HostCapabilities {
        direct_input: true,
        control_messages: vec![INPUT_REPEAT_MESSAGE_TYPE],
        ..caps()
    };
    let config = DriverConfig {
        connect_data: CONNECT_DATA,
        unbatched_input: true,
        ..DriverConfig::new(address)
    };
    let connecting =
        thread::spawn(move || connect(config, caps, &KEY, SessionOptions::default()).unwrap());
    while !connecting.is_finished() {
        host.pump();
        thread::sleep(Duration::from_millis(1));
    }
    let (client, handle) = connecting.join().unwrap();
    (handle, thread::spawn(move || client.run(|_| {})))
}

fn stop(
    host: &mut TestHost<Intercept>,
    handle: &ControlHandle,
    running: thread::JoinHandle<Outcome>,
) {
    handle.stop();
    while !running.is_finished() {
        host.pump();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(running.join().unwrap(), Outcome::Stopped);
}

/// On a good line a press counts when it is made, and it leaves as one packet: with a second one
/// right behind it Wi-Fi can hold both back for milliseconds.
#[test]
fn a_press_leaves_alone_and_counts_at_once_on_a_good_line() {
    const PRESSES: usize = 100;
    let mut host = listening();
    let address = host.host.socket().socket.local_addr().unwrap();
    let (handle, running) = connected(&mut host, address);
    let player = {
        let handle = handle.clone();
        thread::spawn(move || {
            let mut made = Vec::new();
            for n in 0..PRESSES {
                thread::sleep(Duration::from_millis(12));
                made.push(Instant::now());
                handle.with_input(|q| {
                    q.send_controller(0, 1, u32::from(n % 2 == 0), 0, 0, (0, 0), (0, 0))
                        .unwrap();
                });
            }
            made
        })
    };

    let cipher = direct_cipher();
    let mut receiver = Receiver::default();
    let mut buttons = 0;
    let mut counted = Vec::new();
    let mut take = |packet: &[u8]| {
        if let Input::Controller { buttons: now, .. } = decode(packet).unwrap()
            && now != buttons
        {
            buttons = now;
            counted.push(Instant::now());
        }
    };
    let mut message_at = None;
    let mut together = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !player.is_finished() || receiver.confirmed() == 0 {
        host.pump();
        for (_, kind, payload) in std::mem::take(&mut host.received) {
            if kind == INPUT_REPEAT_MESSAGE_TYPE {
                receiver.message(&payload, &mut take).unwrap();
                message_at = Some(Instant::now());
            }
        }
        let mut confirm = Confirm::No;
        for wire in std::mem::take(&mut host.host.socket_mut().direct) {
            let (seq, plain) = open(&cipher, &wire);
            let after = message_at.take().map(|at| at.elapsed());
            together += usize::from(after.is_some_and(|after| after < Duration::from_millis(1)));
            confirm = confirm.max(receiver.datagram(seq, &plain, &mut take).unwrap());
        }
        if confirm != Confirm::No {
            host.send(
                INPUT_REPEAT_MESSAGE_TYPE,
                &encode_confirmed(receiver.confirmed()),
            );
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let made = player.join().unwrap();
    stop(&mut host, &handle, running);
    // A busy PC can bring some together that left apart.
    assert!(together < PRESSES / 4, "{together} with a datagram behind");
    // The last one may still have been on its way.
    assert!(counted.len() + 1 >= made.len(), "{} counted", counted.len());
    let mut took: Vec<_> = made.iter().zip(&counted).map(|(m, c)| *c - *m).collect();
    took.sort();
    let (middle, most) = (took[took.len() / 2], took[took.len() * 9 / 10]);
    assert!(
        middle < Duration::from_millis(2) && most < Duration::from_millis(4),
        "half of the presses took {middle:?}, nine in ten {most:?}"
    );
}

#[test]
fn every_press_key_and_move_arrives_once_and_in_order() {
    let mut host = listening();
    let relay = Relay::new(host.host.socket().socket.local_addr().unwrap());
    let (handle, running) = connected(&mut host, relay.address);
    relay.lossy.store(true, Ordering::Relaxed);

    let player = {
        let handle = handle.clone();
        thread::spawn(move || {
            let mut done = Seen::default();
            for n in 0..200_i16 {
                let buttons = u32::from(n % 5 < 2);
                let stick = if n % 23 == 0 { 0 } else { n * 100 };
                let key = 0x41 + n as u16 % 3;
                let left = mouse_button::LEFT;
                handle.with_input(|q| {
                    q.send_controller(0, 1, buttons, 0, 0, (stick, 0), (0, 0))
                        .unwrap();
                    q.send_mouse_move(n % 7, -1).unwrap();
                    if n % 4 == 0 {
                        q.send_keyboard(key, n % 8 == 0, 0, 0).unwrap();
                    }
                    if n % 10 == 0 {
                        q.send_mouse_button(left, true).unwrap();
                    } else if n % 10 == 3 {
                        q.send_mouse_button(left, false).unwrap();
                    }
                });
                if done.buttons.last().copied().unwrap_or(0) != buttons {
                    done.buttons.push(buttons);
                }
                done.stick = stick;
                done.mouse.0 += i32::from(n % 7);
                done.mouse.1 -= 1;
                if n % 4 == 0 {
                    done.keys.push((key, n % 8 == 0));
                }
                if n % 10 == 0 {
                    done.clicks.push(done.mouse);
                }
                thread::sleep(Duration::from_millis(3));
            }
            done
        })
    };

    let cipher = direct_cipher();
    let mut receiver = Receiver::default();
    let mut seen = Seen::default();
    let mut done = None;
    let mut player = Some(player);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        host.pump();
        for (_, kind, payload) in std::mem::take(&mut host.received) {
            match kind {
                INPUT_REPEAT_MESSAGE_TYPE => receiver
                    .message(&payload, |p| seen.take(decode(p).unwrap()))
                    .unwrap(),
                0x0206 => seen.take(decode(&payload).unwrap()),
                _ => {}
            }
        }
        let mut confirm = Confirm::No;
        for wire in std::mem::take(&mut host.host.socket_mut().direct) {
            let (seq, plain) = open(&cipher, &wire);
            let wanted = receiver
                .datagram(seq, &plain, |p| seen.take(decode(p).unwrap()))
                .unwrap();
            confirm = confirm.max(wanted);
        }
        if confirm != Confirm::No {
            host.send(
                INPUT_REPEAT_MESSAGE_TYPE,
                &encode_confirmed(receiver.confirmed()),
            );
        }
        if player.as_ref().is_some_and(|p| p.is_finished()) {
            done = player.take().map(|p| p.join().unwrap());
        }
        if done.as_ref().is_some_and(|done| *done == seen) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the host has {seen:?}, the player did {done:?}"
        );
        thread::sleep(Duration::from_millis(1));
    }
    stop(&mut host, &handle, running);
}
