//! What `nightjar json` asks the Nightjar windows that are open: what they stream, to change the
//! stream settings they hold, and to leave a stream.
//!
//! The channel is the pairing links' (`link_channel`), under names of its own, so a window of an
//! older version never takes a question for a link. Each window has one of [`SLOTS`] places. A
//! question and its answer are one line of JSON each. The window's main loop answers, which only
//! wakes for a question: nobody asking costs a stream nothing.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::hosts::Waker;
use crate::link_channel::{os, slot_address};

/// The windows that can be asked: the launcher, a stream a game launcher started beside it, and
/// room for more. A window past them works as ever and is not asked.
pub const SLOTS: usize = 4;

/// The longest question or answer.
const MAX_LINE: usize = 16 * 1024;

/// How long the window's main loop gets to answer. Less than the asker waits, which then hears
/// that the window is busy.
const LOOP_PATIENCE: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    State,
    /// The stream settings, after these changes.
    Settings(SettingsChange),
    /// Leave the stream, or give up the one being started.
    Disconnect,
    /// Leave the stream and quit its game on the PC.
    Quit,
}

/// Values to change; None leaves one as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsChange {
    /// 0 x 0 is the display's own.
    pub resolution: Option<(u32, u32)>,
    /// 0 is the display's own.
    pub fps: Option<u32>,
    /// 0 picks one for the resolution and frame rate.
    pub bitrate_kbps: Option<u32>,
    pub hdr: Option<bool>,
}

/// The stream settings as `nightjar json settings` prints them. 0 is "the display's own" or
/// "automatic", as in [`SettingsChange`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub hdr: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    State {
        /// A stream is being started.
        starting: bool,
        stream: Option<Box<StreamState>>,
    },
    Settings(StreamSettings),
    Done,
    /// There is no stream to leave.
    NoStream,
    /// The app lock's PIN screen is up, or its PIN is needed first.
    Locked,
    Failed(String),
}

/// The stream a window shows, as `nightjar json state` prints it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamState {
    pub host: String,
    pub host_name: String,
    pub game: String,
    pub game_name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub hdr: bool,
    pub codec: String,
    /// The bitrate asked for.
    pub bitrate_kbps: u32,
    pub seconds: u64,
    pub live: Live,
}

/// The last second's measurements; null is not measured. Two decimals.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    pub shown_fps: Option<f64>,
    pub received_fps: Option<f64>,
    /// On the wire, everything included.
    pub mbps: Option<f64>,
    /// The round trip to the PC.
    pub network_ms: Option<f64>,
    pub host_ms: Option<f64>,
    pub decode_ms: Option<f64>,
    pub loss_percent: Option<f64>,
}

/// One question waiting for the main loop.
pub struct Asked {
    pub question: Question,
    reply: SyncSender<Answer>,
}

impl Asked {
    pub fn answer(self, answer: Answer) {
        // An asker that gave up needs no answer.
        let _ = self.reply.try_send(answer);
    }
}

/// The window's side: the questions its main loop answers.
#[derive(Default)]
pub struct Desk(Option<Receiver<Asked>>);

impl Desk {
    pub fn next(&self) -> Option<Asked> {
        self.0.as_ref()?.try_recv().ok()
    }
}

/// Starts taking questions for this window, in the first free place.
pub fn listen(wake: Waker) -> Result<Desk, String> {
    let mut why = "this system offers no private channel".to_owned();
    for slot in 0..SLOTS {
        let Some(address) = slot_address(slot) else {
            break;
        };
        match listen_at(address, wake.clone()) {
            Ok(desk) => return Ok(desk),
            Err(e) => why = e,
        }
    }
    Err(why)
}

fn listen_at(address: os::Address, wake: Waker) -> Result<Desk, String> {
    let (sender, receiver) = channel();
    os::serve_at(&address, move |conn| {
        serve(conn, &sender, &wake, LOOP_PATIENCE)
    })?;
    Ok(Desk(Some(receiver)))
}

/// The window's side of one connection. A question this version does not know gets no answer.
fn serve(conn: &mut (impl Read + Write), desk: &Sender<Asked>, wake: &Waker, patience: Duration) {
    let Some(question) = read_line(conn).and_then(|line| serde_json::from_slice(&line).ok()) else {
        return;
    };
    let (reply, answer) = sync_channel(1);
    if desk.send(Asked { question, reply }).is_err() {
        return;
    }
    wake();
    if let Ok(answer) = answer.recv_timeout(patience) {
        let _ = write_line(conn, &answer);
    }
}

