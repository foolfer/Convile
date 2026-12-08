//! Audio conversions, built in: decoding with Symphonia (MP3, AAC/M4A, ALAC,
//! FLAC, WAV, AIFF, Ogg Vorbis, and the audio track of MP4/MOV videos), and
//! encoding to MP3 (LAME), Ogg Vorbis (libvorbis), FLAC and WAV.
//!
//! Audio is streamed packet by packet, so an hour-long recording never has to
//! fit in memory as raw samples. Title, artist, album, year, genre, track
//! number and cover art are carried over to MP3, Ogg and FLAC.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey, StandardVisualKey};
use symphonia::core::probe::Hint;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ------------------------------------------------------------ tags

#[derive(Default, Debug, Clone)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
    pub track: Option<String>,
    /// (MIME type, bytes) of the front cover.
    pub cover: Option<(String, Vec<u8>)>,
}

impl Tags {
    fn absorb(&mut self, rev: &MetadataRevision) {
        for tag in rev.tags() {
            let Some(key) = tag.std_key else { continue };
            let slot = match key {
                StandardTagKey::TrackTitle => &mut self.title,
                StandardTagKey::Artist => &mut self.artist,
                StandardTagKey::Album => &mut self.album,
                StandardTagKey::AlbumArtist => &mut self.album_artist,
                StandardTagKey::Date | StandardTagKey::ReleaseDate => &mut self.date,
                StandardTagKey::Genre => &mut self.genre,
                StandardTagKey::TrackNumber => &mut self.track,
                _ => continue,
            };
            let value = tag.value.to_string();
            if slot.is_none() && !value.trim().is_empty() {
                *slot = Some(value.trim().to_string());
            }
        }
        if self.cover.is_none() {
            let visuals = rev.visuals();
            let front = visuals
                .iter()
                .find(|v| v.usage == Some(StandardVisualKey::FrontCover))
                .or_else(|| visuals.first());
            if let Some(v) = front {
                self.cover = Some((v.media_type.clone(), v.data.to_vec()));
            }
        }
    }

    fn pairs(&self) -> Vec<(&'static str, &str)> {
        [
            ("TITLE", &self.title),
            ("ARTIST", &self.artist),
            ("ALBUM", &self.album),
            ("ALBUMARTIST", &self.album_artist),
            ("DATE", &self.date),
            ("GENRE", &self.genre),
            ("TRACKNUMBER", &self.track),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.as_deref().map(|v| (k, v)))
        .collect()
    }
}

// ------------------------------------------------------------ decoding

pub struct AudioReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_buf: Option<SampleBuffer<f32>>,
    pending: Option<Vec<f32>>,
    pub channels: usize,
    pub rate: u32,
    /// Bits per sample of the source, if it is lossless (WAV/FLAC/ALAC/AIFF).
    pub bits: Option<u32>,
    pub tags: Tags,
}

impl AudioReader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(err)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut probed = symphonia::default::get_probe()
            .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
            .map_err(|e| format!("Can't read this audio file ({e})"))?;

        let mut tags = Tags::default();
        if let Some(rev) = probed.metadata.get().as_ref().and_then(|m| m.current().cloned()) {
            tags.absorb(&rev);
        }
        let mut format = probed.format;
        if let Some(rev) = format.metadata().current() {
            tags.absorb(rev);
        }

        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or("This file has no audio in it")?;
        let track_id = track.id;
        let params = track.codec_params.clone();
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|_| "This file's audio codec isn't supported".to_string())?;
        let lossless_bits = params.bits_per_sample.filter(|_| {
            !matches!(
                params.codec,
                symphonia::core::codecs::CODEC_TYPE_MP3
                    | symphonia::core::codecs::CODEC_TYPE_AAC
                    | symphonia::core::codecs::CODEC_TYPE_VORBIS
            )
        });

        let mut r = AudioReader {
            format,
            decoder,
            track_id,
            sample_buf: None,
            pending: None,
            channels: 0,
            rate: params.sample_rate.unwrap_or(0),
            bits: lossless_bits,
            tags,
        };
        // Decode the first block now: some formats only reveal the channel
        // layout once decoding starts, and encoders need it up front.
        let first = r.decode_next()?.ok_or("This file has no audio in it")?;
        r.pending = Some(first);
        if r.channels == 0 || r.rate == 0 {
            return Err("Couldn't work out the audio format".into());
        }
        Ok(r)
    }

    fn decode_next(&mut self) -> Result<Option<Vec<f32>>, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None)
                }
                Err(SymError::ResetRequired) => return Ok(None),
                Err(e) => return Err(format!("Couldn't read the audio: {e}")),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let frames = decoded.frames();
                    if frames == 0 {
                        continue;
                    }
                    self.channels = spec.channels.count();
                    self.rate = spec.rate;
                    let cap = decoded.capacity() as u64;
                    let buf = match &mut self.sample_buf {
                        Some(b) if b.capacity() >= decoded.capacity() * spec.channels.count() => b,
                        _ => self.sample_buf.insert(SampleBuffer::<f32>::new(cap, spec)),
                    };
                    buf.copy_interleaved_ref(decoded);
                    return Ok(Some(buf.samples().to_vec()));
                }
                // A damaged frame: skip it, like media players do.
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => return Err(format!("Couldn't decode the audio: {e}")),
            }
        }
    }

    /// Next block of interleaved samples in -1.0..=1.0, or None at the end.
    pub fn next_block(&mut self) -> Result<Option<Vec<f32>>, String> {
        if let Some(p) = self.pending.take() {
            return Ok(Some(p));
        }
        self.decode_next()
    }
}

