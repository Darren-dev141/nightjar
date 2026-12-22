//! A player, a host and a network between them in virtual time: random loss, reordering and
//! duplicates on the direct datagrams, the ENet messages and the confirmations.

use super::*;
use alloc::collections::{BTreeMap, BTreeSet, BinaryHeap};
use alloc::vec;
use core::cmp::Reverse;
use proptest::prelude::*;
use std::println;

const KEYBOARD: u8 = 0x02;
const GAMEPAD: u8 = 0x10;
const SENSOR: u8 = 0x20;
const IP_UDP_BYTES: usize = 28;

fn packet(magic: u32, len: usize) -> Vec<u8> {
    let mut p = vec![0; len];
    p[..4].copy_from_slice(&(len as u32 - 4).to_be_bytes());
    p[4..8].copy_from_slice(&magic.to_le_bytes());
    p
}

fn pad_packet(id: u8, pad: Pad) -> Vec<u8> {
    let mut p = packet(12, 34);
    p[10] = id;
    p[12] = 3;
    p[16..18].copy_from_slice(&pad.buttons.to_le_bytes());
    p[20..22].copy_from_slice(&pad.stick.to_le_bytes());
    p
}

fn is_pad(packet: &[u8]) -> bool {
    packet[4..8] == [12, 0, 0, 0]
}

fn key_packet(key: u8, down: bool) -> Vec<u8> {
    let mut p = packet(if down { 3 } else { 4 }, 14);
    p[9] = key;
    p
}

fn click_packet(button: u8, down: bool) -> Vec<u8> {
    let mut p = packet(if down { 8 } else { 9 }, 9);
    p[8] = button;
    p
}

fn finger_packet(event: u8, at: u32) -> Vec<u8> {
    let mut p = packet(0x5500_0005, 28);
    p[9] = event;
    p[16..20].copy_from_slice(&at.to_le_bytes());
    p
}

fn gyro_packet(value: u32) -> Vec<u8> {
    let mut p = packet(0x5500_0006, 24);
    p[9] = 2;
    p[12..16].copy_from_slice(&value.to_le_bytes());
    p
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pad {
    buttons: u16,
    stick: i16,
}

/// What a PC knows of the player's hands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Hands {
    pads: [Pad; 2],
    keys: BTreeSet<u8>,
    clicks: BTreeSet<u8>,
    mouse: (i32, i32),
    /// The mouse position each click landed on.
    clicked_at: Vec<(i32, i32)>,
    finger: Option<u32>,
    /// Every change of the buttons of each pad, and every key event, in order.
    pressed: [Vec<u16>; 2],
    typed: Vec<(u8, bool)>,
}

