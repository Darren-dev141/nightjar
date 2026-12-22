//! The SETUP requests sent together to a host that takes them so, and one by one to any other.

use super::*;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Barrier;
use std::sync::atomic::AtomicBool;

const KEY: [u8; 16] = [7; 16];

fn describe() -> String {
    format!("a=x-rl-rtsp-parallel:1\r\n{DESCRIBE}")
}

fn answer(request: &str, describe: &str) -> Vec<u8> {
    let mut words = request.split(' ');
    let (method, target) = (words.next().unwrap(), words.next().unwrap());
    let cseq = request
        .lines()
        .find_map(|line| line.strip_prefix("CSeq: "))
        .unwrap();
    let raw = match method {
        "DESCRIBE" => ok(1, "", describe),
        _ => sunshine_host(method, target),
    };
    let text = String::from_utf8(raw).unwrap();
    let (status, rest) = text.split_once("\r\n").unwrap();
    let (_, rest) = rest.split_once("\r\n").unwrap();
    format!("{status}\r\nCSeq: {cseq}\r\n{rest}").into_bytes()
}

/// `plain` sealed as the host's message number `sequence`.
fn sealed(plain: &[u8], sequence: u32) -> Vec<u8> {
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &KEY).unwrap());
    let mut body = plain.to_vec();
    let tag = key
        .seal_in_place_separate_tag(rtsp_iv(sequence, b'H'), aead::Aad::empty(), &mut body)
        .unwrap();
    let mut out = (ENCRYPTED_RTSP_BIT | plain.len() as u32)
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(&sequence.to_be_bytes());
    out.extend_from_slice(tag.as_ref());
    out.extend_from_slice(&body);
    out
}

fn opened(raw: &[u8]) -> String {
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &KEY).unwrap());
    let sequence = u32::from_be_bytes(raw[4..8].try_into().unwrap());
    let mut body = raw[ENCRYPTED_HEADER..].to_vec();
    body.extend_from_slice(&raw[8..24]);
    let plain = key
        .open_in_place(rtsp_iv(sequence, b'C'), aead::Aad::empty(), &mut body)
        .unwrap();
    String::from_utf8(plain.to_vec()).unwrap()
}

/// Rounds of requests until the handshake is complete, with the plain requests of each.
fn rounds(handshake: &mut Handshake, describe: &str) -> Vec<Vec<String>> {
    let mut rounds = Vec::new();
    loop {
        let requests = handshake.next_requests().unwrap();
        if requests.is_empty() {
            return rounds;
        }
        let requests: Vec<String> = requests
            .into_iter()
            .map(|raw| String::from_utf8(raw).unwrap())
            .collect();
        let answers: Vec<_> = requests.iter().map(|r| answer(r, describe)).collect();
        handshake.handle_responses(&answers).unwrap();
        rounds.push(requests);
    }
}

#[test]
fn a_host_that_takes_them_gets_every_setup_at_once() {
    let url = Some("rtsp://192.168.1.20:48010");
    let mut parallel = Handshake::new(params(url)).unwrap();
    let sent = rounds(&mut parallel, &describe());
    assert_eq!(
        sent.iter().map(Vec::len).collect::<Vec<_>>(),
        [1, 1, 4, 1, 1]
    );
    let targets = ["audio/0/0", "video/0/0", "control/13/0", "mic/0/0"];
    for ((request, target), cseq) in sent[2].iter().zip(targets).zip(3..) {
        assert!(request.starts_with(&format!("SETUP streamid={target} RTSP/1.0\r\n")));
        assert!(
            request.contains(&format!("\r\nCSeq: {cseq}\r\n")),
            "{request}"
        );
    }
    assert!(sent[3][0].starts_with("ANNOUNCE ") && sent[3][0].contains("\r\nCSeq: 7\r\n"));
    let parallel = parallel.finish().unwrap();

    let mut single = Handshake::new(params(url)).unwrap();
    let sent = rounds(&mut single, DESCRIBE);
    assert_eq!(sent.len(), 8, "one request at a time to any other host");
    let single = single.finish().unwrap();

    // The same stream either way.
    for (a, b) in [(&parallel, &single)] {
        assert_eq!(a.session_id, b.session_id);
        assert_eq!(
            (a.audio_port, a.video_port, a.control_port, a.mic_port),
            (b.audio_port, b.video_port, b.control_port, b.mic_port)
        );
        assert_eq!(a.audio_ping_payload, b.audio_ping_payload);
        assert_eq!(a.control_connect_data, b.control_connect_data);
        assert_eq!(a.microphone, b.microphone);
        assert_eq!(a.sdp, b.sdp);
    }
}

