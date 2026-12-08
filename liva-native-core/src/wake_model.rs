//! Trained wake-word classifier — the real detector `wake.rs`'s module docs
//! call "a dedicated openWakeWord-style detector" that can replace the
//! transcription-based `asr_prefix` heuristic.
//!
//! This re-implements the (Apache-2.0) `livekit-wakeword` Rust crate's
//! inference pipeline in-house against LIVA's own `ort` (rc.9, native
//! onnxruntime backend) rather than depending on that crate directly: on
//! non-aarch64-Windows targets it requires `ort`'s `alternative-backend`
//! feature + a pure-Rust `ort-tract` backend, and Cargo unifies features
//! across the whole dependency graph — pulling it in silently switched
//! *every* other `ort::Session` in this process (VAD/GTCRN/Smart Turn/STT/
//! TTS) onto an uninitialized alternative backend, crashing them all with
//! "attempted to use `ort` APIs before initializing a backend". Confirmed
//! by the actual test failures, not a hypothetical.
//!
//! Two small bundled models (Apache-2.0, from `livekit/rust-sdks`
//! `livekit-wakeword/onnx/`) plus one trained classifier per accent/language
//! (from the Python `livekit-wakeword` training toolkit — see
//! `docs/99-luu-tru/bao-cao-lich-su/LIVA_OSS_Research_2026-07.md`):
//!   1. `models/wakeword_melspec.onnx` — raw f32 PCM [1, num_samples] →
//!      mel spectrogram [1, 1, time_frames, 32]; post-processed `x/10 + 2`
//!      (matches openWakeWord's `melspec_transform`).
//!   2. `models/wakeword_embedding.onnx` — one 76-frame×32-mel window
//!      [1, 76, 32, 1] → a 96-dim embedding [1, 1, 1, 96].
//!   3. The trained classifier — a stack of the last 16 embeddings
//!      [1, 16, 96] → a single confidence score.
//!
//! Exact tensor names/shapes verified against the actual `.onnx` graphs via
//! the `onnx_probe` diagnostic bin, not just the reference source's doc
//! comments.
//!
//! [`TrainedWakeDetector::push_and_check`] buffers incoming 16kHz mono f32
//! audio and runs the mel→embedding→classify pipeline every
//! [`PREDICT_INTERVAL_SAMPLES`] (~200ms) over a rolling ~2.5s window.
//!
//! To keep Raspberry Pi / low-power CPU cost small without drifting from the
//! full-window reference (`predict_raw`), all three ORT sessions are pinned to
//! a single intra/inter thread, and the streaming path caches rolling mel
//! frames (`512`-sample window, `160`-sample hop, no padding) plus recent
//! 96-dim embeddings keyed by global mel frame index. Each 200ms step computes
//! only the newly arrived mel frames and uncached embedding windows while
//! preserving `top_db = 80 dB` window-floor equivalence with `predict_raw`.
use ort::{session::Session, value::Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;

const SAMPLE_RATE: usize = 16000;
const RING_SECONDS: f32 = 2.5; // just above the model's ~2s minimum
const RING_LEN: usize = (SAMPLE_RATE as f32 * RING_SECONDS) as usize;
const PREDICT_INTERVAL_SAMPLES: usize = SAMPLE_RATE / 5; // ~200ms

const MEL_BINS: usize = 32;
/// `wakeword_melspec.onnx` STFT Conv1d parameters (`kernel_shape=[512]`,
/// `strides=[160]`, `pads=[0, 0]`, `top_db=80.0` scaled by `/10.0` -> `8.0`).
const MEL_WINDOW_SAMPLES: usize = 512;
const MEL_HOP_SAMPLES: usize = 160;
const MEL_TOP_DB_SCALED: f32 = 8.0;

const EMBEDDING_WINDOW: usize = 76; // mel frames per embedding
const EMBEDDING_STRIDE: usize = 8; // mel frames between embeddings
const EMBEDDING_DIM: usize = 96;
const MIN_EMBEDDINGS: usize = 16; // classifier input length
const MIN_MEL_FRAMES_FOR_CLASSIFY: usize =
    (MIN_EMBEDDINGS - 1) * EMBEDDING_STRIDE + EMBEDDING_WINDOW;

fn build_single_thread_session(path: &Path, label: &str) -> Result<Session, String> {
    Session::builder()
        .map_err(|e| format!("SessionBuilder: {}", e))?
        .with_intra_threads(1)
        .map_err(|e| format!("SessionBuilder intra_threads: {}", e))?
        .with_inter_threads(1)
        .map_err(|e| format!("SessionBuilder inter_threads: {}", e))?
        .commit_from_file(path)
        .map_err(|e| format!("load {} at {:?}: {}", label, path, e))
}

fn resolve_bundled_model(env_var: &str, default_name: &str) -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Ok(p) = std::env::var(env_var)
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    for candidate in [
        PathBuf::from(format!("models/{}", default_name)),
        PathBuf::from(format!("../models/{}", default_name)),
        // liva-desktop/src-tauri is two levels below the repo root
        PathBuf::from(format!("../../models/{}", default_name)),
    ] {
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(format!("models/{}", default_name))
}

struct MelspectrogramModel {
    session: Session,
}

impl MelspectrogramModel {
    fn new() -> Result<Self, String> {
        let path = resolve_bundled_model("LIVA_WAKE_MELSPEC_PATH", "wakeword_melspec.onnx");
        let session = build_single_thread_session(&path, "melspectrogram model")?;
        Ok(Self { session })
    }

    /// samples: f32 PCM in [-1.0, 1.0]. Returns mel features flattened
    /// row-major as (time_frames, MEL_BINS), plus the frame count.
    fn detect(&mut self, samples: &[f32]) -> Result<(Vec<f32>, usize), String> {
        let inputs = ort::inputs![
            "input" => Value::from_array((vec![1usize, samples.len()], samples.to_vec())).map_err(|e| e.to_string())?,
        ];
        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("melspec run: {}", e))?;
        let (shape, data) = outputs
            .get("output")
            .ok_or("melspec: missing 'output'")?
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let time_frames = shape[2] as usize;
        let mel_bins = shape[3] as usize;
        if mel_bins != MEL_BINS {
            return Err(format!(
                "melspec: expected {} mel bins, model gave {}",
                MEL_BINS, mel_bins
            ));
        }
        // Post-process to match openWakeWord's melspec_transform: x/10 + 2.
        let mel: Vec<f32> = data.iter().map(|&x| x / 10.0 + 2.0).collect();
        Ok((mel, time_frames))
    }
}