impl Hands {
    fn apply(&mut self, p: &[u8]) {
        let magic = u32::from_le_bytes([p[4], p[5], p[6], p[7]]);
        match magic {
            3 => {
                self.keys.insert(p[9]);
                self.typed.push((p[9], true));
            }
            4 => {
                self.keys.remove(&p[9]);
                self.typed.push((p[9], false));
            }
            7 => {
                self.mouse.0 += i32::from(i16::from_be_bytes([p[8], p[9]]));
                self.mouse.1 += i32::from(i16::from_be_bytes([p[10], p[11]]));
            }
            8 => {
                self.clicks.insert(p[8]);
                self.clicked_at.push(self.mouse);
            }
            9 => {
                self.clicks.remove(&p[8]);
            }
            12 => {
                let id = usize::from(p[10]);
                let buttons = u16::from_le_bytes([p[16], p[17]]);
                if self.pads[id].buttons != buttons {
                    self.pressed[id].push(buttons);
                }
                self.pads[id] = Pad {
                    buttons,
                    stick: i16::from_le_bytes([p[20], p[21]]),
                }
            }
            0x5500_0005 => {
                let at = u32::from_le_bytes([p[16], p[17], p[18], p[19]]);
                match p[9] {
                    2 | 4 | 7 => self.finger = None,
                    1 => self.finger = Some(at),
                    _ if self.finger.is_some() => self.finger = Some(at),
                    _ => panic!("a finger moved that is not down"),
                }
            }
            0x5500_0006 => {}
            other => panic!("unexpected packet {other:#x}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Link {
    /// One way, in microseconds, and how much more a datagram may take at random.
    delay: u64,
    jitter: u64,
    /// Chance in 1000 to lose or to double a datagram.
    loss: u32,
    doubled: u32,
    /// ENet's wait before the first resend.
    resend: u64,
    /// ENet delivers at all; without it the direct datagrams are on their own.
    enet: bool,
    direct: bool,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, in_1000: u32) -> bool {
        self.below(1000) < u64::from(in_1000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    /// A direct datagram reaches the host.
    Direct(u32, Vec<u8>),
    /// The client sends the message `(channel, place)` again, for the nth time.
    Resend(u8, usize, u32),
    Message(u8, usize),
    Confirmed(u32),
    /// The host sends the confirmations it put off.
    ConfirmSoon,
    Repeat(u32),
    Act,
}

struct World {
    now: u64,
    rng: Rng,
    link: Link,
    events: BinaryHeap<Reverse<(u64, u64, Event)>>,
    order: u64,
    // The client.
    hands: Hands,
    sender: Sender,
    seq: u32,
    /// By channel: every transition in order, as its message payload.
    messages: BTreeMap<u8, Vec<Vec<u8>>>,
    snapshots: Vec<(u32, Hands, [u32; CHANNELS])>,
    bytes: usize,
    // The host.
    host: Hands,
    receiver: Receiver,
    /// ENet's order: the next message of each channel, and those that wait for an earlier one.
    next: BTreeMap<u8, usize>,
    early: BTreeSet<(u8, usize)>,
    seen: BTreeSet<u32>,
    soon: bool,
    /// Controller packets the client counted as sent, and those the host counted. Frame Warp
    /// pairs a picture with a stick position by these counts.
    pads_sent: u32,
    pads_applied: u32,
    /// Datagrams after which the PC was found to have the player's hands.
    checked: u32,
}

impl World {
    fn new(link: Link, seed: u64) -> Self {
        Self {
            now: 0,
            rng: Rng(seed | 1),
            link,
            events: BinaryHeap::new(),
            order: 0,
            hands: Hands::default(),
            sender: Sender::default(),
            seq: 0,
            messages: BTreeMap::new(),
            snapshots: Vec::new(),
            bytes: 0,
            host: Hands::default(),
            receiver: Receiver::default(),
            next: BTreeMap::new(),
            early: BTreeSet::new(),
            seen: BTreeSet::new(),
            soon: false,
            pads_sent: 0,
            pads_applied: 0,
            checked: 0,
        }
    }

    fn at(&mut self, at: u64, event: Event) {
        self.order += 1;
        self.events.push(Reverse((at, self.order, event)));
    }

    /// Sends `event` over the link: lost, doubled or late.
    fn cross(&mut self, event: Event) -> bool {
        let mut arrived = false;
        let copies = 1 + u32::from(self.rng.chance(self.link.doubled));
        for _ in 0..copies {
            if self.rng.chance(self.link.loss) {
                continue;
            }
            let late = self.rng.below(self.link.jitter + 1);
            self.at(self.now + self.link.delay + late, event.clone());
            arrived = true;
        }
        arrived
    }

    fn transition(&mut self, channel: u8, packet: &[u8]) {
        self.hands.apply(packet);
        let mut message = Vec::new();
        assert!(self.sender.transition(channel, packet, &mut message));
        let sent = self.messages.entry(channel).or_default();
        sent.push(message);
        let place = sent.len() - 1;
        self.send_message(channel, place, 0);
    }

    fn send_message(&mut self, channel: u8, place: usize, tries: u32) {
        if self.link.enet && !self.cross(Event::Message(channel, place)) {
            let wait = self.link.resend << tries.min(6);
            self.at(self.now + wait, Event::Resend(channel, place, tries + 1));
        }
    }

    fn send_direct(&mut self) {
        let mut body = Vec::new();
        self.seq += 1;
        if !self.link.direct || !self.sender.write(self.seq, &mut body) {
            return;
        }
        assert!(body.len() <= MAX_PAYLOAD_BYTES);
        self.bytes += body.len() + crate::direct_input::HEADER_BYTES + IP_UDP_BYTES;
        // A log too long for one datagram holds the states after it back.
        if usize::from(body[0]) == self.sender.log.len() {
            self.snapshots
                .push((self.seq, self.hands.clone(), self.sender.counts));
        }
        self.cross(Event::Direct(self.seq, body));
        if let Some(wait) = self.sender.repeat_after_ms() {
            self.at(self.now + u64::from(wait) * 1000, Event::Repeat(self.seq));
        }
    }

    fn confirm(&mut self) {
        self.soon = false;
        self.cross(Event::Confirmed(self.receiver.confirmed()));
    }

    /// One thing the player does, sent the way the input queue does it.
    fn act(&mut self) {
        match self.rng.below(12) {
            0..=2 => {
                let id = self.rng.below(2) as u8;
                let mut pad = self.hands.pads[usize::from(id)];
                pad.buttons ^= 1 << self.rng.below(4);
                self.pads_sent += 1;
                let packet = pad_packet(id, pad);
                self.transition(GAMEPAD + id, &packet);
            }
            3..=5 => {
                let id = self.rng.below(2) as u8;
                let stick = self.rng.below(4) as i16 * 1000;
                self.pads_sent += 1;
                let pad = &mut self.hands.pads[usize::from(id)];
                pad.stick = stick;
                let packet = pad_packet(id, *pad);
                if stick == 0 {
                    self.transition(GAMEPAD + id, &packet);
                } else {
                    assert!(self.sender.state(GAMEPAD + id, &packet, true));
                }
            }
            6 => {
                let key = 65 + self.rng.below(3) as u8;
                let packet = key_packet(key, !self.hands.keys.contains(&key));
                self.transition(KEYBOARD, &packet);
            }
            7 => {
                let packet = click_packet(1, !self.hands.clicks.contains(&1));
                self.transition(MOUSE_CHANNEL, &packet);
            }
            8 | 9 => {
                let (dx, dy) = (self.rng.below(41) as i32 - 20, self.rng.below(9) as i32);
                self.hands.mouse.0 += dx;
                self.hands.mouse.1 += dy;
                self.sender.motion(dx, dy);
            }
            10 => {
                let at = self.rng.next() as u32;
                if self.hands.finger.is_none() || self.rng.chance(300) {
                    let event = if self.hands.finger.is_none() { 1 } else { 2 };
                    self.transition(GAMEPAD, &finger_packet(event, at));
                } else {
                    let packet = finger_packet(3, at);
                    self.hands.apply(&packet);
                    assert!(self.sender.state(GAMEPAD, &packet, true));
                }
            }
            _ => {
                let packet = gyro_packet(self.rng.next() as u32);
                assert!(self.sender.state(SENSOR, &packet, false));
            }
        }
        self.send_new();
    }

    /// What the control thread does with something new: a transition's message goes alone.
    fn send_new(&mut self) {
        let follows = self.sender.copies_follow();
        if !self.link.enet || !self.link.direct || !self.sender.left_in_messages() {
            self.send_direct();
        } else if !follows {
            let wait = self.sender.repeat_after_ms().expect("a copy follows");
            // The timer of the datagram before counts no more.
            self.seq += 1;
            self.at(self.now + u64::from(wait) * 1000, Event::Repeat(self.seq));
        }
    }

    fn host_datagram(&mut self, seq: u32, body: &[u8]) {
        // The replay window lets each datagram in once.
        if !self.seen.insert(seq) {
            return;
        }
        let newest = seq > self.receiver.newest;
        let (host, pads) = (&mut self.host, &mut self.pads_applied);
        let confirm = self
            .receiver
            .datagram(seq, body, |packet| {
                *pads += u32::from(is_pad(packet));
                host.apply(packet);
            })
            .expect("a valid datagram");
        // The promise: once the newest datagram is in, the PC has the player's hands as they
        // were when it left, unless ENet already brought something newer.
        let sent = self
            .snapshots
            .binary_search_by_key(&seq, |(seq, ..)| *seq)
            .map(|at| &self.snapshots[at]);
        if let Ok((_, hands, counts)) = sent
            && newest
            && self.receiver.confirmed() == seq
            && *counts == self.receiver.counts
        {
            assert_eq!(&self.host, hands, "after datagram {seq}");
            self.checked += 1;
        }
        match confirm {
            Confirm::Now => self.confirm(),
            Confirm::Soon if !self.soon => {
                self.soon = true;
                self.at(self.now + 8000, Event::ConfirmSoon);
            }
            Confirm::Soon | Confirm::No => {}
        }
    }

    fn host_message(&mut self, channel: u8, place: usize) {
        self.early.insert((channel, place));
        loop {
            let next = self.next.entry(channel).or_default();
            if !self.early.remove(&(channel, *next)) {
                break;
            }
            let payload = self.messages[&channel][*next].clone();
            *next += 1;
            let (host, pads) = (&mut self.host, &mut self.pads_applied);
            self.receiver
                .message(&payload, |packet| {
                    *pads += u32::from(is_pad(packet));
                    host.apply(packet);
                })
                .expect("a valid message");
        }
        // A copy ENet has already delivered.
        let next = self.next[&channel];
        self.early
            .retain(|(c, place)| *c != channel || *place >= next);
    }

    /// Runs until `end`, or until nothing is left to happen.
    fn run(&mut self, end: u64) {
        while let Some(Reverse((at, ..))) = self.events.peek()
            && *at <= end
        {
            let Some(Reverse((at, _, event))) = self.events.pop() else {
                unreachable!();
            };
            self.now = at;
            match event {
                Event::Direct(seq, body) => self.host_datagram(seq, &body),
                Event::Message(channel, place) => self.host_message(channel, place),
                Event::Resend(channel, place, tries) => self.send_message(channel, place, tries),
                Event::Confirmed(seq) => self.sender.confirmed(seq),
                Event::ConfirmSoon if self.soon => self.confirm(),
                Event::Repeat(seq) if seq == self.seq => self.send_direct(),
                Event::ConfirmSoon | Event::Repeat(_) => {}
                Event::Act => self.act(),
            }
        }
        self.now = self.now.max(end);
    }
}

fn link() -> impl Strategy<Value = Link> {
    (0u64..60_000, 0u64..12_000, 0u32..400, 0u32..100, 0u8..3).prop_map(
        |(delay, jitter, loss, doubled, paths)| Link {
            delay,
            jitter,
            loss,
            doubled,
            resend: 2 * delay + 4 * jitter + 1000,
            enet: paths != 1,
            direct: true,
        },
    )
}

proptest! {
    /// Whatever the network does, every transition is applied once and in order, the PC has the
    /// player's hands with every newest datagram, and both agree when the network rests.
    #[test]
    fn the_host_always_ends_up_with_the_players_hands(
        link in link(),
        seed in any::<u64>(),
        gaps in proptest::collection::vec(0u64..25_000, 1..250),
    ) {
        let mut world = World::new(link, seed);
        let mut at = 0;
        for gap in gaps {
            at += gap;
            world.at(at, Event::Act);
        }
        world.run(at + 120_000_000);
        prop_assert_eq!(&world.host, &world.hands);
        prop_assert!(!world.sender.pending(), "the client still repeats something");
        prop_assert!(world.events.is_empty());
        prop_assert!(world.pads_applied <= world.pads_sent, "a stick report counted twice");
        for (channel, sent) in &world.messages {
            let count = world.receiver.counts[usize::from(*channel)];
            prop_assert_eq!(count as usize, sent.len(), "channel {}", channel);
        }
    }

    /// Arbitrary bytes are refused whole or applied, never a panic, and nothing is applied from
    /// a refused one.
    #[test]
    fn any_bytes_are_safe(
        body in proptest::collection::vec(prop_oneof![0u8..16, any::<u8>()], 0..200),
        seq in 1u32..,
    ) {
        let mut receiver = Receiver::default();
        let mut applied = 0;
        let datagram = receiver.datagram(seq, &body, |packet| {
            assert!(!packet.is_empty());
            applied += 1;
        });
        prop_assert!(datagram.is_ok() || applied == 0);
        let _ = receiver.message(&body, |_| {});
        let _ = decode_confirmed(&body);
    }
}

/// Ten minutes with 5 % loss each way: every press, release, key and click arrives once and in
/// order, and nothing stays held.
#[test]
fn ten_minutes_at_five_percent_loss_lose_no_tap_and_hold_no_key() {
    for (delay, resend) in [(2000, 12_000), (10_000, 52_000)] {
        let link = Link {
            delay,
            jitter: 2000,
            loss: 50,
            doubled: 5,
            resend,
            enet: true,
            direct: true,
        };
        let mut world = World::new(link, delay);
        for second in 0..600 {
            for n in 0..50 {
                let at = second * 1_000_000 + n * 20_000 + world.rng.below(20_000);
                world.at(at, Event::Act);
            }
            world.run((second + 1) * 1_000_000);
            // They hold the whole history; the next second makes its own.
            world.snapshots.clear();
        }
        world.run(660_000_000);
        assert_eq!(world.host, world.hands);
        assert!(!world.sender.pending());
        let changes = world.hands.pressed.iter().map(Vec::len).sum::<usize>();
        assert!(
            changes > 5000 && world.hands.typed.len() > 1000,
            "{changes}"
        );
    }
}

/// The check in `World::host_datagram` is not idle: most datagrams that arrive in order bring
/// the PC up to date on their own.
#[test]
fn most_datagrams_make_the_host_current() {
    let link = Link {
        delay: 10_000,
        jitter: 2000,
        loss: 100,
        doubled: 20,
        resend: 52_000,
        enet: true,
        direct: true,
    };
    let mut world = World::new(link, 11);
    for n in 0..1000 {
        world.at(n * 8000, Event::Act);
    }
    world.run(20_000_000);
    assert_eq!(world.host, world.hands);
    assert!(world.checked > 600, "{} of {}", world.checked, world.seq);
}

#[test]
fn a_transitions_message_leaves_alone_and_two_copies_follow_soon() {
    let mut sender = Sender::default();
    let (mut message, mut body) = (Vec::new(), Vec::new());
    // A stick report has no message.
    let stick = Pad {
        buttons: 0,
        stick: 9,
    };
    assert!(sender.state(GAMEPAD, &pad_packet(0, stick), true));
    assert!(!sender.left_in_messages());
    assert!(sender.write(1, &mut body));
    assert!(!sender.left_in_messages(), "nothing new");
    assert!(sender.transition(KEYBOARD, &key_packet(65, true), &mut message));
    assert!(sender.left_in_messages());
    let mut waits = Vec::new();
    for seq in 2..5 {
        waits.extend(sender.repeat_after_ms());
        assert_eq!(sender.copies_follow(), seq < 4);
        assert!(sender.write(seq, &mut body));
        assert_eq!(body[0], 1);
    }
    assert_eq!(waits, [FIRST_COPY_MS, FIRST_COPY_MS, 4]);
    // A stick report right after the message counts as the first copy, not as both.
    let mut other = Sender::default();
    assert!(other.transition(KEYBOARD, &key_packet(65, true), &mut message));
    assert!(other.left_in_messages());
    assert!(other.state(GAMEPAD, &pad_packet(0, stick), true));
    assert!(other.write(1, &mut body));
    assert_eq!(other.repeat_after_ms(), Some(FIRST_COPY_MS));
    assert!(other.write(2, &mut body));
    assert_eq!(other.repeat_after_ms(), Some(4));
    // Another one, although the first is unconfirmed.
    assert!(sender.transition(KEYBOARD, &key_packet(66, true), &mut message));
    assert!(sender.left_in_messages());
    assert_eq!(sender.repeat_after_ms(), Some(FIRST_COPY_MS));
    assert!(sender.write(5, &mut body));
    assert_eq!(body[0], 2);
}

#[test]
fn a_lost_press_and_its_release_come_with_the_next_datagram() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut message = Vec::new();
    let mut body = Vec::new();
    let press = pad_packet(
        0,
        Pad {
            buttons: 1,
            stick: 0,
        },
    );
    let release = pad_packet(
        0,
        Pad {
            buttons: 0,
            stick: 0,
        },
    );
    let held = pad_packet(
        0,
        Pad {
            buttons: 0,
            stick: 900,
        },
    );
    assert!(sender.transition(GAMEPAD, &press, &mut message));
    assert!(sender.write(1, &mut body));
    assert_eq!(sender.repeat_after_ms(), Some(4));
    // Lost. The release and a stick report follow.
    message.clear();
    assert!(sender.transition(GAMEPAD, &release, &mut message));
    assert!(sender.state(GAMEPAD, &held, true));
    assert!(sender.write(2, &mut body));
    let mut seen = Vec::new();
    let confirm = receiver.datagram(2, &body, |p| seen.push(p.to_vec()));
    assert_eq!(confirm, Ok(Confirm::Now));
    assert_eq!(seen, [press, release, held]);
    // ENet's copy of the release changes nothing, nor does the same content again.
    seen.clear();
    receiver
        .message(&message, |p| seen.push(p.to_vec()))
        .unwrap();
    assert!(sender.write(3, &mut body));
    let confirm = receiver.datagram(3, &body, |p| seen.push(p.to_vec()));
    assert_eq!(confirm, Ok(Confirm::Soon));
    assert_eq!(seen, Vec::<Vec<u8>>::new());
    sender.confirmed(receiver.confirmed());
    assert!(!sender.pending());
    assert_eq!(sender.repeat_after_ms(), None);
    assert!(!sender.write(4, &mut body));
}

/// Gyro readings, other controllers and repeats carry an unconfirmed stick along. The host must
/// not count it again: Frame Warp pairs a picture with the stick by the number of reports.
#[test]
fn a_state_is_applied_once_however_often_it_travels() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut body = Vec::new();
    let held = pad_packet(
        0,
        Pad {
            buttons: 0,
            stick: 700,
        },
    );
    let (mut sticks, mut gyros) = (0, 0);
    let mut deliver = |sender: &mut Sender, receiver: &mut Receiver, seq: u32| {
        assert!(sender.write(seq, &mut body));
        let mut stick = 0;
        receiver
            .datagram(seq, &body, |p| {
                stick += u32::from(is_pad(p));
                gyros += u32::from(!is_pad(p));
            })
            .unwrap();
        sticks += stick;
        (stick, sticks, gyros)
    };
    assert!(sender.state(GAMEPAD, &held, true));
    assert_eq!(deliver(&mut sender, &mut receiver, 1), (1, 1, 0));
    for seq in 2..5 {
        assert!(sender.state(SENSOR, &gyro_packet(seq), false));
        assert_eq!(deliver(&mut sender, &mut receiver, seq), (0, 1, seq - 1));
    }
    // The player's next report counts, also with the same bytes: the client counted it too.
    assert!(sender.state(GAMEPAD, &held, true));
    assert_eq!(deliver(&mut sender, &mut receiver, 5), (1, 2, 3));
    // After a silence the host let go of everything, so a repeat brings the stick back.
    receiver.released();
    assert_eq!(deliver(&mut sender, &mut receiver, 6), (1, 3, 3));
    sender.confirmed(receiver.confirmed());
    assert!(!sender.pending());
}

/// The count of reports starts again after 127. A different stick with the same number is not
/// taken for a repeat.
#[test]
fn a_report_number_used_again_hides_nothing() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut body = Vec::new();
    let mut host = Hands::default();
    for n in 1..=128 {
        let pad = Pad {
            buttons: 0,
            stick: n,
        };
        assert!(sender.state(GAMEPAD, &pad_packet(0, pad), true));
        assert!(sender.write(n as u32, &mut body));
        // Only the first and the last arrive: both are report 1.
        if n == 1 || n == 128 {
            receiver
                .datagram(n as u32, &body, |p| host.apply(p))
                .unwrap();
            assert_eq!(host.pads[0], pad);
        }
    }
}

/// An event ENet alone carries, two datagrams with the stick after it that swap places, and the
/// event between them: the later one is passed over, so it must not be confirmed.
#[test]
fn a_datagram_that_was_overtaken_confirms_nothing() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut host = Hands::default();
    let mut body = Vec::new();
    let mut last = Vec::new();
    for n in 0..=LOG_ENTRIES as u16 {
        last.clear();
        let press = Pad {
            buttons: 1 + n % 2,
            stick: 0,
        };
        assert!(sender.transition(GAMEPAD, &pad_packet(0, press), &mut last));
    }
    let mut seq = 0;
    while sender.pending() {
        seq += 1;
        assert!(sender.write(seq, &mut body));
        receiver.datagram(seq, &body, |p| host.apply(p)).unwrap();
        sender.confirmed(receiver.confirmed());
    }
    let done = seq;
    let held = Pad {
        buttons: 1,
        stick: 900,
    };
    assert!(sender.state(GAMEPAD, &pad_packet(0, held), true));
    let (mut early, mut late) = (Vec::new(), Vec::new());
    assert!(sender.write(done + 1, &mut late));
    assert!(sender.write(done + 2, &mut early));
    receiver
        .datagram(done + 2, &early, |p| host.apply(p))
        .unwrap();
    receiver.message(&last, |p| host.apply(p)).unwrap();
    receiver
        .datagram(done + 1, &late, |p| host.apply(p))
        .unwrap();
    assert_eq!(host.pads[0].stick, 0);
    assert_eq!(receiver.confirmed(), done);
    sender.confirmed(receiver.confirmed());
    // So the client repeats it.
    assert!(sender.write(done + 3, &mut body));
    receiver
        .datagram(done + 3, &body, |p| host.apply(p))
        .unwrap();
    assert_eq!(host.pads[0], held);
    assert_eq!(receiver.confirmed(), done + 3);
}

