//! A small AirPlay 1 (RAOP) sender, for speakers that take unencrypted,
//! uncompressed ALAC (HomePods, Sonos, Macs).
//!
//! One [`Stream`] is a group of receivers sharing one timeline. A pacing
//! thread takes samples from the player's ring exactly as the audio callback
//! does, packs them in 352-frame packets and sends each one [`LATENCY`] before
//! its play time. It answers retransmit requests and sends a sync packet every
//! second; a second thread answers timing requests. RTSP requests are blocking,
//! so after the handshake each receiver has a control thread that makes them in
//! order (FLUSH, volume) and never the pacing thread, which only sends UDP: a
//! slow receiver cannot delay the audio of the others. A receiver whose request
//! fails is marked lost and leaves the group, and the player pauses when the
//! group is empty. A connection with no request for [`KEEP_ALIVE`] gets a
//! `POST /feedback`, which keeps the session alive (a HomePod ends it after
//! 30 s, and goes quiet) and finds a receiver that left.
//!
//! The position shown and the events follow what is heard: a sent packet
//! publishes the serial and position of its last sample only once that sample
//! has played. Pause is a FLUSH, which drops what was sent and not yet heard.
mod discovery;
mod packet;
mod rtsp;
pub use discovery::AirPlaySpeakers;

use super::{
    CallbackGate, Sample, Shared, Speaker,
    output::{Volumes, volume_of},
    render_buffer,
};
pub(super) use packet::RATE;
use packet::*;
use rtsp::{Rtsp, parse_transport};
use std::{
    collections::VecDeque,
    net::{SocketAddr, UdpSocket},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::watch;

/// How long before its play time a packet is sent. A receiver buffers a
/// packet at least this long, and a pause is heard once the flush arrives.
pub(super) const LATENCY: Duration = if cfg!(test) {
    Duration::from_millis(50)
} else {
    Duration::from_millis(500)
};
const RTSP_TIMEOUT: Duration = Duration::from_millis(300);
/// How long a connection may go without a request, playing or paused.
const KEEP_ALIVE: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(2)
};
/// Packets kept to answer retransmit requests (about 2 s).
const HISTORY: usize = 256;

/// Where a receiver's control thread says a request succeeded: the pacer's
/// channel, and the receiver's index in the group.
type Answer = (mpsc::Sender<usize>, usize);

/// An RTSP request for a receiver's control thread.
enum Job {
    /// With the `RTP-Info` of the next packet.
    Flush(String, Answer),
    /// Checks the session is still there.
    Check(Answer),
    /// Sends the volume last asked for, if it is not the one sent.
    Volume,
}

/// One speaker of the group. Its control thread owns the RTSP connection.
struct Receiver {
    speaker: Speaker,
    audio: SocketAddr,
    control: SocketAddr,
    /// The last volume asked for (`f32` bits), read by the control thread:
    /// volume changes do not pile up in its queue.
    volume: Arc<AtomicU32>,
    jobs: mpsc::Sender<Job>,
    /// Set by the control thread when a request failed; it has then ended.
    lost: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}
impl Receiver {
    /// The whole handshake. `ours` are our control and timing ports, `next` the
    /// sequence number and RTP time of the first packet.
    fn connect(
        speaker: Speaker,
        ours: (u16, u16),
        next: (u16, u32),
        volume: f32,
    ) -> Result<Self, String> {
        let mut rtsp = Rtsp::connect(speaker.address)?;
        let (local, remote) = (rtsp.local_ip()?, speaker.address.ip());
        let sdp = format!(
            "v=0\r\no=iTunes {} 0 IN IP4 {local}\r\ns=iTunes\r\nc=IN IP4 {remote}\r\nt=0 0\r\n\
             m=audio 0 RTP/AVP 96\r\na=rtpmap:96 AppleLossless\r\n\
             a=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n",
            rand::random::<u32>()
        );
        rtsp.request("ANNOUNCE", &[("Content-Type", "application/sdp")], &sdp)?;
        let transport = format!(
            "RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port={};timing_port={}",
            ours.0, ours.1
        );
        let reply = rtsp.request("SETUP", &[("Transport", &transport)], "")?;
        let ports = parse_transport(reply.header("Transport").ok_or("no Transport in SETUP")?)?;
        let info = format!("seq={};rtptime={}", next.0, next.1);
        rtsp.request("RECORD", &[("Range", "npt=0-"), ("RTP-Info", &info)], "")?;
        rtsp.set_volume(volume)?;
        rtsp.set_timeout(RTSP_TIMEOUT)?;
        let (jobs, queue) = mpsc::channel();
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        let sent = volume.to_bits();
        let volume = Arc::new(AtomicU32::new(sent));
        let wanted = volume.clone();
        let name = speaker.name.clone();
        let thread = thread::Builder::new()
            .name("tape-airplay-rtsp".into())
            .spawn(move || {
                if let Err(error) = serve_rtsp(rtsp, &queue, &wanted, sent) {
                    log::warn!("AirPlay {name} lost: {error}");
                    flag.store(true, Ordering::Release);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            audio: SocketAddr::new(remote, ports.server),
            control: SocketAddr::new(remote, ports.control),
            speaker,
            volume,
            jobs,
            lost,
            thread,
        })
    }
    /// Queues a request. A lost receiver ignores it: the pacer drops it soon.
    fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Acquire))
    }
    fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Ordering::Release);
        self.ask(Job::Volume);
    }
    /// Ends the connection with a TEARDOWN; join the thread to wait for it.
    fn end(self) -> thread::JoinHandle<()> {
        self.thread
    }
}