struct EmbeddingModel {
    session: Session,
}

impl EmbeddingModel {
    fn new() -> Result<Self, String> {
        let path = resolve_bundled_model("LIVA_WAKE_EMBEDDING_PATH", "wakeword_embedding.onnx");
        let session = build_single_thread_session(&path, "embedding model")?;
        Ok(Self { session })
    }

    /// mel_window: exactly EMBEDDING_WINDOW*MEL_BINS (76*32) f32 values,
    /// row-major (time, mel). Returns a 96-dim embedding.
    fn detect(&mut self, mel_window: &[f32]) -> Result<Vec<f32>, String> {
        let inputs = ort::inputs![
            "input_1" => Value::from_array((vec![1usize, EMBEDDING_WINDOW, MEL_BINS, 1], mel_window.to_vec())).map_err(|e| e.to_string())?,
        ];
        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("embedding run: {}", e))?;
        let (_, data) = outputs
            .get("conv2d_19")
            .ok_or("embedding: missing 'conv2d_19'")?
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if data.len() != EMBEDDING_DIM {
            return Err(format!(
                "embedding: expected {} dims, got {}",
                EMBEDDING_DIM,
                data.len()
            ));
        }
        Ok(data.to_vec())
    }
}

struct CachedEmbedding {
    floor_used: f32,
    min_raw_mel: f32,
    values: [f32; EMBEDDING_DIM],
}

#[derive(Default)]
struct StreamingCache {
    /// Global sample index corresponding to `ring[0]`.
    ring_start_sample: u64,
    /// Global sample index corresponding to `mel_frames[0]`.
    mel_start_sample: u64,
    /// Monotonic global mel frame index corresponding to `mel_frames[0]`.
    mel_base_frame: u64,
    /// Next safe epoch base when resetting `mel_frames` so stale keys never collide.
    next_epoch_frame: u64,
    /// Rolling mel frames (`x/10 + 2` after per-chunk `top_db=80` clamp).
    mel_frames: VecDeque<[f32; MEL_BINS]>,
    mel_frame_max: VecDeque<f32>,
    mel_frame_min: VecDeque<f32>,
    /// Per-frame `chunk_max - MEL_TOP_DB_SCALED` active when the frame was computed.
    mel_frame_chunk_floor: VecDeque<f32>,
    /// Bounded cache of recent embeddings keyed by global mel start frame.
    embeddings: HashMap<u64, CachedEmbedding>,
    #[cfg(test)]
    mel_samples_computed: u64,
    #[cfg(test)]
    emb_windows_computed: u64,
    #[cfg(test)]
    emb_cache_hits: u64,
    #[cfg(test)]
    corrupt_drop_one_mel_frame: bool,
}

