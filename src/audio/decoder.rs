use crate::api::hls::{HlsEncryptionMethod, HlsKeyInfo};
use aes::cipher::{BlockModeDecrypt, KeyIvInit, StreamCipher, block_padding::Pkcs7};
use anyhow::{Result, anyhow};
use crossbeam_channel::Receiver;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes128CtrBe = ctr::Ctr128BE<aes::Aes128>;

#[derive(Debug, Clone)]
pub struct DecodedAudio {
    /// Interleaved stereo f32 PCM samples (L, R, L, R, ...)
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// Blocking channel-fed non-seekable `MediaSource` that lets ONE Symphonia `FormatReader` +
/// `AudioDecoder` decode an entire multi-segment HLS track seamlessly with zero MDCT/priming resets.
pub struct ChannelMediaSource {
    rx: Receiver<Vec<u8>>,
    current: Vec<u8>,
    offset: usize,
    eof: bool,
}

impl ChannelMediaSource {
    pub fn new(rx: Receiver<Vec<u8>>) -> Self {
        Self {
            rx,
            current: Vec::new(),
            offset: 0,
            eof: false,
        }
    }
}

impl Read for ChannelMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.eof {
            return Ok(0);
        }

        while self.offset >= self.current.len() {
            match self.rx.recv() {
                Ok(chunk) if chunk.is_empty() => continue,
                Ok(chunk) => {
                    self.current = chunk;
                    self.offset = 0;
                }
                Err(_) => {
                    self.eof = true;
                    return Ok(0);
                }
            }
        }

        let avail = self.current.len() - self.offset;
        let to_copy = avail.min(buf.len());
        buf[..to_copy].copy_from_slice(&self.current[self.offset..self.offset + to_copy]);
        self.offset += to_copy;
        Ok(to_copy)
    }
}

impl Seek for ChannelMediaSource {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ChannelMediaSource is a forward-only streaming source",
        ))
    }
}

impl MediaSource for ChannelMediaSource {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// Continuous stateful stereo linear resampler.
///
/// Preserves fractional `phase` and the previous stereo sample across packet/chunk boundaries
/// so streamed output is mathematically identical to resampling one contiguous buffer (zero clicks!).
#[derive(Debug, Clone)]
pub struct StereoResampler {
    src_rate: u32,
    dst_rate: u32,
    phase: f64,
    prev_l: f32,
    prev_r: f32,
    has_prev: bool,
}

impl StereoResampler {
    pub fn new(src_rate: u32, dst_rate: u32) -> Self {
        Self {
            src_rate,
            dst_rate,
            phase: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            has_prev: false,
        }
    }

    /// Updates the source sample rate if a stream announces a different rate after header decode.
    pub fn set_src_rate(&mut self, src_rate: u32) {
        if src_rate > 0 && src_rate != self.src_rate {
            self.src_rate = src_rate;
        }
    }

    /// Resamples `input` (interleaved stereo f32) and appends output stereo frames to `out`.
    pub fn process_into(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let n_frames = input.len() / 2;
        if n_frames == 0 {
            return;
        }
        if self.src_rate == self.dst_rate || self.src_rate == 0 || self.dst_rate == 0 {
            out.extend_from_slice(&input[..n_frames * 2]);
            self.prev_l = input[(n_frames - 1) * 2];
            self.prev_r = input[(n_frames - 1) * 2 + 1];
            self.has_prev = true;
            return;
        }

        let step = self.src_rate as f64 / self.dst_rate as f64;
        let est_frames = ((n_frames as f64) / step).ceil() as usize + 2;
        out.reserve(est_frames * 2);

        // Interpolate across the boundary between previous chunk's last frame (-1) and current chunk's frame 0.
        if self.has_prev {
            while self.phase < 0.0 {
                let frac = (self.phase + 1.0).clamp(0.0, 1.0) as f32;
                let l = self.prev_l + (input[0] - self.prev_l) * frac;
                let r = self.prev_r + (input[1] - self.prev_r) * frac;
                out.push(l);
                out.push(r);
                self.phase += step;
            }
        }

        // Interpolate within the current chunk (0 .. n_frames - 1).
        let limit = (n_frames - 1) as f64;
        while self.phase < limit {
            let idx = self.phase.floor() as usize;
            let frac = (self.phase - idx as f64) as f32;
            let i0 = idx * 2;
            let i1 = (idx + 1) * 2;
            let l = input[i0] + (input[i1] - input[i0]) * frac;
            let r = input[i0 + 1] + (input[i1 + 1] - input[i0 + 1]) * frac;
            out.push(l);
            out.push(r);
            self.phase += step;
        }

        // Save last frame of this chunk as index -1 for the next chunk.
        self.prev_l = input[(n_frames - 1) * 2];
        self.prev_r = input[(n_frames - 1) * 2 + 1];
        self.has_prev = true;
        self.phase -= n_frames as f64;
    }

