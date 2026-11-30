//! The RTSP client side of RAOP: blocking requests on one TCP connection.
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Response {
    headers: Vec<(String, String)>,
}
impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// What a receiver can make us read: the status line and headers, and the body.
const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_HEADER_LINES: usize = 64;
const MAX_BODY: u64 = 64 * 1024;

/// Reads one line of the header block, within what is left of its budget.
fn read_header_line(
    reader: &mut impl BufRead,
    line: &mut String,
    budget: &mut usize,
) -> Result<(), String> {
    line.clear();
    let size = (&mut *reader)
        .take(*budget as u64)
        .read_line(line)
        .map_err(|e| e.to_string())?;
    *budget -= size;
    match (size, line.ends_with('\n')) {
        (0, _) => Err("connection closed".into()),
        (_, false) => Err("header block too large or cut short".into()),
        _ => Ok(()),
    }
}

/// Reads a response and its status. The body is read and dropped.
fn read_response(reader: &mut impl BufRead) -> Result<(u16, Response), String> {
    let (mut line, mut budget) = (String::new(), MAX_HEADER_BYTES);
    read_header_line(reader, &mut line, &mut budget)?;
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok());
    let status: u16 = status.ok_or_else(|| format!("bad status line: {}", line.trim()))?;
    let mut headers = Vec::new();
    loop {
        read_header_line(reader, &mut line, &mut budget)?;
        let Some((key, value)) = line.trim_end().split_once(':') else {
            break;
        };
        if headers.len() == MAX_HEADER_LINES {
            return Err("too many headers".into());
        }
        headers.push((key.trim().to_owned(), value.trim().to_owned()));
    }
    let response = Response { headers };
    if let Some(length) = response.header("Content-Length") {
        let length: u64 = length.parse().map_err(|_| "bad Content-Length")?;
        if length > MAX_BODY {
            return Err(format!("Content-Length {length} is too large"));
        }
        let read = io::copy(&mut reader.take(length), &mut io::sink());
        if read.map_err(|e| e.to_string())? != length {
            return Err("connection closed".into());
        }
    }
    Ok((status, response))
}

/// The connection, whose reads must end before `end`: a reply that trickles in
/// does not last forever.
struct Deadline {
    tcp: TcpStream,
    end: Instant,
}
impl Read for Deadline {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.tcp.set_read_timeout(Some(left))?;
        self.tcp.read(buffer)
    }
}

/// The ports of a SETUP reply's `Transport` header.
#[derive(Debug, PartialEq)]
pub struct Ports {
    pub server: u16,
    pub control: u16,
}
pub fn parse_transport(transport: &str) -> Result<Ports, String> {
    let port = |name: &str| {
        transport
            .split(';')
            .find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='))
            .and_then(|value| value.parse().ok())
    };
    // A missing `timing_port` is fine: the receiver sends timing requests itself.
    Ok(Ports {
        server: port("server_port").ok_or("no server_port in Transport")?,
        control: port("control_port").ok_or("no control_port in Transport")?,
    })
}

/// -144 dB (mute) at 0, up to 0 dB at 1.
pub fn volume_db(volume: f32) -> f32 {
    if volume <= 0.0 {
        -144.0
    } else {
        -30.0 * (1.0 - volume.min(1.0))
    }
}

/// HomePods answer 403 to a User-Agent that does not look like an AirPlay
/// sender ("Tape" and "Tape/1.0" fail; "AirPlay/…" and "iTunes/…" pass).
const USER_AGENT: &str = "AirPlay/320.20";

