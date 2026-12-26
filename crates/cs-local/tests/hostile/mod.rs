//! What the tests with hostile players and servers have in common: odd words and numbers, a
//! transport that changes what goes over it, and a list of what fell over.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;
use std::time::{Duration, Instant};

use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::crypto::{com_munge2, com_unmunge2};
use cs_transport::{LoopbackEndpoint, PacketTransport, PeerAddr, TransportError};

/// A step of a debug build on a busy computer stays far below this.
const TOO_LONG: Duration = Duration::from_secs(4);

pub struct Rng(pub u64);

impl Rng {
    /// `splitmix64`.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Below `end`, 0 for none.
    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }

    pub fn float(&mut self) -> f32 {
        match self.below(4) {
            0 => f32::from_bits(self.next() as u32),
            1 => self.below(20_000) as f32 - 10_000.0,
            _ => self.pick(&FLOATS),
        }
    }

    pub fn whole(&mut self) -> i32 {
        match self.below(4) {
            0 => self.next() as i32,
            1 => self.below(300) as i32,
            _ => self.pick(&WHOLES),
        }
    }
}

const FLOATS: [f32; 14] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::MAX,
    f32::MIN,
    f32::MIN_POSITIVE,
    1e-20,
    4096.0,
    -1e9,
    3.0e9,
];

const WHOLES: [i32; 16] = [
    0,
    1,
    -1,
    2,
    31,
    32,
    33,
    127,
    255,
    256,
    32_767,
    -32_768,
    65_535,
    65_536,
    i32::MAX,
    i32::MIN,
];

const NUMBERS: [&str; 18] = [
    "0",
    "-0",
    "1",
    "-1",
    "33",
    "255",
    "65536",
    "2147483647",
    "2147483648",
    "-2147483648",
    "-9223372036854775808",
    "99999999999999999999999",
    "1e39",
    "nan",
    "-inf",
    "infinity",
    "0x7fffffff",
    "1.1.1.1",
];

/// Letters of two, three and four bytes, one that is not whole, and one that is none.
pub const LETTERS: [&[u8]; 5] = [
    "\u{e9}".as_bytes(),
    "\u{20ac}".as_bytes(),
    "\u{1f4a3}".as_bytes(),
    b"\xe2\x82",
    b"\xff",
];

const PIECES: [&[u8]; 26] = [
    b"%s%n%c%d%f",
    b"%",
    b"%%",
    b"\\",
    b"\\\\",
    b"\"",
    b"\"\"",
    b";",
    b"\n",
    b"\r",
    b"\t",
    b"\x01",
    b"\x02",
    b"\x1b",
    b"\x7f",
    b"//",
    b"..",
    b"../../",
    b"#",
    b"*",
    b"!",
    b":",
    b"{",
    b"}",
    b"$",
    b" ",
];

/// What stands in front of an argument that a command reads.
const FRONTS: [&str; 24] = [
    "", "", "", "!MD5", "#", "# ", "/", "/lang ", "!", "!vote ", "-", "+", "weapon_", "models/",
    "sprites/", "maps/", "sound/", "\"", "'", "name \"", "model ", "@", "\\name\\", "*",
];

/// One argument: empty, a letter, a number, up to 600 bytes of anything. It has no zero.
pub fn odd_word(rng: &mut Rng) -> Vec<u8> {
    let mut word = Vec::new();
    match rng.below(9) {
        0 => {}
        1 => word.push(b'a' + rng.below(26) as u8),
        2 | 3 => word.extend(rng.pick(&NUMBERS).bytes()),
        // One letter of more than a byte, anywhere.
        4 | 5 => {
            word.resize(rng.below(72), b'a');
            word.extend(rng.pick(&LETTERS));
            word.resize(word.len() + rng.below(40), b'b');
        }
        6 => {
            for _ in 0..=rng.below(12) {
                word.extend(rng.pick(&PIECES));
            }
        }
        7 => {
            let len = rng.below(600);
            word = rng.bytes(len);
        }
        _ => {
            let (letter, times) = (rng.pick(&LETTERS), 1 + rng.below(150));
            word = letter.repeat(times);
        }
    }
    word.retain(|&b| b != 0);
    word
}

/// The rest of a line behind the name of a command.
pub fn odd_arguments(rng: &mut Rng) -> Vec<u8> {
    let mut line = Vec::new();
    let count = match rng.below(12) {
        0 => 0,
        1 => 100,
        n => n % 4 + 1,
    };
    for _ in 0..count {
        line.push(b' ');
        let quoted = rng.one_in(2);
        if quoted {
            line.push(b'"');
        }
        line.extend(rng.pick(&FRONTS).bytes());
        line.extend(if count == 100 {
            b"a".to_vec()
        } else {
            odd_word(rng)
        });
        if quoted {
            line.push(b'"');
        }
    }
    line
}

