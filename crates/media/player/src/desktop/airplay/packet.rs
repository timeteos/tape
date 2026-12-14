//! The bytes of AirPlay 1 (RAOP) audio, sync, timing and retransmit packets.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const RATE: u32 = 44_100;
/// Frames in one packet.
pub const FRAMES: usize = 352;
/// Seconds from 1900 (NTP) to 1970 (Unix).
const NTP_OFFSET: u64 = 2_208_988_800;

/// NTP timestamps (seconds since 1900 in the high 32 bits, fraction in the
/// low 32) from one monotonic source: the wall clock read once, then `Instant`.
#[derive(Clone, Copy)]
pub struct Clock {
    base: u64,
    start: Instant,
}
impl Clock {
    pub fn new() -> Self {
        let since_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            base: ntp(since_unix + Duration::from_secs(NTP_OFFSET)),
            start: Instant::now(),
        }
    }
    pub fn ntp(&self, at: Instant) -> u64 {
        self.base + ntp(at.saturating_duration_since(self.start))
    }
}
fn ntp(duration: Duration) -> u64 {
    (duration.as_secs() << 32) | ((u64::from(duration.subsec_nanos()) << 32) / 1_000_000_000)
}

/// Frames to time.
pub fn frames_to_duration(frames: u64) -> Duration {
    Duration::from_nanos(frames * 1_000_000_000 / u64::from(RATE))
}
/// Time to frames.
pub fn duration_to_frames(duration: Duration) -> u64 {
    (duration.as_nanos() * u128::from(RATE) / 1_000_000_000) as u64
}

struct Bits {
    bytes: Vec<u8>,
    used: usize,
}
impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for shift in (0..count).rev() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> shift) & 1 == 1 {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.used % 8);
            }
            self.used += 1;
        }
    }
}

/// One uncompressed ALAC frame of `FRAMES` interleaved stereo samples.
pub fn alac_raw(samples: &[i16]) -> Vec<u8> {
    let mut bits = Bits {
        bytes: Vec::with_capacity(samples.len() * 2 + 8),
        used: 0,
    };
    bits.put(1, 3); // stereo
    bits.put(0, 4);
    bits.put(0, 8);
    bits.put(0, 4);
    bits.put(1, 1); // has size
    bits.put(0, 2);
    bits.put(1, 1); // not compressed
    bits.put((samples.len() / 2) as u32, 32);
    for sample in samples {
        bits.put(u32::from(*sample as u16), 16);
    }
    bits.put(7, 3); // end tag
    bits.bytes
}

/// An RTP audio packet; `first` sets the marker bit that starts a timeline.
pub fn audio_packet(first: bool, seq: u16, rtp: u32, ssrc: u32, samples: &[i16]) -> Vec<u8> {
    let mut packet = vec![0x80, if first { 0xE0 } else { 0x60 }];
    packet.extend(seq.to_be_bytes());
    packet.extend(rtp.to_be_bytes());
    packet.extend(ssrc.to_be_bytes());
    packet.extend(alac_raw(samples));
    packet
}

/// The sync packet: `rtp` is due to be sent at NTP time `ntp`, so
/// `latency_frames` earlier is what plays then.
pub fn sync_packet(first: bool, rtp: u32, latency_frames: u32, ntp: u64) -> Vec<u8> {
    let mut packet = vec![if first { 0x90 } else { 0x80 }, 0xD4, 0x00, 0x07];
    packet.extend(rtp.wrapping_sub(latency_frames).to_be_bytes());
    packet.extend(ntp.to_be_bytes());
    packet.extend(rtp.to_be_bytes());
    packet
}

/// The reply to a timing request, or `None` if the packet is not one.
pub fn timing_reply(request: &[u8], received: u64, transmitted: u64) -> Option<Vec<u8>> {
    if request.len() != 32 || request[1] != 0xD2 {
        return None;
    }
    let mut reply = vec![0x80, 0xD3, 0x00, 0x07, 0, 0, 0, 0];
    reply.extend(&request[24..32]);
    reply.extend(received.to_be_bytes());
    reply.extend(transmitted.to_be_bytes());
    Some(reply)
}

/// The first sequence number and the count of a retransmit request.
pub fn retransmit_request(packet: &[u8]) -> Option<(u16, u16)> {
    if packet.len() < 8 || packet[1] != 0xD5 {
        return None;
    }
    Some((
        u16::from_be_bytes([packet[4], packet[5]]),
        u16::from_be_bytes([packet[6], packet[7]]),
    ))
}

