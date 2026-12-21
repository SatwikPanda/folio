use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

pub const ELOQUENT_MODEL_FILENAME: &str = "gemma-4-E2B-it.litertlm";
pub const LITERT_DLL_FILENAME: &str = "litert-lm.dll";
pub const REQUIRED_DLLS: &[&str] = &["litert-lm.dll", "dxcompiler.dll", "dxil.dll"];
pub const ELOQUENT_MODEL_EXPECTED_BYTES: u64 = 2_481_831_936;
pub const ELOQUENT_MODEL_MIN_VALID_BYTES: u64 = 100_000_000;
pub const ELOQUENT_MODEL_URL: &str =
    "https://huggingface.co/litert-community/gemma-4-E2B-it-litert-lm/resolve/main/gemma-4-E2B-it.litertlm";
pub const LITERT_PYPI_METADATA_URL: &str = "https://pypi.org/pypi/litert-lm-api/0.21.0/json";

const ELOQUENT_SYSTEM_PROMPT: &str = "You are Eloquent, an offline voice dictation engine. \
Transcribe the user's speech cleanly into polished, well-punctuated text. \
Remove filler words (um, uh, like, you know), handle self-corrections naturally, \
and output only the final dictated text with no commentary, quotes, or preamble.";

/// Resolved locations of the bundled LiteRT-LM runtime DLL, Gemma 4 E2B model, and shader cache.
#[derive(Debug, Clone)]
pub struct EloquentPaths {
    pub runtime_dir: PathBuf,
    pub dll_path: PathBuf,
    pub model_path: PathBuf,
    pub cache_dir: PathBuf,
}

/// Install state of the offline GPU Eloquent runtime and model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EloquentInstallStatus {
    Installed {
        dir: PathBuf,
        total_bytes: u64,
    },
    NotInstalled {
        install_dir: PathBuf,
        partial_bytes: u64,
    },
}

/// Live progress snapshot reported while downloading the Eloquent runtime and model.
#[derive(Debug, Clone)]
pub struct EloquentDownloadProgress {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,
    pub eta_secs: Option<u64>,
    pub overall_fraction: f32,
}

/// Default per-user install location for downloaded Eloquent runtime & model files.
pub fn default_eloquent_install_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("prism-local")
        .join("eloquent")
}

/// Checks `<exe_dir>/eloquent/`, `<CARGO_MANIFEST_DIR>/runtime/eloquent/`, and
/// `%LOCALAPPDATA%/prism-local/eloquent/` for all required DLLs and a valid `gemma-4-E2B-it.litertlm`.
pub fn resolve_eloquent_paths() -> Option<EloquentPaths> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("eloquent"));
    }
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("runtime")
            .join("eloquent"),
    );
    candidates.push(default_eloquent_install_dir());

    let cache_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("prism-local")
        .join("eloquent_cache");

    for dir in candidates {
        let all_dlls_present = REQUIRED_DLLS.iter().all(|name| dir.join(name).is_file());
        let model = dir.join(ELOQUENT_MODEL_FILENAME);
        let model_ok = model
            .metadata()
            .map(|m| m.is_file() && m.len() >= ELOQUENT_MODEL_MIN_VALID_BYTES)
            .unwrap_or(false);
        if all_dlls_present && model_ok {
            return Some(EloquentPaths {
                dll_path: dir.join(LITERT_DLL_FILENAME),
                runtime_dir: dir,
                model_path: model,
                cache_dir,
            });
        }
    }
    None
}

/// Returns whether the offline GPU voice runtime is installed, plus disk size or partial bytes.
pub fn eloquent_install_status() -> EloquentInstallStatus {
    if let Some(paths) = resolve_eloquent_paths() {
        let mut total = paths.model_path.metadata().map(|m| m.len()).unwrap_or(0);
        for name in REQUIRED_DLLS {
            total = total.saturating_add(
                paths
                    .runtime_dir
                    .join(name)
                    .metadata()
                    .map(|m| m.len())
                    .unwrap_or(0),
            );
        }
        return EloquentInstallStatus::Installed {
            dir: paths.runtime_dir,
            total_bytes: total,
        };
    }

    let install_dir = default_eloquent_install_dir();
    let partial_bytes = install_dir
        .join(format!("{ELOQUENT_MODEL_FILENAME}.part"))
        .metadata()
        .map(|m| m.len())
        .unwrap_or(0);
    EloquentInstallStatus::NotInstalled {
        install_dir,
        partial_bytes,
    }
}

/// Formats byte counts cleanly for UI display (`B`, `KB`, `MB`, `GB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats an estimated time remaining in seconds cleanly for UI display.
pub fn format_eta(secs: u64) -> String {
    if secs >= 3600 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        format!("{h}h {m:02}m")
    } else if secs >= 60 {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}m {s:02}s")
    } else {
        format!("{secs}s")
    }
}

/// Computes root-mean-square energy of signed 16-bit PCM samples normalized to `[0.0, 1.0]`.
pub fn pcm_rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let f = s as f64 / 32768.0;
            f * f
        })
        .sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

/// Returns `true` if any 200ms frame (at 16 kHz = 3,200 samples) reaches `min_rms`.
pub fn has_speech_energy(samples: &[i16], min_rms: f32) -> bool {
    const FRAME: usize = 3_200;
    if samples.is_empty() {
        return false;
    }
    samples.chunks(FRAME).any(|frame| pcm_rms(frame) >= min_rms)
}

/// Walks backward in 100ms frames from the end of `samples` while energy stays below `silence_rms`.
pub fn trailing_silence_secs(samples: &[i16], sample_rate: u32, silence_rms: f32) -> f32 {
    if samples.is_empty() || sample_rate == 0 {
        return 0.0;
    }
    let frame = ((sample_rate / 10) as usize).max(1);
    let mut silent_samples = 0usize;
    let mut end = samples.len();
    while end > 0 {
        let start = end.saturating_sub(frame);
        if pcm_rms(&samples[start..end]) < silence_rms {
            silent_samples += end - start;
            end = start;
        } else {
            break;
        }
    }
    silent_samples as f32 / sample_rate as f32
}

/// Cleanly composes existing input text with committed live utterances and the current partial hypothesis.
pub fn compose_live_dictation(base: &str, committed: &str, partial: &str) -> String {
    let mut dictation = String::new();
    for seg in [committed.trim(), partial.trim()] {
        if seg.is_empty() {
            continue;
        }
        if !dictation.is_empty() {
            dictation.push(' ');
        }
        dictation.push_str(seg);
    }
    if dictation.is_empty() {
        return base.to_string();
    }
    if base.trim().is_empty() {
        return dictation;
    }
    if base.ends_with(char::is_whitespace) {
        format!("{base}{dictation}")
    } else {
        format!("{base} {dictation}")
    }
}