    /// Flushes the final trailing sample at end-of-stream.
    pub fn flush_into(&mut self, out: &mut Vec<f32>) {
        if !self.has_prev
            || self.src_rate == self.dst_rate
            || self.src_rate == 0
            || self.dst_rate == 0
        {
            return;
        }
        if self.phase < 0.0 {
            out.push(self.prev_l);
            out.push(self.prev_r);
            self.phase = 0.0;
        }
    }
}

/// Decrypts an HLS segment encrypted with AES-128-CBC or AES-128-CTR per RFC 8216.
pub fn decrypt_hls_segment(
    raw: &[u8],
    key_info: &HlsKeyInfo,
    media_sequence: u64,
) -> Result<Vec<u8>> {
    let iv = key_info.explicit_iv.unwrap_or_else(|| {
        let mut seq_iv = [0u8; 16];
        seq_iv[8..16].copy_from_slice(&media_sequence.to_be_bytes());
        seq_iv
    });

    match key_info.method {
        HlsEncryptionMethod::None => Ok(raw.to_vec()),
        HlsEncryptionMethod::Aes128Cbc => {
            if raw.is_empty() || raw.len() % 16 != 0 {
                // Some segments may not be block-aligned if already clear; return as-is if clearly audio header
                if looks_like_clear_audio(raw) {
                    return Ok(raw.to_vec());
                }
                return Err(anyhow!(
                    "AES-128-CBC segment size {} is not a multiple of 16",
                    raw.len()
                ));
            }
            let mut buf = raw.to_vec();
            let dec = Aes128CbcDec::new(&key_info.key_bytes.into(), &iv.into());
            match dec.decrypt_padded::<Pkcs7>(&mut buf) {
                Ok(plain) => Ok(plain.to_vec()),
                Err(_) => {
                    // Fallback: raw CBC without PKCS7 unpadding in case stream uses zero/no padding
                    let mut buf2 = raw.to_vec();
                    let mut dec2 = Aes128CbcDec::new(&key_info.key_bytes.into(), &iv.into());
                    for chunk in buf2.chunks_exact_mut(16) {
                        if let Ok(block) = <&mut aes::cipher::Block<aes::Aes128>>::try_from(chunk) {
                            dec2.decrypt_block(block);
                        }
                    }
                    Ok(buf2)
                }
            }
        }
        HlsEncryptionMethod::Aes128Ctr => {
            let mut buf = raw.to_vec();
            let mut cipher = Aes128CtrBe::new(&key_info.key_bytes.into(), &iv.into());
            cipher.apply_keystream(&mut buf);
            Ok(buf)
        }
    }
}

/// Prepares a decrypted HLS segment for continuous concatenation into a single streaming decoder:
/// - If MPEG-TS, extracts the elementary audio PES stream.
/// - If raw packed ADTS AAC / MP3 with an HLS ID3v2 timestamp header, strips the ID3v2 tag on
///   continuation segments so raw elementary frames concatenate cleanly without sync hiccups.
pub fn prepare_hls_segment_for_stream(
    clear_bytes: Vec<u8>,
    is_fmp4: bool,
    strip_id3: bool,
) -> Vec<u8> {
    if is_fmp4 {
        return clear_bytes;
    }
    let bytes = if is_mpeg_ts(&clear_bytes) {
        extract_audio_from_mpeg_ts(&clear_bytes)
    } else {
        clear_bytes
    };
    if strip_id3 {
        let stripped = strip_leading_id3v2(&bytes);
        if stripped.len() != bytes.len() && !stripped.is_empty() {
            return stripped.to_vec();
        }
    }
    bytes
}

/// Strips a leading ID3v2 tag (RFC 8216 packed-audio timestamp header) if present.
pub fn strip_leading_id3v2(data: &[u8]) -> &[u8] {
    let mut slice = data;
    while slice.len() >= 10 && &slice[0..3] == b"ID3" {
        let flags = slice[5];
        let size = (((slice[6] & 0x7F) as usize) << 21)
            | (((slice[7] & 0x7F) as usize) << 14)
            | (((slice[8] & 0x7F) as usize) << 7)
            | ((slice[9] & 0x7F) as usize);
        let footer = if (flags & 0x10) != 0 { 10 } else { 0 };
        let total = 10 + size + footer;
        if total <= slice.len() {
            slice = &slice[total..];
        } else {
            break;
        }
    }
    slice
}

/// Builds the most accurate Symphonia `Hint` by checking magic bytes first, then MIME/URL hints.
pub fn build_format_hint(
    first_bytes: &[u8],
    has_init_segment: bool,
    mime_hint: &str,
    url_hint: &str,
) -> Hint {
    let mut hint = Hint::new();
    let body = strip_leading_id3v2(first_bytes);

    if has_init_segment
        || (body.len() >= 8
            && (&body[4..8] == b"ftyp" || &body[4..8] == b"styp" || &body[4..8] == b"moof"))
    {
        hint.with_extension("mp4");
        return hint;
    }
    if body.len() >= 4 && &body[0..4] == b"OggS" {
        hint.with_extension("ogg");
        return hint;
    }
    if body.len() >= 4 && &body[0..4] == b"fLaC" {
        hint.with_extension("flac");
        return hint;
    }
    if body.len() >= 12 && &body[0..4] == b"RIFF" && &body[8..12] == b"WAVE" {
        hint.with_extension("wav");
        return hint;
    }
    // ADTS AAC sync word: 0xFFF0..0xFFF1 or 0xFFF8..0xFFF9 (layer bits == 00)
    if body.len() >= 2 && body[0] == 0xFF && (body[1] & 0xF6) == 0xF0 {
        hint.with_extension("aac");
        return hint;
    }
    // MPEG audio (MP3/MP2) sync word: 0xFFE0 with non-zero layer bits
    if body.len() >= 2 && body[0] == 0xFF && (body[1] & 0xE0) == 0xE0 && (body[1] & 0x06) != 0x00 {
        hint.with_extension("mp3");
        return hint;
    }

    let lower_url = url_hint.to_lowercase();
    let lower_mime = mime_hint.to_lowercase();
    if lower_url.contains(".m4s")
        || lower_url.contains(".mp4")
        || lower_url.contains(".m4a")
        || lower_mime.contains("mp4")
    {
        hint.with_extension("mp4");
    } else if lower_url.contains(".aac") || lower_mime.contains("aac") {
        hint.with_extension("aac");
    } else if lower_url.contains(".mp3") || lower_mime.contains("mpeg") {
        hint.with_extension("mp3");
    } else if lower_url.contains(".ogg") || lower_mime.contains("ogg") {
        hint.with_extension("ogg");
    } else if lower_url.contains(".wav") || lower_mime.contains("wav") {
        hint.with_extension("wav");
    }
    hint
}

/// Streams and decodes a continuous [`MediaSource`] using ONE `FormatReader`, ONE `AudioDecoder`,
/// and ONE stateful [`StereoResampler`], invoking `on_pcm(&[f32])` for every resampled stereo packet.
///
/// Returning `false` from `on_pcm` immediately stops decoding (used for instant seek/stop cancellation).
/// Returns total output stereo frames emitted.
pub fn decode_media_source_continuous<F>(
    source: Box<dyn MediaSource>,
    hint: &Hint,
    dst_sample_rate: u32,
    mut on_pcm: F,
) -> Result<u64>
where
    F: FnMut(&[f32]) -> bool,
{
    let mss = MediaSourceStream::new(source, Default::default());
    let fmt_opts = FormatOptions::default();
    let meta_opts = MetadataOptions::default();

    let mut format: Box<dyn FormatReader> = symphonia::default::get_probe()
        .probe(hint, mss, fmt_opts, meta_opts)
        .map_err(|e| anyhow!("Symphonia streaming probe failed: {}", e))?;

    let track = format
        .default_track(TrackType::Audio)
        .or_else(|| format.first_track(TrackType::Audio))
        .ok_or_else(|| anyhow!("No audio track found in media stream"))?;

    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("Missing audio codec parameters"))?
        .clone();

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|e| anyhow!("Failed to create Symphonia audio decoder: {}", e))?;

    let init_rate = audio_params.sample_rate.unwrap_or(44100);
    let mut resampler = StereoResampler::new(init_rate, dst_sample_rate);
    let mut scratch: Vec<f32> = Vec::with_capacity(4096);
    let mut stereo_buf: Vec<f32> = Vec::with_capacity(4096);
    let mut resampled_buf: Vec<f32> = Vec::with_capacity(4608);
    let mut total_out_frames: u64 = 0;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(pkt)) => pkt,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => {
                if total_out_frames > 0 {
                    // Return error so caller knows stream terminated abnormally and can fall back if needed
                    return Err(anyhow!("Stream demux interrupted after {} frames: {}", total_out_frames, e));
                }
                return Err(anyhow!("Stream demux error: {}", e));
            }
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = decoded.spec().clone();
                if spec.rate() > 0 {
                    resampler.set_src_rate(spec.rate());
                }
                let channels = spec.channels().count().max(1);
                scratch.clear();
                decoded.copy_to_vec_interleaved::<f32>(&mut scratch);

                let stereo_slice: &[f32] = if channels == 2 {
                    &scratch
                } else if channels == 1 {
                    stereo_buf.clear();
                    stereo_buf.reserve(scratch.len() * 2);
                    for &s in &scratch {
                        stereo_buf.push(s);
                        stereo_buf.push(s);
                    }
                    &stereo_buf
                } else {
                    stereo_buf.clear();
                    for frame in scratch.chunks_exact(channels) {
                        stereo_buf.push(frame[0]);
                        stereo_buf.push(frame[1]);
                    }
                    &stereo_buf
                };

                resampled_buf.clear();
                resampler.process_into(stereo_slice, &mut resampled_buf);
                if !resampled_buf.is_empty() {
                    total_out_frames += (resampled_buf.len() / 2) as u64;
                    if !on_pcm(&resampled_buf) {
                        return Ok(total_out_frames);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_)) => {
                continue;
            }
            Err(e) => {
                if total_out_frames > 0 {
                    return Err(anyhow!("Stream decode interrupted: {}", e));
                }
                return Err(anyhow!("Stream decode error: {}", e));
            }
        }
    }

    resampled_buf.clear();
    resampler.flush_into(&mut resampled_buf);
    if !resampled_buf.is_empty() {
        total_out_frames += (resampled_buf.len() / 2) as u64;
        let _ = on_pcm(&resampled_buf);
    }

    Ok(total_out_frames)
}

