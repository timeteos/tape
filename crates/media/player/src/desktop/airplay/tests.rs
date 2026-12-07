//! A player playing to a fake receiver on 127.0.0.1.
use super::{
    LATENCY,
    packet::{FRAMES, decode_alac_raw},
};
use crate::desktop::{OutputSelection, Speaker, SpeakerId};
use crate::{DesktopPlayer, Item, Player, PlayerEvent, Window};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tape_core::ops::{DeviceId, OpId, TrackId};

type Log<T> = Arc<Mutex<Vec<T>>>;

/// How a receiver misbehaves.
#[derive(Default)]
struct Flags {
    /// Answers FLUSH with a 500.
    fail_flush: AtomicBool,
    /// Reads requests and never answers.
    stall: AtomicBool,
    /// Answers `POST /feedback` with a 454.
    forget_session: AtomicBool,
}

/// An AirPlay receiver: RTSP over TCP, audio and control over UDP.
struct FakeReceiver {
    address: SocketAddr,
    /// Method and body of each RTSP request but the keep-alives.
    requests: Log<(String, String)>,
    /// `POST /feedback` requests.
    feedbacks: Arc<AtomicUsize>,
    packets: Log<Vec<u8>>,
    /// When each audio packet arrived.
    arrivals: Log<Instant>,
    syncs: Log<Vec<u8>>,
    /// The `Transport` header of the SETUP request.
    transport: Arc<Mutex<String>>,
    flags: Arc<Flags>,
    /// The current RTSP connection, to hang up on it.
    connection: Arc<Mutex<Option<TcpStream>>>,
    /// Hangs up on each new connection.
    refuse: Arc<AtomicBool>,
    /// RTSP connections accepted, refused or not.
    attempts: Arc<AtomicUsize>,
}
impl FakeReceiver {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let audio = UdpSocket::bind("127.0.0.1:0").unwrap();
        let control = UdpSocket::bind("127.0.0.1:0").unwrap();
        let receiver = Self {
            address: listener.local_addr().unwrap(),
            requests: Log::default(),
            feedbacks: Arc::default(),
            packets: Log::default(),
            arrivals: Log::default(),
            syncs: Log::default(),
            transport: Arc::default(),
            flags: Arc::default(),
            connection: Arc::default(),
            refuse: Arc::default(),
            attempts: Arc::default(),
        };
        let reply_ports = format!(
            "RTP/AVP/UDP;unicast;mode=record;server_port={};control_port={}",
            audio.local_addr().unwrap().port(),
            control.local_addr().unwrap().port()
        );
        for (socket, log, arrivals) in [
            (audio, &receiver.packets, Some(&receiver.arrivals)),
            (control, &receiver.syncs, None),
        ] {
            let (log, arrivals) = (log.clone(), arrivals.cloned());
            thread::spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(size) = socket.recv(&mut buffer) {
                    if let Some(arrivals) = &arrivals {
                        arrivals.lock().unwrap().push(Instant::now());
                    }
                    log.lock().unwrap().push(buffer[..size].to_vec());
                }
            });
        }
        let (requests, transport) = (receiver.requests.clone(), receiver.transport.clone());
        let feedbacks = receiver.feedbacks.clone();
        let (flags, connection) = (receiver.flags.clone(), receiver.connection.clone());
        let (refuse, attempts) = (receiver.refuse.clone(), receiver.attempts.clone());
        thread::spawn(move || {
            // One connection at a time: a new one waits until the old one ends.
            while let Ok((stream, _)) = listener.accept() {
                attempts.fetch_add(1, Ordering::AcqRel);
                if refuse.load(Ordering::Acquire) {
                    continue;
                }
                *connection.lock().unwrap() = stream.try_clone().ok();
                serve(
                    stream,
                    &requests,
                    &feedbacks,
                    &transport,
                    &flags,
                    &reply_ports,
                );
            }
        });
        receiver
    }
}
/// Answers the requests of one RTSP connection until it ends.
fn serve(
    stream: TcpStream,
    requests: &Log<(String, String)>,
    feedbacks: &AtomicUsize,
    transport: &Mutex<String>,
    flags: &Flags,
    reply_ports: &str,
) {
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let feedback = line.starts_with("POST /feedback ");
        let method = line.split(' ').next().unwrap().to_owned();
        let (mut cseq, mut length) = (String::new(), 0);
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let Some((key, value)) = line.trim_end().split_once(": ") else {
                break;
            };
            match key {
                "CSeq" => cseq = value.to_owned(),
                "Content-Length" => length = value.parse().unwrap(),
                "Transport" => *transport.lock().unwrap() = value.to_owned(),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        if feedback {
            feedbacks.fetch_add(1, Ordering::AcqRel);
        } else {
            requests
                .lock()
                .unwrap()
                .push((method.clone(), String::from_utf8(body).unwrap()));
        }
        if flags.stall.load(Ordering::Acquire) {
            continue;
        }
        let extra = if method == "SETUP" {
            format!("Session: 77;timeout=60\r\nTransport: {reply_ports}\r\n")
        } else {
            String::new()
        };
        let status = if method == "FLUSH" && flags.fail_flush.load(Ordering::Acquire) {
            "500 Internal Server Error"
        } else if feedback && flags.forget_session.load(Ordering::Acquire) {
            "454 Session Not Found"
        } else {
            "200 OK"
        };
        let reply =
            format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{extra}Content-Length: 0\r\n\r\n");
        if reader.get_mut().write_all(reply.as_bytes()).is_err() {
            return;
        }
    }
}
impl FakeReceiver {
    /// Closes the RTSP connection from the receiver's side.
    fn hang_up(&self) {
        if let Some(stream) = self.connection.lock().unwrap().take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
    /// Our control port, from the SETUP request.
    fn control_port(&self) -> u16 {
        let transport = self.transport.lock().unwrap().clone();
        let tail = transport.split("control_port=").nth(1).unwrap();
        tail.split(';').next().unwrap().parse().unwrap()
    }
    fn methods(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect()
    }
    fn count(&self, method: &str) -> usize {
        self.methods().iter().filter(|m| *m == method).count()
    }
    fn packet_count(&self) -> usize {
        self.packets.lock().unwrap().len()
    }
    /// The samples of the audio packets from `first` on.
    fn samples(&self, first: usize, count: usize) -> Vec<i16> {
        let packets = self.packets.lock().unwrap();
        packets[first..first + count]
            .iter()
            .flat_map(|packet| decode_alac_raw(&packet[12..]))
            .collect()
    }
}

/// Waits for the player to pause itself, as it does when no receiver is left.
fn wait_for_pause(events: &mut tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>) {
    let mut paused = false;
    wait(|| {
        while let Ok(event) = events.try_recv() {
            paused |= matches!(event, PlayerEvent::Command(crate::Command::Pause));
        }
        paused
    });
}

fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out");
        thread::sleep(Duration::from_millis(2));
    }
}

