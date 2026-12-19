use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};

pub const ELOQUENT_MODEL_FILENAME: &str = "gemma-4-E2B-it.litertlm";
pub const LITERT_DLL_FILENAME: &str = "litert-lm.dll";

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

/// Checks `<exe_dir>/eloquent/`, `<CARGO_MANIFEST_DIR>/runtime/eloquent/`, and
/// `%LOCALAPPDATA%/prism-local/eloquent/` for `litert-lm.dll` and `gemma-4-E2B-it.litertlm`.
pub fn resolve_eloquent_paths() -> Option<EloquentPaths> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("eloquent"));
    }
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join("eloquent"));
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("prism-local").join("eloquent"));
    }

    let cache_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("prism-local")
        .join("eloquent_cache");

    for dir in candidates {
        let dll = dir.join(LITERT_DLL_FILENAME);
        let model = dir.join(ELOQUENT_MODEL_FILENAME);
        if dll.is_file() && model.is_file() {
            return Some(EloquentPaths {
                runtime_dir: dir,
                dll_path: dll,
                model_path: model,
                cache_dir,
            });
        }
    }
    None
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
    level_bits: Arc<AtomicU32>,
    started_at: Instant,
    thread: Option<JoinHandle<Result<Vec<i16>>>>,
}

impl AudioRecorder {
    pub fn elapsed_secs(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32()
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub fn start() -> Result<Self> {
        #[cfg(target_os = "windows")]
        {
            let stop_flag = Arc::new(AtomicBool::new(false));
            let level_bits = Arc::new(AtomicU32::new(0f32.to_bits()));
            let stop_bg = stop_flag.clone();
            let level_bg = level_bits.clone();
            let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();

            let thread = std::thread::Builder::new()
                .name("prism-voice-rec".to_string())
                .spawn(move || winmm_record_loop(stop_bg, level_bg, ready_tx))
                .context("Failed to spawn microphone recording thread")?;

            match ready_rx.recv() {
                Ok(Ok(())) => Ok(Self {
                    stop_flag,
                    level_bits,
                    started_at: Instant::now(),
                    thread: Some(thread),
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

    pub fn stop(mut self) -> Result<Vec<u8>> {
        self.stop_flag.store(true, Ordering::Release);
        let handle = self
            .thread
            .take()
            .ok_or_else(|| anyhow!("Recorder already stopped"))?;
        let samples = handle
            .join()
            .map_err(|_| anyhow!("Microphone recording thread panicked"))??;
        if samples.len() < 1600 {
            bail!("Recording was too short — hold or speak a little longer.");
        }
        Ok(encode_pcm16_wav(&samples, 16_000))
    }

    pub fn cancel(mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
fn winmm_record_loop(
    stop_flag: Arc<AtomicBool>,
    level_bits: Arc<AtomicU32>,
    ready_tx: mpsc::Sender<Result<()>>,
) -> Result<Vec<i16>> {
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

    let mut recorded: Vec<i16> = Vec::with_capacity(sample_rate as usize * 15);
    while !stop_flag.load(Ordering::Acquire) {
        let mut drained = false;
        for (idx, hdr) in headers.iter_mut().enumerate() {
            if (hdr.dw_flags & WHDR_DONE) != 0 {
                drained = true;
                let n_samples = (hdr.dw_bytes_recorded as usize / 2).min(BUF_SAMPLES);
                if n_samples > 0 {
                    let slice = &buffers[idx][..n_samples];
                    recorded.extend_from_slice(slice);
                    let sum_sq: f64 = slice
                        .iter()
                        .map(|&s| {
                            let f = s as f64 / 32768.0;
                            f * f
                        })
                        .sum();
                    let rms = (sum_sq / n_samples as f64).sqrt() as f32;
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
            recorded.extend_from_slice(&buffers[idx][..n_samples]);
        }
        unsafe {
            let _ = waveInUnprepareHeader(hwi, hdr, std::mem::size_of::<WaveHdr>() as u32);
        }
    }
    unsafe {
        let _ = waveInClose(hwi);
    }

    level_bits.store(0f32.to_bits(), Ordering::Relaxed);
    Ok(recorded)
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
}

#[derive(Clone)]
pub struct EloquentGpuEngine {
    tx: mpsc::Sender<EngineCmd>,
}

impl EloquentGpuEngine {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<EloquentGpuEngine> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<EngineCmd>();
            let _ = std::thread::Builder::new()
                .name("prism-eloquent-gpu".to_string())
                .spawn(move || engine_worker_loop(rx));
            Self { tx }
        })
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
}

fn engine_worker_loop(rx: mpsc::Receiver<EngineCmd>) {
    #[cfg(target_os = "windows")]
    fn ensure_loaded(
        slot: &mut Option<win_litert::LoadedEngine>,
    ) -> Result<&mut win_litert::LoadedEngine> {
        if slot.is_none() {
            let paths = resolve_eloquent_paths().ok_or_else(|| {
                anyhow!(
                    "Eloquent offline GPU runtime not installed. Run packaging\\install-eloquent.ps1 to download LiteRT-LM and Gemma 4 E2B."
                )
            })?;
            *slot = Some(win_litert::LoadedEngine::load(&paths)?);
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
                    let res = ensure_loaded(&mut loaded).map(|_| ());
                    let _ = reply.send(res);
                }
                EngineCmd::Transcribe { wav_bytes, reply } => {
                    let res =
                        ensure_loaded(&mut loaded).and_then(|eng| eng.transcribe_wav(&wav_bytes));
                    let _ = reply.send(res);
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            match cmd {
                EngineCmd::Prewarm { reply } => {
                    let _ = reply.send(Err(anyhow!("Offline GPU voice is Windows-only.")));
                }
                EngineCmd::Transcribe { reply, .. } => {
                    let _ = reply.send(Err(anyhow!("Offline GPU voice is Windows-only.")));
                }
            }
        }
    }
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
                let _ = (api.set_min_log_level)(3); // WARNING+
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
    #[ignore]
    fn gpu_smoke_test_eloquent_transcribe() {
        let paths = resolve_eloquent_paths()
            .expect("Eloquent runtime not found; run packaging/install-eloquent.ps1 first");
        println!("Testing GPU-only LiteRT-LM with {:?}", paths);
        let engine = EloquentGpuEngine::global();
        engine.prewarm_gpu().expect("GPU engine init failed");
        let silence = vec![0i16; 16_000];
        let wav = encode_pcm16_wav(&silence, 16_000);
        let out = engine
            .transcribe_wav_gpu(wav)
            .expect("GPU audio transcription failed");
        println!("GPU transcription result: {out:?}");
    }
}