/// Trims leading near-silent encoder priming frames (up to `max_trim_frames`, e.g. 2112 frames for AAC/MP3)
/// used ONLY in per-fragment fallback mode when a codec had to be re-instantiated.
pub fn trim_leading_priming_silence(samples: &[f32], max_trim_frames: usize) -> &[f32] {
    let total_frames = samples.len() / 2;
    let limit = total_frames.min(max_trim_frames);
    let threshold = 1e-4_f32;
    let mut first_active = 0usize;
    while first_active < limit {
        let l = samples[first_active * 2].abs();
        let r = samples[first_active * 2 + 1].abs();
        if l > threshold || r > threshold {
            break;
        }
        first_active += 1;
    }
    &samples[first_active * 2..]
}

/// Applies a 2ms raised-cosine crossfade between `tail` (last `N` stereo samples of previous
/// segment) and the start of `next` (mutating `next` in place), eliminating any click or gap
/// in per-segment fallback decoding.
pub fn apply_cosine_crossfade(tail: &[f32], next: &mut [f32]) {
    let frames = (tail.len() / 2).min(next.len() / 2);
    if frames == 0 {
        return;
    }
    let denom = frames as f32;
    for i in 0..frames {
        let t = (i as f32 + 0.5) / denom;
        let fade_in = 0.5 * (1.0 - (std::f32::consts::PI * t).cos());
        let fade_out = 1.0 - fade_in;
        let idx = i * 2;
        next[idx] = tail[idx] * fade_out + next[idx] * fade_in;
        next[idx + 1] = tail[idx + 1] * fade_out + next[idx + 1] * fade_in;
    }
}

