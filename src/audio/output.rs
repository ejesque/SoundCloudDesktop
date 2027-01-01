use crate::config::{EQ_BAND_COUNT, EQ_FREQUENCIES_HZ};
use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream};
use parking_lot::Mutex;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Minimum ring buffer capacity in seconds of stereo f32 PCM.
/// 6 seconds gives generous jitter headroom on top of the ~1.2s pre-buffer with zero reallocations.
pub const RING_BUFFER_SECONDS: usize = 6;

/// Real-time audio spectrum band count (logarithmically spaced from ~45 Hz to ~13.5 kHz).
pub const SPECTRUM_BANDS: usize = 28;
/// Power-of-two FFT window size (~21ms at 48 kHz) for crisp sub-bass & treble separation.
const SPECTRUM_FFT_SIZE: usize = 1024;
const SPECTRUM_RING_MASK: usize = SPECTRUM_FFT_SIZE - 1;

/// Lock-free stereo `s16le` circular tap capacity for Local Broadcast streaming (~1.36s at 48 kHz).
pub const BROADCAST_RING_FRAMES: usize = 65_536;
const BROADCAST_RING_MASK: usize = BROADCAST_RING_FRAMES - 1;

struct ProducerState {
    producer: Producer<f32>,
    /// Monotonic count of f32 samples ever written into the SPSC ring buffer.
    total_written: u64,
}

/// Lock-free (on the real-time audio callback side) shared audio engine state.
///
/// The CPAL WASAPI callback exclusively owns [`AudioConsumer`] and NEVER locks any mutex
/// or allocates on the heap. All coordination with the producer/UI threads happens through
/// the lock-free `rtrb` SPSC ring buffer and atomics.
pub struct AudioSharedBuffer {
    /// Producer end of the SPSC ring buffer (only touched by non-real-time decoder/control threads).
    producer: Mutex<ProducerState>,
    /// Total f32 samples written by the producer (mirror atomic for lock-free buffered_secs queries).
    written_samples: AtomicU64,
    /// Total f32 samples consumed or discarded by the real-time audio callback.
    read_samples: AtomicU64,
    /// Any sample with index `< discard_until` is stale (from before a seek/reset) and is
    /// silently discarded by the callback without ever touching the producer mutex.
    discard_until: AtomicU64,
    pub output_sample_rate: u32,
    #[allow(dead_code)]
    pub capacity_samples: usize,
    pub is_playing: AtomicBool,
    pub end_of_stream: AtomicBool,
    pub finished: AtomicBool,
    /// Target volume (0.0..=1.0) stored as f32 bits.
    volume_bits: AtomicU32,
    muted: AtomicBool,
    /// Lock-free 8-band parametric equalizer state read by the audio callback.
    eq_enabled: AtomicBool,
    eq_gains_bits: [AtomicU32; EQ_BAND_COUNT],
    eq_generation: AtomicU64,
    /// Number of stereo frames actually rendered to the audio device since the start of the current track/seek.
    played_frames: AtomicU64,
    /// Base offset in milliseconds (updated on seek).
    base_offset_ms: AtomicU64,
    /// Live peak audio level (0.0..=1.0) stored as f32 bits for smooth UI pulse.
    level_bits: AtomicU32,
    /// Smoothed low-frequency (<160Hz) bass energy (0.0..=1.0) stored as f32 bits.
    bass_bits: AtomicU32,
    /// Sharp-attack / smooth-decay beat onset impulse (0.0..=1.0) stored as f32 bits.
    beat_bits: AtomicU32,
    /// Lock-free circular mono sample tap for real-time FFT spectrum visualizer (zero audio-thread allocs).
    scope_ring: Box<[AtomicU32; SPECTRUM_FFT_SIZE]>,
    scope_write_pos: AtomicUsize,
    /// Lock-free stereo s16le circular tap for Local Broadcast audio streaming (disabled = zero overhead).
    broadcast_enabled: AtomicBool,
    broadcast_ring: Box<[AtomicU32]>,
    broadcast_write_frame: AtomicU64,
}

#[derive(Clone, Copy)]
struct StereoBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
    active: bool,
}

impl Default for StereoBiquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
            active: false,
        }
    }
}

impl StereoBiquad {
    fn configure(&mut self, band_idx: usize, freq_hz: f32, gain_db: f32, sample_rate: f32) {
        let g = gain_db.clamp(-12.0, 12.0);
        if g.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            self.active = false;
            return;
        }

        let nyquist_safe = (sample_rate * 0.45).max(1000.0);
        let f0 = freq_hz.clamp(20.0, nyquist_safe);
        let w0 = 2.0 * std::f32::consts::PI * f0 / sample_rate.max(8000.0);
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let a = 10.0_f32.powf(g / 40.0);