/// Extracts the Windows x64 wheel `(url, size_bytes)` from PyPI package metadata JSON.
pub fn parse_pypi_win_amd64_wheel_url(json_str: &str) -> Result<(String, u64)> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).context("Failed to parse PyPI JSON metadata")?;
    let urls = v
        .get("urls")
        .and_then(|u| u.as_array())
        .ok_or_else(|| anyhow!("PyPI metadata missing 'urls' array"))?;
    for entry in urls {
        let filename = entry.get("filename").and_then(|s| s.as_str()).unwrap_or("");
        if filename.ends_with("win_amd64.whl")
            && let Some(url) = entry.get("url").and_then(|s| s.as_str())
        {
            let size = entry.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
            return Ok((url.to_string(), size));
        }
    }
    Err(anyhow!("Could not find win_amd64 wheel in PyPI metadata"))
}

/// Encodes mono 16-bit signed little-endian PCM samples into a RIFF WAVE buffer.
pub fn encode_pcm16_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate: u32 = sample_rate * num_channels as u32 * (bits_per_sample as u32 / 8);
    let block_align: u16 = num_channels * (bits_per_sample / 8);
    let data_len: u32 = (samples.len() * 2) as u32;
    let riff_size: u32 = 36 + data_len;

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&num_channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Encodes arbitrary bytes as standard RFC 4648 base64 without line breaks.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Extracts the plain text transcription from a LiteRT-LM JSON response payload.
pub fn parse_litert_response_text(json_str: &str) -> Result<String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).context("Failed to parse LiteRT-LM JSON response")?;

    if let Some(arr) = v.get("content").and_then(|c| c.as_array()) {
        let mut text = String::new();
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("text")
                && let Some(t) = item.get("text").and_then(|t| t.as_str())
            {
                text.push_str(t);
            }
        }
        if !text.trim().is_empty() {
            return Ok(text.trim().to_string());
        }
    }

    if let Some(s) = v.get("content").and_then(|c| c.as_str())
        && !s.trim().is_empty()
    {
        return Ok(s.trim().to_string());
    }
    if let Some(s) = v.get("text").and_then(|c| c.as_str())
        && !s.trim().is_empty()
    {
        return Ok(s.trim().to_string());
    }
    if let Some(s) = v
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|first| first.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        && !s.trim().is_empty()
    {
        return Ok(s.trim().to_string());
    }

    Err(anyhow!("LiteRT-LM returned empty or unrecognized response: {json_str}"))
}

// ============================================================================
// Microphone Recorder (Win32 winmm.dll: 16 kHz, 16-bit, mono PCM)
// ============================================================================

pub struct AudioRecorder {
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    level_bits: Arc<AtomicU32>,
    samples: Arc<Mutex<Vec<i16>>>,
    accumulated_secs: Mutex<f32>,
    last_resumed_at: Mutex<Option<Instant>>,
    thread: Mutex<Option<JoinHandle<Result<()>>>>,
}

impl AudioRecorder {
    pub fn elapsed_secs(&self) -> f32 {
        let acc = *self
            .accumulated_secs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let live = self
            .last_resumed_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        acc + live
    }

    pub fn is_paused(&self) -> bool {
        self.paused_flag.load(Ordering::Acquire)
    }

