//! `slist`, `pingservers` and `list` (hw.dll `0x101a59b0`, `0x101a4400`, `0x101a3690`): the
//! servers of the local network that answer a broadcast. Nothing is sent beyond it.

use cs_proto48::query::{
    A2sInfoReply, ServerQueryInfo, decode_a2s_info_reply, encode_a2s_info_request,
};
use std::net::UdpSocket;
use std::time::Instant;

/// The ten ports from 27015 are asked.
const PORTS: std::ops::Range<u16> = 27015..27025;
const MOST: usize = 16;

/// Whether a search `elapsed` seconds old no longer listens.
fn window_closed(elapsed: f32, window: f32) -> bool {
    window > 0.0 && elapsed >= window
}

#[derive(Debug, Default)]
pub struct LocalServers {
    list: Vec<ServerQueryInfo>,
    search: Option<(UdpSocket, Instant)>,
}

fn entry(number: usize, s: &ServerQueryInfo) -> Vec<String> {
    let kind = match s.server_type {
        b'd' => "Dedicated",
        b'p' => "Proxy",
        b'l' => "Listen",
        _ => "Unknown",
    };
    let os = match s.environment {
        b'w' => "Windows",
        b'l' => "Linux",
        _ => "macOS",
    };
    let access = if s.password_protected {
        "Private"
    } else {
        "Public"
    };
    let secure = if s.vac_secure { "Secure" } else { "Insecure" };
    vec![
        "------------------".to_string(),
        format!("{number} Name: {}", s.name),
        format!("Address: {}", s.addr),
        format!("Map: {}", s.map),
        format!("Description: {}", s.game),
        format!(
            "Players: {}/{}   Bots: {}",
            s.players, s.max_players, s.bots
        ),
        format!("{kind} - {os} - {access} - {secure}"),
    ]
}

impl LocalServers {
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// Asks the local network who is there; the answers come in [`poll`](Self::poll).
    pub fn ping(&mut self, now: Instant) -> std::io::Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_nonblocking(true)?;
        socket.set_broadcast(true)?;
        let request = encode_a2s_info_request(None);
        for port in PORTS {
            // A machine without a network has nobody to ask.
            let _ = socket.send_to(&request, ("255.255.255.255", port));
        }
        self.search_on(socket, now);
        Ok(())
    }

    /// Listens on `socket` for the answers to what was asked at `asked`.
    pub fn search_on(&mut self, socket: UdpSocket, asked: Instant) {
        self.search = Some((socket, asked));
    }

    /// The lines of the answers that came in; `window` is `cl_slist`, the seconds a search
    /// listens (0 or less: for good).
    pub fn poll(&mut self, now: Instant, window: f32) -> Vec<String> {
        let mut out = Vec::new();
        let Some((socket, asked)) = self.search.take() else {
            return out;
        };
        if window_closed(now.duration_since(asked).as_secs_f32(), window) {
            return out;
        }
        let mut buf = [0u8; 2048];
        // At most a full list of them a frame.
        for _ in 0..MOST {
            let Ok((len, from)) = socket.recv_from(&mut buf) else {
                break;
            };
            match decode_a2s_info_reply(&buf[..len], &from.to_string(), 0) {
                Ok(A2sInfoReply::Info(info)) => out.extend(self.add(info)),
                Ok(A2sInfoReply::Challenge(challenge)) => {
                    let _ = socket.send_to(&encode_a2s_info_request(Some(challenge)), from);
                }
                Err(_) => {}
            }
        }
        self.search = Some((socket, asked));
        out
    }

    /// A server that answered: listed once, and said.
    fn add(&mut self, info: ServerQueryInfo) -> Vec<String> {
        if self.list.len() >= MOST || self.list.iter().any(|s| s.addr == info.addr) {
            return Vec::new();
        }
        let lines = entry(self.list.len() + 1, &info);
        self.list.push(info);
        lines
    }

    /// What `list` prints.
    pub fn lines(&self) -> Vec<String> {
        if self.list.is_empty() {
            return vec![
                "No local servers in list.".to_string(),
                "Try 'slist' to search again.".to_string(),
            ];
        }
        self.list
            .iter()
            .enumerate()
            .flat_map(|(i, s)| entry(i + 1, s))
            .collect()
    }

    /// `connect <n>`: the address of the n-th server of the list.
    pub fn address(&self, typed: &str) -> Option<&str> {
        if typed.contains('.') {
            return None;
        }
        let number = usize::try_from(cs_cvar::parser::atoi(typed)).ok()?;
        let at = number.checked_sub(1)?;
        self.list.get(at).map(|s| s.addr.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::query::{cs16_server_query_info, encode_s2a_info_src};

    fn server(addr: &str) -> ServerQueryInfo {
        let mut sent = cs16_server_query_info("home", "de_dust2", 3, 16, 1);
        sent.server_type = b'd';
        sent.environment = b'l';
        let packet = encode_s2a_info_src(&sent);
        match decode_a2s_info_reply(&packet, addr, 0) {
            Ok(A2sInfoReply::Info(info)) => info,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_search_listens_for_cl_slist_seconds() {
        assert!(!window_closed(9.9, 10.0));
        assert!(window_closed(10.0, 10.0));
        assert!(!window_closed(1000.0, 0.0));
    }

    #[test]
    fn list_prints_the_servers_that_answered_and_connect_takes_their_numbers() {
        let mut servers = LocalServers::default();
        assert_eq!(
            servers.lines(),
            ["No local servers in list.", "Try 'slist' to search again."]
        );
        let said = servers.add(server("192.168.0.2:27015"));
        assert_eq!(
            said[..4],
            [
                "------------------",
                "1 Name: home",
                "Address: 192.168.0.2:27015",
                "Map: de_dust2",
            ]
        );
        assert_eq!(
            said[5..],
            [
                "Players: 3/16   Bots: 1",
                "Dedicated - Linux - Public - Insecure"
            ]
        );
        assert!(servers.add(server("192.168.0.2:27015")).is_empty());
        servers.add(server("192.168.0.3:27015"));
        assert_eq!(servers.lines().len(), 14);
        assert_eq!(servers.address("2"), Some("192.168.0.3:27015"));
        for not_a_number in ["0", "3", "-1", "10.0.0.1", "local"] {
            assert_eq!(servers.address(not_a_number), None, "{not_a_number}");
        }
        servers.clear();
        assert_eq!(servers.address("1"), None);
    }
}
