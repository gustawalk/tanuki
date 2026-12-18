use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use rand::{Rng, rngs::OsRng, seq::SliceRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::collections::BTreeSet;
#[cfg(unix)]
use std::{
    io::{self, Read},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
}

macro_rules! entries {
    ($(($name:literal, $usage:literal, $description:literal)),+ $(,)?) => {
        &[$(Entry { name: $name, usage: $usage, description: $description }),+]
    };
}

pub const CATALOG: &[Entry] = entries![
    (
        "jp",
        "/jp <word|phrase|quiz|answer N>",
        "Look up Japanese or get a beginner quiz"
    ),
    (
        "fact",
        "/fact [topic]",
        "Find a short Wikipedia fact about a topic"
    ),
    ("help", "/help [command]", "Find a command or see its usage"),
    (
        "say",
        "/say [topic]",
        "Get a live fact about code, focus, breaks, or nature, or hear a joke"
    ),
    (
        "agents",
        "/agents",
        "Show tracked Codex and Claude Code sessions"
    ),
    (
        "cpf",
        "/cpf [--formatted | --raw]",
        "Generate a CPF sample for testing"
    ),
    (
        "cnpj",
        "/cnpj [--formatted | --raw]",
        "Generate a CNPJ sample for testing"
    ),
    (
        "cep",
        "/cep [UF] [--formatted | --raw] [--prefix digits]",
        "Find a random postal address by state, e.g. /cep PR"
    ),
    ("uuid", "/uuid", "Generate a version 4 UUID"),
    (
        "password",
        "/password [length]",
        "Generate a random password"
    ),
    ("hash", "/hash <sha256|sha512> <text>", "Hash text"),
    (
        "base64",
        "/base64 <encode|decode> <text>",
        "Convert UTF-8 text to or from Base64"
    ),
    (
        "timestamp",
        "/timestamp [Unix seconds or RFC3339]",
        "Convert a timestamp or show the current time"
    ),
    (
        "json",
        "/json [JSON]",
        "Format JSON or read it from the clipboard"
    ),
    (
        "color",
        "/color <#RGB|#RRGGBB|R G B>",
        "Convert between hex and RGB"
    ),
    ("lorem", "/lorem [count]", "Generate placeholder paragraphs"),
    ("timer", "/timer <10s|5m|1h|1d> [label]", "Start a timer"),
    (
        "remind",
        "/remind <10s|5m|1h|1d|RFC3339> <message>",
        "Schedule a reminder"
    ),
    (
        "note",
        "/note [text]",
        "Save a note or list notes and their numbers"
    ),
    (
        "note-remove",
        "/note-remove <number>",
        "Remove a saved note by number"
    ),
    (
        "pick",
        "/pick <option | option | …>",
        "Choose one of the supplied options"
    ),
    ("ip", "/ip", "List local network addresses"),
    (
        "sleep",
        "/sleep [on|off]",
        "Toggle or set the pet's sleep state"
    ),
];

pub const CEP_STATES: &[(&str, &str)] = &[
    ("AC", "Rio%20Branco"),
    ("AL", "Macei%C3%B3"),
    ("AP", "Macap%C3%A1"),
    ("AM", "Manaus"),
    ("BA", "Salvador"),
    ("CE", "Fortaleza"),
    ("DF", "Bras%C3%ADlia"),
    ("ES", "Vit%C3%B3ria"),
    ("GO", "Goi%C3%A2nia"),
    ("MA", "S%C3%A3o%20Lu%C3%ADs"),
    ("MT", "Cuiab%C3%A1"),
    ("MS", "Campo%20Grande"),
    ("MG", "Belo%20Horizonte"),
    ("PA", "Bel%C3%A9m"),
    ("PB", "Jo%C3%A3o%20Pessoa"),
    ("PR", "Curitiba"),
    ("PE", "Recife"),
    ("PI", "Teresina"),
    ("RJ", "Rio%20de%20Janeiro"),
    ("RN", "Natal"),
    ("RS", "Porto%20Alegre"),
    ("RO", "Porto%20Velho"),
    ("RR", "Boa%20Vista"),
    ("SC", "Florian%C3%B3polis"),
    ("SP", "S%C3%A3o%20Paulo"),
    ("SE", "Aracaju"),
    ("TO", "Palmas"),
];

pub enum Request {
    Japanese(String),
    Cep {
        state: Option<&'static str>,
        prefix: Option<String>,
    },
    Text(String),
    Agents,
    Say(Option<usize>),
    Fact(Option<String>),
    Json(Option<String>),
    Schedule {
        kind: ScheduleKind,
        deadline: i64,
        label: String,
    },
    Note(Option<String>),
    RemoveNote(u64),
    Sleep(Option<bool>),
    Custom(CustomCommand, Vec<String>),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    Timer,
    Reminder,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct CustomCommand {
    pub name: String,
    pub executable: String,
    pub args: Vec<String>,
    pub timeout_ms: u64,
    pub auto_copy: bool,
}

pub fn validate_custom(commands: &[CustomCommand]) -> Result<(), String> {
    if commands.len() > 100 {
        return Err("Register at most 100 custom commands".into());
    }
    let mut names = BTreeSet::new();
    for command in commands {
        let name = &command.name;
        if name.len() > 40
            || !name.starts_with(|c: char| c.is_ascii_lowercase())
            || !name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || CATALOG.iter().any(|entry| entry.name == name)
            || !names.insert(name)
        {
            return Err(format!(
                "Invalid, reserved, or duplicate command name: {name}"
            ));
        }
        if command.executable.trim().is_empty()
            || command.executable.len() > 4096
            || command.executable.contains('\0')
            || command.args.len() > 100
            || command
                .args
                .iter()
                .any(|arg| arg.len() > 8192 || arg.contains('\0'))
            || !(50..=60_000).contains(&command.timeout_ms)
        {
            return Err(format!(
                "Invalid executable, argument array, or timeout for /{name}"
            ));
        }
    }
    Ok(())
}

fn split(input: &str) -> (&str, &str) {
    let boundary = input.find(char::is_whitespace).unwrap_or(input.len());
    (&input[..boundary], input[boundary..].trim_start())
}

fn command_parts(input: &str) -> Option<(&str, &str)> {
    input.trim().strip_prefix('/').map(split)
}

pub fn recognizes(input: &str, custom: &[CustomCommand]) -> bool {
    command_parts(input).is_some_and(|(name, _)| {
        CATALOG.iter().any(|entry| entry.name == name)
            || custom.iter().any(|command| command.name == name)
    })
}

pub fn evaluate(
    input: &str,
    custom: &[CustomCommand],
    now: DateTime<Utc>,
) -> Result<Request, String> {
    let input = input.trim();
    if input.len() > 65_536 || input.contains('\0') {
        return Err("Command input is invalid or exceeds 64 KiB".into());
    }
    let (name, tail) = command_parts(input).ok_or("Start a command with /")?;
    let no_args = || {
        if tail.is_empty() {
            Ok(())
        } else {
            Err(format!("/{name} takes no arguments"))
        }
    };
    let output = match name {
        "jp" => {
            if tail.is_empty() {
                return Err("Usage: /jp <word or phrase> | /jp quiz".into());
            }
            return Ok(Request::Japanese(tail.to_owned()));
        }
        "say" => {
            let topic = if tail.is_empty() {
                None
            } else {
                Some(
                    SAY_TOPICS
                        .iter()
                        .position(|name| name.eq_ignore_ascii_case(tail))
                        .ok_or("Choose a topic: code, focus, breaks, nature, or jokes")?,
                )
            };
            return Ok(Request::Say(topic));
        }
        "help" => {
            let requested = tail.trim_start_matches('/');
            let mut entries: Vec<_> = CATALOG
                .iter()
                .filter(|entry| requested.is_empty() || requested == entry.name)
                .map(|entry| format!("{}  ·  {}", entry.usage, entry.description))
                .collect();
            entries.extend(
                custom
                    .iter()
                    .filter(|cmd| requested.is_empty() || requested == cmd.name)
                    .map(|cmd| format!("/{} [arguments]  ·  Run {}", cmd.name, cmd.executable)),
            );
            if entries.is_empty() {
                return Err(format!("Unknown command /{requested}"));
            }
            if requested.is_empty() {
                format!("Available commands\n{}", entries.join("\n"))
            } else {
                entries.join("\n")
            }
        }
        "fact" => return Ok(Request::Fact((!tail.is_empty()).then(|| tail.to_owned()))),
        "agents" => {
            no_args()?;
            return Ok(Request::Agents);
        }
        "cpf" | "cnpj" | "cep" => return sample_document(name, tail, &mut OsRng),
        "uuid" => {
            no_args()?;
            uuid::Uuid::new_v4().to_string()
        }
        "password" => {
            let length = number(tail, 24, 4, 256)?;
            let alphabet =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*_-+=?";
            (0..length)
                .map(|_| alphabet[OsRng.gen_range(0..alphabet.len())] as char)
                .collect()
        }
        "hash" => {
            let (algorithm, text) = split(tail);
            match algorithm {
                "sha256" => format!("{:x}", Sha256::digest(text)),
                "sha512" => format!("{:x}", Sha512::digest(text)),
                _ => return Err("Usage: /hash <sha256|sha512> <text>".into()),
            }
        }
        "base64" => {
            let (operation, text) = split(tail);
            match operation {
                "encode" => STANDARD.encode(text),
                "decode" => String::from_utf8(STANDARD.decode(text).map_err(|_| "Invalid Base64")?)
                    .map_err(|_| "Decoded data is not UTF-8")?,
                _ => return Err("Usage: /base64 <encode|decode> <text>".into()),
            }
        }
        "timestamp" => {
            let value = if tail.is_empty() {
                now
            } else if let Ok(seconds) = tail.parse() {
                DateTime::from_timestamp(seconds, 0).ok_or("Timestamp is out of range")?
            } else {
                parse_date(tail)?
            };
            format!("{}\n{}", value.to_rfc3339(), value.timestamp())
        }
        "json" => return Ok(Request::Json((!tail.is_empty()).then(|| tail.to_owned()))),
        "color" => color(tail)?,
        "lorem" => {
            const PARAGRAPH: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.";
            vec![PARAGRAPH; number(tail, 1, 1, 20)?].join("\n\n")
        }
        "timer" | "remind" => {
            let (when, label) = split(tail);
            let kind = if name == "timer" {
                ScheduleKind::Timer
            } else {
                ScheduleKind::Reminder
            };
            let deadline = match parse_duration(when) {
                Some(seconds) => now
                    .timestamp()
                    .checked_add(seconds)
                    .ok_or("Deadline is out of range")?,
                None if name == "remind" => parse_date(when)?.timestamp(),
                None => return Err("Supply a positive duration such as 10s, 5m, 1h, or 1d".into()),
            };
            if deadline <= now.timestamp()
                || label.len() > 1024
                || (name == "remind" && label.is_empty())
            {
                return Err(
                    "Supply a future deadline and a short label. Reminders require a message."
                        .into(),
                );
            }
            let label = if label.is_empty() {
                "Timer".into()
            } else {
                label.into()
            };
            return Ok(Request::Schedule {
                kind,
                deadline,
                label,
            });
        }
        "note" => return Ok(Request::Note((!tail.is_empty()).then(|| tail.to_owned()))),
        "note-remove" => {
            let id = tail
                .strip_prefix('#')
                .unwrap_or(tail)
                .parse::<u64>()
                .ok()
                .filter(|id| *id > 0)
                .ok_or("Use /note-remove <number>. Run /note to see your notes.")?;
            return Ok(Request::RemoveNote(id));
        }
        "pick" => {
            let choices: Vec<_> = tail
                .split('|')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .collect();
            if choices.len() < 2 {
                return Err("Supply at least two options separated by |".into());
            }
            choices.choose(&mut OsRng).unwrap().to_string()
        }
        "ip" => {
            no_args()?;
            local_ips()?
        }
        "sleep" => {
            return Ok(Request::Sleep(match tail {
                "" => None,
                "on" => Some(true),
                "off" => Some(false),
                _ => return Err("Usage: /sleep [on|off]".into()),
            }));
        }
        _ => {
            let command = custom
                .iter()
                .find(|command| command.name == name)
                .ok_or_else(|| format!("Unknown command /{name}"))?;
            let args = shell_words::split(tail).map_err(|err| err.to_string())?;
            return Ok(Request::Custom(command.clone(), args));
        }
    };
    Ok(Request::Text(output))
}

fn number(input: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
    if input.is_empty() {
        return Ok(default);
    }
    input
        .parse::<usize>()
        .ok()
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| format!("Enter a number from {min} to {max}"))
}

fn sample_document(name: &str, args: &str, rng: &mut impl Rng) -> Result<Request, String> {
    let mut args = args.split_whitespace();
    let mut prefix = None;
    let mut format_seen = false;
    let mut state = None;
    while let Some(flag) = args.next() {
        match flag {
            "--raw" | "--formatted" if !format_seen => format_seen = true,
            "--prefix" if name == "cep" && prefix.is_none() => {
                prefix = Some(
                    args.next()
                        .filter(|value| {
                            (1..=7).contains(&value.len())
                                && value.bytes().all(|byte| byte.is_ascii_digit())
                        })
                        .ok_or(
                            "Use --prefix with 1 to 7 digits, for example /cep --prefix 01310.",
                        )?,
                );
            }
            value if name == "cep" && !value.starts_with('-') && state.is_none() => {
                state = CEP_STATES
                    .iter()
                    .map(|(uf, _)| *uf)
                    .find(|uf| uf.eq_ignore_ascii_case(value));
                if state.is_none() {
                    return Err(format!(
                        "Unknown Brazilian state {value}. Use a two-letter abbreviation, for example /cep PR."
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "Unexpected option {flag}. Run /help {name} for valid options."
                ));
            }
        }
    }
    if name != "cep" {
        return Ok(Request::Text(sample_id(name == "cnpj", rng)));
    }
    // Keep the existing prefix-only mode for synthetic test data.
    if let (None, Some(prefix)) = (state, prefix) {
        let mut cep = prefix.to_owned();
        while cep.len() < 8 {
            cep.push(char::from(b'0' + rng.gen_range(0..10)));
        }
        return Ok(Request::Text(cep));
    }
    Ok(Request::Cep {
        state,
        prefix: prefix.map(str::to_owned),
    })
}

fn sample_id(cnpj: bool, rng: &mut impl Rng) -> String {
    let size = if cnpj { 12 } else { 9 };
    let mut digits: Vec<u32> = (0..size).map(|_| rng.gen_range(0..10)).collect();
    if digits.iter().all(|digit| *digit == digits[0]) {
        digits[0] = (digits[0] + 1) % 10;
    }
    for _ in 0..2 {
        let sum: u32 = digits
            .iter()
            .rev()
            .enumerate()
            .map(|(index, digit)| digit * (if cnpj { index % 8 } else { index } as u32 + 2))
            .sum();
        digits.push(match sum % 11 {
            0 | 1 => 0,
            remainder => 11 - remainder,
        });
    }
    digits
        .into_iter()
        .map(|digit| char::from_digit(digit, 10).unwrap())
        .collect()
}

fn parse_date(input: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(input)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| "Enter a valid RFC3339 date, such as 2027-01-01T09:00:00-03:00".into())
}

fn parse_duration(input: &str) -> Option<i64> {
    let (value, unit) = input.as_bytes().split_last()?;
    let factor = match value {
        b's' => 1,
        b'm' => 60,
        b'h' => 3600,
        b'd' => 86400,
        _ => return None,
    };
    let seconds = std::str::from_utf8(unit)
        .ok()?
        .parse::<i64>()
        .ok()?
        .checked_mul(factor)?;
    (1..=365 * 86_400).contains(&seconds).then_some(seconds)
}

pub const SAY_TOPICS: [&str; 5] = ["code", "focus", "breaks", "nature", "jokes"];

#[derive(Default)]
pub struct SayRotation {
    remaining: Vec<usize>,
    last_topic: Option<usize>,
}

impl SayRotation {
    pub fn next(&mut self, topic: Option<usize>) -> &'static str {
        let index = topic.unwrap_or_else(|| {
            if self.remaining.is_empty() {
                self.remaining.extend(0..SAY_TOPICS.len());
                self.remaining.shuffle(&mut OsRng);
            }
            let last = self.remaining.len() - 1;
            if last > 0 && self.last_topic == Some(self.remaining[last]) {
                self.remaining.swap(last, 0);
            }
            self.remaining.pop().unwrap()
        });
        self.last_topic = Some(index);
        SAY_TOPICS[index]
    }
}