#[test]
fn a_trigger_near_half_pull_stays_what_it_was() {
    let mut pulled = false;
    let mut changes = 0;
    for value in [
        0, 127, 128, 127, 129, 126, 128, 97, 96, 128, 95, 96, 127, 128,
    ] {
        let now = trigger_pulled(value, pulled);
        changes += u32::from(now != pulled);
        pulled = now;
    }
    assert_eq!((changes, pulled), (3, true));
}

#[test]
fn a_click_lands_where_the_mouse_was_although_the_motion_was_lost() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut message = Vec::new();
    let mut body = Vec::new();
    sender.motion(300, -5);
    assert!(sender.write(1, &mut body));
    assert!(sender.transition(MOUSE_CHANNEL, &click_packet(1, true), &mut message));
    sender.motion(40_000, 0);
    let mut host = Hands::default();
    // ENet was faster than any direct datagram.
    receiver.message(&message, |p| host.apply(p)).unwrap();
    assert_eq!(host.clicked_at, [(300, -5)]);
    assert!(sender.write(2, &mut body));
    receiver.datagram(2, &body, |p| host.apply(p)).unwrap();
    assert_eq!(host.mouse, (40_300, -5));
    assert_eq!(host.clicked_at, [(300, -5)]);
}

#[test]
fn a_full_log_leaves_the_rest_to_enet() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut messages = Vec::new();
    let mut body = Vec::new();
    for n in 0..LOG_ENTRIES as u8 + 3 {
        let mut message = Vec::new();
        assert!(sender.transition(KEYBOARD, &key_packet(n, true), &mut message));
        messages.push(message);
    }
    let mut keys = 0;
    let mut seq = 0;
    // The log goes over in a few datagrams, each confirmed.
    while sender.pending() && seq < 10 {
        seq += 1;
        assert!(sender.write(seq, &mut body));
        assert!(body.len() <= LOG_BYTES);
        receiver.datagram(seq, &body, |_| keys += 1).unwrap();
        sender.confirmed(receiver.confirmed());
    }
    assert_eq!(keys, LOG_ENTRIES);
    // The next one leaves a gap: not applied and not confirmed until ENet has filled it.
    let mut last = Vec::new();
    assert!(sender.transition(KEYBOARD, &key_packet(200, true), &mut last));
    seq += 1;
    assert!(sender.write(seq, &mut body));
    receiver.datagram(seq, &body, |_| keys += 1).unwrap();
    assert_eq!((keys, receiver.confirmed()), (LOG_ENTRIES, seq - 1));
    for message in &messages {
        receiver.message(message, |_| keys += 1).unwrap();
    }
    assert_eq!(keys, LOG_ENTRIES + 3);
    seq += 1;
    assert!(sender.write(seq, &mut body));
    receiver.datagram(seq, &body, |_| keys += 1).unwrap();
    assert_eq!((keys, receiver.confirmed()), (LOG_ENTRIES + 4, seq));
}