    /// Toggles pause/resume state and returns the new paused value.
    pub fn toggle_pause(&self) -> bool {
        let next_paused = !self.paused_flag.load(Ordering::Acquire);
        if next_paused {
            if let Ok(mut last) = self.last_resumed_at.lock()
                && let Some(t) = last.take()
                && let Ok(mut acc) = self.accumulated_secs.lock()
            {
                *acc += t.elapsed().as_secs_f32();
            }
            self.level_bits.store(0f32.to_bits(), Ordering::Relaxed);
        } else if let Ok(mut last) = self.last_resumed_at.lock() {
            *last = Some(Instant::now());
        }
        self.paused_flag.store(next_paused, Ordering::Release);
        next_paused
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /// Returns a cloned slice of recorded PCM samples starting at `sample_offset` plus the total sample count.
    pub fn snapshot_from(&self, sample_offset: usize) -> (Vec<i16>, usize) {
        let guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let total = guard.len();
        let start = sample_offset.min(total);
        (guard[start..].to_vec(), total)
    }

    pub fn start() -> Result<Self> {
        #[cfg(target_os = "windows")]
        {
            let stop_flag = Arc::new(AtomicBool::new(false));
            let paused_flag = Arc::new(AtomicBool::new(false));
            let level_bits = Arc::new(AtomicU32::new(0f32.to_bits()));
            let samples = Arc::new(Mutex::new(Vec::with_capacity(16_000 * 30)));
            let stop_bg = stop_flag.clone();
            let paused_bg = paused_flag.clone();
            let level_bg = level_bits.clone();
            let samples_bg = samples.clone();
            let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();

            let thread = std::thread::Builder::new()
                .name("prism-voice-rec".to_string())
                .spawn(move || winmm_record_loop(stop_bg, paused_bg, level_bg, samples_bg, ready_tx))
                .context("Failed to spawn microphone recording thread")?;

            match ready_rx.recv() {
                Ok(Ok(())) => Ok(Self {
                    stop_flag,
                    paused_flag,
                    level_bits,
                    samples,
                    accumulated_secs: Mutex::new(0.0),
                    last_resumed_at: Mutex::new(Some(Instant::now())),
                    thread: Mutex::new(Some(thread)),
                }),
                Ok(Err(e)) => {
                    let _ = thread.join();
                    Err(e)
                }
                Err(_) => {
                    let _ = thread.join();
                    Err(anyhow!("Microphone recording thread exited unexpectedly"))
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            bail!("Voice recording is currently supported on Windows only.")
        }
    }

    /// Stops recording, joins the capture thread, and returns all captured 16 kHz mono PCM samples.
    pub fn stop(&self) -> Result<Vec<i16>> {
        self.stop_flag.store(true, Ordering::Release);
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(h) = handle {
            h.join()
                .map_err(|_| anyhow!("Microphone recording thread panicked"))??;
        }
        let guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.clone())
    }

    pub fn cancel(&self) {
        self.stop_flag.store(true, Ordering::Release);
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

impl Drop for AudioRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Ok(mut guard) = self.thread.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
fn winmm_record_loop(
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    level_bits: Arc<AtomicU32>,
    samples: Arc<Mutex<Vec<i16>>>,
    ready_tx: mpsc::Sender<Result<()>>,
) -> Result<()> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    type Hwavein = *mut c_void;
    type Mmresult = u32;

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_MAPPER: u32 = u32::MAX;
    const WHDR_DONE: u32 = 0x0000_0001;
    const MMSYSERR_NOERROR: u32 = 0;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveInOpen(
            phwi: *mut Hwavein,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> Mmresult;
        fn waveInPrepareHeader(hwi: Hwavein, pwh: *mut WaveHdr, cbwh: u32) -> Mmresult;
        fn waveInUnprepareHeader(hwi: Hwavein, pwh: *mut WaveHdr, cbwh: u32) -> Mmresult;
        fn waveInAddBuffer(hwi: Hwavein, pwh: *mut WaveHdr, cbwh: u32) -> Mmresult;
        fn waveInStart(hwi: Hwavein) -> Mmresult;
        fn waveInStop(hwi: Hwavein) -> Mmresult;
        fn waveInReset(hwi: Hwavein) -> Mmresult;
        fn waveInClose(hwi: Hwavein) -> Mmresult;
    }

    let sample_rate = 16_000u32;
    let fmt = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: 1,
        n_samples_per_sec: sample_rate,
        n_avg_bytes_per_sec: sample_rate * 2,
        n_block_align: 2,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwi: Hwavein = null_mut();
    let res = unsafe { waveInOpen(&mut hwi, WAVE_MAPPER, &fmt, 0, 0, 0) };
    if res != MMSYSERR_NOERROR || hwi.is_null() {
        let err = anyhow!("Could not open microphone (winmm error {res})");
        let _ = ready_tx.send(Err(anyhow!("{err}")));
        return Err(err);
    }

    // 4 x 100ms ring buffers (1600 samples = 3200 bytes each)
    const BUF_COUNT: usize = 4;
    const BUF_SAMPLES: usize = 1600;
    let mut buffers: Vec<Vec<i16>> = (0..BUF_COUNT).map(|_| vec![0i16; BUF_SAMPLES]).collect();
    let mut headers: Vec<WaveHdr> = buffers
        .iter_mut()
        .map(|b| WaveHdr {
            lp_data: b.as_mut_ptr() as *mut u8,
            dw_buffer_length: (BUF_SAMPLES * 2) as u32,
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: 0,
            dw_loops: 0,
            lp_next: null_mut(),
            reserved: 0,
        })
        .collect();

    for hdr in &mut headers {
        let r = unsafe { waveInPrepareHeader(hwi, hdr, std::mem::size_of::<WaveHdr>() as u32) };
        if r != MMSYSERR_NOERROR {
            unsafe {
                let _ = waveInClose(hwi);
            }
            let err = anyhow!("waveInPrepareHeader failed (winmm error {r})");
            let _ = ready_tx.send(Err(anyhow!("{err}")));
            return Err(err);
        }
        let r = unsafe { waveInAddBuffer(hwi, hdr, std::mem::size_of::<WaveHdr>() as u32) };
        if r != MMSYSERR_NOERROR {
            unsafe {
                let _ = waveInReset(hwi);
                let _ = waveInClose(hwi);
            }
            let err = anyhow!("waveInAddBuffer failed (winmm error {r})");
            let _ = ready_tx.send(Err(anyhow!("{err}")));
            return Err(err);
        }
    }

    let r = unsafe { waveInStart(hwi) };
    if r != MMSYSERR_NOERROR {
        unsafe {
            let _ = waveInReset(hwi);
            let _ = waveInClose(hwi);
        }
        let err = anyhow!("waveInStart failed (winmm error {r})");
        let _ = ready_tx.send(Err(anyhow!("{err}")));
        return Err(err);
    }

    let _ = ready_tx.send(Ok(()));

    while !stop_flag.load(Ordering::Acquire) {
        let mut drained = false;
        for (idx, hdr) in headers.iter_mut().enumerate() {
            if (hdr.dw_flags & WHDR_DONE) != 0 {
                drained = true;
                let n_samples = (hdr.dw_bytes_recorded as usize / 2).min(BUF_SAMPLES);
                if paused_flag.load(Ordering::Acquire) {
                    level_bits.store(0f32.to_bits(), Ordering::Relaxed);
                } else if n_samples > 0 {
                    let slice = &buffers[idx][..n_samples];
                    if let Ok(mut guard) = samples.lock() {
                        guard.extend_from_slice(slice);
                    }
                    let rms = pcm_rms(slice);
                    let norm = (rms * 4.5).clamp(0.0, 1.0);
                    level_bits.store(norm.to_bits(), Ordering::Relaxed);
                }
                hdr.dw_bytes_recorded = 0;
                unsafe {
                    let _ = waveInAddBuffer(hwi, hdr, std::mem::size_of::<WaveHdr>() as u32);
                }
            }
        }
        if !drained {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    unsafe {
        let _ = waveInStop(hwi);
        let _ = waveInReset(hwi);
    }
    for (idx, hdr) in headers.iter_mut().enumerate() {
        let n_samples = (hdr.dw_bytes_recorded as usize / 2).min(BUF_SAMPLES);
        if n_samples > 0 {
            let slice = &buffers[idx][..n_samples];
            if let Ok(mut guard) = samples.lock() {
                guard.extend_from_slice(slice);
            }
        }
        unsafe {
            let _ = waveInUnprepareHeader(hwi, hdr, std::mem::size_of::<WaveHdr>() as u32);
        }
    }
    unsafe {
        let _ = waveInClose(hwi);
    }

    level_bits.store(0f32.to_bits(), Ordering::Relaxed);
    Ok(())
}

// ============================================================================
// LiteRT-LM Offline GPU Engine (Gemma 4 E2B — STRICTLY GPU-ONLY)
// ============================================================================

enum EngineCmd {
    Prewarm {
        reply: mpsc::Sender<Result<()>>,
    },
    Transcribe {
        wav_bytes: Vec<u8>,
        reply: mpsc::Sender<Result<String>>,
    },
    Unload {
        reply: mpsc::Sender<Result<()>>,
    },
}

#[derive(Clone)]
pub struct EloquentGpuEngine {
    tx: mpsc::Sender<EngineCmd>,
    loaded_flag: Arc<AtomicBool>,
}

impl EloquentGpuEngine {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<EloquentGpuEngine> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<EngineCmd>();
            let loaded_flag = Arc::new(AtomicBool::new(false));
            let loaded_bg = loaded_flag.clone();
            let _ = std::thread::Builder::new()
                .name("prism-eloquent-gpu".to_string())
                .spawn(move || engine_worker_loop(rx, loaded_bg));
            Self { tx, loaded_flag }
        })
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded_flag.load(Ordering::Acquire)
    }

    pub fn prewarm_gpu(&self) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::Prewarm { reply: reply_tx })
            .map_err(|_| anyhow!("Eloquent GPU worker thread stopped"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("Eloquent GPU worker thread dropped reply"))?
    }

    pub fn transcribe_wav_gpu(&self, wav_bytes: Vec<u8>) -> Result<String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::Transcribe {
                wav_bytes,
                reply: reply_tx,
            })
            .map_err(|_| anyhow!("Eloquent GPU worker thread stopped"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("Eloquent GPU worker thread dropped reply"))?
    }