impl StreamingCache {
    fn clear_mel_and_embeddings(&mut self) {
        self.mel_frames.clear();
        self.mel_frame_max.clear();
        self.mel_frame_min.clear();
        self.mel_frame_chunk_floor.clear();
        self.embeddings.clear();
    }

    fn push_mel_batch(&mut self, flat_mel: &[f32], num_frames: usize) {
        let mut chunk_max = f32::NEG_INFINITY;
        for &v in flat_mel {
            if v > chunk_max {
                chunk_max = v;
            }
        }
        let chunk_floor = chunk_max - MEL_TOP_DB_SCALED;
        for frame_slice in flat_mel.chunks_exact(MEL_BINS).take(num_frames) {
            let mut frame = [0.0f32; MEL_BINS];
            frame.copy_from_slice(frame_slice);
            let mut fmax = f32::NEG_INFINITY;
            let mut fmin = f32::INFINITY;
            for &v in &frame {
                if v > fmax {
                    fmax = v;
                }
                if v < fmin {
                    fmin = v;
                }
            }
            self.mel_frames.push_back(frame);
            self.mel_frame_max.push_back(fmax);
            self.mel_frame_min.push_back(fmin);
            self.mel_frame_chunk_floor.push_back(chunk_floor);
        }
    }

    fn drop_front_frames(&mut self, count: usize) {
        for _ in 0..count {
            self.mel_frames.pop_front();
            self.mel_frame_max.pop_front();
            self.mel_frame_min.pop_front();
            self.mel_frame_chunk_floor.pop_front();
        }
    }
}

pub struct TrainedWakeDetector {
    mel_model: MelspectrogramModel,
    emb_model: EmbeddingModel,
    classifiers: HashMap<String, Session>,
    ring: VecDeque<f32>,
    since_last_predict: usize,
    threshold: f32,
    cache: Box<StreamingCache>,
}

impl TrainedWakeDetector {
    /// Load one classifier per path (e.g. one per language/accent — a hit on
    /// *any* of them counts as a wake). `threshold` is the per-classifier
    /// confidence cutoff (the livekit-wakeword project's own benchmark found
    /// ~0.68 optimal for its conv-attention head; tune per exported model
    /// via the training toolkit's `eval` step). Expects 16kHz mono input —
    /// LIVA's mic pipeline is already 16kHz, so no resampling is needed here.
    pub fn new(model_paths: &[impl AsRef<Path>], threshold: f32) -> Result<Self, String> {
        let mut classifiers = HashMap::new();
        for path in model_paths {
            let path = path.as_ref();
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("wakeword")
                .to_string();
            let session = build_single_thread_session(path, &format!("classifier '{}'", name))?;
            classifiers.insert(name, session);
        }
        Ok(Self {
            mel_model: MelspectrogramModel::new()?,
            emb_model: EmbeddingModel::new()?,
            classifiers,
            ring: VecDeque::with_capacity(RING_LEN),
            since_last_predict: 0,
            threshold,
            cache: Box::default(),
        })
    }

    /// Ngưỡng tin cậy hiện tại của classifier đánh thức.
    pub fn threshold(&self) -> f32 {
        self.threshold
    }

    /// Cập nhật nóng ngưỡng tin cậy classifier (`0.30..=0.95`, từ chối `NaN`/ngoài dải).
    pub fn set_threshold(&mut self, threshold: f32) -> Result<f32, String> {
        let valid = crate::wake::validate_wake_threshold(threshold)?;
        self.threshold = valid;
        Ok(valid)
    }

    /// Push new 16kHz mono f32 samples ([-1.0, 1.0]). Returns
    /// `Some((name, score))` the moment any loaded classifier crosses
    /// `threshold` on a periodic check (not necessarily every call — see
    /// module docs).
    pub fn push_and_check(&mut self, samples: &[f32]) -> Option<(String, f32)> {
        match self.push_scores(samples) {
            Ok(Some(scores)) => scores
                .into_iter()
                .filter(|(_, score)| *score > self.threshold)
                .max_by(|a, b| a.1.total_cmp(&b.1)),
            Ok(None) => None,
            Err(e) => {
                tracing::error!("Wake-word predict failed: {}", e);
                None
            }
        }
    }

    /// Feed streaming audio and expose raw classifier scores at the normal
    /// inference cadence. Production detection remains in [`Self::push_and_check`];
    /// this threshold-free path exists so the corpus benchmark can sweep a
    /// threshold and calculate recall/FPPH without duplicating the ring logic.
    pub fn push_scores(&mut self, samples: &[f32]) -> Result<Option<HashMap<String, f32>>, String> {
        for &s in samples {
            self.ring.push_back(s.clamp(-1.0, 1.0));
            if self.ring.len() > RING_LEN {
                self.ring.pop_front();
                self.cache.ring_start_sample += 1;
            }
        }
        self.since_last_predict += samples.len();
        if self.since_last_predict < PREDICT_INTERVAL_SAMPLES || self.classifiers.is_empty() {
            return Ok(None);
        }
        self.since_last_predict = 0;
        self.predict_streaming().map(Some)
    }