/// An encrypted handshake up to the SETUP round, and that round's plain requests.
fn encrypted_setup() -> (Handshake, Vec<String>) {
    let mut handshake = Handshake::new(params(Some("rtspenc://192.168.1.20:48010"))).unwrap();
    for sequence in 1..=2 {
        let requests = handshake.next_requests().unwrap();
        let request = opened(&requests[0]);
        handshake
            .handle_responses(&[sealed(&answer(&request, &describe()), sequence)])
            .unwrap();
    }
    let requests = handshake.next_requests().unwrap();
    let requests = requests.iter().map(|raw| opened(raw)).collect();
    (handshake, requests)
}

#[test]
fn encrypted_answers_may_be_numbered_in_any_order_but_never_repeat() {
    let numbered = |numbers: [u32; 4]| {
        let (mut handshake, requests) = encrypted_setup();
        let answers: Vec<_> = requests
            .iter()
            .zip(numbers)
            .map(|(request, number)| sealed(&answer(request, &describe()), number))
            .collect();
        handshake.handle_responses(&answers).map(|()| handshake)
    };
    let mut handshake = numbered([5, 3, 6, 4]).unwrap();
    assert!(matches!(
        numbered([5, 3, 3, 4]),
        Err(RtspError::Encryption(_))
    ));
    // 2 is DESCRIBE's: an answer from before this round.
    assert!(matches!(
        numbered([5, 3, 2, 4]),
        Err(RtspError::Encryption(_))
    ));
    // What follows must be newer than all of them.
    let announce = opened(&handshake.next_requests().unwrap()[0]);
    let late = sealed(&answer(&announce, &describe()), 6);
    assert!(matches!(
        handshake.handle_responses(&[late]),
        Err(RtspError::Encryption(_))
    ));
}

#[test]
fn answers_swapped_between_the_requests_are_refused() {
    let (mut handshake, requests) = encrypted_setup();
    let mut answers: Vec<_> = requests
        .iter()
        .zip(3..)
        .map(|(request, number)| sealed(&answer(request, &describe()), number))
        .collect();
    answers.swap(0, 1);
    assert!(matches!(
        handshake.handle_responses(&answers),
        Err(RtspError::Malformed(_))
    ));
}

#[test]
fn a_missing_or_empty_answer_fails_the_handshake() {
    let (mut handshake, requests) = encrypted_setup();
    let answers: Vec<_> = requests
        .iter()
        .zip(3..)
        .map(|(request, number)| sealed(&answer(request, &describe()), number))
        .collect();
    let mut closed = answers.clone();
    closed[2].clear();
    assert!(handshake.handle_responses(&closed).is_err());
    let (mut handshake, _) = encrypted_setup();
    assert!(handshake.handle_responses(&answers[..3]).is_err());
}

#[test]
fn requests_sent_together_are_all_on_the_wire_before_any_is_answered() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let requests: Vec<Vec<u8>> = (0..4u8).map(|n| vec![b'a' + n; 8]).collect();
    let everyone = Barrier::new(requests.len());
    std::thread::scope(|scope| {
        for _ in &requests {
            let (listener, everyone) = (&listener, &everyone);
            scope.spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = [0; 8];
                socket.read_exact(&mut request).unwrap();
                // One request after the other would never get past this.
                everyone.wait();
                socket
                    .write_all(&request.map(|b| b.to_ascii_uppercase()))
                    .unwrap();
            });
        }
        let answers =
            transact_together(address, &requests, &AtomicBool::new(false), false, |_| {}).unwrap();
        let expected: Vec<Vec<u8>> = requests.iter().map(|r| r.to_ascii_uppercase()).collect();
        assert_eq!(answers, expected, "in the order of the requests");
    });
}