    pub fn unload_gpu(&self) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::Unload { reply: reply_tx })
            .map_err(|_| anyhow!("Eloquent GPU worker thread stopped"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("Eloquent GPU worker thread dropped reply"))?
    }
}

fn engine_worker_loop(rx: mpsc::Receiver<EngineCmd>, loaded_flag: Arc<AtomicBool>) {
    #[cfg(target_os = "windows")]
    fn ensure_loaded<'a>(
        slot: &'a mut Option<win_litert::LoadedEngine>,
        loaded_flag: &AtomicBool,
    ) -> Result<&'a mut win_litert::LoadedEngine> {
        if slot.is_none() {
            let paths = resolve_eloquent_paths().ok_or_else(|| {
                anyhow!(
                    "Eloquent offline GPU runtime not installed. Download it in Settings → Voice."
                )
            })?;
            *slot = Some(win_litert::LoadedEngine::load(&paths)?);
            loaded_flag.store(true, Ordering::Release);
        }
        Ok(slot.as_mut().unwrap())
    }

    #[cfg(target_os = "windows")]
    let mut loaded: Option<win_litert::LoadedEngine> = None;

    while let Ok(cmd) = rx.recv() {
        #[cfg(target_os = "windows")]
        {
            match cmd {
                EngineCmd::Prewarm { reply } => {
                    let res = ensure_loaded(&mut loaded, &loaded_flag).map(|_| ());
                    let _ = reply.send(res);
                }
                EngineCmd::Transcribe { wav_bytes, reply } => {
                    let res = ensure_loaded(&mut loaded, &loaded_flag)
                        .and_then(|eng| eng.transcribe_wav(&wav_bytes));
                    let _ = reply.send(res);
                }
                EngineCmd::Unload { reply } => {
                    loaded = None;
                    loaded_flag.store(false, Ordering::Release);
                    let _ = reply.send(Ok(()));
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = &loaded_flag;
            match cmd {
                EngineCmd::Prewarm { reply } => {
                    let _ = reply.send(Err(anyhow!("Offline GPU voice is Windows-only.")));
                }
                EngineCmd::Transcribe { reply, .. } => {
                    let _ = reply.send(Err(anyhow!("Offline GPU voice is Windows-only.")));
                }
                EngineCmd::Unload { reply } => {
                    let _ = reply.send(Ok(()));
                }
            }
        }
    }
    loaded_flag.store(false, Ordering::Release);
}

#[cfg(target_os = "windows")]
mod win_litert {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    type Hmodule = *mut c_void;
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(lp_lib_file_name: *const u16, h_file: *mut c_void, dw_flags: u32) -> Hmodule;
        fn GetProcAddress(h_module: Hmodule, lp_proc_name: *const c_char) -> *mut c_void;
        fn FreeLibrary(h_lib_module: Hmodule) -> i32;
    }

    type FnGetLastError = unsafe extern "C" fn() -> *const c_char;
    type FnSetMinLogLevel = unsafe extern "C" fn(c_int) -> c_int;
    type FnEngineSettingsCreate = unsafe extern "C" fn(
        model_path: *const c_char,
        backend: *const c_char,
        vision_backend: *const c_char,
        audio_backend: *const c_char,
        out_settings: *mut *mut c_void,
    ) -> c_int;
    type FnEngineSettingsDelete = unsafe extern "C" fn(*mut c_void);
    type FnEngineSettingsSetMaxNumTokens = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type FnEngineSettingsSetCacheDir = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
    type FnEngineCreate = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
    type FnEngineDelete = unsafe extern "C" fn(*mut c_void);
    type FnSessionConfigCreate = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
    type FnSessionConfigDelete = unsafe extern "C" fn(*mut c_void);
    type FnSessionConfigSetMaxOutputTokens = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type FnThinkingConfigCreate = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
    type FnThinkingConfigDelete = unsafe extern "C" fn(*mut c_void);
    type FnThinkingConfigSetEnableThinking = unsafe extern "C" fn(*mut c_void, bool) -> c_int;
    type FnConvConfigCreate = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
    type FnConvConfigDelete = unsafe extern "C" fn(*mut c_void);
    type FnConvConfigSetPtr = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
    type FnConvConfigSetStr = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
    type FnConvCreate =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> c_int;
    type FnConvDelete = unsafe extern "C" fn(*mut c_void);
    type FnConvSendMessage = unsafe extern "C" fn(
        conv: *mut c_void,
        message_json: *const c_char,
        extra_context_json: *const c_char,
        optional_args: *mut c_void,
        out_response: *mut *mut c_void,
    ) -> c_int;
    type FnJsonResponseGetString =
        unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> c_int;
    type FnJsonResponseDelete = unsafe extern "C" fn(*mut c_void);

    struct LiteRtApi {
        _module: Hmodule,
        get_last_error: FnGetLastError,
        set_min_log_level: FnSetMinLogLevel,
        engine_settings_create: FnEngineSettingsCreate,
        engine_settings_delete: FnEngineSettingsDelete,
        engine_settings_set_max_num_tokens: FnEngineSettingsSetMaxNumTokens,
        engine_settings_set_cache_dir: FnEngineSettingsSetCacheDir,
        engine_create: FnEngineCreate,
        engine_delete: FnEngineDelete,
        session_config_create: FnSessionConfigCreate,
        session_config_delete: FnSessionConfigDelete,
        session_config_set_max_output_tokens: FnSessionConfigSetMaxOutputTokens,
        thinking_config_create: FnThinkingConfigCreate,
        thinking_config_delete: FnThinkingConfigDelete,
        thinking_config_set_enable_thinking: FnThinkingConfigSetEnableThinking,
        conv_config_create: FnConvConfigCreate,
        conv_config_delete: FnConvConfigDelete,
        conv_config_set_session_config: FnConvConfigSetPtr,
        conv_config_set_thinking_config: FnConvConfigSetPtr,
        conv_config_set_system_message: FnConvConfigSetStr,
        conv_create: FnConvCreate,
        conv_delete: FnConvDelete,
        conv_send_message: FnConvSendMessage,
        json_response_get_string: FnJsonResponseGetString,
        json_response_delete: FnJsonResponseDelete,
    }

    impl Drop for LiteRtApi {
        fn drop(&mut self) {
            unsafe {
                if !self._module.is_null() {
                    FreeLibrary(self._module);
                }
            }
        }
    }

    unsafe fn load_sym<T: Copy>(module: Hmodule, name: &CStr) -> Result<T> {
        let ptr = unsafe { GetProcAddress(module, name.as_ptr()) };
        if ptr.is_null() {
            bail!("Missing LiteRT-LM export: {}", name.to_string_lossy());
        }
        Ok(unsafe { std::mem::transmute_copy(&ptr) })
    }

    impl LiteRtApi {
        fn load(dll_path: &Path) -> Result<Self> {
            let wide: Vec<u16> = dll_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let module = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            };
            if module.is_null() {
                bail!(
                    "LoadLibraryExW failed for {} (OS error {})",
                    dll_path.display(),
                    std::io::Error::last_os_error()
                );
            }
            unsafe {
                Ok(Self {
                    _module: module,
                    get_last_error: load_sym(module, c"litert_lm_get_last_error_message")?,
                    set_min_log_level: load_sym(module, c"litert_lm_set_min_log_level")?,
                    engine_settings_create: load_sym(module, c"litert_lm_engine_settings_create")?,
                    engine_settings_delete: load_sym(module, c"litert_lm_engine_settings_delete")?,
                    engine_settings_set_max_num_tokens: load_sym(
                        module,
                        c"litert_lm_engine_settings_set_max_num_tokens",
                    )?,
                    engine_settings_set_cache_dir: load_sym(
                        module,
                        c"litert_lm_engine_settings_set_cache_dir",
                    )?,
                    engine_create: load_sym(module, c"litert_lm_engine_create")?,
                    engine_delete: load_sym(module, c"litert_lm_engine_delete")?,
                    session_config_create: load_sym(module, c"litert_lm_session_config_create")?,
                    session_config_delete: load_sym(module, c"litert_lm_session_config_delete")?,
                    session_config_set_max_output_tokens: load_sym(
                        module,
                        c"litert_lm_session_config_set_max_output_tokens",
                    )?,
                    thinking_config_create: load_sym(module, c"litert_lm_thinking_config_create")?,
                    thinking_config_delete: load_sym(module, c"litert_lm_thinking_config_delete")?,
                    thinking_config_set_enable_thinking: load_sym(
                        module,
                        c"litert_lm_thinking_config_set_enable_thinking",
                    )?,
                    conv_config_create: load_sym(
                        module,
                        c"litert_lm_conversation_config_create",
                    )?,
                    conv_config_delete: load_sym(
                        module,
                        c"litert_lm_conversation_config_delete",
                    )?,
                    conv_config_set_session_config: load_sym(
                        module,
                        c"litert_lm_conversation_config_set_session_config",
                    )?,
                    conv_config_set_thinking_config: load_sym(
                        module,
                        c"litert_lm_conversation_config_set_thinking_config",
                    )?,
                    conv_config_set_system_message: load_sym(
                        module,
                        c"litert_lm_conversation_config_set_system_message",
                    )?,
                    conv_create: load_sym(module, c"litert_lm_conversation_create")?,
                    conv_delete: load_sym(module, c"litert_lm_conversation_delete")?,
                    conv_send_message: load_sym(module, c"litert_lm_conversation_send_message")?,
                    json_response_get_string: load_sym(
                        module,
                        c"litert_lm_json_response_get_string",
                    )?,
                    json_response_delete: load_sym(module, c"litert_lm_json_response_delete")?,
                })
            }
        }

        fn last_error(&self) -> String {
            unsafe {
                let p = (self.get_last_error)();
                if p.is_null() {
                    "unknown LiteRT-LM error".to_string()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            }
        }

        fn check(&self, status: c_int, op: &str) -> Result<()> {
            if status == 0 {
                Ok(())
            } else {
                bail!("{op} failed (status {status}): {}", self.last_error())
            }
        }
    }

    pub struct LoadedEngine {
        api: LiteRtApi,
        engine: *mut c_void,
    }

    impl Drop for LoadedEngine {
        fn drop(&mut self) {
            unsafe {
                if !self.engine.is_null() {
                    (self.api.engine_delete)(self.engine);
                    self.engine = std::ptr::null_mut();
                }
            }
        }
    }

    impl LoadedEngine {
        pub fn load(paths: &EloquentPaths) -> Result<Self> {
            let _ = std::fs::create_dir_all(&paths.cache_dir);
            let api = LiteRtApi::load(&paths.dll_path)?;
            unsafe {
                let _ = (api.set_min_log_level)(4); // ERROR+
            }

            let model_c = CString::new(paths.model_path.to_string_lossy().as_bytes())
                .context("Model path contains NUL byte")?;
            let cache_c = CString::new(paths.cache_dir.to_string_lossy().as_bytes())
                .context("Cache dir contains NUL byte")?;
            let gpu_c = c"gpu";

            let mut settings: *mut c_void = std::ptr::null_mut();
            let status = unsafe {
                (api.engine_settings_create)(
                    model_c.as_ptr(),
                    gpu_c.as_ptr(), // main backend: strictly GPU
                    null(),         // vision backend: unused for voice
                    gpu_c.as_ptr(), // audio backend: strictly GPU (NO CPU fallback)
                    &mut settings,
                )
            };
            api.check(status, "litert_lm_engine_settings_create(gpu, audio=gpu)")?;

            let mut engine: *mut c_void = std::ptr::null_mut();
            let init_res = (|| -> Result<()> {
                let s1 = unsafe { (api.engine_settings_set_max_num_tokens)(settings, 2048) };
                api.check(s1, "litert_lm_engine_settings_set_max_num_tokens")?;
                let s2 =
                    unsafe { (api.engine_settings_set_cache_dir)(settings, cache_c.as_ptr()) };
                api.check(s2, "litert_lm_engine_settings_set_cache_dir")?;
                let s3 = unsafe { (api.engine_create)(settings, &mut engine) };
                api.check(s3, "litert_lm_engine_create(gpu, audio=gpu)")?;
                Ok(())
            })();

            unsafe {
                (api.engine_settings_delete)(settings);
            }
            init_res?;

            Ok(Self { api, engine })
        }

        pub fn transcribe_wav(&mut self, wav_bytes: &[u8]) -> Result<String> {
            let mut sess_cfg: *mut c_void = std::ptr::null_mut();
            let mut think_cfg: *mut c_void = std::ptr::null_mut();
            let mut conv_cfg: *mut c_void = std::ptr::null_mut();
            let mut conv: *mut c_void = std::ptr::null_mut();
            let mut resp: *mut c_void = std::ptr::null_mut();

            let res = (|| -> Result<String> {
                let s = unsafe { (self.api.session_config_create)(&mut sess_cfg) };
                self.api.check(s, "litert_lm_session_config_create")?;
                let s =
                    unsafe { (self.api.session_config_set_max_output_tokens)(sess_cfg, 512) };
                self.api
                    .check(s, "litert_lm_session_config_set_max_output_tokens")?;

                let s = unsafe { (self.api.thinking_config_create)(&mut think_cfg) };
                self.api.check(s, "litert_lm_thinking_config_create")?;
                let s = unsafe {
                    (self.api.thinking_config_set_enable_thinking)(think_cfg, false)
                };
                self.api
                    .check(s, "litert_lm_thinking_config_set_enable_thinking")?;

                let s = unsafe { (self.api.conv_config_create)(&mut conv_cfg) };
                self.api.check(s, "litert_lm_conversation_config_create")?;
                let s = unsafe {
                    (self.api.conv_config_set_session_config)(conv_cfg, sess_cfg)
                };
                self.api
                    .check(s, "litert_lm_conversation_config_set_session_config")?;
                let s = unsafe {
                    (self.api.conv_config_set_thinking_config)(conv_cfg, think_cfg)
                };
                self.api
                    .check(s, "litert_lm_conversation_config_set_thinking_config")?;
                let sys_c = CString::new(ELOQUENT_SYSTEM_PROMPT)?;
                let s = unsafe {
                    (self.api.conv_config_set_system_message)(conv_cfg, sys_c.as_ptr())
                };
                self.api
                    .check(s, "litert_lm_conversation_config_set_system_message")?;

                let s = unsafe { (self.api.conv_create)(self.engine, conv_cfg, &mut conv) };
                self.api.check(s, "litert_lm_conversation_create")?;

                let b64 = base64_encode(wav_bytes);
                let msg_json = serde_json::json!({
                    "role": "user",
                    "content": [
                        { "type": "audio", "blob": b64 },
                        { "type": "text", "text": "Transcribe this audio cleanly." }
                    ]
                })
                .to_string();
                let msg_c = CString::new(msg_json)?;
                let ctx_c = c"{}";

                let s = unsafe {
                    (self.api.conv_send_message)(
                        conv,
                        msg_c.as_ptr(),
                        ctx_c.as_ptr(),
                        std::ptr::null_mut(),
                        &mut resp,
                    )
                };
                self.api.check(s, "litert_lm_conversation_send_message")?;

                let mut raw_c: *const c_char = null();
                let s = unsafe { (self.api.json_response_get_string)(resp, &mut raw_c) };
                self.api.check(s, "litert_lm_json_response_get_string")?;
                if raw_c.is_null() {
                    bail!("LiteRT-LM returned null JSON response string");
                }
                let raw = unsafe { CStr::from_ptr(raw_c) }.to_string_lossy().into_owned();
                parse_litert_response_text(&raw)
            })();

            unsafe {
                if !resp.is_null() {
                    (self.api.json_response_delete)(resp);
                }
                if !conv.is_null() {
                    (self.api.conv_delete)(conv);
                }
                if !conv_cfg.is_null() {
                    (self.api.conv_config_delete)(conv_cfg);
                }
                if !think_cfg.is_null() {
                    (self.api.thinking_config_delete)(think_cfg);
                }
                if !sess_cfg.is_null() {
                    (self.api.session_config_delete)(sess_cfg);
                }
            }
            res
        }
    }
}