/// A 44.1 kHz stereo 16-bit WAV of two sines, so that nothing resamples it.
fn write_wav(path: &std::path::Path, frames: usize) -> Vec<i16> {
    let samples: Vec<i16> = (0..frames)
        .flat_map(|i| {
            let t = i as f32 / 44_100.0;
            let side = |hz: f32| (8000.0 * (t * hz * std::f32::consts::TAU).sin()) as i16;
            [side(440.0), side(660.0)]
        })
        .collect();
    let bytes = samples.len() as u32 * 2;
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(*b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]); // PCM, stereo
    wav.extend(44_100u32.to_le_bytes());
    wav.extend((44_100u32 * 4).to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(*b"data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, wav).unwrap();
    samples
}

fn close(a: &[i16], b: &[i16]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| (i32::from(*x) - i32::from(*y)).abs() <= 1)
}

fn speaker(receiver: &FakeReceiver, id: &str) -> Speaker {
    Speaker {
        id: SpeakerId(id.into()),
        name: id.into(),
        address: receiver.address,
    }
}

fn window(path: std::path::PathBuf) -> Window {
    Window {
        seq: 1,
        generation: 1,
        items: vec![Item {
            id: 1,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path,
            title: String::new(),
            artist: String::new(),
            album: None,
            cover: None,
            duration_ms: Some(4000),
            gain: 1.0,
        }],
        current: 0,
        if_playing: None,
    }
}