/// The answer to a retransmit request carries the original packet.
pub fn retransmit_reply(original: &[u8]) -> Vec<u8> {
    let mut reply = vec![0x80, 0xD6, 0x00, 0x01];
    reply.extend(original);
    reply
}

/// The samples of a raw ALAC frame, checking its header and end tag.
#[cfg(test)]
pub fn decode_alac_raw(bytes: &[u8]) -> Vec<i16> {
    let mut position = 0;
    let mut get = |count: u32| {
        (0..count).fold(0, |value, _| {
            let bit = (bytes[position / 8] >> (7 - position % 8)) & 1;
            position += 1;
            (value << 1) | u32::from(bit)
        })
    };
    assert_eq!(get(3), 1, "stereo");
    assert_eq!(get(16), 0);
    assert_eq!(get(1), 1, "has size");
    assert_eq!(get(2), 0);
    assert_eq!(get(1), 1, "not compressed");
    let frames = get(32) as usize;
    let samples = (0..2 * frames).map(|_| get(16) as i16).collect();
    assert_eq!(get(3), 7, "end tag");
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alac_raw_round_trips() {
        let samples: Vec<i16> = (0..2 * FRAMES as i32)
            .map(|i| (i * 93 - 32_000) as i16)
            .collect();
        let bytes = alac_raw(&samples);
        assert_eq!(bytes.len(), (55 + 16 * samples.len() + 3).div_ceil(8));
        assert_eq!(decode_alac_raw(&bytes), samples);
    }

    #[test]
    fn audio_packet_header() {
        let packet = audio_packet(true, 0x0102, 0x03040506, 0x0708090A, &[0; 4]);
        assert_eq!(packet[..12], [0x80, 0xE0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(audio_packet(false, 0, 0, 0, &[0; 4])[1], 0x60);
        assert_eq!(packet[12..], alac_raw(&[0; 4]));
    }

    #[test]
    fn sync_packet_layout() {
        let packet = sync_packet(true, 1000, 300, 0x1122334455667788);
        assert_eq!(packet[..4], [0x90, 0xD4, 0, 7]);
        assert_eq!(packet[4..8], 700u32.to_be_bytes());
        assert_eq!(packet[8..16], 0x1122334455667788u64.to_be_bytes());
        assert_eq!(packet[16..], 1000u32.to_be_bytes());
        assert_eq!(sync_packet(false, 1, 2, 0)[0], 0x80);
        assert_eq!(sync_packet(false, 1, 2, 0)[4..8], u32::MAX.to_be_bytes());
    }

    #[test]
    fn timing_request_is_answered_with_its_transmit_time_as_origin() {
        let mut request = vec![0x80, 0xD2, 0, 7, 0, 0, 0, 0];
        request.extend([0; 16]);
        request.extend([1, 2, 3, 4, 5, 6, 7, 8]);
        let reply = timing_reply(&request, 10, 20).unwrap();
        assert_eq!(reply[..8], [0x80, 0xD3, 0, 7, 0, 0, 0, 0]);
        assert_eq!(reply[8..16], [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(reply[16..24], 10u64.to_be_bytes());
        assert_eq!(reply[24..], 20u64.to_be_bytes());
        assert!(timing_reply(&request[..31], 0, 0).is_none());
        request[1] = 0xD4;
        assert!(timing_reply(&request, 0, 0).is_none());
    }

    #[test]
    fn retransmit_request_and_reply() {
        let request = [0x80, 0xD5, 0, 1, 0x12, 0x34, 0, 3];
        assert_eq!(retransmit_request(&request), Some((0x1234, 3)));
        assert_eq!(retransmit_request(&[0x80, 0xD4, 0, 1, 0, 0, 0, 3]), None);
        assert_eq!(retransmit_reply(&[9, 8]), [0x80, 0xD6, 0, 1, 9, 8]);
    }

    #[test]
    fn ntp_clock_counts_seconds_and_fractions() {
        assert_eq!(ntp(Duration::from_millis(1500)), (1 << 32) | (1 << 31));
        assert_eq!(frames_to_duration(44_100), Duration::from_secs(1));
        assert_eq!(duration_to_frames(Duration::from_millis(500)), 22_050);
        let clock = Clock::new();
        let later = clock.start + Duration::from_secs(2);
        assert_eq!(clock.ntp(later) - clock.ntp(clock.start), 2 << 32);
    }
}