// ============================================================================
// Native WinHTTP Resumable Model Downloader & Removal
// ============================================================================

/// Downloads the LiteRT-LM Windows DLLs and `gemma-4-E2B-it.litertlm` into `target_dir`
/// with resumable HTTP Range support, live byte/speed/ETA progress, and cooperative cancellation.
pub fn download_eloquent_runtime(
    target_dir: &Path,
    progress: Arc<Mutex<EloquentDownloadProgress>>,
    cancel: Arc<AtomicBool>,
) -> Result<EloquentPaths> {
    #[cfg(target_os = "windows")]
    {
        std::fs::create_dir_all(target_dir)
            .with_context(|| format!("Failed to create {}", target_dir.display()))?;

        let set_stage = |stage: &str, frac: f32, downloaded: u64, total: u64| {
            if let Ok(mut p) = progress.lock() {
                p.stage = stage.to_string();
                p.overall_fraction = p.overall_fraction.max(frac.clamp(0.0, 1.0));
                p.downloaded_bytes = downloaded;
                p.total_bytes = total;
                p.speed_bps = 0.0;
                p.eta_secs = None;
            }
        };

        // Step 1: Download & extract LiteRT-LM runtime DLLs if missing.
        let dlls_missing = REQUIRED_DLLS
            .iter()
            .any(|name| !target_dir.join(name).is_file());
        if dlls_missing {
            if cancel.load(Ordering::Acquire) {
                bail!("Download cancelled");
            }
            set_stage("Fetching LiteRT-LM runtime metadata...", 0.005, 0, 0);
            let meta_bytes = winhttp_fetch_bytes(LITERT_PYPI_METADATA_URL, &cancel)?;
            let meta_str = String::from_utf8(meta_bytes)
                .context("PyPI metadata response was not valid UTF-8")?;
            let (wheel_url, wheel_size) = parse_pypi_win_amd64_wheel_url(&meta_str)?;

            let whl_part = target_dir.join("litert_lm.whl.part");
            winhttp_download_file(
                &wheel_url,
                &whl_part,
                wheel_size,
                "Downloading LiteRT-LM GPU runtime...",
                0.01,
                0.035,
                &progress,
                &cancel,
            )?;

            if cancel.load(Ordering::Acquire) {
                bail!("Download cancelled");
            }
            set_stage("Extracting GPU runtime DLLs...", 0.038, wheel_size, wheel_size);
            extract_required_dlls_from_wheel(&whl_part, target_dir)?;
            let _ = std::fs::remove_file(&whl_part);
        }

        // Step 2: Download Gemma 4 E2B multimodal model (resumable .part -> atomic rename).
        let model_final = target_dir.join(ELOQUENT_MODEL_FILENAME);
        let model_ok = model_final
            .metadata()
            .map(|m| m.is_file() && m.len() >= ELOQUENT_MODEL_MIN_VALID_BYTES)
            .unwrap_or(false);
        if !model_ok {
            let model_part = target_dir.join(format!("{ELOQUENT_MODEL_FILENAME}.part"));
            winhttp_download_file(
                ELOQUENT_MODEL_URL,
                &model_part,
                ELOQUENT_MODEL_EXPECTED_BYTES,
                "Downloading Gemma 4 E2B voice model...",
                0.04,
                0.99,
                &progress,
                &cancel,
            )?;
            if model_final.exists() {
                let _ = std::fs::remove_file(&model_final);
            }
            std::fs::rename(&model_part, &model_final).with_context(|| {
                format!(
                    "Failed to finalize model file at {}",
                    model_final.display()
                )
            })?;
        }

        set_stage(
            "Offline GPU voice runtime ready",
            1.0,
            ELOQUENT_MODEL_EXPECTED_BYTES,
            ELOQUENT_MODEL_EXPECTED_BYTES,
        );

        let cache_dir = dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("prism-local")
            .join("eloquent_cache");
        Ok(EloquentPaths {
            dll_path: target_dir.join(LITERT_DLL_FILENAME),
            runtime_dir: target_dir.to_path_buf(),
            model_path: model_final,
            cache_dir,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (target_dir, progress, cancel);
        bail!("Offline GPU voice download is supported on Windows only.")
    }
}

/// Unloads the GPU engine (releasing DLL/file locks) and removes Eloquent runtime files from `dir`.
pub fn remove_eloquent_runtime(dir: &Path) -> Result<()> {
    let _ = EloquentGpuEngine::global().unload_gpu();
    // Give Windows a brief moment to release memory-mapped handles after FreeLibrary.
    std::thread::sleep(Duration::from_millis(120));

    let targets = [
        "litert-lm.dll",
        "dxcompiler.dll",
        "dxil.dll",
        ELOQUENT_MODEL_FILENAME,
        "gemma-4-E2B-it.litertlm.part",
        "litert_lm.whl.part",
    ];
    for name in targets {
        let p = dir.join(name);
        if p.exists() {
            std::fs::remove_file(&p)
                .with_context(|| format!("Failed to remove {}", p.display()))?;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_required_dlls_from_wheel(wheel_path: &Path, target_dir: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let whl_esc = wheel_path.to_string_lossy().replace('\'', "''");
    let dst_esc = target_dir.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.IO.Compression.FileSystem; \
         $z=[System.IO.Compression.ZipFile]::OpenRead('{whl_esc}'); \
         try {{ foreach($n in @('litert-lm.dll','dxcompiler.dll','dxil.dll')) {{ \
           $e=$z.Entries | Where-Object {{ $_.FullName -eq \"litert_lm/$n\" }} | Select-Object -First 1; \
           if(-not $e) {{ throw \"Missing litert_lm/$n in wheel\" }}; \
           [System.IO.Compression.ZipFileExtensions]::ExtractToFile($e, (Join-Path '{dst_esc}' $n), $true); \
         }} }} finally {{ $z.Dispose() }}"
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("Failed to run PowerShell to extract LiteRT-LM DLLs")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("Failed to extract LiteRT-LM DLLs: {}", stderr.trim());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod winhttp_dl {
    use super::*;
    use std::ffi::c_void;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    type HInternet = *mut c_void;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
    const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP: u32 = 1;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
        fn WinHttpSetOption(
            h_internet: HInternet,
            dw_option: u32,
            lp_buffer: *mut c_void,
            dw_buffer_length: u32,
        ) -> i32;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpAddRequestHeaders(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            dw_modifiers: u32,
        ) -> i32;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *mut c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(h_request: HInternet, lp_reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HInternet) -> i32;
    }

    struct HandleGuard(HInternet);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn split_url_object(raw_url: &str) -> Result<(bool, String, u16, String)> {
        let parsed = crate::services::ai::parse_http_url(raw_url)?;
        let after_scheme = raw_url
            .trim()
            .split_once("://")
            .map(|(_, r)| r)
            .unwrap_or(raw_url);
        let obj = match after_scheme.find('/') {
            Some(idx) => &after_scheme[idx..],
            None => "/",
        };
        Ok((parsed.is_https, parsed.host, parsed.port, obj.to_string()))
    }

    fn open_get(
        raw_url: &str,
        range_start: Option<u64>,
    ) -> Result<(HandleGuard, HandleGuard, HandleGuard, u32, u64)> {
        let (is_https, host, port, obj) = split_url_object(raw_url)?;
        let agent_w = to_wide("PrismLocal/1.0");
        let session = HandleGuard(unsafe {
            WinHttpOpen(
                agent_w.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            )
        });
        if session.0.is_null() {
            bail!("WinHttpOpen failed ({})", std::io::Error::last_os_error());
        }
        unsafe {
            let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
            let mut policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
            let _ = WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&mut policy as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }

        let host_w = to_wide(&host);
        let conn = HandleGuard(unsafe { WinHttpConnect(session.0, host_w.as_ptr(), port, 0) });
        if conn.0.is_null() {
            bail!(
                "WinHttpConnect failed for {host} ({})",
                std::io::Error::last_os_error()
            );
        }

        let verb_w = to_wide("GET");
        let obj_w = to_wide(&obj);
        let flags = if is_https { WINHTTP_FLAG_SECURE } else { 0 };
        let req = HandleGuard(unsafe {
            WinHttpOpenRequest(
                conn.0,
                verb_w.as_ptr(),
                obj_w.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        });
        if req.0.is_null() {
            bail!(
                "WinHttpOpenRequest failed ({})",
                std::io::Error::last_os_error()
            );
        }

        if let Some(start) = range_start
            && start > 0
        {
            let range_hdr = to_wide(&format!("Range: bytes={start}-\r\n"));
            unsafe {
                let _ = WinHttpAddRequestHeaders(
                    req.0,
                    range_hdr.as_ptr(),
                    u32::MAX,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                );
            }
        }

        let sent = unsafe { WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) };
        if sent == 0 {
            bail!(
                "WinHttpSendRequest failed ({})",
                std::io::Error::last_os_error()
            );
        }
        let recv = unsafe { WinHttpReceiveResponse(req.0, null_mut()) };
        if recv == 0 {
            bail!(
                "WinHttpReceiveResponse failed ({})",
                std::io::Error::last_os_error()
            );
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut idx: u32 = 0;
        let ok = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32).cast(),
                &mut status_len,
                &mut idx,
            )
        };
        if ok == 0 {
            bail!(
                "Failed to read HTTP status code ({})",
                std::io::Error::last_os_error()
            );
        }

        let mut cl_buf = [0u16; 64];
        let mut cl_bytes = (cl_buf.len() * 2) as u32;
        let mut cl_idx: u32 = 0;
        let content_len = if unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                null(),
                cl_buf.as_mut_ptr().cast(),
                &mut cl_bytes,
                &mut cl_idx,
            )
        } != 0
        {
            let u16_len = (cl_bytes as usize / 2).min(cl_buf.len());
            String::from_utf16_lossy(&cl_buf[..u16_len])
                .trim_matches(char::from(0))
                .trim()
                .parse::<u64>()
                .unwrap_or(0)
        } else {
            0
        };

        Ok((session, conn, req, status_code, content_len))
    }

    pub fn fetch_bytes(url: &str, cancel: &AtomicBool) -> Result<Vec<u8>> {
        let (_s, _c, req, status, _) = open_get(url, None)?;
        if !(200..300).contains(&status) {
            bail!("HTTP {status} fetching {url}");
        }
        let mut out = Vec::new();
        let mut buf = [0u8; 32 * 1024];
        loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Download cancelled");
            }
            let mut read: u32 = 0;
            let ok = unsafe {
                WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                bail!("WinHttpReadData failed ({})", std::io::Error::last_os_error());
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn download_file(
        url: &str,
        dest_part: &Path,
        fallback_total: u64,
        stage: &str,
        frac_start: f32,
        frac_end: f32,
        progress: &Arc<Mutex<EloquentDownloadProgress>>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let existing_len = dest_part.metadata().map(|m| m.len()).unwrap_or(0);
        let range_req = if existing_len > 0 {
            Some(existing_len)
        } else {
            None
        };
        let (_s, _c, req, status, content_len) = open_get(url, range_req)?;

        if status == 416 && existing_len >= fallback_total && fallback_total > 0 {
            return Ok(());
        }

        let (mut downloaded, total_bytes, append) = if status == 206 && existing_len > 0 {
            let total = if content_len > 0 {
                existing_len + content_len
            } else {
                fallback_total.max(existing_len)
            };
            (existing_len, total, true)
        } else if (200..300).contains(&status) {
            let total = if content_len > 0 {
                content_len
            } else {
                fallback_total
            };
            (0u64, total, false)
        } else {
            bail!("HTTP {status} downloading {url}");
        };

        let mut file = if append {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dest_part)
        } else {
            std::fs::File::create(dest_part)
        }
        .with_context(|| format!("Failed to open {}", dest_part.display()))?;

        let mut buf = vec![0u8; 64 * 1024];
        let mut last_tick = Instant::now();
        let mut bytes_since_tick = 0u64;
        let mut ema_speed = 0.0f64;

        let push_progress = |dl: u64, tot: u64, spd: f64| {
            let ratio = if tot > 0 {
                (dl as f64 / tot as f64).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let overall = frac_start + (frac_end - frac_start) * ratio;
            let eta = if spd > 1024.0 && tot > dl {
                Some(((tot - dl) as f64 / spd).ceil() as u64)
            } else {
                None
            };
            if let Ok(mut p) = progress.lock() {
                p.stage = stage.to_string();
                p.downloaded_bytes = dl;
                p.total_bytes = tot;
                p.speed_bps = spd;
                p.eta_secs = eta;
                p.overall_fraction = overall.clamp(0.0, 1.0);
            }
        };

        push_progress(downloaded, total_bytes, 0.0);

        loop {
            if cancel.load(Ordering::Acquire) {
                let _ = file.flush();
                bail!("Download cancelled");
            }
            let mut read: u32 = 0;
            let ok = unsafe {
                WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                let _ = file.flush();
                bail!("WinHttpReadData failed ({})", std::io::Error::last_os_error());
            }
            if read == 0 {
                break;
            }
            file.write_all(&buf[..read as usize])
                .context("Failed writing downloaded model chunk to disk")?;
            let n = read as u64;
            downloaded += n;
            bytes_since_tick += n;

            let dt = last_tick.elapsed().as_secs_f64();
            if dt >= 0.25 {
                let inst_speed = bytes_since_tick as f64 / dt;
                ema_speed = if ema_speed <= 0.0 {
                    inst_speed
                } else {
                    ema_speed * 0.65 + inst_speed * 0.35
                };
                last_tick = Instant::now();
                bytes_since_tick = 0;
                push_progress(downloaded, total_bytes, ema_speed);
            }
        }

        file.flush().context("Failed flushing downloaded file")?;
        push_progress(downloaded, total_bytes.max(downloaded), ema_speed);
        Ok(())
    }
}

#[cfg(target_os = "windows")]
use winhttp_dl::{download_file as winhttp_download_file, fetch_bytes as winhttp_fetch_bytes};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_pcm16_wav_header_and_length_match() {
        let samples = vec![0i16, 1000, -1000, 32767, -32768];
        let wav = encode_pcm16_wav(&samples, 16_000);
        assert_eq!(wav.len(), 44 + samples.len() * 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 10);
    }

    #[test]
    fn base64_encode_matches_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn parse_litert_response_text_handles_shapes() {
        let arr = r#"{"role":"assistant","content":[{"type":"text","text":"Hello world."}]}"#;
        assert_eq!(parse_litert_response_text(arr).unwrap(), "Hello world.");
        let flat = r#"{"content":"  Polished dictation.  "}"#;
        assert_eq!(
            parse_litert_response_text(flat).unwrap(),
            "Polished dictation."
        );
    }

    #[test]
    fn vad_and_live_composition_helpers_work() {
        let silence = vec![0i16; 16_000];
        assert_eq!(pcm_rms(&silence), 0.0);
        assert!(!has_speech_energy(&silence, 0.008));
        assert!((trailing_silence_secs(&silence, 16_000, 0.006) - 1.0).abs() < 0.01);

        let mut speech_then_pause = vec![4000i16; 8_000];
        speech_then_pause.extend(vec![0i16; 16_000]);
        assert!(has_speech_energy(&speech_then_pause, 0.008));
        let trail = trailing_silence_secs(&speech_then_pause, 16_000, 0.006);
        assert!((trail - 1.0).abs() < 0.01, "got trail={trail}");

        assert_eq!(compose_live_dictation("", "Hello world.", "Testing"), "Hello world. Testing");
        assert_eq!(compose_live_dictation("Hi", "there.", ""), "Hi there.");
        assert_eq!(compose_live_dictation("Hi ", "", "friend"), "Hi friend");
        assert_eq!(compose_live_dictation("Keep me", "", ""), "Keep me");
    }

    #[test]
    fn format_bytes_eta_and_pypi_parser_work() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(ELOQUENT_MODEL_EXPECTED_BYTES), "2.31 GB");

        assert_eq!(format_eta(42), "42s");
        assert_eq!(format_eta(192), "3m 12s");
        assert_eq!(format_eta(3840), "1h 04m");

        let meta = r#"{"urls":[
            {"filename":"litert_lm_api-0.21.0-py3-none-manylinux.whl","url":"https://example.com/linux.whl","size":10},
            {"filename":"litert_lm_api-0.21.0-py3-none-win_amd64.whl","url":"https://example.com/win.whl","size":30900000}
        ]}"#;
        let (u, sz) = parse_pypi_win_amd64_wheel_url(meta).unwrap();
        assert_eq!(u, "https://example.com/win.whl");
        assert_eq!(sz, 30_900_000);
    }

    #[test]
    #[ignore]
    fn gpu_smoke_test_eloquent_transcribe() {
        let paths = resolve_eloquent_paths()
            .expect("Eloquent runtime not found; download it in Settings -> Voice first");
        println!("Testing GPU-only LiteRT-LM with {:?}", paths);
        let engine = EloquentGpuEngine::global();
        engine.prewarm_gpu().expect("GPU engine init failed");
        assert!(engine.is_loaded());
        let silence = vec![0i16; 16_000];
        let wav = encode_pcm16_wav(&silence, 16_000);
        let out = engine
            .transcribe_wav_gpu(wav)
            .expect("GPU audio transcription failed");
        println!("GPU transcription result: {out:?}");
        engine.unload_gpu().expect("GPU engine unload failed");
        assert!(!engine.is_loaded());
    }
}