pub struct Rtsp {
    stream: BufReader<Deadline>,
    /// How long a request may take, whole reply included.
    timeout: Duration,
    uri: String,
    cseq: u32,
    session: Option<String>,
    client_instance: String,
    dacp_id: String,
    active_remote: u32,
}
impl Rtsp {
    pub fn connect(address: SocketAddr) -> Result<Self, String> {
        let timeout = Duration::from_secs(1);
        let tcp = TcpStream::connect_timeout(&address, timeout).map_err(|e| e.to_string())?;
        tcp.set_nodelay(true).ok();
        let local = tcp.local_addr().map_err(|e| e.to_string())?.ip();
        let mut rtsp = Self {
            stream: BufReader::new(Deadline {
                tcp,
                end: Instant::now(),
            }),
            timeout,
            uri: format!("rtsp://{local}/{}", rand::random::<u32>()),
            cseq: 0,
            session: None,
            client_instance: format!("{:016X}", rand::random::<u64>()),
            dacp_id: format!("{:016X}", rand::random::<u64>()),
            active_remote: rand::random(),
        };
        rtsp.set_timeout(timeout)?;
        Ok(rtsp)
    }
    pub fn set_timeout(&mut self, timeout: Duration) -> Result<(), String> {
        self.timeout = timeout;
        let tcp = &self.stream.get_ref().tcp;
        tcp.set_write_timeout(Some(timeout))
            .map_err(|e| e.to_string())
    }
    pub fn local_ip(&self) -> Result<IpAddr, String> {
        let local = self.stream.get_ref().tcp.local_addr();
        local.map(|a| a.ip()).map_err(|e| e.to_string())
    }
    /// Sends a request on the session's URI. Anything but 2xx is an error.
    pub fn request(
        &mut self,
        method: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Result<Response, String> {
        let uri = self.uri.clone();
        let (status, response) = self.send(method, &uri, headers, body)?;
        if !(200..300).contains(&status) {
            return Err(format!("{method}: RTSP status {status}"));
        }
        Ok(response)
    }
    /// Keeps the session alive: a HomePod ends one that has had no request
    /// for 30 s. Any answer will do, 4xx included (a receiver that does not
    /// know `/feedback` still answers), except 454: the receiver forgot our
    /// session.
    pub fn feedback(&mut self) -> Result<(), String> {
        match self.send("POST", "/feedback", &[], "")?.0 {
            454 => Err("feedback: session not found".into()),
            _ => Ok(()),
        }
    }
    fn send(
        &mut self,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Result<(u16, Response), String> {
        self.cseq += 1;
        self.stream.get_mut().end = Instant::now() + self.timeout;
        let mut text = format!(
            "{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: {USER_AGENT}\r\nClient-Instance: {}\r\nDACP-ID: {}\r\nActive-Remote: {}\r\n",
            self.cseq, self.client_instance, self.dacp_id, self.active_remote
        );
        if let Some(session) = &self.session {
            text += &format!("Session: {session}\r\n");
        }
        for (key, value) in headers {
            text += &format!("{key}: {value}\r\n");
        }
        if !body.is_empty() {
            text += &format!("Content-Length: {}\r\n", body.len());
        }
        text += "\r\n";
        text += body;
        let result = self
            .stream
            .get_mut()
            .tcp
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())
            .and_then(|()| read_response(&mut self.stream));
        let (status, response) = result.map_err(|e| format!("{method}: {e}"))?;
        if method == "SETUP" {
            let session = response.header("Session");
            self.session = session.map(|s| s.split(';').next().unwrap_or(s).trim().to_owned());
        }
        Ok((status, response))
    }
    pub fn set_volume(&mut self, volume: f32) -> Result<(), String> {
        let body = format!("volume: {:.2}\r\n", volume_db(volume));
        let headers = [("Content-Type", "text/parameters")];
        self.request("SET_PARAMETER", &headers, &body).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<(u16, Response), String> {
        read_response(&mut text.as_bytes())
    }

    #[test]
    fn responses_have_headers_and_skip_the_body() {
        let response = parse(
            "RTSP/1.0 200 OK\r\nCSeq: 3\r\nsession: 12;timeout=60\r\nContent-Length: 4\r\n\r\nabcd",
        )
        .unwrap()
        .1;
        assert_eq!(response.header("Session"), Some("12;timeout=60"));
    }

    #[test]
    fn what_a_receiver_makes_us_read_is_bounded() {
        let big = parse("RTSP/1.0 200 OK\r\nContent-Length: 65537\r\n\r\n");
        assert!(big.is_err(), "body too large");
        assert!(parse("RTSP/1.0 200 OK\r\nContent-Length: x\r\n\r\n").is_err());
        let many = "A: b\r\n".repeat(MAX_HEADER_LINES + 1);
        assert!(parse(&format!("RTSP/1.0 200 OK\r\n{many}\r\n")).is_err());
        let long = format!(
            "RTSP/1.0 200 OK\r\nA: {}\r\n\r\n",
            "b".repeat(MAX_HEADER_BYTES)
        );
        assert!(parse(&long).is_err(), "header block too large");
    }

    #[test]
    fn the_status_is_read_and_bad_responses_are_errors() {
        let failure = parse("RTSP/1.0 453 Not Enough Bandwidth\r\n\r\n");
        assert_eq!(failure.unwrap().0, 453);
        assert!(parse("garbage\r\n\r\n").is_err());
        assert!(
            parse("RTSP/1.0 200 OK\r\nCSeq: 1\r\n").is_err(),
            "cut short"
        );
    }

    #[test]
    fn transport_gives_the_ports_and_tolerates_no_timing_port() {
        let transport = "RTP/AVP/UDP;unicast;mode=record;server_port=6000;control_port=6001";
        assert_eq!(
            parse_transport(transport),
            Ok(Ports {
                server: 6000,
                control: 6001
            })
        );
        assert!(parse_transport("RTP/AVP/UDP;control_port=6001").is_err());
    }

    #[test]
    fn volume_maps_to_decibels() {
        assert_eq!(volume_db(0.0), -144.0);
        assert_eq!(volume_db(1.0), 0.0);
        assert_eq!(volume_db(2.0), 0.0);
        assert!((volume_db(0.3) + 21.0).abs() < 1e-4);
    }
}