#[test]
fn more_transitions_than_fit_go_over_without_enet_and_the_state_follows() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut body = Vec::new();
    for n in 0..30 {
        let press = Pad {
            buttons: n % 2,
            stick: 0,
        };
        assert!(sender.transition(GAMEPAD, &pad_packet(0, press), &mut body));
    }
    let held = Pad {
        buttons: 1,
        stick: 800,
    };
    assert!(sender.state(GAMEPAD, &pad_packet(0, held), true));
    sender.motion(5, 5);
    let mut host = Hands::default();
    for seq in 1..=3 {
        assert!(sender.write(seq, &mut body));
        receiver.datagram(seq, &body, |p| host.apply(p)).unwrap();
        assert_eq!(receiver.confirmed(), seq, "each datagram stands on its own");
        assert_eq!(host.mouse, (5, 5), "the mouse has nothing to wait for");
        sender.confirmed(seq);
    }
    assert!(!sender.pending());
    assert_eq!(host.pressed[0].len(), 29);
    assert_eq!(host.pads[0], held);
}

#[test]
fn numbers_at_the_end_of_their_range_are_harmless() {
    let mut receiver = Receiver::default();
    let mut message = Vec::from([VERSION, KIND_EVENT]);
    let last = Entry {
        channel: KEYBOARD,
        number: u32::MAX,
        report: 0,
        total: None,
        packet: &key_packet(65, true),
    };
    last.append(&mut message);
    receiver.message(&message, |_| {}).unwrap();
    let mut body = vec![1];
    last.append(&mut body);
    receiver
        .datagram(1, &body, |_| panic!("applied twice"))
        .unwrap();
}