/// Makes a receiver's requests in order until its queue closes, then tears the
/// session down. Fails with the first failed request, or when `KEEP_ALIVE` has
/// passed without one and the keep-alive fails. `sent` is the volume of the
/// handshake (`f32` bits); queued volume jobs after the first send nothing.
fn serve_rtsp(
    mut rtsp: Rtsp,
    queue: &mpsc::Receiver<Job>,
    wanted: &AtomicU32,
    mut sent: u32,
) -> Result<(), String> {
    loop {
        match queue.recv_timeout(KEEP_ALIVE) {
            Ok(Job::Flush(info, (done, index))) => {
                rtsp.request("FLUSH", &[("RTP-Info", &info)], "")?;
                let _ = done.send(index);
            }
            Ok(Job::Check((done, index))) => {
                rtsp.feedback()?;
                let _ = done.send(index);
            }
            Ok(Job::Volume) => {
                let volume = wanted.load(Ordering::Acquire);
                if volume != sent {
                    rtsp.set_volume(f32::from_bits(volume))?;
                    sent = volume;
                }
            }
            Err(RecvTimeoutError::Timeout) => rtsp.feedback()?,
            Err(RecvTimeoutError::Disconnected) => {
                let _ = rtsp.request("TEARDOWN", &[], "");
                return Ok(());
            }
        }
    }
}