/// A player playing a 4 s file to these receivers, and the file's samples.
struct Setup {
    player: DesktopPlayer,
    outputs: OutputSelection,
    events: tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>,
    file: Vec<i16>,
    _directory: tempfile::TempDir,
}
fn setup(receivers: &[&FakeReceiver]) -> Setup {
    setup_with(receivers, 44_100 * 4)
}
fn setup_with(receivers: &[&FakeReceiver], frames: usize) -> Setup {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tone.wav");
    let file = write_wav(&path, frames);
    let outputs = OutputSelection::default();
    for (i, receiver) in receivers.iter().enumerate() {
        outputs.toggle(speaker(receiver, &format!("S{i}")));
    }
    let (events, received) = tokio::sync::mpsc::unbounded_channel();
    let mut player = DesktopPlayer::new(events, &outputs).unwrap();
    player.set_window(window(path));
    Setup {
        player,
        outputs,
        events: received,
        file,
        _directory: directory,
    }
}

#[test]
fn a_receiver_that_fails_a_flush_leaves_and_comes_back_on_the_next_play() {
    let (good, bad) = (FakeReceiver::start(), FakeReceiver::start());
    let mut s = setup(&[&good, &bad]);
    s.player.play();
    wait(|| good.packet_count() >= 5 && bad.packet_count() >= 5);
    bad.flags.fail_flush.store(true, Ordering::Release);
    s.player.pause();
    wait(|| good.count("FLUSH") == 1 && bad.count("FLUSH") == 1);
    assert_eq!(bad.count("ANNOUNCE"), 1);

    let before = good.packet_count();
    s.player.play();
    wait(|| bad.count("ANNOUNCE") == 2 && bad.count("RECORD") == 2);
    wait(|| good.packet_count() > before + 5);
    assert_eq!(good.count("ANNOUNCE"), 1, "the good one stays connected");
}

#[test]
fn a_receiver_that_hung_up_while_paused_is_connected_again_on_play() {
    let receiver = FakeReceiver::start();
    let mut s = setup(&[&receiver]);
    s.player.play();
    wait(|| receiver.packet_count() >= 5);
    s.player.pause();
    wait(|| receiver.count("FLUSH") == 1);
    receiver.hang_up();
    // The keep-alive finds it, and the player pauses: Play opens it again.
    wait_for_pause(&mut s.events);

    let before = receiver.packet_count();
    s.player.play();
    wait(|| receiver.count("RECORD") == 2);
    assert_eq!(receiver.count("SETUP"), 2);
    wait(|| receiver.packet_count() > before + 5);
}

#[test]
fn an_unreachable_receiver_is_tried_once_per_play() {
    let (good, bad) = (FakeReceiver::start(), FakeReceiver::start());
    let mut s = setup(&[&good, &bad]);
    s.player.play();
    wait(|| good.packet_count() >= 5 && bad.packet_count() >= 5);
    bad.refuse.store(true, Ordering::Release);
    bad.hang_up();
    s.player.pause();
    wait(|| good.count("FLUSH") == 1);
    let (before, attempts) = (good.packet_count(), bad.attempts.load(Ordering::Acquire));
    s.player.play();
    wait(|| good.packet_count() > before + 5);
    assert_eq!(bad.attempts.load(Ordering::Acquire), attempts + 1);
}

#[test]
fn audio_shorter_than_a_packet_still_plays_to_its_end() {
    let receiver = FakeReceiver::start();
    let mut s = setup_with(&[&receiver], 100);
    s.player.play();
    let mut ended = false;
    wait(|| {
        while let Ok(event) = s.events.try_recv() {
            ended |= matches!(event, PlayerEvent::Ended { .. });
        }
        ended
    });
    assert!(receiver.packet_count() >= 1);
}