#[test]
fn states_of_a_controller_that_left_are_not_repeated() {
    let mut sender = Sender::default();
    let mut body = Vec::new();
    assert!(sender.state(
        GAMEPAD,
        &pad_packet(
            0,
            Pad {
                buttons: 0,
                stick: 5
            }
        ),
        true
    ));
    assert!(sender.state(GAMEPAD, &finger_packet(3, 7), true));
    sender.forget(GAMEPAD);
    assert!(!sender.pending());
    // A cancel ends every finger, an arrival everything.
    assert!(sender.state(GAMEPAD, &finger_packet(3, 7), true));
    assert!(sender.transition(GAMEPAD, &finger_packet(7, 0), &mut body));
    assert!(sender.states.is_empty());
    assert!(sender.state(
        GAMEPAD,
        &pad_packet(
            0,
            Pad {
                buttons: 0,
                stick: 5
            }
        ),
        true
    ));
    assert!(sender.transition(GAMEPAD, &packet(0x5500_0004, 16), &mut body));
    assert!(sender.states.is_empty());
}

#[test]
fn many_controllers_share_datagrams_and_all_get_through() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut body = Vec::new();
    for id in 0..16 {
        let mut p = pad_packet(
            0,
            Pad {
                buttons: 0,
                stick: 100,
            },
        );
        p[10] = id;
        assert!(sender.state(GAMEPAD + id, &p, true));
    }
    let mut seen = BTreeSet::new();
    for seq in 1..4 {
        if sender.write(seq, &mut body) {
            assert!(body.len() <= MAX_PAYLOAD_BYTES);
            receiver
                .datagram(seq, &body, |p| {
                    seen.insert(p[10]);
                })
                .unwrap();
            sender.confirmed(receiver.confirmed());
        }
    }
    assert_eq!(seen.len(), 16);
    assert!(!sender.pending());
}

