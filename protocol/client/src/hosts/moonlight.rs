//! The PCs and the pairing Moonlight keeps on this computer, taken over when the player asks for it.
//!
//! Moonlight stores both through Qt's `QSettings`: in the registry on Windows, in an INI file on
//! Linux and beside a portable copy, and in the preferences on a Mac. The readers here turn each
//! into the same [`MoonlightSettings`]; [`MoonlightSettings::import`] decides what Nightjar takes.
//! Nothing here touches the system or writes anywhere: the caller reads, and only after a click.
//!
//! The settings hold Moonlight's private key, so no type here prints its values.

use std::collections::BTreeMap;

use nightjar_policy::hosts::pairing::strip_bidi_controls;
use nightjar_policy::hosts::{DEFAULT_HTTP_PORT, EndpointSlot};

use super::HostEntry;
use crate::http::{ClientIdentity, der};

/// The registry key under `HKEY_CURRENT_USER`, with `\` between its parts.
pub const REGISTRY_KEY: &str = r"Software\Moonlight Game Streaming Project\Moonlight";
/// The preferences domain on a Mac.
pub const MAC_DOMAIN: &str = "com.moonlight-stream.Moonlight";
/// The settings file below the configuration folder on Linux.
pub const LINUX_FILE: &str = "Moonlight Game Streaming Project/Moonlight.conf";
/// The folder of [`LINUX_FILE`]'s Flatpak copy, below the home folder.
pub const FLATPAK_CONFIG: &str = ".var/app/com.moonlight_stream.Moonlight/config";

/// Larger settings are not read. Moonlight keeps every PC's app list in them, some 100 KB for a
/// PC with hundreds of games.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// PCs past this many are left out.
pub const MAX_HOSTS: usize = 64;
/// A longer value is dropped. Certificates and keys take a few KB.
pub const MAX_VALUE_BYTES: usize = 64 * 1024;
const MAX_NAME_CHARS: usize = 128;

/// The names of one PC's values, below `hosts/<n>/`, that [`MoonlightSettings::import`] reads.
pub const HOST_VALUES: [&str; 13] = [
    "hostname",
    "customname",
    "uuid",
    "mac",
    "srvcert",
    "localaddress",
    "localport",
    "remoteaddress",
    "remoteport",
    "manualaddress",
    "manualport",
    "ipv6address",
    "ipv6port",
];
/// The names of the values beside the PCs.
pub const OWN_VALUES: [&str; 2] = ["certificate", "key"];
/// The two copies of the PC list. Moonlight fills the first while it rewrites the second, so one
/// that is there is the whole list and the other may be cut off.
pub const HOST_LISTS: [&str; 2] = ["hostsbackup", "hosts"];

enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Number(i64),
}

/// Moonlight's settings by name, with `/` between the parts and lists counted from 1, as Qt does.
#[derive(Default)]
pub struct MoonlightSettings {
    values: BTreeMap<String, Value>,
}

impl std::fmt::Debug for MoonlightSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MoonlightSettings")
            .field("values", &self.values.len())
            .finish_non_exhaustive()
    }
}

/// What became of Moonlight's pairing key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyUse {
    /// Nightjar uses it from now on, so the PCs know this device.
    Taken,
    /// Nightjar has a paired PC of its own, or Moonlight has none: Nightjar's key stays.
    KeptOwn,
    /// It is damaged, belongs to another certificate, or is of a kind Nightjar can't use.
    Unusable,
}

/// What Nightjar takes from Moonlight.
#[derive(Debug)]
pub struct MoonlightImport {
    /// Moonlight's key and certificate under Nightjar's own unique ID; Some only for [`KeyUse::Taken`].
    pub identity: Option<ClientIdentity>,
    pub key: KeyUse,
    /// The PCs. They are paired only together with [`Self::identity`].
    pub hosts: Vec<HostEntry>,
}