/// A few bytes changed, cut off, taken out or doubled.
pub fn spoil(rng: &mut Rng, data: &mut Vec<u8>, from: usize) {
    for _ in 0..=rng.below(3) {
        if data.len() <= from {
            return;
        }
        let at = from + rng.below(data.len() - from);
        match rng.below(8) {
            0 => data.truncate(at),
            1 => {
                let end = (at + rng.below(9)).min(data.len());
                data.drain(at..end);
            }
            2 => {
                let end = (at + rng.below(40)).min(data.len());
                let again = data[at..end].to_vec();
                data.splice(at..at, again);
            }
            3 => {
                let word = odd_word(rng);
                data.splice(at..at, word);
            }
            4 => {
                let edge = rng.whole().to_le_bytes();
                let end = (at + 4).min(data.len());
                data[at..end].copy_from_slice(&edge[..end - at]);
            }
            _ => data[at] = rng.next() as u8,
        }
    }
}

type Change = Box<dyn FnMut(&mut Vec<u8>)>;

/// The end of a loopback at the client that changes what goes over it: the messages inside a
/// packet, without the disguise they travel in, or the packet itself.
pub struct Twist {
    end: LoopbackEndpoint,
    /// Put behind the messages of the next packet of the client.
    pub more: Vec<u8>,
    /// Everything the client sent, when it is wanted.
    pub seen: Option<Vec<Vec<u8>>>,
    pub out_messages: Option<Change>,
    pub out_packet: Option<Change>,
    pub in_messages: Option<Change>,
    pub in_packet: Option<Change>,
    /// Packets of messages that went out and came in.
    pub counts: [u32; 2],
}

fn is_channel(data: &[u8]) -> bool {
    data.len() >= 8 && data[..4] != [0xff; 4]
}

/// `change` for the messages of the packet `data`.
fn inside(data: &mut Vec<u8>, change: impl FnOnce(&mut Vec<u8>)) {
    let key = i32::from(data[0]);
    let mut body = data.split_off(8);
    com_unmunge2(&mut body, key);
    change(&mut body);
    com_munge2(&mut body, key);
    data.extend(body);
}

impl Twist {
    pub fn new(end: LoopbackEndpoint) -> Self {
        Self {
            end,
            more: Vec::new(),
            seen: None,
            out_messages: None,
            out_packet: None,
            in_messages: None,
            in_packet: None,
            counts: [0; 2],
        }
    }

    pub fn id(&self) -> u32 {
        self.end.id()
    }
}

impl PacketTransport for Twist {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        let (from, mut data) = self.end.recv()?;
        if is_channel(&data) {
            self.counts[1] += 1;
            if let Some(change) = &mut self.in_messages {
                inside(&mut data, change);
            }
        }
        if let Some(change) = &mut self.in_packet {
            change(&mut data);
        }
        Some((from, data))
    }

    fn send(&mut self, to: PeerAddr, data: &[u8]) -> Result<(), TransportError> {
        let mut data = data.to_vec();
        if let Some(seen) = &mut self.seen {
            seen.push(data.clone());
        }
        if is_channel(&data) {
            self.counts[0] += 1;
            let more = std::mem::take(&mut self.more);
            inside(&mut data, |body| {
                body.extend(more);
                if let Some(change) = &mut self.out_messages {
                    change(body);
                }
            });
        }
        if let Some(change) = &mut self.out_packet {
            change(&mut data);
        }
        self.end.send(to, &data)
    }
}

/// One message made by `write`.
pub fn message(write: impl FnOnce(&mut MsgWriter)) -> Vec<u8> {
    let mut w = MsgWriter::new();
    write(&mut w);
    w.into_bytes()
}

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static PLACE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The places in the code that fell over or took long, each with one thing that did it.
#[derive(Default)]
pub struct Faults(BTreeMap<String, (u32, String)>);

impl Faults {
    /// Runs `what`. `false` when it fell over: what it worked on is not to be used again.
    pub fn watch(&mut self, tell: impl FnOnce() -> String, what: impl FnOnce()) -> bool {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if WATCHING.get() {
                    PLACE.set(info.to_string());
                } else {
                    before(info);
                }
            }));
        });
        let start = Instant::now();
        WATCHING.set(true);
        let end = catch_unwind(AssertUnwindSafe(what));
        WATCHING.set(false);
        let took = start.elapsed();
        if end.is_err() {
            let place = PLACE.take();
            // The place without the numbers of the case.
            let key = place.lines().next().unwrap_or_default().to_string();
            let entry = self.0.entry(key).or_insert_with(|| (0, String::new()));
            entry.0 += 1;
            if entry.1.is_empty() {
                entry.1 = format!("{place}\n    by {}", tell());
            }
        } else if took > TOO_LONG {
            let key = "takes too long".to_string();
            let entry = self.0.entry(key).or_insert_with(|| (0, String::new()));
            entry.0 += 1;
            if entry.1.is_empty() {
                entry.1 = format!("{took:?} by {}", tell());
            }
        }
        end.is_ok()
    }

    /// Ends the test when something is on the list.
    pub fn check(&self) {
        let mut text = String::new();
        for (place, (times, by)) in &self.0 {
            text.push_str(&format!("\n{times} x {place}\n  {by}\n"));
        }
        assert!(text.is_empty(), "{text}");
    }
}

/// Bytes as they can stand in a string of the source.
pub fn shown(bytes: &[u8]) -> String {
    let end = bytes.len().min(700);
    bytes[..end].escape_ascii().to_string()
}
