# `src/services/` — Persistence, Secrets & AI HTTP Clients

Handles all external I/O: local project storage, Windows DPAPI encrypted secret storage, and multi-provider AI HTTP requests.

## Files

- **`mod.rs`**: Exports `ai`, `secure_store`, `storage`, `updater`, `voice`.
- **`storage.rs`**: Local disk manager (`LocalStorage`) storing projects, nested `.tex`/image assets & folders, version snapshots, and `AppSettings` JSON under the user's local app data directory. Provides `normalize_rel_path`, `validate_single_segment`, `create_folder`, `move_file`, `move_folder`, `rename_item`, `delete_folder`, and `import_external_paths_into_project`. Also holds `EXAMPLE_MAIN_TEX` (the seeded `Satwik-resume` / `Satwik-resume.tex` XeLaTeX starter project with no bundled images) and `BLANK_MAIN_TEX`.
- **`secure_store.rs`**: Encrypted API key vault (`SecureStore`, `SecretVault`) backed by Windows DPAPI (`CryptProtectData` / `CryptUnprotectData` via `protect_bytes` / `unprotect_bytes`). Keeps each `AiProvider`'s API key encrypted independently on disk.
- **`ai.rs`**: Multi-provider AI client over a persistent thread-safe WinHTTP HTTP/2 session supporting **Gemini**, **OpenAI**, **Anthropic**, and **Ollama**:
  - Request/response builders & parsers: `build_gemini_request_body` / `_ex` (omits `thinkingLevel: "low"` on Gemini 3/4 `Low` reasoning to prevent v1beta stalls; maps `AiReasoningLevel` across `Low`/`Medium`/`High`/`ExtraHigh` and supports `selection_context` + text/binary multimodal `attachments`), `build_openai_request_body` / `_ex` (`reasoning_effort` scaled by `AiReasoningLevel`, JSON mode, image/PDF content blocks), `build_anthropic_request_body` (image/document base64 blocks), `base64_encode`, `AiAttachmentContent`, `AiRequestAttachment`, `parse_*_response`.
  - Model discovery & validation: `fetch_available_models`, `parse_*_models_response`, `parse_ollama_tags_response`, `validate_model_name`, `DiscoveredModel`.
  - Execution, cancellation & wire telemetry: `send_ai_latex_edit_streaming_traced`, `send_ai_chat_streaming_traced`, `send_ai_latex_edit_streaming`, `probe_model_stream_benchmark`, `AiCancelToken` (double-close-safe WinHTTP handle cancellation), `AiDebugTrace` (sanitized payload, timings, SSE event timeline, raw excerpt — never logs API keys), `AiModelBenchmarkRow`, `AiRequestPhase`, `send_ai_chat`, `send_ai_latex_edit`, `test_ai_connection`, `parse_http_url`, `format_winhttp_code`, `AiChatRequest`, `AiDocumentContext`, `HttpTimeouts`. Tight `[u8; 4096]` `WinHttpReadData` streaming loop with HTTP/1.1 & HTTP/2 session support and SSE headers (`Accept: text/event-stream`, `Cache-Control: no-cache`, `Accept-Encoding: identity`).
- **`updater.rs`**: GitHub Releases auto-updater (`SatwikPanda/folio` `releases/latest`, falling back to legacy `SatwikPanda/local-prism`) with zero extra crates:
  - Uses WinHTTP (`winhttp.dll`) with 60 s receive timeout, `Content-Length` truncation detection, HTTP `Range` resume (`206 Partial Content`), up to 4 automatic attempts (exponential-style backoff), and live progress reporting (`UpdateDownloadProgress`, `UpdateState::{Idle, Checking, UpToDate, Downloading, Verifying, ReadyToRestart, Failed}`) to check `releases/latest`, download the matching asset (`prism-local-<tag>-windows-x86_64-setup.exe` when `unins000.exe` exists beside `current_exe()`, otherwise `prism-local.exe`), and verify both the PE `"MZ"` header and a pure-Rust FIPS 180-4 SHA-256 digest against `SHA256SUMS.txt` (fails closed if missing/mismatched; never silently swallows errors).
  - Stages updates under `%LOCALAPPDATA%/prism-local/updates/<tag>/` (preserving `.part` files across transient retries and deleting only on corruption/HTTP 416), spawns a detached hidden `apply_update.cmd` helper (`ping -n 2 127.0.0.1 >nul` exit wait, Inno Setup `/VERYSILENT` or atomic portable `.old` swap with rollback, then auto-relaunch and self-delete), and removes stale `.old` binaries on startup.
  - Env overrides (inert in production, used for E2E tests): `FOLIO_UPDATE_API_URL`, `FOLIO_UPDATE_CURRENT_VERSION`, `FOLIO_UPDATE_DIR`.
- **`voice.rs`**: Offline GPU-only live voice dictation & native model downloader powered by **LiteRT-LM** (`litert-lm.dll`, `dxcompiler.dll`, `dxil.dll`) and **Gemma 4 E2B** (`gemma-4-E2B-it.litertlm`):
  - `resolve_eloquent_paths`, `default_eloquent_install_dir`, `eloquent_install_status`, `EloquentInstallStatus`: locates `<exe_dir>/eloquent/`, `<CARGO_MANIFEST_DIR>/runtime/eloquent/`, or `%LOCALAPPDATA%/prism-local/eloquent/` and checks required DLLs + minimum model size (or resumable `.part` bytes).
  - `AudioRecorder`: zero-extra-crate Win32 `winmm.dll` capture (16 kHz, 16-bit, mono PCM, 4×100 ms ring buffers, live `AtomicU32` RMS level, `snapshot_from(offset)` for live rolling transcription while recording). Includes pure-Rust VAD & composition helpers (`pcm_rms`, `has_speech_energy`, `trailing_silence_secs`, `compose_live_dictation`, `encode_pcm16_wav`).
  - `EloquentGpuEngine`: dedicated worker thread loading `litert-lm.dll` via `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`; both main backend and audio backend are forced to `"gpu"` (no CPU fallback). Supports `prewarm_gpu`, `transcribe_wav_gpu`, `unload_gpu` (releases DLL/file locks before deletion), and `is_loaded`.
  - Native WinHTTP resumable downloader: `download_eloquent_runtime`, `EloquentDownloadProgress`, `remove_eloquent_runtime`, `parse_pypi_win_amd64_wheel_url`, `format_bytes`, `format_eta`. Downloads LiteRT-LM wheel DLLs and `gemma-4-E2B-it.litertlm` using HTTP `Range` resume, 64 KiB streaming chunks, EMA speed/ETA tracking, and cooperative cancellation.

## Security Invariants

- **Never persist plaintext API keys** in `settings.json` or project files (`storage::tests::settings_roundtrip_never_writes_api_key` enforces this). All provider secrets MUST go through `SecureStore`.
- **URL validation**: Always validate custom/Ollama base URLs via `parse_http_url` before issuing WinHTTP calls.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever files or storage/AI contracts change in `src/services/`.