impl MoonlightSettings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether this is Moonlight's at all: another program's file has neither a key nor a PC list.
    pub fn is_moonlight(&self) -> bool {
        self.values.contains_key("certificate")
            || HOST_LISTS
                .iter()
                .any(|list| self.values.contains_key(&format!("{list}/size")))
    }

    /// The PC list to read, and how many PCs it says it has.
    pub fn host_list(&self) -> Option<(&'static str, usize)> {
        HOST_LISTS.into_iter().find_map(|list| {
            let size = usize::try_from(self.number(&format!("{list}/size"))?).ok()?;
            (size > 0).then_some((list, size.min(MAX_HOSTS)))
        })
    }

    pub fn put_number(&mut self, name: &str, value: i64) {
        self.values
            .insert(name.to_ascii_lowercase(), Value::Number(value));
    }

    /// Takes in a string as Qt writes it: `@ByteArray(...)` holds one byte per character,
    /// `@String(...)` text with a NUL in it, and a leading `@` of plain text is doubled.
    pub fn put_text(&mut self, name: &str, text: &[u16]) {
        if text.len() > MAX_VALUE_BYTES {
            return;
        }
        let inside = |kind: &str| {
            let kind: Vec<u16> = kind.encode_utf16().collect();
            text.strip_prefix(kind.as_slice())?
                .strip_suffix(&[u16::from(b')')])
        };
        let at = u16::from(b'@');
        let value = if let Some(bytes) = inside("@ByteArray(") {
            match bytes.iter().map(|&c| u8::try_from(c)).collect() {
                Ok(bytes) => Value::Bytes(bytes),
                Err(_) => return,
            }
        } else if let Some(text) = inside("@String(") {
            Value::Text(String::from_utf16_lossy(text))
        } else if text.starts_with(&[at, at]) {
            Value::Text(String::from_utf16_lossy(&text[1..]))
        } else if text.first() == Some(&at) {
            // `@Invalid()` and the types Moonlight uses for its window only.
            return;
        } else {
            Value::Text(String::from_utf16_lossy(text))
        };
        self.values.insert(name.to_ascii_lowercase(), value);
    }

    fn put_bytes(&mut self, name: &str, bytes: Vec<u8>) {
        if bytes.len() > MAX_VALUE_BYTES {
            return;
        }
        // Text with a NUL in it is stored as data on a Mac.
        if bytes.starts_with(b"@String(")
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            let text: Vec<u16> = text.encode_utf16().collect();
            return self.put_text(name, &text);
        }
        self.values
            .insert(name.to_ascii_lowercase(), Value::Bytes(bytes));
    }

    /// Reads Qt's INI format: `Moonlight.conf` on Linux, `Moonlight.ini` beside a portable copy.
    /// A file that was cut off gives what can be read of it.
    pub fn from_ini(data: &[u8]) -> Self {
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let mut settings = Self::default();
        let mut section = String::new();
        let mut at = 0;
        while let Some((line, equals)) = ini_line(data, &mut at) {
            if let Some(name) = line.strip_prefix(b"[") {
                let end = name.iter().position(|&c| c == b']').unwrap_or(name.len());
                let name = ini_name(&name[..end]);
                section = if name.eq_ignore_ascii_case("general") {
                    String::new()
                } else {
                    format!("{name}/")
                };
            } else if let Some(equals) = equals
                && let Some(text) = ini_text(&line[equals + 1..])
            {
                let name = format!("{section}{}", ini_name(&line[..equals]));
                settings.put_text(&name, &text);
            }
        }
        settings
    }

    /// Reads the XML property list that `defaults export` writes on a Mac. Qt keeps the names flat
    /// in it, with `.` where they have `/` elsewhere, and byte arrays as data.
    pub fn from_plist(xml: &str) -> Self {
        let mut settings = Self::default();
        let Some((_, mut rest)) = xml.split_once("<dict>") else {
            return settings;
        };
        let mut name = None;
        // Lists and dictionaries inside belong to nothing read here.
        let mut depth = 0usize;
        while let Some((_, after)) = rest.split_once('<') {
            let Some((tag, after)) = after.split_once('>') else {
                break;
            };
            rest = after;
            match tag {
                "dict" | "array" => depth += 1,
                "/dict" | "/array" if depth == 0 => break,
                "/dict" | "/array" => {
                    depth -= 1;
                    name = None;
                }
                "key" | "string" | "data" | "integer" => {
                    let Some(end) = rest.find('<') else {
                        break;
                    };
                    let text = &rest[..end];
                    rest = &rest[end..];
                    if depth > 0 {
                        continue;
                    }
                    if tag == "key" {
                        name = Some(xml_text(text).replace('.', "/"));
                        continue;
                    }
                    let Some(name) = name.take() else {
                        continue;
                    };
                    match tag {
                        "string" => {
                            let text: Vec<u16> = xml_text(text).encode_utf16().collect();
                            settings.put_text(&name, &text);
                        }
                        "data" => {
                            if let Ok(bytes) = der::base64_decode(text) {
                                settings.put_bytes(&name, bytes);
                            }
                        }
                        _ => {
                            if let Ok(number) = text.trim().parse() {
                                settings.put_number(&name, number);
                            }
                        }
                    }
                }
                "true/" | "false/" if depth == 0 => {
                    if let Some(name) = name.take() {
                        settings.put_number(&name, i64::from(tag == "true/"));
                    }
                }
                _ => {}
            }
        }
        settings
    }

    fn number(&self, name: &str) -> Option<i64> {
        match self.values.get(name)? {
            Value::Number(number) => Some(*number),
            Value::Text(text) => text.trim().parse().ok(),
            Value::Bytes(_) => None,
        }
    }

    fn flag(&self, name: &str) -> bool {
        match self.values.get(name) {
            Some(Value::Number(number)) => *number != 0,
            Some(Value::Text(text)) => text == "true" || text == "1",
            _ => false,
        }
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name)? {
            Value::Text(text) => Some(text),
            Value::Bytes(bytes) => std::str::from_utf8(bytes).ok(),
            Value::Number(_) => None,
        }
    }

    /// Text to show, as short and plain as a name should be.
    fn name(&self, name: &str) -> String {
        let plain: String = strip_bidi_controls(self.text(name).unwrap_or_default())
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let short: String = plain.trim().chars().take(MAX_NAME_CHARS).collect();
        short.trim_end().to_owned()
    }

    fn slot(&self, host: &str, kind: &str) -> Option<EndpointSlot> {
        let address = self.text(&format!("{host}/{kind}address"))?.trim();
        if !usable_address(address) {
            return None;
        }
        let port = self
            .number(&format!("{host}/{kind}port"))
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0)
            .unwrap_or(DEFAULT_HTTP_PORT);
        EndpointSlot::new(address, port)
    }

    /// The PC at `host` (`hosts/1`). None without an ID or an address to reach it at.
    fn host(&self, host: &str) -> Option<HostEntry> {
        let id = self.text(&format!("{host}/uuid"))?;
        if id.is_empty()
            || id.chars().count() > MAX_NAME_CHARS
            || id.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        let mut entry = HostEntry {
            local_endpoint: self.slot(host, "local"),
            manual_endpoint: self.slot(host, "manual"),
            ipv6_endpoint: self.slot(host, "ipv6"),
            remote_endpoint: self.slot(host, "remote"),
            ..Default::default()
        };
        if !entry.has_android_slots() {
            return None;
        }
        entry.sync_shared_from_slots();
        entry.shared.unique_id = id.to_owned();
        entry.shared.name = self.name(&format!("{host}/hostname"));
        if self.flag(&format!("{host}/customname")) {
            let given = entry.shared.name.clone();
            entry.shared.set_alias(&given);
        }
        if let Some(Value::Bytes(mac)) = self.values.get(&format!("{host}/mac"))
            && mac.len() == 6
            && mac.iter().any(|&byte| byte != 0)
        {
            let mac: Vec<String> = mac.iter().map(|byte| format!("{byte:02X}")).collect();
            entry.shared.mac = Some(mac.join(":"));
        }
        let certificate = self
            .text(&format!("{host}/srvcert"))
            .and_then(|pem| der::pem_decode_certificate(pem).ok())
            .filter(|der| der::parse_certificate(der).is_ok());
        entry.set_server_certificate_der(certificate.as_deref());
        Some(entry)
    }

    fn hosts(&self) -> Vec<HostEntry> {
        let Some((list, size)) = self.host_list() else {
            return Vec::new();
        };
        let mut hosts: Vec<HostEntry> = Vec::new();
        for n in 1..=size {
            let Some(host) = self.host(&format!("{list}/{n}")) else {
                continue;
            };
            // Moonlight's own list keeps the last PC of an ID.
            hosts.retain(|known| known.shared.unique_id != host.shared.unique_id);
            hosts.push(host);
        }
        hosts
    }

    /// What Nightjar takes. `unique_id` is Nightjar's own, which stays: Moonlight's can be shorter
    /// than hosts allow. With `has_paired_pc` the key stays too, since that PC knows only it; then,
    /// and when Moonlight's key can't be used, the PCs come with their addresses and are paired once.
    pub fn import(&self, unique_id: &str, has_paired_pc: bool) -> MoonlightImport {
        let mut hosts = self.hosts();
        let paired = hosts
            .iter()
            .any(|host| host.shared.server_certificate.is_some());
        let (identity, key) = if has_paired_pc || !paired {
            (None, KeyUse::KeptOwn)
        } else {
            let pem = |name| self.text(name).unwrap_or_default();
            // The error may quote what it could not read, so it goes no further.
            match ClientIdentity::from_pem(unique_id, pem("certificate"), pem("key")) {
                Ok(identity) => (Some(identity), KeyUse::Taken),
                Err(_) => (None, KeyUse::Unusable),
            }
        };
        for host in &mut hosts {
            if identity.is_none() {
                host.shared.server_certificate = None;
            }
            // An unpaired PC is kept only as one added by hand.
            host.shared.manual |= host.shared.server_certificate.is_none();
        }
        MoonlightImport {
            identity,
            key,
            hosts,
        }
    }
}

