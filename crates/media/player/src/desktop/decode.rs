use std::{collections::VecDeque, fs::File};

use rubato::{FftFixedInOut, Resampler};
use symphonia::core::{
    audio::{Channels, Position},
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
    units::{TimeBase, Timestamp},
};

use crate::Item;

/// A streaming decoder. Only a few packets and one resampling block stay in memory.
pub(super) struct Audio {
    #[cfg(test)]
    pub(super) panic_on_decode: bool,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    time_base: TimeBase,
    start_ts: Timestamp,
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
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                MediaSourceStream::new(Box::new(file), Default::default()),
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or("no audio track")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .ok_or("missing audio codec parameters")?;
        let source_rate = params.sample_rate.ok_or("missing sample rate")?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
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
            .time_base
            .or_else(|| TimeBase::try_from_recip(source_rate))
            .ok_or("invalid sample rate")?;
        let mut audio = Self {
            #[cfg(test)]
            panic_on_decode: false,
            track: track.id,
            start_ts: track.start_ts,
            duration_ts: track.duration.map(|duration| duration.get()),
            format,
            decoder,
            time_base,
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
        #[cfg(test)]
        assert!(!self.panic_on_decode, "injected decoder panic");
        // Convert with integers first. A float round-trip through seconds
        // can otherwise move an exact PCM seek back by one sample.
        let target = (frame as u128 * u128::from(self.time_base.denom.get())
            / (u128::from(self.rate) * u128::from(self.time_base.numer.get())))
        .min(u128::from(u64::MAX)) as u64;
        let target = self
            .duration_ts
            .map_or(target, |duration| target.min(duration));
        let absolute =
            (i128::from(self.start_ts.get()) + i128::from(target)).min(i128::from(i64::MAX)) as i64;
        let reached = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Timestamp {
                    ts: Timestamp::new(absolute),
                    track_id: self.track,
                },
            )
            .map_err(|e| e.to_string())?;
        self.decoder.reset();
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
        self.skip = self.resampler.as_ref().map_or(0, |r| r.output_delay());
        // The decoder trims any preroll before the playable start.
        let actual = reached.actual_ts.max(self.start_ts);
        self.source_skip = self.timestamp_frames(
            (i128::from(absolute) - i128::from(actual.get())).max(0) as u64,
            self.source_rate,
        );
        for channel in &mut self.input {
            channel.clear();
        }
        self.samples.clear();
        self.source_frames = 0;
        self.output_frames = 0;
        self.eof = false;
        Ok(self.timestamp_frames(target, self.rate))
    }
    fn timestamp_frames(&self, ts: u64, rate: u32) -> usize {
        (u128::from(ts) * u128::from(self.time_base.numer.get()) * u128::from(rate)
            / u128::from(self.time_base.denom.get()))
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
        #[cfg(test)]
        assert!(!self.panic_on_decode, "injected decoder panic");
        if !self.samples.is_empty() {
            return Ok(());
        }
        let needed = self
            .resampler
            .as_ref()
            .map_or(1024, |r| r.input_frames_next());
        while !self.eof && self.input[0].len() < needed {
            let Some(packet) = self.format.next_packet().map_err(|e| e.to_string())? else {
                self.eof = true;
                break;
            };
            if packet.track_id != self.track {
                continue;
            }
            let decoded = self.decoder.decode(&packet).map_err(|e| e.to_string())?;
            if decoded.spec().rate() != self.source_rate {
                return Err("sample rate changed within track".into());
            }
            let channels = decoded.spec().channels();
            let source_channels = channels.count();
            let layout = match channels {
                Channels::Positioned(positions) => *positions,
                _ => Position::from_count(source_channels as u32)
                    .ok_or("unsupported channel layout")?,
            };
            if source_channels == 0 {
                return Err("missing audio channels".into());
            }
            let mut buffer = Vec::new();
            decoded.copy_to_vec_interleaved(&mut buffer);
            let mut mixed = vec![0.0; self.channels];
            for frame in buffer.chunks_exact(source_channels) {
                if self.source_skip > 0 {
                    self.source_skip -= 1;
                    continue;
                }
                super::mix::mix(frame, layout, &mut mixed);
                for (channel, value) in self.input.iter_mut().zip(&mixed) {
                    channel.push_back(*value);
                }
                self.source_frames += 1;
            }
        }
        let target = (self.source_frames as u64 * u64::from(self.rate)
            + u64::from(self.source_rate) / 2)
            / u64::from(self.source_rate);
        let target = target as usize;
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