    /// Legacy streaming path kept exclusively for equivalence tests: recomputes
    /// the entire rolling ~2.5s window from scratch via [`Self::predict_raw`].
    #[cfg(test)]
    fn push_scores_legacy(
        &mut self,
        samples: &[f32],
    ) -> Result<Option<HashMap<String, f32>>, String> {
        for &s in samples {
            self.ring.push_back(s.clamp(-1.0, 1.0));
            if self.ring.len() > RING_LEN {
                self.ring.pop_front();
            }
        }
        self.since_last_predict += samples.len();
        if self.since_last_predict < PREDICT_INTERVAL_SAMPLES || self.classifiers.is_empty() {
            return Ok(None);
        }
        self.since_last_predict = 0;
        let audio: Vec<f32> = self.ring.iter().copied().collect();
        self.predict_raw(&audio).map(Some)
    }

    fn reset_mel_cache_from_ring(&mut self) -> Result<usize, String> {
        let audio: Vec<f32> = self.ring.iter().copied().collect();
        #[cfg(test)]
        {
            self.cache.mel_samples_computed += audio.len() as u64;
        }
        let (mel, num_frames) = self.mel_model.detect(&audio)?;
        self.cache.clear_mel_and_embeddings();
        self.cache.mel_start_sample = self.cache.ring_start_sample;
        self.cache.mel_base_frame = self.cache.next_epoch_frame;
        self.cache.next_epoch_frame = self
            .cache
            .next_epoch_frame
            .saturating_add(num_frames as u64 + 1024);
        self.cache.push_mel_batch(&mel, num_frames);
        Ok(num_frames)
    }