pub fn format_json(input: &str) -> Result<String, String> {
    if input.len() > 256 * 1024 {
        return Err("JSON input exceeds 256 KiB".into());
    }
    let value: serde_json::Value = serde_json::from_str(input).map_err(|err| err.to_string())?;
    serde_json::to_string_pretty(&value).map_err(|err| err.to_string())
}

fn color(input: &str) -> Result<String, String> {
    let invalid = "Enter #RGB, #RRGGBB, or three decimal values from 0 to 255";
    let values: Vec<u8> = if let Some(hex) = input.strip_prefix('#') {
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid.into());
        }
        match hex.len() {
            3 => hex
                .bytes()
                .map(|byte| (byte as char).to_digit(16).unwrap() as u8 * 17)
                .collect(),
            6 => (0..6)
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect(),
            _ => return Err(invalid.into()),
        }
    } else {
        input
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|part| !part.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| invalid)?
    };
    let [r, g, b] = values.as_slice() else {
        return Err(invalid.into());
    };
    Ok(format!("#{r:02X}{g:02X}{b:02X}\nrgb({r}, {g}, {b})"))
}

#[cfg(unix)]
fn local_ips() -> Result<String, String> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let mut head = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let mut addresses = BTreeSet::new();
    let mut cursor = head;
    unsafe {
        while let Some(interface) = cursor.as_ref() {
            cursor = interface.ifa_next;
            if interface.ifa_flags & libc::IFF_UP as u32 == 0 {
                continue;
            }
            let Some(address) = interface.ifa_addr.as_ref() else {
                continue;
            };
            let ip = match i32::from(address.sa_family) {
                libc::AF_INET => IpAddr::V4(Ipv4Addr::from(
                    (*(interface.ifa_addr.cast::<libc::sockaddr_in>()))
                        .sin_addr
                        .s_addr
                        .to_ne_bytes(),
                )),
                libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from(
                    (*(interface.ifa_addr.cast::<libc::sockaddr_in6>()))
                        .sin6_addr
                        .s6_addr,
                )),
                _ => continue,
            };
            let name = std::ffi::CStr::from_ptr(interface.ifa_name).to_string_lossy();
            addresses.insert(format!("{name}  {ip}"));
        }
        libc::freeifaddrs(head);
    }
    if addresses.is_empty() {
        return Ok("No local IP addresses".into());
    }
    Ok(addresses.into_iter().collect::<Vec<_>>().join("\n"))
}