#[test]
fn a_huge_total_is_bounded() {
    let (mut sender, mut receiver) = (Sender::default(), Receiver::default());
    let mut body = Vec::new();
    sender.motion(i32::MAX, i32::MIN);
    assert!(sender.write(1, &mut body));
    let mut moves = 0;
    receiver.datagram(1, &body, |_| moves += 1).unwrap();
    assert_eq!(moves, MAX_MOVES);
}

#[test]
fn control_messages_round_trip_and_refuse_what_is_not_theirs() {
    assert_eq!(decode_confirmed(&encode_confirmed(77)), Ok(77));
    assert_eq!(decode_confirmed(&[1, 2, 0]), Err(DecodeError::Length));
    assert_eq!(decode_confirmed(&[2; 8]), Err(DecodeError::Version));
    let mut message = Vec::new();
    let mut sender = Sender::default();
    assert!(sender.transition(KEYBOARD, &key_packet(65, true), &mut message));
    assert_eq!(decode_confirmed(&message), Err(DecodeError::Kind));
    let mut receiver = Receiver::default();
    let mut refused = |bytes: &[u8]| receiver.message(bytes, |_| panic!("applied")).unwrap_err();
    assert_eq!(refused(&encode_confirmed(1)), DecodeError::Kind);
    assert_eq!(refused(&message[..message.len() - 1]), DecodeError::Length);
    let mut other = message.clone();
    other[3] = CHANNELS as u8;
    assert_eq!(refused(&other), DecodeError::Entry);
    message.push(9);
    let mut keys = 0;
    receiver.message(&message, |_| keys += 1).unwrap();
    assert_eq!(keys, 1, "trailing bytes are a newer client's");
    // Channels and packets no input has.
    assert!(!sender.transition(CHANNELS as u8, &[1], &mut message));
    assert!(!sender.transition(KEYBOARD, &[], &mut message));
    assert!(!sender.transition(KEYBOARD, &[0; MAX_EVENT_BYTES + 1], &mut message));
}