fn looks_like_clear_audio(data: &[u8]) -> bool {
    if data.len() < 4 {
        return false;
    }
    // ID3, MP3/ADTS sync, OggS, fLaC, MPEG-TS 0x47, MP4 ftyp/styp/moof
    &data[0..3] == b"ID3"
        || &data[0..4] == b"OggS"
        || &data[0..4] == b"fLaC"
        || (data[0] == 0xFF && (data[1] & 0xE0) == 0xE0)
        || (data.len() >= 188 && data[0] == 0x47 && data[188] == 0x47)
        || (data.len() >= 8
            && (&data[4..8] == b"ftyp" || &data[4..8] == b"styp" || &data[4..8] == b"moof"))
}

/// Decodes a complete audio buffer (MP3, ADTS AAC, MP4/fMP4, MPEG-TS, OGG, FLAC, WAV) into stereo f32 PCM.
pub fn decode_audio_bytes(
    data: Vec<u8>,
    init_segment: Option<&[u8]>,
    mime_hint: &str,
    url_hint: &str,
) -> Result<DecodedAudio> {
    let combined = if let Some(init) = init_segment {
        let mut buf = Vec::with_capacity(init.len() + data.len());
        buf.extend_from_slice(init);
        buf.extend_from_slice(&data);
        buf
    } else if is_mpeg_ts(&data) {
        extract_audio_from_mpeg_ts(&data)
    } else {
        data
    };

    if combined.is_empty() {
        return Err(anyhow!("Empty audio buffer after demuxing"));
    }

    let hint = build_format_hint(&combined, init_segment.is_some(), mime_hint, url_hint);

    // Try with hint first; if probing fails, retry without hint so Symphonia auto-detects magic bytes.
    let format = match probe_buffer(combined.clone(), &hint) {
        Ok(f) => f,
        Err(_) => probe_buffer(combined, &Hint::new())?,
    };

    decode_format_reader(format)
}