    fn predict_streaming(&mut self) -> Result<HashMap<String, f32>, String> {
        let ring_len = self.ring.len();
        if ring_len < MEL_WINDOW_SAMPLES {
            return Ok(HashMap::new());
        }
        let target_num_frames = (ring_len - MEL_WINDOW_SAMPLES) / MEL_HOP_SAMPLES + 1;
        if target_num_frames < MIN_MEL_FRAMES_FOR_CLASSIFY {
            return Ok(HashMap::new());
        }

        // 1. Synchronize rolling mel buffer with `self.ring`.
        let sample_delta = self
            .cache
            .ring_start_sample
            .saturating_sub(self.cache.mel_start_sample);
        let can_slide = !self.cache.mel_frames.is_empty()
            && self.cache.ring_start_sample >= self.cache.mel_start_sample
            && sample_delta.is_multiple_of(MEL_HOP_SAMPLES as u64)
            && ((sample_delta / MEL_HOP_SAMPLES as u64) as usize) <= self.cache.mel_frames.len();

        let num_frames = if can_slide {
            let drop_frames = (sample_delta / MEL_HOP_SAMPLES as u64) as usize;
            self.cache.drop_front_frames(drop_frames);
            self.cache.mel_start_sample += sample_delta;
            self.cache.mel_base_frame += drop_frames as u64;
            if self.cache.mel_base_frame + target_num_frames as u64 >= self.cache.next_epoch_frame {
                self.cache.next_epoch_frame =
                    self.cache.mel_base_frame + target_num_frames as u64 + 1024;
            }

            let have_frames = self.cache.mel_frames.len();
            let need_new = target_num_frames.saturating_sub(have_frames);
            if need_new > 0 {
                let first_sample = have_frames * MEL_HOP_SAMPLES;
                let end_sample = (target_num_frames - 1) * MEL_HOP_SAMPLES + MEL_WINDOW_SAMPLES;
                if end_sample <= ring_len {
                    let mut chunk = Vec::with_capacity(end_sample - first_sample);
                    let (s1, s2) = self.ring.as_slices();
                    if end_sample <= s1.len() {
                        chunk.extend_from_slice(&s1[first_sample..end_sample]);
                    } else if first_sample >= s1.len() {
                        chunk
                            .extend_from_slice(&s2[first_sample - s1.len()..end_sample - s1.len()]);
                    } else {
                        chunk.extend_from_slice(&s1[first_sample..]);
                        chunk.extend_from_slice(&s2[..end_sample - s1.len()]);
                    }
                    #[cfg(test)]
                    {
                        self.cache.mel_samples_computed += chunk.len() as u64;
                    }
                    let (new_mel, new_count) = self.mel_model.detect(&chunk)?;
                    if new_count == need_new {
                        self.cache.push_mel_batch(&new_mel, new_count);
                        #[cfg(test)]
                        if self.cache.corrupt_drop_one_mel_frame && self.cache.mel_frames.len() > 1
                        {
                            // NC simulation: drop 1 mel frame from the rolling buffer and
                            // advance `mel_start_sample` by 1 hop so the lost frame is not
                            // silently re-fetched on the next step.
                            self.cache.drop_front_frames(1);
                            self.cache.mel_start_sample += MEL_HOP_SAMPLES as u64;
                        }
                        self.cache.mel_frames.len()
                    } else {
                        // External model with unexpected STFT geometry: fall back cleanly.
                        self.reset_mel_cache_from_ring()?
                    }
                } else {
                    self.reset_mel_cache_from_ring()?
                }
            } else {
                self.cache.mel_frames.len()
            }
        } else {
            self.reset_mel_cache_from_ring()?
        };

        if num_frames < MIN_MEL_FRAMES_FOR_CLASSIFY {
            return Ok(HashMap::new());
        }

        // 2. Compute exact `top_db = 80 dB` window floor (`max_mel - 8.0`).
        //    If an earlier chunk peak >80 dB above a surviving frame rolled out
        //    of the 2.5s window, refresh mel frames once to stay exact.
        let mut window_max = self
            .cache
            .mel_frame_max
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let mut cur_floor = window_max - MEL_TOP_DB_SCALED;

        let needs_floor_refresh = self
            .cache
            .mel_frame_chunk_floor
            .iter()
            .zip(self.cache.mel_frame_min.iter())
            .any(|(&cf, &fmin)| cf > cur_floor + 1e-5 && fmin <= cf + 1e-4);

        let num_frames = if needs_floor_refresh {
            let refreshed = self.reset_mel_cache_from_ring()?;
            if refreshed < MIN_MEL_FRAMES_FOR_CLASSIFY {
                return Ok(HashMap::new());
            }
            window_max = self
                .cache
                .mel_frame_max
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            cur_floor = window_max - MEL_TOP_DB_SCALED;
            refreshed
        } else {
            num_frames
        };

        // 3. Gather the last `MIN_EMBEDDINGS` (16) windows, reusing cached
        //    embeddings whenever the window floor did not change their input.
        let total_embeddings = (num_frames - EMBEDDING_WINDOW) / EMBEDDING_STRIDE + 1;
        if total_embeddings < MIN_EMBEDDINGS {
            return Ok(HashMap::new());
        }
        let first_emb_idx = total_embeddings - MIN_EMBEDDINGS;

        let mut slots: [[f32; EMBEDDING_DIM]; MIN_EMBEDDINGS] =
            [[0.0f32; EMBEDDING_DIM]; MIN_EMBEDDINGS];
        // Re-use one 76×32 buffer per single-window ORT call so ORT's CPU
        // memory arena stays at batch=1 footprint (~33 MiB RSS instead of
        // expanding to ~49 MiB on a batch=16 transient refresh).
        let mut window_buf: Vec<f32> = Vec::with_capacity(EMBEDDING_WINDOW * MEL_BINS);

        for (slot_idx, slot) in slots.iter_mut().enumerate() {
            let local_start = (first_emb_idx + slot_idx) * EMBEDDING_STRIDE;
            let global_start = self.cache.mel_base_frame + local_start as u64;

            if let Some(cached) = self.cache.embeddings.get(&global_start) {
                let floor_unchanged = (cached.floor_used - cur_floor).abs() <= 1e-5;
                let unclipped_both = cached.min_raw_mel >= cached.floor_used + 1e-5
                    && cached.min_raw_mel >= cur_floor + 1e-5;
                if floor_unchanged || unclipped_both {
                    *slot = cached.values;
                    #[cfg(test)]
                    {
                        self.cache.emb_cache_hits += 1;
                    }
                    continue;
                }
            }

            let mut min_raw = f32::INFINITY;
            window_buf.clear();
            for offset in 0..EMBEDDING_WINDOW {
                let idx = local_start + offset;
                let fmin = self.cache.mel_frame_min[idx];
                if fmin < min_raw {
                    min_raw = fmin;
                }
                let frame = &self.cache.mel_frames[idx];
                if fmin >= cur_floor {
                    window_buf.extend_from_slice(frame);
                } else {
                    for &v in frame {
                        window_buf.push(v.max(cur_floor));
                    }
                }
            }

            #[cfg(test)]
            {
                self.cache.emb_windows_computed += 1;
            }
            let emb_vec = self.emb_model.detect(&window_buf)?;
            let mut emb = [0.0f32; EMBEDDING_DIM];
            emb.copy_from_slice(&emb_vec);
            *slot = emb;
            self.cache.embeddings.insert(
                global_start,
                CachedEmbedding {
                    floor_used: cur_floor,
                    min_raw_mel: min_raw,
                    values: emb,
                },
            );
        }

        // Keep embedding cache bounded strictly to the active rolling window.
        let min_keep_frame = self.cache.mel_base_frame;
        self.cache
            .embeddings
            .retain(|&start_frame, _| start_frame >= min_keep_frame);

        let mut flat = Vec::with_capacity(MIN_EMBEDDINGS * EMBEDDING_DIM);
        for emb in &slots {
            flat.extend_from_slice(emb);
        }
        self.classify_embeddings(flat)
    }