/// What asking one window came to.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Answer(Answer),
    /// A window is there and did not answer in time, or not in words this version knows.
    Silent,
}

/// Asks every open window, in the order of their places. Empty when none is open.
pub fn ask_all(question: &Question) -> Vec<Heard> {
    (0..SLOTS)
        .filter_map(slot_address)
        .filter_map(|address| ask_at(address, question))
        .collect()
}

fn ask_at(address: os::Address, question: &Question) -> Option<Heard> {
    let mut conn = os::connect(&address)?;
    Some(exchange(&mut conn, question))
}

fn exchange(conn: &mut (impl Read + Write), question: &Question) -> Heard {
    write_line(conn, question)
        .ok()
        .and_then(|()| read_line(conn))
        .and_then(|line| serde_json::from_slice(&line).ok())
        .map_or(Heard::Silent, Heard::Answer)
}

fn write_line(conn: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    conn.write_all(&line)?;
    conn.flush()
}

/// One line without its end; None when the connection ends first or the line is too long.
fn read_line(conn: &mut impl Read) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        let count = conn.read(&mut chunk).ok().filter(|count| *count > 0)?;
        line.extend_from_slice(&chunk[..count]);
        if let Some(end) = line.iter().position(|&b| b == b'\n') {
            line.truncate(end);
            return Some(line);
        }
        if line.len() > MAX_LINE {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A connection whose other side wrote `input`; what is written to it is kept.
    struct Fake {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Fake {
        fn new(input: &[u8]) -> Self {
            Self {
                input: std::io::Cursor::new(input.to_vec()),
                output: Vec::new(),
            }
        }
    }

    impl Read for Fake {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.output.write(buffer)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn no_wake() -> Waker {
        Arc::new(|| {})
    }

    #[test]
    fn a_question_is_answered_by_the_loop_that_reads_the_desk() {
        let (sender, desk) = channel();
        let window = std::thread::spawn(move || {
            let asked: Asked = desk.recv().unwrap();
            assert_eq!(asked.question, Question::Disconnect);
            asked.answer(Answer::NoStream);
        });
        let mut conn = Fake::new(b"\"disconnect\"\n");
        serve(&mut conn, &sender, &no_wake(), Duration::from_secs(5));
        window.join().unwrap();
        assert_eq!(conn.output, b"\"no_stream\"\n");
    }

    #[test]
    fn a_loop_that_is_busy_and_a_question_from_the_future_get_no_answer() {
        let (sender, desk) = channel();
        for (line, reaches) in [(&b"\"state\"\n"[..], true), (b"\"dance\"\n", false)] {
            let mut conn = Fake::new(line);
            serve(&mut conn, &sender, &no_wake(), Duration::from_millis(10));
            assert!(conn.output.is_empty());
            assert_eq!(desk.try_recv().is_ok(), reaches);
        }
    }

    #[test]
    fn an_answer_that_does_not_come_or_cannot_be_read_is_a_silent_window() {
        for input in [&b""[..], b"\"dance\"\n", b"\"done\""] {
            assert_eq!(
                exchange(&mut Fake::new(input), &Question::State),
                Heard::Silent
            );
        }
        assert_eq!(
            exchange(&mut Fake::new(b"\"done\"\n"), &Question::Quit),
            Heard::Answer(Answer::Done)
        );
    }

    #[test]
    fn a_line_without_an_end_is_not_read_forever() {
        assert_eq!(read_line(&mut Fake::new(&vec![b'a'; 1 << 20])), None);
    }

    #[test]
    fn a_stream_state_survives_the_wire() {
        let answer = Answer::State {
            starting: false,
            stream: Some(Box::new(StreamState {
                host: "u1".into(),
                game_name: "Tëst \"Game\"\nTwo".into(),
                live: Live {
                    shown_fps: Some(59.9),
                    ..Live::default()
                },
                ..StreamState::default()
            })),
        };
        let mut conn = Fake::new(b"");
        write_line(&mut conn, &answer).unwrap();
        let line = read_line(&mut Fake::new(&conn.output)).unwrap();
        assert_eq!(serde_json::from_slice::<Answer>(&line).unwrap(), answer);
    }
}