fn probe_buffer(bytes: Vec<u8>, hint: &Hint) -> Result<Box<dyn FormatReader>> {
    let cursor = Cursor::new(bytes);
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());
    let fmt_opts = FormatOptions::default();
    let meta_opts = MetadataOptions::default();
    symphonia::default::get_probe()
        .probe(hint, mss, fmt_opts, meta_opts)
        .map_err(|e| anyhow!("Symphonia probe failed: {}", e))
}

fn decode_format_reader(mut format: Box<dyn FormatReader>) -> Result<DecodedAudio> {
    let track = format
        .default_track(TrackType::Audio)
        .or_else(|| format.first_track(TrackType::Audio))
        .ok_or_else(|| anyhow!("No audio track found in media stream"))?;

    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("Missing audio codec parameters"))?
        .clone();

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|e| anyhow!("Failed to create Symphonia audio decoder: {}", e))?;

    let mut sample_rate = audio_params.sample_rate.unwrap_or(44100);
    let mut out_stereo: Vec<f32> = Vec::new();
    let mut scratch: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(pkt)) => pkt,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) => break,
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = decoded.spec().clone();
                if spec.rate() > 0 {
                    sample_rate = spec.rate();
                }
                let channels = spec.channels().count().max(1);
                scratch.clear();
                decoded.copy_to_vec_interleaved::<f32>(&mut scratch);

                if channels == 2 {
                    out_stereo.extend_from_slice(&scratch);
                } else if channels == 1 {
                    out_stereo.reserve(scratch.len() * 2);
                    for &s in &scratch {
                        out_stereo.push(s);
                        out_stereo.push(s);
                    }
                } else {
                    for frame in scratch.chunks_exact(channels) {
                        out_stereo.push(frame[0]);
                        out_stereo.push(frame[1]);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }

    Ok(DecodedAudio {
        samples: out_stereo,
        sample_rate,
    })
}

