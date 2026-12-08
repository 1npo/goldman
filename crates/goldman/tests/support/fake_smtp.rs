//! A tiny SMTP server on localhost: it accepts a login and mail, and records every
//! line the client sent. It offers STARTTLS when given a TLS identity.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// Wraps an accepted connection in TLS.
pub type Upgrade = Box<dyn Fn(TcpStream) -> Option<Box<dyn Connection>> + Send>;

pub trait Connection: Read + Write {}
impl<T: Read + Write> Connection for T {}

pub struct FakeSmtp {
    pub port: u16,
    lines: Arc<Mutex<Vec<String>>>,
}

impl FakeSmtp {
    pub fn start() -> Self {
        Self::serve(None, true)
    }

    /// Refuses every login.
    pub fn refusing_login() -> Self {
        Self::serve(None, false)
    }

    #[cfg(unix)]
    pub fn with_starttls(upgrade: Upgrade) -> Self {
        Self::serve(Some(upgrade), true)
    }

    fn serve(upgrade: Option<Upgrade>, accept_login: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&lines);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                session(stream, upgrade.as_ref(), accept_login, &seen);
            }
        });
        Self { port, lines }
    }

    /// Every line received, message bodies included.
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    /// The first word of each command, in order (message bodies left out).
    pub fn commands(&self) -> Vec<String> {
        let mut in_data = false;
        let mut commands = Vec::new();
        for line in self.lines() {
            if in_data {
                in_data = line != ".";
                continue;
            }
            let command = line.split(' ').next().unwrap_or_default().to_owned();
            in_data = command == "DATA";
            commands.push(command);
        }
        commands
    }
}

fn session(
    stream: TcpStream,
    upgrade: Option<&Upgrade>,
    accept_login: bool,
    seen: &Mutex<Vec<String>>,
) {
    let mut plain = stream.try_clone().unwrap();
    if plain.write_all(b"220 localhost ready\r\n").is_err() {
        return;
    }
    let starttls = converse(stream, upgrade.is_some(), accept_login, seen);
    if let (true, Some(upgrade)) = (starttls, upgrade)
        && let Some(secured) = upgrade(plain)
    {
        converse(secured, false, accept_login, seen);
    }
}

/// Answers commands until the client quits or asks for TLS (then true).
fn converse(
    stream: impl Read + Write,
    offer_tls: bool,
    accept_login: bool,
    seen: &Mutex<Vec<String>>,
) -> bool {
    let mut reader = BufReader::new(stream);
    let mut in_data = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return false;
        }
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        seen.lock().unwrap().push(line.clone());
        let reply = if in_data {
            if line != "." {
                continue;
            }
            in_data = false;
            "250 queued"
        } else {
            match line.split(' ').next().unwrap_or_default() {
                "EHLO" if offer_tls => "250-localhost\r\n250-STARTTLS\r\n250 AUTH PLAIN",
                "EHLO" => "250-localhost\r\n250 AUTH PLAIN",
                "STARTTLS" => "220 go ahead",
                "AUTH" if accept_login => "235 welcome",
                "AUTH" => "535 bad credentials",
                "DATA" => {
                    in_data = true;
                    "354 end with ."
                }
                "QUIT" => "221 bye",
                _ => "250 ok",
            }
        };
        let stream = reader.get_mut();
        if stream
            .write_all(format!("{reply}\r\n").as_bytes())
            .and_then(|()| stream.flush())
            .is_err()
        {
            return false;
        }
        if reply == "220 go ahead" {
            return true;
        }
        if reply == "221 bye" {
            return false;
        }
    }
}