const MAX_OUTPUT: usize = 64 * 1024;

#[cfg(unix)]
pub fn run_custom(command: &CustomCommand, args: &[String]) -> Result<String, String> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    validate_custom(std::slice::from_ref(command))?;
    // AppImage launchers point LD_LIBRARY_PATH at bundled libraries. Passing
    // that through makes system tools such as curl load incompatible copies
    // (for example an older libnghttp2), so let child processes use the host
    // libraries they were built against.
    let mut child = Command::new(&command.executable)
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_AUDIT")
        .args(&command.args)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|err| format!("Could not run {}: {err}", command.executable))?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let result = (|| {
        for fd in [stdout.as_raw_fd(), stderr.as_raw_fd()] {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags == -1
                || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
            {
                return Err(io::Error::last_os_error().to_string());
            }
        }
        let deadline = Instant::now() + Duration::from_millis(command.timeout_ms);
        let mut out = Vec::new();
        let mut err = Vec::new();
        loop {
            drain(&mut stdout, &mut out, MAX_OUTPUT - err.len())?;
            drain(&mut stderr, &mut err, MAX_OUTPUT - out.len())?;
            if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
                // Close the gap between the first reads and the process exiting.
                drain(&mut stdout, &mut out, MAX_OUTPUT - err.len())?;
                drain(&mut stderr, &mut err, MAX_OUTPUT - out.len())?;
                let output = String::from_utf8_lossy(&out);
                let diagnostics = String::from_utf8_lossy(&err);
                let text = match (out.is_empty(), err.is_empty()) {
                    (_, true) => output.into_owned(),
                    (true, false) => diagnostics.into_owned(),
                    (false, false) => format!("{output}\n{diagnostics}"),
                };
                return if status.success() {
                    Ok(text)
                } else {
                    Err(format!("{status}\n{text}"))
                };
            }
            if Instant::now() >= deadline {
                return Err(format!("/{} timed out", command.name));
            }
            thread::sleep(Duration::from_millis(5));
        }
    })();
    if result.is_err() && matches!(child.try_wait(), Ok(None) | Err(_)) {
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
    }
    result
}