/// Convenience one-shot stereo resampler backed by [`StereoResampler`].
pub fn resample_stereo(samples: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if src_rate == dst_rate || samples.len() < 4 || src_rate == 0 || dst_rate == 0 {
        return samples.to_vec();
    }
    let mut resampler = StereoResampler::new(src_rate, dst_rate);
    let mut out = Vec::new();
    resampler.process_into(samples, &mut out);
    resampler.flush_into(&mut out);
    out
}

/// Detects standard 188-byte MPEG-TS container packets (sync byte 0x47 every 188 bytes).
pub fn is_mpeg_ts(data: &[u8]) -> bool {
    if data.len() < 188 * 2 {
        return false;
    }
    data[0] == 0x47 && data[188] == 0x47
}

/// Pure-Rust ISO 13818-1 MPEG-TS audio elementary stream extractor.
/// Extracts raw ADTS AAC or MP3 audio frames from PES packets (stream_id 0xC0..=0xDF).
pub fn extract_audio_from_mpeg_ts(data: &[u8]) -> Vec<u8> {
    let mut audio_out = Vec::with_capacity(data.len());
    let mut audio_pid: Option<u16> = None;

    for pkt in data.chunks_exact(188) {
        if pkt[0] != 0x47 {
            continue;
        }
        let payload_unit_start = (pkt[1] & 0x40) != 0;
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | (pkt[2] as u16);
        let adaptation_ctrl = (pkt[3] >> 4) & 0x03;

        if pid == 0x0000 || pid == 0x0001 || pid == 0x1FFF {
            continue;
        }
        if adaptation_ctrl == 0 || adaptation_ctrl == 2 {
            continue;
        }

        let mut offset = 4usize;
        if adaptation_ctrl == 3 {
            let af_len = pkt[4] as usize;
            offset = 5 + af_len;
        }
        if offset >= 188 {
            continue;
        }

        let payload = &pkt[offset..];

        if payload_unit_start
            && payload.len() >= 9
            && payload[0] == 0x00
            && payload[1] == 0x00
            && payload[2] == 0x01
        {
            let stream_id = payload[3];
            if (0xC0..=0xDF).contains(&stream_id) {
                if audio_pid.is_none() {
                    audio_pid = Some(pid);
                }
                if audio_pid == Some(pid) {
                    let pes_header_data_len = payload[8] as usize;
                    let es_start = 9 + pes_header_data_len;
                    if es_start < payload.len() {
                        audio_out.extend_from_slice(&payload[es_start..]);
                    }
                }
            }
        } else if audio_pid == Some(pid) {
            audio_out.extend_from_slice(payload);
        }
    }

    if audio_out.is_empty() {
        data.to_vec()
    } else {
        audio_out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockModeEncrypt;

    #[test]
    fn aes128_cbc_and_ctr_roundtrip() {
        let key = [0x11u8; 16];
        let iv = [0x22u8; 16];
        let plain = b"SoundCloud Go+ native Rust audio stream payload!";

        // CBC test
        let mut cbc_buf = vec![0u8; plain.len() + 16];
        cbc_buf[..plain.len()].copy_from_slice(plain);
        let enc_cbc = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &iv.into())
            .encrypt_padded::<Pkcs7>(&mut cbc_buf, plain.len())
            .unwrap()
            .to_vec();
        let dec_cbc = decrypt_hls_segment(
            &enc_cbc,
            &HlsKeyInfo {
                method: HlsEncryptionMethod::Aes128Cbc,
                key_bytes: key,
                explicit_iv: Some(iv),
            },
            0,
        )
        .unwrap();
        assert_eq!(dec_cbc, plain);

        // CTR test
        let mut enc_ctr = plain.to_vec();
        Aes128CtrBe::new(&key.into(), &iv.into()).apply_keystream(&mut enc_ctr);
        let dec_ctr = decrypt_hls_segment(
            &enc_ctr,
            &HlsKeyInfo {
                method: HlsEncryptionMethod::Aes128Ctr,
                key_bytes: key,
                explicit_iv: Some(iv),
            },
            0,
        )
        .unwrap();
        assert_eq!(dec_ctr, plain);
    }

    #[test]
    fn stateful_resampler_has_zero_discontinuity_across_chunk_boundaries() {
        // Generate a continuous 440Hz stereo sine wave at 44.1kHz (4096 frames)
        let src_rate = 44_100u32;
        let dst_rate = 48_000u32;
        let total_frames = 4096usize;
        let mut full = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let t = i as f32 / src_rate as f32;
            let l = (2.0 * std::f32::consts::PI * 440.0 * t).sin();
            let r = (2.0 * std::f32::consts::PI * 880.0 * t).cos();
            full.push(l);
            full.push(r);
        }

        // Reference: resample the entire buffer in one shot
        let reference = resample_stereo(&full, src_rate, dst_rate);

        // Streamed: feed irregular chunk sizes (including 1-frame chunk!) into StereoResampler
        let chunk_frame_sizes = [333, 1, 777, 1024, 513, 17, 1431];
        let mut resampler = StereoResampler::new(src_rate, dst_rate);
        let mut streamed = Vec::new();
        let mut offset = 0usize;
        for &sz in &chunk_frame_sizes {
            let end = (offset + sz).min(total_frames);
            resampler.process_into(&full[offset * 2..end * 2], &mut streamed);
            offset = end;
        }
        if offset < total_frames {
            resampler.process_into(&full[offset * 2..], &mut streamed);
        }
        resampler.flush_into(&mut streamed);

        assert_eq!(streamed.len(), reference.len());
        let max_diff = streamed
            .iter()
            .zip(reference.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            max_diff < 1e-5,
            "Chunked stateful resampling diverged from contiguous reference: max_diff={}",
            max_diff
        );
    }

    #[test]
    fn continuous_channel_media_source_decodes_multi_segment_stream_seamlessly() {
        // Synthesize a valid 44.1kHz stereo 16-bit PCM WAV stream containing a continuous sine wave
        // and feed it across 5 separate chunks through ChannelMediaSource into ONE FormatReader + Decoder.
        let src_rate = 44_100u32;
        let dst_rate = 48_000u32;
        let total_frames = 8820u32; // 200ms
        let data_bytes = total_frames * 4;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
        wav.extend_from_slice(&src_rate.to_le_bytes());
        wav.extend_from_slice(&(src_rate * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..total_frames {
            let t = i as f32 / src_rate as f32;
            let sample = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 16000.0) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
            wav.extend_from_slice(&sample.to_le_bytes());
        }

        let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(4);
        let wav_clone = wav.clone();
        let feeder = std::thread::spawn(move || {
            for chunk in wav_clone.chunks(wav_clone.len() / 5 + 1) {
                tx.send(chunk.to_vec()).unwrap();
            }
        });

        let hint = build_format_hint(&wav[..64], false, "audio/wav", "test.wav");
        let source = Box::new(ChannelMediaSource::new(rx));
        let mut decoded_pcm = Vec::new();
        let out_frames = decode_media_source_continuous(source, &hint, dst_rate, |pcm| {
            decoded_pcm.extend_from_slice(pcm);
            true
        })
        .unwrap();
        feeder.join().unwrap();

        // Expected ~200ms at 48kHz = 9600 stereo frames
        assert!((out_frames as i64 - 9600).abs() <= 4);
        assert_eq!(decoded_pcm.len(), (out_frames as usize) * 2);

        // Verify zero sudden spike/dropout discontinuity across entire resampled sine wave
        let max_step = decoded_pcm
            .chunks_exact(2)
            .map(|f| f[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        // 440Hz at 48kHz has max per-sample delta ~ 0.5 * 2*pi*440/48000 ≈ 0.029
        assert!(max_step < 0.05, "Detected audio glitch/discontinuity: max_step={}", max_step);
    }

    #[test]
    fn strips_hls_id3v2_timestamp_header() {
        // ID3v2.4 header with 14-byte payload followed by ADTS AAC sync word
        let mut buf = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 14];
        buf.extend_from_slice(&[0u8; 14]);
        buf.extend_from_slice(&[0xFF, 0xF1, 0x50, 0x80]);
        let stripped = strip_leading_id3v2(&buf);
        assert_eq!(stripped, &[0xFF, 0xF1, 0x50, 0x80]);
    }

    #[test]
    fn extracts_audio_pes_from_mpeg_ts() {
        let mut pkt = [0u8; 188 * 2];
        pkt[0] = 0x47;
        pkt[1] = 0x41;
        pkt[2] = 0x00;
        pkt[3] = 0x10;
        pkt[4..13].copy_from_slice(&[0x00, 0x00, 0x01, 0xC0, 0x00, 0x00, 0x80, 0x00, 0x00]);
        pkt[13..17].copy_from_slice(&[0xFF, 0xF1, 0x50, 0x80]);
        pkt[188] = 0x47;
        pkt[189] = 0x01;
        pkt[190] = 0x00;
        pkt[191] = 0x10;
        assert!(is_mpeg_ts(&pkt));
        let es = extract_audio_from_mpeg_ts(&pkt);
        assert_eq!(&es[0..4], &[0xFF, 0xF1, 0x50, 0x80]);
    }

    #[test]
    fn priming_trim_and_cosine_crossfade_eliminate_step_clicks() {
        let mut raw = vec![0.0f32; 1024 * 2]; // 1024 priming silence frames
        for _ in 0..200 {
            raw.push(0.6);
            raw.push(-0.6);
        }
        let trimmed = trim_leading_priming_silence(&raw, 2112);
        assert_eq!(trimmed.len(), 200 * 2);
        assert!((trimmed[0] - 0.6).abs() < 1e-6);

        let tail = vec![-0.5f32; 96 * 2];
        let mut next = vec![0.5f32; 192 * 2];
        apply_cosine_crossfade(&tail, &mut next);
        // Smooth transition from -0.5 to +0.5 over 96 frames (no single-sample 1.0 jump!)
        assert!(next[0] < -0.45);
        assert!(next[95 * 2] > 0.45);
        let max_delta = next
            .chunks_exact(2)
            .map(|f| f[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_delta < 0.03, "Crossfade step too large: {}", max_delta);
    }
}