    fn classify_embeddings(&mut self, flat: Vec<f32>) -> Result<HashMap<String, f32>, String> {
        let mut predictions = HashMap::new();
        for (name, session) in &mut self.classifiers {
            let inputs = ort::inputs![
                "embeddings" => Value::from_array((vec![1usize, MIN_EMBEDDINGS, EMBEDDING_DIM], flat.clone())).map_err(|e| e.to_string())?,
            ];
            let outputs = session
                .run(inputs)
                .map_err(|e| format!("classifier '{}' run: {}", name, e))?;
            let (_, data) = outputs
                .get("score")
                .ok_or_else(|| format!("classifier '{}': missing 'score' output", name))?
                .try_extract_tensor::<f32>()
                .map_err(|e| e.to_string())?;
            predictions.insert(name.clone(), data.first().copied().unwrap_or(0.0));
        }
        Ok(predictions)
    }

    /// Run the full mel→embedding→classify pipeline once on an arbitrary
    /// audio clip, bypassing the ring buffer/throttle — for one-shot
    /// evaluation (tests, the `wakeword_probe` diagnostic bin) rather than
    /// live streaming.
    pub fn predict_raw(&mut self, audio: &[f32]) -> Result<HashMap<String, f32>, String> {
        let (mel, num_frames) = self.mel_model.detect(audio)?;
        if num_frames < EMBEDDING_WINDOW {
            return Ok(HashMap::new());
        }

        let mut embeddings: Vec<Vec<f32>> = Vec::new();
        let mut start = 0;
        while start + EMBEDDING_WINDOW <= num_frames {
            let window = &mel[start * MEL_BINS..(start + EMBEDDING_WINDOW) * MEL_BINS];
            embeddings.push(self.emb_model.detect(window)?);
            start += EMBEDDING_STRIDE;
        }
        if embeddings.len() < MIN_EMBEDDINGS {
            return Ok(HashMap::new());
        }

        let last = &embeddings[embeddings.len() - MIN_EMBEDDINGS..];
        let mut flat = Vec::with_capacity(MIN_EMBEDDINGS * EMBEDDING_DIM);
        for e in last {
            flat.extend_from_slice(e);
        }

        self.classify_embeddings(flat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures_dir() -> Option<std::path::PathBuf> {
        for candidate in ["models/wake_fixtures", "../models/wake_fixtures"] {
            let p = std::path::PathBuf::from(candidate);
            if p.exists() {
                return Some(p);
            }
        }
        None
    }

    fn read_wav_pcm16_mono(path: &std::path::Path) -> Vec<f32> {
        let bytes = std::fs::read(path).expect("read wav");
        let mut pos = 12;
        let mut data = Vec::new();
        while pos + 8 <= bytes.len() {
            let chunk_id = &bytes[pos..pos + 4];
            let chunk_size =
                u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let body_start = pos + 8;
            if chunk_id == b"data" {
                data = bytes[body_start..body_start + chunk_size]
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect();
            }
            pos = body_start + chunk_size + (chunk_size % 2);
        }
        data
    }

    /// End-to-end validation against livekit-wakeword's own reference
    /// fixtures (Apache-2.0, `livekit/rust-sdks` `livekit-wakeword/tests/
    /// fixtures/`): if this from-scratch mel→embedding→classify port is
    /// correct, it must reproduce the reference crate's own pass/fail split
    /// on the SAME classifier + WAV clips (reference asserts score>=0.5 for
    /// positive.wav, score<0.5 for negative.wav).
    #[test]
    fn matches_reference_positive_and_negative_fixtures() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        let mut detector =
            TrainedWakeDetector::new(&[&classifier], 0.5).expect("load hey_livekit classifier");

        let positive = read_wav_pcm16_mono(&dir.join("positive.wav"));
        let pos_scores = detector
            .predict_raw(&positive)
            .expect("predict positive.wav");
        let pos_score = pos_scores["hey_livekit"];
        assert!(
            pos_score >= 0.5,
            "positive.wav score {} should be >= 0.5",
            pos_score
        );

        let negative = read_wav_pcm16_mono(&dir.join("negative.wav"));
        let neg_scores = detector
            .predict_raw(&negative)
            .expect("predict negative.wav");
        let neg_score = neg_scores["hey_livekit"];
        assert!(
            neg_score < 0.5,
            "negative.wav score {} should be < 0.5",
            neg_score
        );
    }

    #[test]
    fn short_audio_returns_no_scores() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        let mut detector =
            TrainedWakeDetector::new(&[&classifier], 0.5).expect("load hey_livekit classifier");

        let short = vec![0.0f32; 1600]; // 0.1s, far under the ~2s minimum
        let scores = detector.predict_raw(&short).expect("predict short clip");
        assert!(
            scores.is_empty(),
            "sub-minimum-duration audio should yield no scores"
        );
    }