/// The extra delay of presses, in microseconds beyond the link's own, sorted.
fn press_delays(link: Link, stick_every: u64, presses: usize, seed: u64) -> (Vec<u64>, f64) {
    let mut world = World::new(link, seed);
    let mut delays = Vec::with_capacity(presses);
    let hold = 60_000;
    let mut pad = Pad::default();
    let mut next_stick = 0;
    for n in 0..presses {
        // A press and a release a player could make, not in step with the stick reports.
        for down in [1, 0] {
            let at = world.now + hold + world.rng.below(4000);
            while stick_every != 0 && next_stick < at {
                world.run(next_stick);
                pad.stick = 1000 + (next_stick / 1000 % 500) as i16;
                let packet = pad_packet(0, pad);
                world.hands.pads[0] = pad;
                world.sender.state(GAMEPAD, &packet, true);
                world.send_direct();
                next_stick += stick_every;
            }
            world.run(at);
            pad.buttons = down;
            world.transition(GAMEPAD, &pad_packet(0, pad));
            world.send_new();
            let number = 2 * n as u32 + 2 - u32::from(down);
            let sent = world.now;
            let mut step = sent;
            while world.receiver.counts[usize::from(GAMEPAD)] < number {
                step += 100;
                // The stick keeps moving while the press is on its way.
                while stick_every != 0 && next_stick < step {
                    world.run(next_stick);
                    pad.stick = 1000 + (next_stick / 1000 % 500) as i16;
                    world.hands.pads[0] = pad;
                    world.sender.state(GAMEPAD, &pad_packet(0, pad), true);
                    world.send_direct();
                    next_stick += stick_every;
                }
                world.run(step);
            }
            if down == 1 {
                delays.push((step - sent).saturating_sub(world.link.delay));
            }
        }
    }
    delays.sort_unstable();
    let seconds = world.now as f64 / 1e6;
    (delays, world.bytes as f64 * 8.0 / 1000.0 / seconds)
}