#[cfg(unix)]
fn drain(pipe: &mut impl Read, bytes: &mut Vec<u8>, limit: usize) -> Result<(), String> {
    let mut buffer = [0; 4096];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) if bytes.len() + count <= limit => bytes.extend_from_slice(&buffer[..count]),
            Ok(_) => return Err("Command output exceeded 64 KiB".into()),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::run_custom;
#[cfg(windows)]
use windows::local_ips;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn say_uses_every_topic_before_repeating() {
        let mut rotation = SayRotation::default();
        let mut previous = None;
        for _ in 0..4 {
            let mut heard = BTreeSet::new();
            for _ in 0..SAY_TOPICS.len() {
                let _ = rotation.next(None);
                assert_ne!(rotation.last_topic, previous);
                let topic = rotation.last_topic.unwrap();
                assert!(heard.insert(topic));
                previous = Some(topic);
            }
        }
        assert_eq!(rotation.next(Some(0)), "code");
        assert_ne!(rotation.next(None), "code");
        assert_eq!(rotation.next(Some(4)), "jokes");
    }

    #[test]
    fn catalog_has_working_examples() {
        for input in [
            "/help",
            "/agents",
            "/cpf",
            "/cnpj",
            "/uuid",
            "/password 30",
            "/hash sha256 abc",
            "/base64 decode YQ==",
            "/timestamp 0",
            "/json {\"a\":1}",
            "/color #abc",
            "/lorem 2",
            "/timer 2s",
            "/remind 2s Message",
            "/note Example",
            "/pick one | two",
            "/ip",
            "/sleep off",
        ] {
            assert!(evaluate(input, &[], Utc::now()).is_ok(), "{input}");
        }
        assert_eq!(sample_id(false, &mut OsRng).len(), 11);
        assert_eq!(sample_id(true, &mut OsRng).len(), 14);
    }

    #[cfg(unix)]
    #[test]
    fn custom_preserves_arguments_and_recovers_from_timeout() {
        let mut command = CustomCommand {
            name: "example".into(),
            executable: "/usr/bin/printf".into(),
            args: vec!["%s".into()],
            timeout_ms: 1000,
            auto_copy: false,
        };
        let Request::Custom(_, args) =
            evaluate("/example 'a b; c'", &[command.clone()], Utc::now()).unwrap()
        else {
            panic!("expected custom command");
        };
        assert_eq!(run_custom(&command, &args).unwrap(), "a b; c");
        command.executable = "/usr/bin/sleep".into();
        command.args = vec!["10".into()];
        command.timeout_ms = 50;
        assert!(run_custom(&command, &[]).unwrap_err().contains("timed out"));
        command.executable = "/no/such/program".into();
        assert!(
            run_custom(&command, &[])
                .unwrap_err()
                .contains("Could not run")
        );
    }
}