    #[test]
    fn streaming_scores_are_available_for_benchmarking_without_thresholding() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        let mut detector =
            TrainedWakeDetector::new(&[&classifier], 0.5).expect("load hey_livekit classifier");
        let positive = read_wav_pcm16_mono(&dir.join("positive.wav"));

        let mut best = 0.0f32;
        for frame in positive.chunks(PREDICT_INTERVAL_SAMPLES) {
            if let Some(scores) = detector
                .push_scores(frame)
                .expect("streaming score should not fail")
            {
                best = best.max(scores.get("hey_livekit").copied().unwrap_or(0.0));
            }
        }

        assert!(best >= 0.5, "positive fixture best streaming score={best}");
    }

    /// Deterministic seeded noise + linear frequency chirp (+ high-dynamic-range
    /// burst) used to test streaming vs legacy `predict_raw` equivalence.
    fn build_seeded_noise_and_chirp_stream(total_samples: usize, seed: u64) -> Vec<f32> {
        let mut state = seed;
        let mut next_f32 = || -> f32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // Map to [-1.0, 1.0]
            ((state >> 40) as f32 / ((1u64 << 24) as f32)) * 2.0 - 1.0
        };

        let mut samples = Vec::with_capacity(total_samples);
        for i in 0..total_samples {
            let t = i as f32 / SAMPLE_RATE as f32;
            let mut val = next_f32() * 0.08;
            // Linear chirp 300 Hz -> 3400 Hz across t in [1.8s, 3.4s]
            if (1.8..3.4).contains(&t) {
                let u = t - 1.8;
                let phase = 2.0 * std::f32::consts::PI * (300.0 * u + 0.5 * (3100.0 / 1.6) * u * u);
                val += 0.65 * phase.sin();
            }
            // High-amplitude speech-band burst across t in [5.0s, 5.8s] to exercise
            // `top_db = 80 dB` window floor transitions.
            if (5.0..5.8).contains(&t) {
                let u = t - 5.0;
                let phase = 2.0 * std::f32::consts::PI * (650.0 * u + 120.0 * (8.0 * u).sin());
                val += 0.85 * phase.sin();
            }
            samples.push(val.clamp(-1.0, 1.0));
        }
        samples
    }

    fn compare_streaming_vs_legacy(
        classifier: &std::path::Path,
        audio: &[f32],
        chunk_size: usize,
        corrupt_drop_one_frame: bool,
    ) -> (usize, f32, u64, u64, u64) {
        let mut streaming =
            TrainedWakeDetector::new(&[classifier], 0.5).expect("load streaming detector");
        streaming.cache.corrupt_drop_one_mel_frame = corrupt_drop_one_frame;
        let mut legacy =
            TrainedWakeDetector::new(&[classifier], 0.5).expect("load legacy detector");

        let mut compared = 0usize;
        let mut max_abs_diff = 0.0f32;
        for (step, chunk) in audio.chunks(chunk_size).enumerate() {
            let new_out = streaming
                .push_scores(chunk)
                .expect("streaming push_scores should not fail");
            let old_out = legacy
                .push_scores_legacy(chunk)
                .expect("legacy push_scores should not fail");
            assert_eq!(
                new_out.is_some(),
                old_out.is_some(),
                "cadence mismatch at step {step}"
            );
            if let (Some(new_map), Some(old_map)) = (new_out, old_out) {
                assert_eq!(
                    new_map.is_empty(),
                    old_map.is_empty(),
                    "warmup/empty-score mismatch at step {step}"
                );
                for (name, old_score) in &old_map {
                    let new_score = new_map
                        .get(name)
                        .copied()
                        .unwrap_or_else(|| panic!("missing classifier '{name}' at step {step}"));
                    let diff = (new_score - old_score).abs();
                    if diff > max_abs_diff {
                        max_abs_diff = diff;
                    }
                    compared += 1;
                }
            }
        }
        (
            compared,
            max_abs_diff,
            streaming.cache.mel_samples_computed,
            streaming.cache.emb_windows_computed,
            streaming.cache.emb_cache_hits,
        )
    }

    #[test]
    fn k60_streaming_matches_legacy_within_1e4_on_seeded_noise_and_chirp() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        // 8.0s stream (40 chunks of 200ms = 3200 samples): covers warmup,
        // phase-0 & phase-4 alternation, chirp sweep, and dynamic-range peak.
        let audio = build_seeded_noise_and_chirp_stream(SAMPLE_RATE * 8, 0x5EED_C0DE_2026_0060);
        let (compared, max_abs_diff, mel_samples, emb_computed, emb_hits) =
            compare_streaming_vs_legacy(&classifier, &audio, PREDICT_INTERVAL_SAMPLES, false);

        eprintln!(
            "K60 noise+chirp (3200-sample chunks): compared={compared}, max_abs_diff={max_abs_diff:.3e}, mel_samples={mel_samples}, emb_computed={emb_computed}, emb_hits={emb_hits}"
        );
        assert!(
            compared >= 25,
            "expected at least 25 scored steps, got {compared}"
        );
        assert!(
            max_abs_diff <= 1e-4,
            "streaming vs legacy max_abs_diff={max_abs_diff:.6e} exceeded 1e-4"
        );
        // Verify rolling buffer actually skips redundant mel & embedding work
        // (legacy runs ~40_000 samples and 22 embeddings per scored step).
        let legacy_approx_mel_samples = (compared as u64) * (RING_LEN as u64);
        let legacy_approx_emb_windows = (compared as u64) * 22;
        assert!(
            emb_hits > 0 && emb_computed * 2 < legacy_approx_emb_windows,
            "rolling embedding cache did not sufficiently reduce work: computed={emb_computed}, hits={emb_hits}, legacy~={legacy_approx_emb_windows}"
        );
        assert!(
            mel_samples * 3 < legacy_approx_mel_samples,
            "rolling mel buffer did not sufficiently reduce work: mel_samples={mel_samples}, legacy~={legacy_approx_mel_samples}"
        );
    }

    #[test]
    fn k60_streaming_matches_legacy_on_real_fixtures_and_varied_chunk_sizes() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        let positive = read_wav_pcm16_mono(&dir.join("positive.wav"));
        let negative = read_wav_pcm16_mono(&dir.join("negative.wav"));

        // Concatenate negative + positive + silence + negative to exercise real
        // wake activation peak entering AND rolling out of the 2.5s window.
        let mut combined = Vec::new();
        combined.extend_from_slice(&negative);
        combined.extend_from_slice(&positive);
        combined.extend(std::iter::repeat_n(0.0f32, SAMPLE_RATE));
        combined.extend_from_slice(&negative);

        // Test 200ms (3200), 80ms (1280, openWakeWord native frame), and
        // non-160-aligned 512-sample audio callbacks.
        for chunk_size in [PREDICT_INTERVAL_SAMPLES, 1280, 512] {
            let (compared, max_abs_diff, _, _, _) =
                compare_streaming_vs_legacy(&classifier, &combined, chunk_size, false);
            eprintln!(
                "K60 fixtures (chunk={chunk_size}): compared={compared}, max_abs_diff={max_abs_diff:.3e}"
            );
            assert!(compared >= 15, "chunk={chunk_size}: compared={compared}");
            assert!(
                max_abs_diff <= 1e-4,
                "chunk={chunk_size}: max_abs_diff={max_abs_diff:.6e} exceeded 1e-4"
            );
        }
    }

    #[test]
    fn k60_nc_dropping_one_mel_frame_causes_equivalence_failure() {
        let Some(dir) = fixtures_dir() else {
            eprintln!("skip: models/wake_fixtures not present");
            return;
        };
        let classifier = dir.join("hey_livekit.onnx");
        let positive = read_wav_pcm16_mono(&dir.join("positive.wav"));
        let mut stream =
            build_seeded_noise_and_chirp_stream(SAMPLE_RATE * 4 + 1600, 0x5EED_C0DE_2026_0060);
        stream.extend_from_slice(&positive);
        stream.extend(std::iter::repeat_n(0.0f32, SAMPLE_RATE));

        let (compared, corrupted_max_diff, _, _, _) =
            compare_streaming_vs_legacy(&classifier, &stream, PREDICT_INTERVAL_SAMPLES, true);
        eprintln!(
            "K60 NC (drop 1 mel frame): compared={compared}, corrupted_max_diff={corrupted_max_diff:.6e}"
        );
        assert!(compared >= 20);
        assert!(
            corrupted_max_diff > 1e-4,
            "NC failed: dropping 1 mel frame only produced diff={corrupted_max_diff:.6e} (<= 1e-4)"
        );
    }
}