/// The table of the design note. Simulated: independent loss, ENet as it was (the first resend
/// after the round trip and four variances, then doubling) against repeated direct datagrams.
/// `PRESSES=20000 cargo test ... -- --nocapture` prints finer numbers.
#[test]
fn a_press_waits_milliseconds_not_resends() {
    let presses = std::env::var("PRESSES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1500);
    println!(
        "| round trip | stick | loss | before mean / p99 / max ms | after mean / p99 / max ms \
         | direct kbit/s |"
    );
    for (name, delay, resend) in [("4 ms", 2000, 12_000), ("20 ms", 10_000, 52_000)] {
        for (stick, every) in [("still", 0), ("250 Hz", 4000)] {
            for loss in [0, 10, 20, 50, 100] {
                let link = Link {
                    delay,
                    jitter: 0,
                    loss,
                    doubled: 0,
                    resend,
                    enet: true,
                    direct: false,
                };
                let show = |delays: &[u64]| {
                    let mean = delays.iter().sum::<u64>() as f64 / delays.len() as f64;
                    let at = |q: usize| delays[(delays.len() - 1) * q / 1000] as f64 / 1000.0;
                    (mean / 1000.0, at(990), at(1000))
                };
                let (before, _) = press_delays(link, every, presses, 7);
                let direct = Link {
                    direct: true,
                    ..link
                };
                let (after, kbit) = press_delays(direct, every, presses, 7);
                let (before, after) = (show(&before), show(&after));
                println!(
                    "| {name} | {stick} | {} % | {:.2} / {:.1} / {:.1} | {:.2} / {:.1} / {:.1} \
                     | {kbit:.0} |",
                    loss / 10,
                    before.0,
                    before.1,
                    before.2,
                    after.0,
                    after.1,
                    after.2
                );
                assert!(after.0 <= before.0 + 0.001);
                // One copy at once, two more 2 ms apart, then one every 4 ms.
                assert!(after.1 <= 4.2, "99 % of presses wait at most one repeat");
                assert!(after.2 <= 16.2, "the unluckiest: {after:?}");
            }
        }
    }
}