#[test]
fn a_seek_flushes_and_starts_a_timeline_at_the_target() {
    let receiver = FakeReceiver::start();
    let mut s = setup(&[&receiver]);
    s.player.play();
    wait(|| receiver.packet_count() >= 20);
    s.player.seek(2500);
    wait(|| receiver.count("FLUSH") == 1);
    let marker = || {
        let packets = receiver.packets.lock().unwrap();
        (1..packets.len()).find(|i| packets[*i][1] == 0xE0)
    };
    wait(|| marker().is_some());
    let index = marker().unwrap();
    wait(|| receiver.packet_count() > index + 1);
    let target = 2500 * 44_100 / 1000;
    let first = receiver.samples(index, 1);
    let found = (target - 2205..target + 2205)
        .find(|frame| close(&first[..64], &s.file[frame * 2..frame * 2 + 64]));
    assert!(
        found.is_some(),
        "audio after the marker starts at the target"
    );

    // Once the new timeline is heard, the position never goes back.
    let mut reached = false;
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        let position = s.player.position_ms();
        reached |= position >= 2400;
        assert!(!reached || position >= 2400, "back to the old timeline");
        thread::sleep(Duration::from_millis(2));
    }
    assert!(reached, "the position follows the seek");
}

#[test]
fn the_player_pauses_when_every_receiver_is_gone() {
    let receiver = FakeReceiver::start();
    let mut s = setup(&[&receiver]);
    s.player.play();
    wait(|| receiver.packet_count() >= 5);
    receiver.hang_up();
    // The keep-alive finds the connection closed.
    wait_for_pause(&mut s.events);
}

#[test]
fn a_receiver_that_forgot_the_session_is_lost_but_other_answers_to_feedback_are_not() {
    let receiver = FakeReceiver::start();
    let mut s = setup(&[&receiver]);
    s.player.play();
    wait(|| receiver.packet_count() >= 5);
    receiver.flags.forget_session.store(true, Ordering::Release);
    wait_for_pause(&mut s.events);
}

#[test]
fn receivers_that_stop_answering_do_not_delay_a_healthy_one() {
    let (good, slow, slower) = (
        FakeReceiver::start(),
        FakeReceiver::start(),
        FakeReceiver::start(),
    );
    let mut s = setup(&[&good, &slow, &slower]);
    s.player.play();
    wait(|| good.packet_count() >= 5);
    for receiver in [&slow, &slower] {
        receiver.flags.stall.store(true, Ordering::Release);
    }
    good.arrivals.lock().unwrap().clear();
    // One hangs on a volume request, the other on a keep-alive (every 100 ms),
    // for RTSP_TIMEOUT each.
    s.outputs.set_volume(&SpeakerId("S1".into()), 0.5);
    thread::sleep(Duration::from_millis(1000));
    assert_eq!(slow.count("SET_PARAMETER"), 2, "the volume was asked");
    assert!(
        slower.feedbacks.load(Ordering::Acquire) >= 1,
        "the keep-alive was asked"
    );
    let arrivals = good.arrivals.lock().unwrap().clone();
    assert!(arrivals.len() > 80, "the healthy one kept receiving");
    let gap = arrivals.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(gap < 2 * LATENCY, "a gap of {gap:?} in the audio");
}

#[test]
fn a_retransmit_request_gets_the_original_packet() {
    let receiver = FakeReceiver::start();
    let mut s = setup(&[&receiver]);
    s.player.play();
    wait(|| receiver.packet_count() >= 5);
    let original = receiver.packets.lock().unwrap()[2].clone();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut request = vec![0x80, 0xD5, 0, 1];
    request.extend(&original[2..4]);
    request.extend([0, 1]);
    socket
        .send_to(&request, ("127.0.0.1", receiver.control_port()))
        .unwrap();
    let mut reply = [0; 4096];
    let size = socket.recv(&mut reply).unwrap();
    assert_eq!(reply[..4], [0x80, 0xD6, 0, 1]);
    assert_eq!(reply[4..size], original[..]);
}