/// An IP address, or a name as DNS has them.
fn usable_address(address: &str) -> bool {
    match address.parse::<std::net::IpAddr>() {
        Ok(ip) => !ip.is_unspecified() && !ip.is_multicast(),
        Err(_) => {
            !address.is_empty()
                && address.len() <= 253
                && address
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        }
    }
}

/// The next line that says something, from `at` on, and where its first `=` outside quotes is.
/// Quoted text may run over line ends; `;` starts a comment; a backslash takes the next character
/// with it.
fn ini_line<'a>(data: &'a [u8], at: &mut usize) -> Option<(&'a [u8], Option<usize>)> {
    loop {
        while data.get(*at).is_some_and(u8::is_ascii_whitespace) {
            *at += 1;
        }
        let start = *at;
        let first = *data.get(start)?;
        let comment = first == b';';
        let mut quoted = false;
        let mut equals = None;
        let mut i = start;
        while let Some(&c) = data.get(i) {
            match c {
                b'\n' | b'\r' if comment || !quoted => break,
                _ if comment => {}
                b'\\' => i += 1,
                b'"' => quoted = !quoted,
                b';' if !quoted => break,
                b'=' if !quoted && equals.is_none() => equals = Some(i - start),
                _ => {}
            }
            i += 1;
        }
        let end = i.min(data.len());
        *at = end;
        if !comment {
            return Some((&data[start..end], equals));
        }
    }
}