/// Sends the player's samples to a group of receivers.
/// Dropping it ends the stream: what was heard is published, then TEARDOWN.
pub(super) struct Stream {
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}
impl Stream {
    /// Connects to the speakers in turn; at least one must succeed.
    pub(super) fn open(
        shared: Arc<Shared>,
        speakers: &[Speaker],
        volumes: watch::Receiver<Volumes>,
    ) -> Result<(Self, rtrb::Producer<Sample>), String> {
        let bind = || UdpSocket::bind(("0.0.0.0", 0)).map_err(|e| e.to_string());
        let (audio, control, timing) = (bind()?, bind()?, bind()?);
        control.set_nonblocking(true).map_err(|e| e.to_string())?;
        timing
            .set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| e.to_string())?;
        let port = |socket: &UdpSocket| socket.local_addr().map(|a| a.port());
        let ours = (
            port(&control).map_err(|e| e.to_string())?,
            port(&timing).map_err(|e| e.to_string())?,
        );
        let spawn = |name: &str, work: Box<dyn FnOnce() + Send>| {
            thread::Builder::new()
                .name(name.into())
                .spawn(work)
                .map_err(|e| e.to_string())
        };
        // A receiver asks for timing during SETUP and answers once it has it.
        let clock = Clock::new();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let timing = spawn(
            "tape-airplay-timing",
            Box::new(move || serve_timing(&timing, clock, &flag)),
        )?;
        let mut stream = Self {
            stop: stop.clone(),
            threads: vec![timing],
        };
        let (seq, rtp) = (rand::random(), rand::random());
        let mut receivers = Vec::new();
        let mut failure = String::new();
        for speaker in speakers {
            let volume = volume_of(&volumes.borrow(), &speaker.id);
            match Receiver::connect(speaker.clone(), ours, (seq, rtp), volume) {
                Ok(receiver) => receivers.push(receiver),
                Err(error) => {
                    log::warn!("AirPlay {}: {error}", speaker.name);
                    failure = error;
                }
            }
        }
        if receivers.is_empty() {
            return Err(format!("cannot connect to AirPlay: {failure}"));
        }
        let (producer, consumer) = rtrb::RingBuffer::new(RATE as usize);
        let pacer = Pacer {
            shared,
            consumer,
            receivers,
            volumes,
            audio,
            control,
            ours,
            clock,
            speakers: speakers.to_vec(),
            ssrc: rand::random(),
            seq,
            rtp,
            timeline: None,
            pending: VecDeque::new(),
            history: VecDeque::new(),
        };
        let pacing = spawn(
            "tape-airplay",
            Box::new(move || {
                let shared = pacer.shared.clone();
                if catch_unwind(AssertUnwindSafe(|| pacer.run(&stop))).is_err() {
                    log::error!("AirPlay: the pacing thread panicked");
                    shared.playing.store(false, Ordering::Release);
                    shared.error.store(true, Ordering::Release);
                }
            }),
        )?;
        stream.threads.push(pacing);
        Ok((stream, producer))
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Answers the receivers' timing requests until stopped.
fn serve_timing(socket: &UdpSocket, clock: Clock, stop: &AtomicBool) {
    let mut buffer = [0; 64];
    while !stop.load(Ordering::Acquire) {
        let Ok((size, from)) = socket.recv_from(&mut buffer) else {
            continue; // timeout
        };
        let received = clock.ntp(Instant::now());
        let reply = timing_reply(&buffer[..size], received, clock.ntp(Instant::now()));
        if let Some(reply) = reply {
            let _ = socket.send_to(&reply, from);
        }
    }
}

/// A run of packets paced from `start`: the packet of `sent` frames is sent
/// at `start + sent / RATE` and heard `latency` later.
struct Timeline {
    start: Instant,
    r0: u32,
    generation: u64,
    sent: u64,
    next_sync: Instant,
}
/// What a sent packet publishes once it has played: the serial and position of
/// its last real sample.
struct Heard {
    play: Instant,
    serial: u64,
    position: u64,
}
struct Pacer {
    shared: Arc<Shared>,
    consumer: rtrb::Consumer<Sample>,
    receivers: Vec<Receiver>,
    volumes: watch::Receiver<Volumes>,
    audio: UdpSocket,
    control: UdpSocket,
    ours: (u16, u16),
    clock: Clock,
    /// The selected speakers, to connect again those that dropped.
    speakers: Vec<Speaker>,
    ssrc: u32,
    /// Of the next packet.
    seq: u16,
    rtp: u32,
    timeline: Option<Timeline>,
    pending: VecDeque<Heard>,
    history: VecDeque<(u16, Vec<u8>)>,
}
impl Pacer {
    fn run(mut self, stop: &AtomicBool) {
        while !stop.load(Ordering::Acquire) {
            self.receivers
                .retain(|receiver| !receiver.lost.load(Ordering::Acquire));
            if self.receivers.is_empty() {
                log::warn!("AirPlay: no receiver left");
                self.shared.error.store(true, Ordering::Release);
                break;
            }
            let wait = self.tick();
            thread::sleep(wait);
        }
        // Every TEARDOWN is sent at once.
        let threads: Vec<_> = self.receivers.drain(..).map(Receiver::end).collect();
        for thread in threads {
            let _ = thread.join();
        }
    }

    /// Does what is due and returns how long to wait.
    fn tick(&mut self) -> Duration {
        self.apply_volumes();
        self.answer_retransmits();
        let shared = self.shared.clone();
        // The player's worker holds the gate while it changes the playback.
        let Some(gate) = CallbackGate::acquire(&shared.gate) else {
            return Duration::from_millis(1);
        };
        let now = Instant::now();
        let playing = shared.playing.load(Ordering::Acquire);
        let generation = shared.generation.load(Ordering::SeqCst);
        let stale = |t: &Timeline| !playing || t.generation != generation;
        let flush = self.timeline.as_ref().is_some_and(stale);
        if flush {
            // What was sent and not heard is dropped, never published: the
            // worker has taken the heard position when it paused or seeked.
            self.timeline = None;
            self.pending.clear();
            self.history.clear();
        } else {
            self.publish(now);
        }
        let mut wait = Duration::from_millis(5);
        if self.timeline.is_none() {
            while (self.consumer.peek()).is_ok_and(|sample| sample.generation != generation) {
                let _ = self.consumer.pop();
            }
        } else {
            wait = self.send_due(now);
        }
        drop(gate);
        if flush {
            // No packet of the next timeline may reach a receiver before its
            // FLUSH.
            let info = format!("seq={};rtptime={}", self.seq, self.rtp);
            self.ask_all(|answer| Job::Flush(info.clone(), answer));
        } else if self.timeline.is_none() && playing {
            // A last packet shorter than one starts once the decoder is done.
            let slots = self.consumer.slots();
            if slots >= 2 * FRAMES || (slots > 0 && shared.ended.load(Ordering::Acquire)) {
                self.start(generation);
            }
        }
        wait
    }