#[test]
fn a_player_plays_to_a_receiver_and_pauses_with_a_flush() {
    let receiver = FakeReceiver::start();
    let Setup {
        mut player,
        outputs,
        mut events,
        file,
        _directory,
    } = setup(&[&receiver]);

    // Connecting: ANNOUNCE, SETUP, RECORD, then the volume.
    assert_eq!(
        receiver.methods(),
        ["ANNOUNCE", "SETUP", "RECORD", "SET_PARAMETER"]
    );
    let requests = receiver.requests.lock().unwrap().clone();
    assert!(requests[0].1.contains("a=rtpmap:96 AppleLossless"));
    assert_eq!(requests[3].1, "volume: -21.00\r\n");

    // The receiver asks for the time and gets an answer.
    let transport = receiver.transport.lock().unwrap().clone();
    let timing_port: u16 = transport
        .rsplit("timing_port=")
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut request = vec![0x80, 0xD2, 0, 7, 0, 0, 0, 0];
    request.extend([0; 16]);
    request.extend([1, 2, 3, 4, 5, 6, 7, 8]);
    socket
        .send_to(&request, ("127.0.0.1", timing_port))
        .unwrap();
    let mut reply = [0; 64];
    assert_eq!(socket.recv(&mut reply).unwrap(), 32);
    assert_eq!(reply[..2], [0x80, 0xD3]);
    assert_eq!(reply[8..16], [1, 2, 3, 4, 5, 6, 7, 8]);

    player.play();

    // The packets carry the file, the first one starts the timeline, a sync
    // packet came first, and the track starts once its packet is heard.
    wait(|| receiver.packet_count() >= 40);
    let first = receiver.packets.lock().unwrap()[0].clone();
    assert_eq!(first[..2], [0x80, 0xE0]);
    assert_eq!(receiver.packets.lock().unwrap()[1][1], 0x60);
    assert_eq!(receiver.syncs.lock().unwrap()[0][..2], [0x90, 0xD4]);
    let played = receiver.samples(0, 40);
    assert!(
        close(&played, &file[..played.len()]),
        "audio differs from the file"
    );
    let mut started = false;
    wait(|| {
        while let Ok(event) = events.try_recv() {
            match event {
                PlayerEvent::Started {
                    id: 1,
                    generation: 1,
                } => started = true,
                PlayerEvent::Window { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        started
    });

    // Pause is a FLUSH. What was sent and not heard is dropped: playing
    // again continues from the heard position, which is before the sent one.
    player.pause();
    wait(|| receiver.count("FLUSH") == 1);
    thread::sleep(Duration::from_millis(100));
    let sent = receiver.packet_count();
    let heard = player.position_ms();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        player.position_ms(),
        heard,
        "the position holds while paused"
    );
    assert_eq!(
        receiver.packet_count(),
        sent,
        "nothing is sent while paused"
    );
    let feedbacks = receiver.feedbacks.load(Ordering::Acquire);
    wait(|| receiver.feedbacks.load(Ordering::Acquire) >= feedbacks + 2);
    let sent_frames = sent * FRAMES;
    let heard_frame = (heard * 44_100 / 1000) as usize;
    assert!(
        heard_frame + FRAMES < sent_frames,
        "some of what was sent was never heard"
    );

    player.play();
    wait(|| receiver.packet_count() > sent);
    assert_eq!(
        receiver.packets.lock().unwrap()[sent][1],
        0xE0,
        "a new timeline"
    );
    let resumed = receiver.samples(sent, 1);
    let start = (heard_frame.saturating_sub(100)..heard_frame + 100)
        .find(|frame| close(&resumed[..64], &file[frame * 2..frame * 2 + 64]));
    assert!(
        start.is_some(),
        "playing resumes at the heard position {heard_frame}"
    );

    // A volume change reaches the receiver without moving the stream.
    outputs.set_volume(&SpeakerId("S0".into()), 0.5);
    wait(|| {
        receiver
            .requests
            .lock()
            .unwrap()
            .last()
            .is_some_and(|r| r.1 == "volume: -15.00\r\n")
    });

    drop(player);
    wait(|| receiver.count("TEARDOWN") == 1);
}
