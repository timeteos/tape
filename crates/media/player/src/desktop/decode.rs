use std::{collections::VecDeque, fs::File};

use rubato::{FftFixedInOut, Resampler};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
    units::{Time, TimeBase},
};

use crate::Item;

/// A streaming decoder. Only a few packets and one resampling block stay in memory.
pub(super) struct Audio {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    time_base: TimeBase,
    duration_ts: Option<u64>,
    source_skip: usize,
    source_rate: u32,
    rate: u32,
    channels: usize,
    input: Vec<VecDeque<f32>>,
    resampler: Option<FftFixedInOut<f32>>,
    skip: usize,
    source_frames: usize,
    output_frames: usize,
    eof: bool,
    pub samples: VecDeque<f32>,
}

impl Audio {
    pub fn open(item: &Item, rate: u32, channels: usize) -> Result<Self, String> {
        let file = File::open(&item.path).map_err(|e| e.to_string())?;
        let mut hint = Hint::new();
        if let Some(ext) = item.path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                MediaSourceStream::new(Box::new(file), Default::default()),
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let track = probed.format.default_track().ok_or("no audio track")?;
        let source_rate = track
            .codec_params
            .sample_rate
            .ok_or("missing sample rate")?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| e.to_string())?;
        let resampler = if source_rate != rate {
            Some(
                FftFixedInOut::new(source_rate as usize, rate as usize, 1024, channels)
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        let skip = resampler.as_ref().map_or(0, |r| r.output_delay());
        let time_base = track
            .codec_params
            .time_base
            .unwrap_or(TimeBase::new(1, source_rate));
        let duration_ts = track.codec_params.n_frames;
        let mut audio = Self {
            track: track.id,
            format: probed.format,
            decoder,
            time_base,
            duration_ts,
            source_skip: 0,
            source_rate,
            rate,
            channels,
            input: vec![VecDeque::new(); channels],
            resampler,
            skip,
            source_frames: 0,
            output_frames: 0,
            eof: false,
            samples: VecDeque::new(),
        };
        audio.refill()?;
        if audio.samples.is_empty() {
            return Err("empty audio track".into());
        }
        Ok(audio)
    }

    /// Seeks to a file timestamp, then discards only the packet prefix before
    /// the requested sample. No audio before that packet is decoded.
    pub fn seek(&mut self, frame: usize) -> Result<usize, String> {
        let mut time = Time::new(
            frame as u64 / u64::from(self.rate),
            (frame as u64 % u64::from(self.rate)) as f64 / f64::from(self.rate),
        );
        if let Some(duration) = self.duration_ts {
            let target = self.time_base.calc_timestamp(time).min(duration);
            time = self.time_base.calc_time(target);
        }
        let reached = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track),
                },
            )
            .map_err(|e| e.to_string())?;
        self.decoder.reset();
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
        self.skip = self.resampler.as_ref().map_or(0, |r| r.output_delay());
        self.source_skip = self.timestamp_frames(
            reached.required_ts.saturating_sub(reached.actual_ts),
            self.source_rate,
        );
        for channel in &mut self.input {
            channel.clear();
        }
        self.samples.clear();
        self.source_frames = 0;
        self.output_frames = 0;
        self.eof = false;
        Ok(self.timestamp_frames(reached.required_ts, self.rate))
    }
    fn timestamp_frames(&self, ts: u64, rate: u32) -> usize {
        (u128::from(ts) * u128::from(self.time_base.numer) * u128::from(rate)
            / u128::from(self.time_base.denom))
        .min(usize::MAX as u128) as usize
    }
    pub fn buffered_samples(&self) -> usize {
        self.samples.len()
            + self.input.iter().map(VecDeque::len).sum::<usize>()
            + self.resampler.as_ref().map_or(0, |r| {
                self.channels * (r.input_frames_max() + r.output_frames_max())
            })
    }

    pub fn refill(&mut self) -> Result<(), String> {
        if !self.samples.is_empty() {
            return Ok(());
        }
        let needed = self
            .resampler
            .as_ref()
            .map_or(1024, |r| r.input_frames_next());
        while !self.eof && self.input[0].len() < needed {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.eof = true;
                    break;
                }
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = self.decoder.decode(&packet).map_err(|e| e.to_string())?;
            if decoded.spec().rate != self.source_rate {
                return Err("sample rate changed within track".into());
            }
            let source_channels = decoded.spec().channels.count();
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
            buffer.copy_interleaved_ref(decoded);
            for frame in buffer.samples().chunks_exact(source_channels) {
                if self.source_skip > 0 {
                    self.source_skip -= 1;
                    continue;
                }
                for ch in 0..self.channels {
                    self.input[ch].push_back(if source_channels == 1 {
                        frame[0]
                    } else {
                        frame.get(ch).copied().unwrap_or(0.0)
                    });
                }
                self.source_frames += 1;
            }
        }
        let target = (self.source_frames as u64 * u64::from(self.rate)
            / u64::from(self.source_rate)) as usize;
        if self.eof && self.output_frames >= target {
            return Ok(());
        }
        let count = self.input[0].len().min(needed);
        let input: Vec<Vec<f32>> = self
            .input
            .iter_mut()
            .map(|channel| {
                let mut block: Vec<_> = channel.drain(..count).collect();
                block.resize(needed, 0.0);
                block
            })
            .collect();
        let output = if let Some(r) = &mut self.resampler {
            r.process(&input, None).map_err(|e| e.to_string())?
        } else {
            input
        };
        for frame in 0..output[0].len() {
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            if self.eof && self.output_frames >= target {
                break;
            }
            for channel in &output {
                self.samples.push_back(channel[frame]);
            }
            self.output_frames += 1;
        }
        // The filter delay may consume the whole first block.
        if self.samples.is_empty() && (!self.eof || self.output_frames < target) {
            self.refill()?;
        }
        Ok(())
    }
}