/// A section's or value's name. Qt writes `/` as a backslash. It also escapes characters none of
/// Moonlight's names have; those stay as they are.
fn ini_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name.trim_ascii()).replace('\\', "/")
}

/// A value without its quotes and escapes, in UTF-16 as Qt has it: `\x` escapes are its units.
/// None for a list, which Moonlight does not write.
fn ini_text(value: &[u8]) -> Option<Vec<u16>> {
    let value = value.trim_ascii();
    let mut out = Vec::with_capacity(value.len());
    let mut quoted = false;
    let mut i = 0;
    while let Some(&c) = value.get(i) {
        i += 1;
        match c {
            b'"' => quoted = !quoted,
            b',' if !quoted => return None,
            b'\\' => {
                let Some(&escaped) = value.get(i) else {
                    break;
                };
                i += 1;
                let (radix, from) = match escaped {
                    b'x' => (16, i),
                    b'0'..=b'7' => (8, i - 1),
                    _ => {
                        out.extend(match escaped {
                            b'a' => Some(0x07),
                            b'b' => Some(0x08),
                            b'f' => Some(0x0c),
                            b'n' => Some(0x0a),
                            b'r' => Some(0x0d),
                            b't' => Some(0x09),
                            b'v' => Some(0x0b),
                            b'"' | b'?' | b'\'' | b'\\' => Some(u16::from(escaped)),
                            _ => None,
                        });
                        continue;
                    }
                };
                let mut unit = 0u16;
                i = from;
                while let Some(digit) = value.get(i).and_then(|&c| (c as char).to_digit(radix)) {
                    unit = unit.wrapping_mul(radix as u16).wrapping_add(digit as u16);
                    i += 1;
                }
                if i > from {
                    out.push(unit);
                }
            }
            _ => {
                let from = i - 1;
                while value
                    .get(i)
                    .is_some_and(|c| !matches!(c, b'\\' | b'"' | b','))
                {
                    i += 1;
                }
                out.extend(String::from_utf8_lossy(&value[from..i]).encode_utf16());
            }
        }
    }
    Some(out)
}

/// XML text without its entities. An unknown one stays as it is.
fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let entity = after.split_once(';').and_then(|(name, after)| {
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let code = match code.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => code.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, after))
        });
        match entity {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