        let (b0, b1, b2, a0, a1, a2) = if band_idx == 0 {
            // Low-shelf filter for 60 Hz sub-bass band (RBJ Cookbook, S = 1.0)
            let sqrt_a = a.sqrt();
            let alpha = sin_w0 * 0.5 * std::f32::consts::SQRT_2;
            (
                a * ((a + 1.0) - (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                a * ((a + 1.0) - (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha),
                (a + 1.0) + (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                (a + 1.0) + (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha,
            )
        } else if band_idx + 1 == EQ_BAND_COUNT {
            // High-shelf filter for 16 kHz air/treble band
            let sqrt_a = a.sqrt();
            let alpha = sin_w0 * 0.5 * std::f32::consts::SQRT_2;
            (
                a * ((a + 1.0) + (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                a * ((a + 1.0) + (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha),
                (a + 1.0) - (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                (a + 1.0) - (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha,
            )
        } else {
            // Peaking EQ filter for middle octave bands (Q = 1.41)
            let q = 1.41_f32;
            let alpha = sin_w0 / (2.0 * q);
            (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            )
        };

        let inv_a0 = 1.0 / a0.max(1e-6);
        self.b0 = b0 * inv_a0;
        self.b1 = b1 * inv_a0;
        self.b2 = b2 * inv_a0;
        self.a1 = a1 * inv_a0;
        self.a2 = a2 * inv_a0;
        self.active = true;
    }

    #[inline(always)]
    fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        if !self.active {
            return (l, r);
        }
        // Direct Form II Transposed — numerically stable in f32 with zero allocations
        let out_l = self.b0 * l + self.z1_l;
        self.z1_l = self.b1 * l - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * l - self.a2 * out_l;

        let out_r = self.b0 * r + self.z1_r;
        self.z1_r = self.b1 * r - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * r - self.a2 * out_r;
        (out_l, out_r)
    }

    fn reset_state(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }
}

#[inline(always)]
fn soft_limit(x: f32) -> f32 {
    let ax = x.abs();
    if ax <= 0.92 {
        x
    } else {
        // Gentle tanh soft-knee above 0.92 so +12 dB EQ boosts stay punchy without harsh clipping
        let excess = (ax - 0.92) / 0.08;
        x.signum() * (0.92 + 0.08 * excess.tanh())
    }
}

/// Real-time consumer half exclusively owned by the CPAL audio callback (or unit tests).
///
/// Contains ZERO mutexes and performs ZERO heap allocations in [`AudioConsumer::fill_output`].
pub struct AudioConsumer {
    consumer: Consumer<f32>,
    shared: Arc<AudioSharedBuffer>,
    /// Local monotonic sample index consumed/discarded from `consumer`.
    local_read: u64,
    /// Smoothly ramped volume/play gain (0.0..=1.0) to eliminate clicks on pause/mute/volume change.
    current_gain: f32,
    /// Smoothly ramped underrun envelope (0.0..=1.0) for soft fade-in after buffer underruns.
    underrun_gain: f32,
    /// Last output stereo sample for clickless soft fade-out on underrun or pause.
    last_l: f32,
    last_r: f32,
    /// Local 8-band stereo biquad equalizer filters.
    eq_filters: [StereoBiquad; EQ_BAND_COUNT],
    eq_applied_gen: u64,
    eq_active: bool,
    /// Local smoothed audio meter level.
    smoothed_level: f32,
    /// 1-pole low-pass filter state (~140Hz cutoff) for real-time sub-bass/kick extraction.
    lp_state: f32,
    /// Local smoothed low-frequency bass envelope (0.0..=1.0).
    smoothed_bass: f32,
    /// Running slow average of bass energy used as adaptive onset threshold.
    bass_avg: f32,
    /// Sharp-attack / smooth-decay beat onset impulse (0.0..=1.0).
    beat_env: f32,
    /// Local write cursor mirrored to `shared.scope_write_pos` once per audio callback.
    local_scope_pos: usize,
    /// Local monotonic stereo frame counter for the lock-free broadcast tap.
    local_broadcast_frame: u64,
    /// Last broadcast stereo sample (unity gain post-EQ) for clickless silence fade on pause/underrun.
    last_bc_l: f32,
    last_bc_r: f32,
}

impl AudioSharedBuffer {
    /// Creates a matched `(Arc<AudioSharedBuffer>, AudioConsumer)` pair backed by a lock-free
    /// `rtrb` SPSC ring buffer sized for [`RING_BUFFER_SECONDS`] seconds of stereo f32 PCM.
    pub fn create_pair(
        output_sample_rate: u32,
        initial_volume: f32,
        muted: bool,
    ) -> (Arc<Self>, AudioConsumer) {
        let rate = output_sample_rate.max(8000);
        // Ensure even capacity (whole stereo frames).
        let capacity_samples = (rate as usize) * 2 * RING_BUFFER_SECONDS;
        let (producer, consumer) = RingBuffer::<f32>::new(capacity_samples);

        let shared = Arc::new(Self {
            producer: Mutex::new(ProducerState {
                producer,
                total_written: 0,
            }),
            written_samples: AtomicU64::new(0),
            read_samples: AtomicU64::new(0),
            discard_until: AtomicU64::new(0),
            output_sample_rate: rate,
            capacity_samples,
            is_playing: AtomicBool::new(false),
            end_of_stream: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            volume_bits: AtomicU32::new(initial_volume.clamp(0.0, 1.0).to_bits()),
            muted: AtomicBool::new(muted),
            eq_enabled: AtomicBool::new(false),
            eq_gains_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            eq_generation: AtomicU64::new(0),
            played_frames: AtomicU64::new(0),
            base_offset_ms: AtomicU64::new(0),
            level_bits: AtomicU32::new(0.0f32.to_bits()),
            bass_bits: AtomicU32::new(0.0f32.to_bits()),
            beat_bits: AtomicU32::new(0.0f32.to_bits()),
            scope_ring: Box::new(std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits()))),
            scope_write_pos: AtomicUsize::new(0),
            broadcast_enabled: AtomicBool::new(false),
            broadcast_ring: (0..BROADCAST_RING_FRAMES)
                .map(|_| AtomicU32::new(0))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            broadcast_write_frame: AtomicU64::new(0),
        });

        let audio_consumer = AudioConsumer {
            consumer,
            shared: shared.clone(),
            local_read: 0,
            current_gain: 0.0,
            underrun_gain: 0.0,
            last_l: 0.0,
            last_r: 0.0,
            eq_filters: [StereoBiquad::default(); EQ_BAND_COUNT],
            eq_applied_gen: 0,
            eq_active: false,
            smoothed_level: 0.0,
            lp_state: 0.0,
            smoothed_bass: 0.0,
            bass_avg: 0.0,
            beat_env: 0.0,
            local_scope_pos: 0,
            local_broadcast_frame: 0,
            last_bc_l: 0.0,
            last_bc_r: 0.0,
        };

        (shared, audio_consumer)
    }

    /// Fallback constructor when no hardware audio output device is available.
    pub fn new(output_sample_rate: u32, initial_volume: f32, muted: bool) -> Self {
        let rate = output_sample_rate.max(8000);
        let capacity_samples = (rate as usize) * 2 * RING_BUFFER_SECONDS;
        let (producer, _consumer) = RingBuffer::<f32>::new(capacity_samples);
        Self {
            producer: Mutex::new(ProducerState {
                producer,
                total_written: 0,
            }),
            written_samples: AtomicU64::new(0),
            read_samples: AtomicU64::new(0),
            discard_until: AtomicU64::new(0),
            output_sample_rate: rate,
            capacity_samples,
            is_playing: AtomicBool::new(false),
            end_of_stream: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            volume_bits: AtomicU32::new(initial_volume.clamp(0.0, 1.0).to_bits()),
            muted: AtomicBool::new(muted),
            eq_enabled: AtomicBool::new(false),
            eq_gains_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            eq_generation: AtomicU64::new(0),
            played_frames: AtomicU64::new(0),
            base_offset_ms: AtomicU64::new(0),
            level_bits: AtomicU32::new(0.0f32.to_bits()),
            bass_bits: AtomicU32::new(0.0f32.to_bits()),
            beat_bits: AtomicU32::new(0.0f32.to_bits()),
            scope_ring: Box::new(std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits()))),
            scope_write_pos: AtomicUsize::new(0),
            broadcast_enabled: AtomicBool::new(false),
            broadcast_ring: (0..BROADCAST_RING_FRAMES)
                .map(|_| AtomicU32::new(0))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            broadcast_write_frame: AtomicU64::new(0),
        }
    }

    pub fn set_broadcast_enabled(&self, enabled: bool) {
        self.broadcast_enabled.store(enabled, Ordering::Release);
    }

    pub fn broadcast_write_frame(&self) -> u64 {
        self.broadcast_write_frame.load(Ordering::Acquire)
    }

    /// Reads newly produced stereo `pcm_s16le` frames from the lock-free broadcast tap into `out`.
    /// Automatically catches up if the reader fell more than half a ring behind.
    pub fn read_broadcast_pcm_s16le(
        &self,
        cursor: &mut u64,
        out: &mut Vec<u8>,
        max_frames: usize,
    ) -> usize {
        let head = self.broadcast_write_frame.load(Ordering::Acquire);
        let max_lag = (BROADCAST_RING_FRAMES / 2) as u64;
        if head > *cursor + max_lag {
            // Consumer fell behind; jump close to live edge (~80ms buffer)
            let live_margin = (self.output_sample_rate as u64 / 12).min(max_lag / 2);
            *cursor = head.saturating_sub(live_margin);
        }
        let avail = head.saturating_sub(*cursor) as usize;
        let to_read = avail.min(max_frames);
        if to_read == 0 {
            return 0;
        }
        out.reserve(to_read * 4);
        let mut pos = *cursor;
        for _ in 0..to_read {
            let packed = self.broadcast_ring[(pos as usize) & BROADCAST_RING_MASK]
                .load(Ordering::Relaxed);
            out.extend_from_slice(&packed.to_le_bytes());
            pos += 1;
        }
        *cursor = pos;
        to_read
    }

    pub fn set_volume(&self, vol: f32) {
        self.volume_bits
            .store(vol.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    /// Updates the 8-band parametric equalizer atomically (lock-free on the audio callback thread).
    pub fn set_equalizer(&self, enabled: bool, bands_db: [f32; EQ_BAND_COUNT]) {
        self.eq_enabled.store(enabled, Ordering::Relaxed);
        for (slot, &g) in self.eq_gains_bits.iter().zip(bands_db.iter()) {
            slot.store(g.clamp(-12.0, 12.0).to_bits(), Ordering::Relaxed);
        }
        self.eq_generation.fetch_add(1, Ordering::Release);
    }

    #[allow(dead_code)]
    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn set_playing(&self, playing: bool) {
        self.is_playing.store(playing, Ordering::Release);
    }

    #[allow(dead_code)]
    pub fn is_playing(&self) -> bool {
        self.is_playing.load(Ordering::Acquire)
    }

    /// Marks all previously buffered samples as discarded (lock-free from the audio callback's
    /// perspective!) and resets playback position tracking to `offset_secs`.
    pub fn reset_for_position(&self, offset_secs: f64) {
        self.is_playing.store(false, Ordering::Release);
        let state = self.producer.lock();
        self.discard_until
            .store(state.total_written, Ordering::Release);
        self.played_frames.store(0, Ordering::Release);
        self.base_offset_ms
            .store((offset_secs.max(0.0) * 1000.0) as u64, Ordering::Release);
        self.end_of_stream.store(false, Ordering::Release);
        self.finished.store(false, Ordering::Release);
    }

    /// Non-blocking write of as many whole stereo frames (`2 * k` samples) from `samples` as
    /// currently fit in the lock-free ring buffer. Returns the number of `f32` samples pushed.
    pub fn try_push_stereo_samples(&self, samples: &[f32]) -> usize {
        // Always write whole stereo frames so L/R never desynchronize.
        let aligned_len = samples.len() & !1;
        if aligned_len == 0 {
            return 0;
        }

        let mut state = self.producer.lock();
        let avail = state.producer.slots() & !1;
        let to_write = aligned_len.min(avail);
        if to_write == 0 {
            return 0;
        }

        let wrote = {
            if let Ok(mut chunk) = state.producer.write_chunk(to_write) {
                let (first, second) = chunk.as_mut_slices();
                let first_len = first.len();
                first.copy_from_slice(&samples[..first_len]);
                if !second.is_empty() {
                    second.copy_from_slice(&samples[first_len..to_write]);
                }
                chunk.commit_all();
                to_write
            } else {
                0
            }
        };

        if wrote > 0 {
            state.total_written += wrote as u64;
            self.written_samples
                .store(state.total_written, Ordering::Release);
        }
        wrote
    }

    /// Pushes interleaved stereo samples into the ring buffer, yielding briefly if full, until
    /// all samples are written or `should_abort()` returns `true`.
    /// Returns `true` if all samples were pushed, `false` if aborted.
    pub fn push_stereo_blocking<F>(&self, mut samples: &[f32], should_abort: F) -> bool
    where
        F: Fn() -> bool,
    {
        samples = &samples[..(samples.len() & !1)];
        while !samples.is_empty() {
            if should_abort() {
                return false;
            }
            let pushed = self.try_push_stereo_samples(samples);
            if pushed > 0 {
                samples = &samples[pushed..];
            } else {
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        }
        true
    }

    /// Number of valid (non-discarded) stereo seconds currently buffered in the ring buffer.
    pub fn buffered_secs(&self) -> f64 {
        let written = self.written_samples.load(Ordering::Acquire);
        let read = self.read_samples.load(Ordering::Acquire);
        let discard = self.discard_until.load(Ordering::Acquire);
        let effective_read = read.max(discard);
        let valid_samples = written.saturating_sub(effective_read);
        let frames = valid_samples / 2;
        frames as f64 / (self.output_sample_rate.max(1) as f64)
    }

    pub fn position_secs(&self) -> f64 {
        let base = self.base_offset_ms.load(Ordering::Acquire) as f64 / 1000.0;
        let played = self.played_frames.load(Ordering::Acquire) as f64
            / (self.output_sample_rate.max(1) as f64);
        base + played
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed))
    }

    pub fn bass_level(&self) -> f32 {
        f32::from_bits(self.bass_bits.load(Ordering::Relaxed))
    }

    pub fn beat_pulse(&self) -> f32 {
        f32::from_bits(self.beat_bits.load(Ordering::Relaxed))
    }

    /// Computes live `SPECTRUM_BANDS` logarithmically spaced frequency bars (`0.0..=1.0`)
    /// from the latest `SPECTRUM_FFT_SIZE` mono PCM samples via a Hann-windowed radix-2 FFT.
    /// Called only on the UI thread when the frequency visualizer is visible.
    pub fn spectrum_bands(&self) -> [f32; SPECTRUM_BANDS] {
        if !self.is_playing.load(Ordering::Acquire) || self.muted.load(Ordering::Relaxed) {
            return [0.0; SPECTRUM_BANDS];
        }
        let end = self.scope_write_pos.load(Ordering::Acquire);
        let mut re = [0.0_f32; SPECTRUM_FFT_SIZE];
        let mut im = [0.0_f32; SPECTRUM_FFT_SIZE];

        let inv_n_minus_1 = 1.0 / (SPECTRUM_FFT_SIZE - 1) as f32;
        for i in 0..SPECTRUM_FFT_SIZE {
            let ring_idx = (end + i) & SPECTRUM_RING_MASK;
            let sample = f32::from_bits(self.scope_ring[ring_idx].load(Ordering::Relaxed));
            let hann = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 * inv_n_minus_1).cos());
            re[i] = sample * hann;
        }

        fft_radix2_in_place(&mut re, &mut im);

        let sr = self.output_sample_rate.max(8000) as f32;
        let half = SPECTRUM_FFT_SIZE / 2;
        let bin_hz = sr / SPECTRUM_FFT_SIZE as f32;
        let min_hz = 45.0_f32;
        let max_hz = (sr * 0.44).min(13_500.0_f32);
        let ratio = max_hz / min_hz;
        let norm = 2.0 / (SPECTRUM_FFT_SIZE as f32 * 0.5);

        let mut bands = [0.0_f32; SPECTRUM_BANDS];
        for (b, slot) in bands.iter_mut().enumerate() {
            let f_lo = min_hz * ratio.powf(b as f32 / SPECTRUM_BANDS as f32);
            let f_hi = min_hz * ratio.powf((b + 1) as f32 / SPECTRUM_BANDS as f32);
            let k_lo = ((f_lo / bin_hz).floor() as usize).clamp(1, half - 1);
            let k_hi = ((f_hi / bin_hz).ceil() as usize).clamp(k_lo + 1, half);

            let mut sum_sq = 0.0_f32;
            let mut peak_mag = 0.0_f32;
            for k in k_lo..k_hi {
                let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() * norm;
                sum_sq += mag * mag;
                peak_mag = peak_mag.max(mag);
            }
            let rms = (sum_sq / (k_hi - k_lo).max(1) as f32).sqrt();
            let energy = peak_mag * 0.65 + rms * 0.35;

            // Perceptual pink-noise tilt so mid/high frequencies sparkle naturally beside bass
            let tilt = 1.0 + (b as f32 / (SPECTRUM_BANDS - 1) as f32).powf(1.15) * 1.45;
            let db = 20.0 * (energy * tilt).max(1e-6).log10();
            // Map roughly -54 dB .. -4 dB into 0.0 .. 1.0 with slight punch curve
            let v = ((db + 54.0) / 50.0).clamp(0.0, 1.0);
            *slot = v.powf(1.18);
        }
        bands
    }
}

/// Iterative in-place Cooley-Tukey radix-2 FFT (power-of-two length, zero heap allocations).
fn fft_radix2_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = -2.0 * std::f32::consts::PI / len as f32;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let mut i = 0usize;
        while i < n {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

impl AudioConsumer {
    /// Real-time audio callback entry point.
    ///
    /// Guarantees:
    /// - 100% lock-free (no `Mutex`, no `RwLock`, no syscalls).
    /// - Zero heap allocations.
    /// - Smooth gain ramping on play/pause/mute/volume changes (15ms ramp).
    /// - Soft fade-out on buffer underrun (~3ms) and soft fade-in on resume (~5ms) to avoid clicks.
    pub fn fill_output<T: Sample + SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        out_channels: usize,
    ) {
        if out_channels == 0 || data.is_empty() {
            return;
        }

        // 1. Lock-free discard of stale samples from prior seeks/tracks.
        let discard_target = self.shared.discard_until.load(Ordering::Acquire);
        if self.local_read < discard_target {
            let to_skip = (discard_target - self.local_read) as usize;
            let avail = self.consumer.slots();
            let drop_now = to_skip.min(avail);
            if drop_now > 0 {
                if let Ok(chunk) = self.consumer.read_chunk(drop_now) {
                    chunk.commit_all();
                    self.local_read += drop_now as u64;
                    self.shared
                        .read_samples
                        .store(self.local_read, Ordering::Release);
                }
            }
            // If we haven't caught up to discard_target yet, output smooth silence decay.
            if self.local_read < discard_target {
                self.underrun_gain = 0.0;
                self.write_fadeout_silence(data, out_channels);
                return;
            }
        }

        let playing = self.shared.is_playing.load(Ordering::Acquire);
        let muted = self.shared.muted.load(Ordering::Relaxed);
        let broadcast_on = self.shared.broadcast_enabled.load(Ordering::Relaxed);
        let target_gain = if playing && !muted {
            let v = self.shared.volume();
            v * v
        } else {
            0.0
        };

        let sample_rate = self.shared.output_sample_rate.max(1) as f32;

        // Recompute 8-band biquad filter coefficients ONLY when UI updates EQ settings.
        let eq_gen = self.shared.eq_generation.load(Ordering::Acquire);
        if eq_gen != self.eq_applied_gen {
            self.eq_applied_gen = eq_gen;
            let was_active = self.eq_active;
            self.eq_active = self.shared.eq_enabled.load(Ordering::Relaxed);
            for i in 0..EQ_BAND_COUNT {
                let db = f32::from_bits(self.shared.eq_gains_bits[i].load(Ordering::Relaxed));
                self.eq_filters[i].configure(i, EQ_FREQUENCIES_HZ[i], db, sample_rate);
                if !self.eq_active && was_active {
                    self.eq_filters[i].reset_state();
                }
            }
        }

        let gain_ramp_step = 1.0 / (sample_rate * 0.015); // 15ms smooth volume/play ramp
        let resume_ramp_step = 1.0 / (sample_rate * 0.005); // 5ms soft fade-in after underrun
        let underrun_decay = (-1.0_f32 / (sample_rate * 0.002)).exp(); // ~2ms smooth exponential decay
        // 1-pole low-pass filter (~140Hz cutoff <160Hz) for zero-allocation bass/beat detection.
        let lp_alpha = 1.0 - (-2.0 * std::f32::consts::PI * 140.0 / sample_rate).exp();

        let mut frames_consumed: u64 = 0;
        let mut total_frames: usize = 0;
        let mut peak: f32 = 0.0;
        let mut bass_sq_sum: f32 = 0.0;

        for frame in data.chunks_mut(out_channels) {
            // Smooth gain ramp (volume / mute / play-pause)
            if (target_gain - self.current_gain).abs() <= gain_ramp_step {
                self.current_gain = target_gain;
            } else if target_gain > self.current_gain {
                self.current_gain += gain_ramp_step;
            } else {
                self.current_gain -= gain_ramp_step;
            }

            let (out_l, out_r, scope_mono, bc_l, bc_r) = if playing && self.consumer.slots() >= 2 {
                // Soft fade-in envelope when recovering from underrun or initial start
                if self.underrun_gain < 1.0 {
                    self.underrun_gain = (self.underrun_gain + resume_ramp_step).min(1.0);
                }

                let mut raw_l = self.consumer.pop().unwrap_or(0.0);
                let mut raw_r = self.consumer.pop().unwrap_or(0.0);
                self.local_read += 2;
                frames_consumed += 1;

                if self.eq_active {
                    for bq in &mut self.eq_filters {
                        let (fl, fr) = bq.process_stereo(raw_l, raw_r);
                        raw_l = fl;
                        raw_r = fr;
                    }
                }

                let eff_gain = self.current_gain * self.underrun_gain;
                let l = soft_limit(raw_l * eff_gain);
                let r = soft_limit(raw_r * eff_gain);
                self.last_l = l;
                self.last_r = r;

                // Post-EQ unity-gain broadcast stereo (independent of local mute/volume — ideal for 3D game radio!)
                let bl = soft_limit(raw_l * self.underrun_gain);
                let br = soft_limit(raw_r * self.underrun_gain);
                self.last_bc_l = bl;
                self.last_bc_r = br;

                let viz_mono = if muted {
                    0.0
                } else {
                    (raw_l + raw_r) * 0.5 * self.underrun_gain
                };
                (l, r, viz_mono, bl, br)
            } else {
                // Paused or temporary underrun: decay last output smoothly to 0.0 (zero click!)
                if playing {
                    // Mark underrun so resume fades back in smoothly
                    self.underrun_gain = 0.0;
                }
                self.last_l *= underrun_decay;
                self.last_r *= underrun_decay;
                if self.last_l.abs() < 1e-6 {
                    self.last_l = 0.0;
                }
                if self.last_r.abs() < 1e-6 {
                    self.last_r = 0.0;
                }
                self.last_bc_l *= underrun_decay;
                self.last_bc_r *= underrun_decay;
                if self.last_bc_l.abs() < 1e-6 {
                    self.last_bc_l = 0.0;
                }
                if self.last_bc_r.abs() < 1e-6 {
                    self.last_bc_r = 0.0;
                }
                (self.last_l, self.last_r, 0.0, self.last_bc_l, self.last_bc_r)
            };

            if broadcast_on {
                let bc_idx = (self.local_broadcast_frame as usize) & BROADCAST_RING_MASK;
                self.shared.broadcast_ring[bc_idx]
                    .store(pack_stereo_s16le(bc_l, bc_r), Ordering::Relaxed);
                self.local_broadcast_frame = self.local_broadcast_frame.wrapping_add(1);
            }

            let scope_idx = self.local_scope_pos & SPECTRUM_RING_MASK;
            self.shared.scope_ring[scope_idx].store(scope_mono.to_bits(), Ordering::Relaxed);
            self.local_scope_pos = self.local_scope_pos.wrapping_add(1);

            peak = peak.max(out_l.abs()).max(out_r.abs());
            let mono = (out_l + out_r) * 0.5;
            self.lp_state += lp_alpha * (mono - self.lp_state);
            if self.lp_state.abs() < 1e-7 {
                self.lp_state = 0.0;
            }
            bass_sq_sum += self.lp_state * self.lp_state;
            total_frames += 1;

            write_stereo_frame(frame, out_channels, out_l, out_r);
        }

        if broadcast_on {
            self.shared
                .broadcast_write_frame
                .store(self.local_broadcast_frame, Ordering::Release);
        }

        self.shared
            .scope_write_pos
            .store(self.local_scope_pos & SPECTRUM_RING_MASK, Ordering::Release);

        if frames_consumed > 0 {
            self.shared
                .read_samples
                .store(self.local_read, Ordering::Release);
            self.shared
                .played_frames
                .fetch_add(frames_consumed, Ordering::Relaxed);
        }

        // Smooth decay on audio level meter
        self.smoothed_level = if peak > self.smoothed_level {
            peak
        } else {
            self.smoothed_level * 0.85 + peak * 0.15
        };
        if self.smoothed_level < 1e-4 {
            self.smoothed_level = 0.0;
        }
        self.shared
            .level_bits
            .store(self.smoothed_level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);

        // Update lock-free smoothed bass energy & beat onset impulse
        self.update_bass_and_beat(bass_sq_sum, total_frames, sample_rate);

        let is_empty = self.consumer.slots() < 2;
        if playing && is_empty && self.shared.end_of_stream.load(Ordering::Acquire) {
            self.shared.is_playing.store(false, Ordering::Release);
            self.shared.finished.store(true, Ordering::Release);
        }
    }

    #[inline]
    fn update_bass_and_beat(&mut self, bass_sq_sum: f32, total_frames: usize, sample_rate: f32) {
        if total_frames == 0 {
            return;
        }
        let block_secs = total_frames as f32 / sample_rate.max(1.0);
        let bass_rms = (bass_sq_sum / total_frames as f32).sqrt();
        let bass_energy = (bass_rms * 2.4).clamp(0.0, 1.0);

        // Smooth low-frequency bass envelope (fast 25ms attack, smooth 140ms release)
        if bass_energy > self.smoothed_bass {
            let a = 1.0 - (-block_secs / 0.025).exp();
            self.smoothed_bass += a * (bass_energy - self.smoothed_bass);
        } else {
            let d = (-block_secs / 0.14).exp();
            self.smoothed_bass = bass_energy + (self.smoothed_bass - bass_energy) * d;
        }
        if self.smoothed_bass < 1e-4 {
            self.smoothed_bass = 0.0;
        }
        self.smoothed_bass = self.smoothed_bass.clamp(0.0, 1.0);

        // Sharp-attack / smooth-decay beat onset impulse whenever instantaneous bass exceeds running average
        let beat_decay = (-block_secs / 0.16).exp();
        self.beat_env *= beat_decay;
        let threshold = self.bass_avg * 1.18 + 0.03;
        let excess = bass_energy - threshold;
        if excess > 0.0 {
            let onset = (excess * 2.6).clamp(0.0, 1.0);
            if onset > self.beat_env {
                self.beat_env = onset;
            }
        }
        if self.beat_env < 1e-4 {
            self.beat_env = 0.0;
        }
        self.beat_env = self.beat_env.clamp(0.0, 1.0);

        // Slow adaptive baseline (~450ms) tracks average bass level
        let avg_alpha = 1.0 - (-block_secs / 0.45).exp();
        self.bass_avg += avg_alpha * (bass_energy - self.bass_avg);
        if self.bass_avg < 1e-4 {
            self.bass_avg = 0.0;
        }

        self.shared
            .bass_bits
            .store(self.smoothed_bass.to_bits(), Ordering::Relaxed);
        self.shared
            .beat_bits
            .store(self.beat_env.to_bits(), Ordering::Relaxed);
    }

    fn write_fadeout_silence<T: Sample + SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        out_channels: usize,
    ) {
        let sample_rate = self.shared.output_sample_rate.max(1) as f32;
        let decay = (-1.0_f32 / (sample_rate * 0.002)).exp();
        let lp_alpha = 1.0 - (-2.0 * std::f32::consts::PI * 140.0 / sample_rate).exp();
        let mut bass_sq_sum: f32 = 0.0;
        let mut total_frames: usize = 0;

        let broadcast_on = self.shared.broadcast_enabled.load(Ordering::Relaxed);
        for frame in data.chunks_mut(out_channels) {
            self.last_l *= decay;
            self.last_r *= decay;
            if self.last_l.abs() < 1e-6 {
                self.last_l = 0.0;
            }
            if self.last_r.abs() < 1e-6 {
                self.last_r = 0.0;
            }
            self.last_bc_l *= decay;
            self.last_bc_r *= decay;
            if self.last_bc_l.abs() < 1e-6 {
                self.last_bc_l = 0.0;
            }
            if self.last_bc_r.abs() < 1e-6 {
                self.last_bc_r = 0.0;
            }
            if broadcast_on {
                let bc_idx = (self.local_broadcast_frame as usize) & BROADCAST_RING_MASK;
                self.shared.broadcast_ring[bc_idx]
                    .store(pack_stereo_s16le(self.last_bc_l, self.last_bc_r), Ordering::Relaxed);
                self.local_broadcast_frame = self.local_broadcast_frame.wrapping_add(1);
            }
            let mono = (self.last_l + self.last_r) * 0.5;
            self.lp_state += lp_alpha * (mono - self.lp_state);
            if self.lp_state.abs() < 1e-7 {
                self.lp_state = 0.0;
            }
            bass_sq_sum += self.lp_state * self.lp_state;
            total_frames += 1;
            write_stereo_frame(frame, out_channels, self.last_l, self.last_r);
        }
        if broadcast_on {
            self.shared
                .broadcast_write_frame
                .store(self.local_broadcast_frame, Ordering::Release);
        }
        self.smoothed_level *= 0.85;
        if self.smoothed_level < 1e-4 {
            self.smoothed_level = 0.0;
        }
        self.shared
            .level_bits
            .store(self.smoothed_level.to_bits(), Ordering::Relaxed);
        self.update_bass_and_beat(bass_sq_sum, total_frames, sample_rate);
    }
}

#[inline(always)]
fn pack_stereo_s16le(l: f32, r: f32) -> u32 {
    let li = (l.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16;
    let ri = (r.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16;
    (li as u32) | ((ri as u32) << 16)
}

#[inline(always)]
fn write_stereo_frame<T: Sample + SizedSample + FromSample<f32>>(
    frame: &mut [T],
    out_channels: usize,
    l: f32,
    r: f32,
) {
    if out_channels == 1 {
        frame[0] = T::from_sample((l + r) * 0.5);
    } else {
        frame[0] = T::from_sample(l);
        frame[1] = T::from_sample(r);
        for ch in frame.iter_mut().skip(2) {
            *ch = T::from_sample(0.0);
        }
    }
}

pub struct AudioOutput {
    _stream: Stream,
    pub shared: Arc<AudioSharedBuffer>,
}

impl AudioOutput {
    pub fn open(initial_volume: f32, muted: bool) -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("No default audio output device found"))?;

        let supported = device
            .default_output_config()
            .map_err(|e| anyhow!("Failed to query default audio config: {}", e))?;

        let sample_format = supported.sample_format();
        let out_channels = supported.channels() as usize;
        let sample_rate = supported.sample_rate();
        let config: cpal::StreamConfig = supported.into();

        let (shared, mut consumer) =
            AudioSharedBuffer::create_pair(sample_rate, initial_volume, muted);

        let err_fn = |err| {
            tracing::error!("CPAL audio stream error: {}", err);
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_output_stream(
                config,
                move |data: &mut [f32], _| consumer.fill_output(data, out_channels),
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_output_stream(
                config,
                move |data: &mut [i16], _| consumer.fill_output(data, out_channels),
                err_fn,
                None,
            )?,
            SampleFormat::U16 => device.build_output_stream(
                config,
                move |data: &mut [u16], _| consumer.fill_output(data, out_channels),
                err_fn,
                None,
            )?,
            other => {
                return Err(anyhow!(
                    "Unsupported audio output sample format: {:?}",
                    other
                ));
            }
        };

        stream.play()?;

        Ok(Self {
            _stream: stream,
            shared,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_free_ring_buffer_streams_and_tracks_position() {
        let rate = 48_000;
        let (shared, mut consumer) = AudioSharedBuffer::create_pair(rate, 1.0, false);
        assert!(shared.capacity_samples >= (rate as usize) * 2 * 4);

        // Push 1 second of constant stereo signal (0.5, -0.5)
        let mut pcm = Vec::with_capacity(rate as usize * 2);
        for _ in 0..rate {
            pcm.push(0.5);
            pcm.push(-0.5);
        }
        let pushed = shared.try_push_stereo_samples(&pcm);
        assert_eq!(pushed, pcm.len());
        assert!((shared.buffered_secs() - 1.0).abs() < 0.001);

        shared.set_playing(true);
        shared.end_of_stream.store(true, Ordering::Release);

        // Drain in 480-frame (10ms) WASAPI-style callbacks
        let mut out = vec![0.0f32; 480 * 2];
        for _ in 0..100 {
            consumer.fill_output(&mut out, 2);
        }
        // After 100 * 10ms = 1.0s, signal should have ramped to full (0.5, -0.5) and finished
        assert!((out[out.len() - 2] - 0.5).abs() < 1e-4);
        assert!((out[out.len() - 1] + 0.5).abs() < 1e-4);
        assert!((shared.position_secs() - 1.0).abs() < 0.001);
        assert!(shared.finished.load(Ordering::Acquire));
    }

    #[test]
    fn lock_free_reset_discards_only_stale_samples() {
        let rate = 48_000;
        let (shared, mut consumer) = AudioSharedBuffer::create_pair(rate, 1.0, false);

        // Push old track samples (0.25)
        let old = vec![0.25f32; 4800 * 2];
        assert_eq!(shared.try_push_stereo_samples(&old), old.len());

        // Reset before consumer ever reads old samples, then immediately push new samples (0.75)
        shared.reset_for_position(12.5);
        let new_samples = vec![0.75f32; 4800 * 2];
        assert_eq!(shared.try_push_stereo_samples(&new_samples), new_samples.len());
        shared.set_playing(true);

        // First callback discards old samples and immediately plays new samples
        let mut out = vec![0.0f32; 2400 * 2];
        consumer.fill_output(&mut out, 2);
        // After 50ms ramp, output should be 0.75 (NOT 0.25!)
        assert!((out[out.len() - 2] - 0.75).abs() < 1e-3);
        assert!((shared.position_secs() - 12.55).abs() < 0.01);
    }

    #[test]
    fn underrun_fades_out_and_resumes_smoothly_without_hard_step() {
        let rate = 48_000;
        let (shared, mut consumer) = AudioSharedBuffer::create_pair(rate, 1.0, false);

        // Prime with 50ms of 0.8 signal so gain reaches 1.0
        let prime = vec![0.8f32; 2400 * 2];
        shared.try_push_stereo_samples(&prime);
        shared.set_playing(true);
        let mut out = vec![0.0f32; 2400 * 2];
        consumer.fill_output(&mut out, 2);
        assert!((out[out.len() - 2] - 0.8).abs() < 1e-3);

        // Trigger underrun (buffer empty, end_of_stream=false)
        let mut underrun_out = vec![0.0f32; 512 * 2];
        consumer.fill_output(&mut underrun_out, 2);
        // First underrun sample must NOT snap immediately to 0.0; it decays smoothly from ~0.8
        assert!(underrun_out[0] > 0.75);
        // By the end of ~10ms, it has smoothly decayed near 0.0
        assert!(underrun_out[underrun_out.len() - 2] < 0.02);

        // Push new samples to resume: first sample should softly fade in from near 0 (no 0 -> 0.8 click!)
        let resume = vec![0.8f32; 1024 * 2];
        shared.try_push_stereo_samples(&resume);
        let mut resume_out = vec![0.0f32; 1024 * 2];
        consumer.fill_output(&mut resume_out, 2);
        assert!(resume_out[0] < 0.05);
        assert!((resume_out[resume_out.len() - 2] - 0.8).abs() < 1e-3);
    }

    #[test]
    fn bass_and_beat_detector_responds_to_low_frequency_pulses_and_decays_cleanly() {
        let rate = 48_000u32;
        let (shared, mut consumer) = AudioSharedBuffer::create_pair(rate, 1.0, false);
        assert_eq!(shared.bass_level(), 0.0);
        assert_eq!(shared.beat_pulse(), 0.0);

        let mut out = vec![0.0f32; 480 * 2]; // 10ms WASAPI callback
        shared.set_playing(true);

        // 1. High-frequency 4 kHz tone should be strongly attenuated by <160Hz LPF
        let hf_frames = rate as usize / 5; // 200ms
        let mut hf_pcm = Vec::with_capacity(hf_frames * 2);
        for i in 0..hf_frames {
            let s = (2.0 * std::f32::consts::PI * 4000.0 * (i as f32) / (rate as f32)).sin() * 0.7;
            hf_pcm.push(s);
            hf_pcm.push(s);
        }
        shared.try_push_stereo_samples(&hf_pcm);
        let mut max_hf_bass = 0.0f32;
        for _ in 0..20 {
            consumer.fill_output(&mut out, 2);
            let b = shared.bass_level();
            let p = shared.beat_pulse();
            assert!((0.0..=1.0).contains(&b), "bass out of range: {b}");
            assert!((0.0..=1.0).contains(&p), "beat out of range: {p}");
            max_hf_bass = max_hf_bass.max(b);
        }
        assert!(
            max_hf_bass < 0.15,
            "4kHz signal should not trigger strong bass: {max_hf_bass}"
        );

        // 2. Low-frequency 80 Hz kick pulse should drive both bass_level and beat_pulse high
        let bass_frames = (rate as usize * 150) / 1000; // 150ms kick
        let mut bass_pcm = Vec::with_capacity(bass_frames * 2);
        for i in 0..bass_frames {
            let s = (2.0 * std::f32::consts::PI * 80.0 * (i as f32) / (rate as f32)).sin() * 0.8;
            bass_pcm.push(s);
            bass_pcm.push(s);
        }
        shared.try_push_stereo_samples(&bass_pcm);
        let mut max_lf_bass = 0.0f32;
        let mut max_beat = 0.0f32;
        for _ in 0..15 {
            consumer.fill_output(&mut out, 2);
            let b = shared.bass_level();
            let p = shared.beat_pulse();
            assert!((0.0..=1.0).contains(&b), "bass out of range: {b}");
            assert!((0.0..=1.0).contains(&p), "beat out of range: {p}");
            max_lf_bass = max_lf_bass.max(b);
            max_beat = max_beat.max(p);
        }
        assert!(
            max_lf_bass > 0.5,
            "80Hz kick should produce strong bass_level, got {max_lf_bass}"
        );
        assert!(
            max_beat > 0.5,
            "80Hz kick onset should produce strong beat_pulse, got {max_beat}"
        );

        // 3. Pausing should smoothly decay both bass_level and beat_pulse cleanly to 0.0
        shared.set_playing(false);
        for _ in 0..120 {
            consumer.fill_output(&mut out, 2);
            let b = shared.bass_level();
            let p = shared.beat_pulse();
            assert!((0.0..=1.0).contains(&b));
            assert!((0.0..=1.0).contains(&p));
        }
        assert!(
            shared.bass_level() < 0.01,
            "bass_level did not decay when paused: {}",
            shared.bass_level()
        );
        assert!(
            shared.beat_pulse() < 0.01,
            "beat_pulse did not decay when paused: {}",
            shared.beat_pulse()
        );
    }

    #[test]
    fn eight_band_equalizer_boosts_low_frequency_sine_without_clipping() {
        let rate = 48_000u32;
        let frames = 4800usize; // 100ms
        let mut sine_60hz = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * 60.0 * (i as f32) / (rate as f32)).sin() * 0.25;
            sine_60hz.push(s);
            sine_60hz.push(s);
        }

        // Baseline: EQ disabled
        let (sh_flat, mut c_flat) = AudioSharedBuffer::create_pair(rate, 1.0, false);
        sh_flat.try_push_stereo_samples(&sine_60hz);
        sh_flat.set_playing(true);
        let mut out_flat = vec![0.0f32; frames * 2];
        c_flat.fill_output(&mut out_flat, 2);
        let rms_flat: f32 = (out_flat[2400..].iter().map(|x| x * x).sum::<f32>()
            / (out_flat.len() - 2400) as f32)
            .sqrt();

        // Boosted: +9 dB on band 0 (60 Hz low-shelf)
        let (sh_eq, mut c_eq) = AudioSharedBuffer::create_pair(rate, 1.0, false);
        sh_eq.set_equalizer(true, [9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        sh_eq.try_push_stereo_samples(&sine_60hz);
        sh_eq.set_playing(true);
        let mut out_eq = vec![0.0f32; frames * 2];
        c_eq.fill_output(&mut out_eq, 2);
        let rms_eq: f32 = (out_eq[2400..].iter().map(|x| x * x).sum::<f32>()
            / (out_eq.len() - 2400) as f32)
            .sqrt();

        // At the low-shelf corner frequency (60 Hz), RBJ low-shelf +9 dB yields +4.5 dB (~1.68x RMS)
        assert!(
            rms_eq > rms_flat * 1.55,
            "60Hz +9dB shelf should boost RMS by ~+4.5dB at corner (flat={rms_flat:.4}, eq={rms_eq:.4})"
        );
        for &s in &out_eq {
            assert!(s.is_finite() && s.abs() <= 1.0, "EQ output out of [-1, 1]: {s}");
        }
    }

    #[test]
    fn spectrum_analyzer_separates_bass_and_treble_frequencies() {
        let rate = 48_000u32;
        let frames = 2048usize;

        let run_sine = |freq_hz: f32| -> [f32; SPECTRUM_BANDS] {
            let mut buf = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let s = (2.0 * std::f32::consts::PI * freq_hz * (i as f32) / (rate as f32)).sin()
                    * 0.5;
                buf.push(s);
                buf.push(s);
            }
            let (sh, mut c) = AudioSharedBuffer::create_pair(rate, 0.8, false);
            sh.try_push_stereo_samples(&buf);
            sh.set_playing(true);
            let mut out = vec![0.0f32; frames * 2];
            c.fill_output(&mut out, 2);
            sh.spectrum_bands()
        };

        let bass = run_sine(120.0);
        let treble = run_sine(4000.0);

        let bass_peak_idx = bass
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        let treble_peak_idx = treble
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();

        assert!(
            bass_peak_idx < 10 && bass[bass_peak_idx] > 0.5,
            "120 Hz sine should peak in low bands (idx={bass_peak_idx}, val={:.3})",
            bass[bass_peak_idx]
        );
        assert!(
            treble_peak_idx > 16 && treble[treble_peak_idx] > 0.5,
            "4 kHz sine should peak in high bands (idx={treble_peak_idx}, val={:.3})",
            treble[treble_peak_idx]
        );
    }
}