    /// Asks every receiver for a request and waits for the answers, while no
    /// timeline plays. Those that fail or do not answer in time leave the group.
    fn ask_all(&mut self, job: impl Fn(Answer) -> Job) {
        let (done, answers) = mpsc::channel();
        for (index, receiver) in self.receivers.iter().enumerate() {
            receiver.ask(job((done.clone(), index)));
        }
        drop(done);
        let deadline = Instant::now() + 2 * RTSP_TIMEOUT;
        let mut answered = vec![false; self.receivers.len()];
        while let Ok(index) =
            answers.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            answered[index] = true;
        }
        let mut answered = answered.into_iter();
        self.receivers.retain(|_| answered.next() == Some(true));
    }

    /// Starts a timeline now: checks the receivers, connects the speakers that
    /// left, and syncs them.
    fn start(&mut self, generation: u64) {
        // A receiver may have hung up since the last keep-alive.
        self.ask_all(Job::Check);
        let volumes = self.volumes.borrow().clone();
        let (ours, next) = (self.ours, (self.seq, self.rtp));
        for speaker in &self.speakers {
            if self.receivers.iter().any(|r| r.speaker.id == speaker.id) {
                continue;
            }
            let volume = volume_of(&volumes, &speaker.id);
            match Receiver::connect(speaker.clone(), ours, next, volume) {
                Ok(receiver) => self.receivers.push(receiver),
                Err(error) => log::warn!("AirPlay {}: {error}", speaker.name),
            }
        }
        let start = Instant::now();
        let timeline = Timeline {
            start,
            r0: self.rtp,
            generation,
            sent: 0,
            next_sync: start + Duration::from_secs(1),
        };
        self.send_sync(&timeline, true);
        self.timeline = Some(timeline);
    }

    /// Sends the packets whose time has come, and the sync packet if due.
    fn send_due(&mut self, now: Instant) -> Duration {
        let Some(mut t) = self.timeline.take() else {
            return Duration::ZERO;
        };
        let mut due = t.start + frames_to_duration(t.sent);
        while due <= now {
            let mut samples = [0i16; 2 * FRAMES];
            let mut last = None;
            render_buffer(
                &mut samples,
                &mut self.consumer,
                &self.shared,
                |serial, position| last = Some((serial, position)),
            );
            let data = audio_packet(t.sent == 0, self.seq, self.rtp, self.ssrc, &samples);
            for receiver in &self.receivers {
                let _ = self.audio.send_to(&data, receiver.audio);
            }
            self.history.push_back((self.seq, data));
            if self.history.len() > HISTORY {
                self.history.pop_front();
            }
            if let Some((serial, position)) = last {
                // Heard once the whole packet has played: never early, at
                // most a packet late.
                self.pending.push_back(Heard {
                    play: due + LATENCY + frames_to_duration(FRAMES as u64),
                    serial,
                    position,
                });
            }
            self.seq = self.seq.wrapping_add(1);
            self.rtp = self.rtp.wrapping_add(FRAMES as u32);
            t.sent += FRAMES as u64;
            due = t.start + frames_to_duration(t.sent);
        }
        if now >= t.next_sync {
            self.send_sync(&t, false);
            t.next_sync += Duration::from_secs(1);
        }
        let wait = due.saturating_duration_since(now);
        self.timeline = Some(t);
        wait.min(Duration::from_millis(2))
    }

    fn send_sync(&self, t: &Timeline, first: bool) {
        let now = Instant::now();
        let rtp = t.r0.wrapping_add(duration_to_frames(now - t.start) as u32);
        let latency = duration_to_frames(LATENCY) as u32;
        let packet = sync_packet(first, rtp, latency, self.clock.ntp(now));
        for receiver in &self.receivers {
            let _ = self.control.send_to(&packet, receiver.control);
        }
    }

    /// Publishes what has been heard by `now`.
    fn publish(&mut self, now: Instant) {
        while self.pending.front().is_some_and(|heard| heard.play <= now) {
            if let Some(heard) = self.pending.pop_front() {
                self.shared.consumed.store(heard.serial, Ordering::Release);
                self.shared
                    .position
                    .store(heard.position, Ordering::Release);
            }
        }
    }

    fn apply_volumes(&mut self) {
        if !self.volumes.has_changed().unwrap_or(false) {
            return;
        }
        let volumes = self.volumes.borrow_and_update().clone();
        for receiver in &self.receivers {
            let volume = volume_of(&volumes, &receiver.speaker.id);
            if volume != receiver.volume() {
                receiver.set_volume(volume);
            }
        }
    }

    fn answer_retransmits(&self) {
        let mut buffer = [0; 64];
        while let Ok((size, from)) = self.control.recv_from(&mut buffer) {
            let Some((first, count)) = retransmit_request(&buffer[..size]) else {
                continue;
            };
            for seq in (0..count.min(HISTORY as u16)).map(|i| first.wrapping_add(i)) {
                if let Some((_, original)) = self.history.iter().find(|(s, _)| *s == seq) {
                    let _ = self.control.send_to(&retransmit_reply(original), from);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