/// Folds any channel layout into at most `max` channels (1 or 2).
fn fold_channels(block: &[f32], channels: usize, max: usize) -> Vec<f32> {
    if channels <= max {
        return block.to_vec();
    }
    let frames = block.len() / channels;
    let mut out = Vec::with_capacity(frames * max);
    for f in block.chunks_exact(channels) {
        if max == 1 {
            out.push(f.iter().sum::<f32>() / channels as f32);
        } else {
            // Even-numbered channels lean left, odd ones right.
            let (mut l, mut r, mut nl, mut nr) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (i, s) in f.iter().enumerate() {
                if i % 2 == 0 {
                    l += s;
                    nl += 1.0;
                } else {
                    r += s;
                    nr += 1.0;
                }
            }
            out.push(l / nl);
            out.push(r / nr.max(1.0));
        }
    }
    out
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn to_i24(s: f32) -> i32 {
    (s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32
}

// ------------------------------------------------------------ encoders

pub fn convert(input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let reader = AudioReader::open(input)?;
    let result = match target {
        "mp3" => to_mp3(reader, output),
        "ogg" => to_ogg(reader, output),
        "flac" => to_flac(reader, output),
        "wav" => to_wav(reader, output),
        _ => Err(format!("Unknown audio format {target}")),
    };
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn to_wav(mut r: AudioReader, output: &Path) -> Result<(), String> {
    let wide = r.bits.is_some_and(|b| b > 16);
    let spec = hound::WavSpec {
        channels: r.channels as u16,
        sample_rate: r.rate,
        bits_per_sample: if wide { 24 } else { 16 },
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(output, spec).map_err(err)?;
    while let Some(block) = r.next_block()? {
        for s in block {
            if wide {
                w.write_sample(to_i24(s)).map_err(err)?;
            } else {
                w.write_sample(to_i16(s)).map_err(err)?;
            }
        }
    }
    w.finalize().map_err(err)
}

fn to_mp3(mut r: AudioReader, output: &Path) -> Result<(), String> {
    use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, InterleavedPcm, MonoPcm, Quality, VbrMode};

    let ch = r.channels.min(2);
    let lame = |e: mp3lame_encoder::BuildError| format!("MP3 encoder: {e:?}");
    let mut enc = Builder::new()
        .ok_or("Couldn't start the MP3 encoder")?
        .with_num_channels(ch as u8)
        .map_err(lame)?
        .with_sample_rate(r.rate)
        .map_err(lame)?
        .with_vbr_mode(VbrMode::Off)
        .map_err(lame)?
        .with_brate(if ch == 1 { Bitrate::Kbps128 } else { Bitrate::Kbps256 })
        .map_err(lame)?
        .with_quality(Quality::NearBest)
        .map_err(lame)?
        .build()
        .map_err(lame)?;

    let mut file = BufWriter::new(File::create(output).map_err(err)?);
    let mut out = Vec::new();
    while let Some(block) = r.next_block()? {
        let pcm = fold_channels(&block, r.channels, ch);
        let frames = pcm.len() / ch;
        out.clear();
        out.reserve(mp3lame_encoder::max_required_buffer_size(frames));
        let res = if ch == 1 {
            enc.encode_to_vec(MonoPcm(pcm.as_slice()), &mut out)
        } else {
            enc.encode_to_vec(InterleavedPcm(pcm.as_slice()), &mut out)
        };
        res.map_err(|e| format!("MP3 encoder: {e:?}"))?;
        file.write_all(&out).map_err(err)?;
    }
    out.clear();
    out.reserve(7200);
    enc.flush_to_vec::<FlushNoGap>(&mut out)
        .map_err(|e| format!("MP3 encoder: {e:?}"))?;
    file.write_all(&out).map_err(err)?;
    file.flush().map_err(err)?;
    drop(file);

    write_id3(&r.tags, output)
}

fn write_id3(tags: &Tags, output: &Path) -> Result<(), String> {
    use id3::{frame, Tag, TagLike, Version};

    let pairs = tags.pairs();
    if pairs.is_empty() && tags.cover.is_none() {
        return Ok(());
    }
    let mut t = Tag::new();
    if let Some(v) = &tags.title {
        t.set_title(v);
    }
    if let Some(v) = &tags.artist {
        t.set_artist(v);
    }
    if let Some(v) = &tags.album {
        t.set_album(v);
    }
    if let Some(v) = &tags.album_artist {
        t.set_album_artist(v);
    }
    if let Some(v) = &tags.genre {
        t.set_genre(v);
    }
    if let Some(v) = &tags.date {
        t.set_text("TDRC", v);
    }
    if let Some(n) = tags.track.as_ref().and_then(|s| s.split('/').next()?.trim().parse::<u32>().ok()) {
        t.set_track(n);
    }
    if let Some((mime, data)) = &tags.cover {
        t.add_frame(frame::Picture {
            mime_type: mime.clone(),
            picture_type: frame::PictureType::CoverFront,
            description: String::new(),
            data: data.clone(),
        });
    }
    t.write_to_path(output, Version::Id3v24)
        .map_err(|e| format!("Couldn't write the song info: {e}"))
}

fn to_ogg(mut r: AudioReader, output: &Path) -> Result<(), String> {
    use std::num::{NonZeroU32, NonZeroU8};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

    let ch = r.channels.min(2);
    let file = BufWriter::new(File::create(output).map_err(err)?);
    let rate = NonZeroU32::new(r.rate).ok_or("Bad sample rate")?;
    let chans = NonZeroU8::new(ch as u8).ok_or("No audio channels")?;
    let serial = (r.rate as i32) ^ 0x434F_4E56;

    let mut builder = VorbisEncoderBuilder::new_with_serial(rate, chans, file, serial);
    builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
        target_quality: 0.6,
    });
    builder.comment_tags(r.tags.pairs()).map_err(err)?;
    let mut enc = builder.build().map_err(err)?;

    let mut planar: Vec<Vec<f32>> = vec![Vec::new(); ch];
    while let Some(block) = r.next_block()? {
        let pcm = fold_channels(&block, r.channels, ch);
        for p in planar.iter_mut() {
            p.clear();
        }
        for frame in pcm.chunks_exact(ch) {
            for (c, s) in frame.iter().enumerate() {
                planar[c].push(*s);
            }
        }
        enc.encode_audio_block(&planar).map_err(err)?;
    }
    let mut file = enc.finish().map_err(err)?;
    file.flush().map_err(err)
}

/// Feeds decoded audio to the FLAC encoder as integer samples.
struct FlacSource {
    reader: AudioReader,
    bits: usize,
    leftover: Vec<i32>,
    error: Option<String>,
}

impl flacenc::source::Source for FlacSource {
    fn channels(&self) -> usize {
        self.reader.channels
    }
    fn bits_per_sample(&self) -> usize {
        self.bits
    }
    fn sample_rate(&self) -> usize {
        self.reader.rate as usize
    }
    fn read_samples<F: flacenc::source::Fill>(
        &mut self,
        block_size: usize,
        dest: &mut F,
    ) -> Result<usize, flacenc::error::SourceError> {
        let ch = self.reader.channels;
        let want = block_size * ch;
        while self.leftover.len() < want {
            match self.reader.next_block() {
                Ok(Some(block)) => {
                    let wide = self.bits == 24;
                    self.leftover.extend(
                        block
                            .iter()
                            .map(|&s| if wide { to_i24(s) } else { to_i16(s) as i32 }),
                    );
                }
                Ok(None) => break,
                Err(e) => {
                    self.error = Some(e);
                    break;
                }
            }
        }
        let take = self.leftover.len().min(want);
        let take = take - take % ch;
        let chunk: Vec<i32> = self.leftover.drain(..take).collect();
        dest.fill_interleaved(&chunk)?;
        Ok(take / ch)
    }
}

fn to_flac(r: AudioReader, output: &Path) -> Result<(), String> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    if r.channels > 8 {
        return Err("FLAC supports at most 8 channels".into());
    }
    let bits = if r.bits.is_some_and(|b| b > 16) { 24 } else { 16 };
    let tags = r.tags.clone();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| format!("FLAC encoder: {e:?}"))?;
    let mut src = FlacSource { reader: r, bits, leftover: Vec::new(), error: None };
    let stream = flacenc::encode_with_fixed_block_size(&config, &mut src, config.block_size)
        .map_err(|e| format!("FLAC encoder: {e}"))?;
    if let Some(e) = src.error {
        return Err(e);
    }
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| format!("FLAC encoder: {e:?}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // STREAMINFO's "minimum block size" must not count the (shorter) last
    // block, or strict decoders treat the stream as variable-blocksize and
    // fail. Every block but the last has the fixed size, so copy the maximum.
    if bytes.len() > 12 && &bytes[..4] == b"fLaC" && bytes[4] & 0x7F == 0 {
        bytes.copy_within(10..12, 8);
    }
    std::fs::write(output, bytes).map_err(err)?;

    let pairs = tags.pairs();
    if pairs.is_empty() && tags.cover.is_none() {
        return Ok(());
    }
    let mut t = metaflac::Tag::read_from_path(output).map_err(err)?;
    for (k, v) in pairs {
        t.set_vorbis(k, vec![v]);
    }
    if let Some((mime, data)) = tags.cover {
        t.add_picture(mime, metaflac::block::PictureType::CoverFront, data);
    }
    t.save().map_err(|e| format!("Couldn't write the song info: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of a stereo 440/660 Hz tone as a 24-bit WAV.
    pub(super) fn tone(dir: &Path) -> std::path::PathBuf {
        let p = dir.join("tone.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&p, spec).unwrap();
        for i in 0..44_100 {
            let t = i as f32 / 44_100.0;
            w.write_sample(to_i24((t * 440.0 * std::f32::consts::TAU).sin() * 0.5)).unwrap();
            w.write_sample(to_i24((t * 660.0 * std::f32::consts::TAU).sin() * 0.5)).unwrap();
        }
        w.finalize().unwrap();
        p
    }

    fn frames(path: &Path) -> (usize, usize, u32) {
        let mut r = AudioReader::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (ch, rate) = (r.channels, r.rate);
        let mut n = 0;
        while let Some(b) = r.next_block().unwrap() {
            n += b.len() / ch;
        }
        (n, ch, rate)
    }

    #[test]
    fn wav_converts_to_every_format_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let src = tone(dir.path());
        for t in ["mp3", "ogg", "flac", "wav"] {
            let out = dir.path().join(format!("out.{t}"));
            convert(&src, &out, t).unwrap_or_else(|e| panic!("{t}: {e}"));
            let (n, ch, rate) = frames(&out);
            assert_eq!((ch, rate), (2, 44_100), "{t}");
            // Lossy codecs may pad a little; length must stay about 1 s.
            assert!((43_000..=46_500).contains(&n), "{t}: {n} frames");
        }
        // FLAC keeps the 24-bit depth losslessly.
        let r = AudioReader::open(&dir.path().join("out.flac")).unwrap();
        assert_eq!(r.bits, Some(24));
    }

    #[test]
    fn tags_survive_mp3_to_flac() {
        let dir = tempfile::tempdir().unwrap();
        let src = tone(dir.path());
        let mp3 = dir.path().join("a.mp3");
        convert(&src, &mp3, "mp3").unwrap();
        let tags = Tags {
            title: Some("Пісня".into()),
            artist: Some("Artist".into()),
            ..Default::default()
        };
        write_id3(&tags, &mp3).unwrap();

        let flac = dir.path().join("a.flac");
        convert(&mp3, &flac, "flac").unwrap();
        let t = metaflac::Tag::read_from_path(&flac).unwrap();
        let title: Vec<_> = t.get_vorbis("TITLE").unwrap().collect();
        assert_eq!(title, vec!["Пісня"]);
    }

    #[test]
    fn surround_folds_to_stereo() {
        let six = [0.6, 0.2, 0.6, 0.2, 0.6, 0.2];
        assert_eq!(fold_channels(&six, 6, 2), vec![0.6, 0.2]);
        assert_eq!(fold_channels(&[0.2, 0.4], 2, 1), vec![0.3]);
    }
}
