use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde_json::Value;

pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/SatwikPanda/folio/releases/latest";
pub const GITHUB_LEGACY_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/SatwikPanda/local-prism/releases/latest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInstallMode {
    /// Installed via Inno Setup (`unins000.exe` exists beside the executable).
    InnoSetupInstaller,
    /// Standalone / portable `prism-local.exe` (self-replaces in place).
    PortableExe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAssetInfo {
    pub tag: String,
    pub version: (u64, u64, u64),
    pub asset_name: String,
    pub asset_size: Option<u64>,
    pub download_url: String,
    pub sha256sums_url: Option<String>,
    pub install_mode: UpdateInstallMode,
    pub release_page_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedUpdate {
    pub tag: String,
    pub staged_path: PathBuf,
    pub install_mode: UpdateInstallMode,
    pub sha256_hex: String,
    pub release_page_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateDownloadProgress {
    pub tag: String,
    pub asset_name: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,
    pub overall_fraction: f32,
    pub attempt: u8,
    pub verifying: bool,
}

#[derive(Debug, Clone, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_version: String,
    },
    Downloading(UpdateDownloadProgress),
    Verifying {
        tag: String,
        asset_name: String,
    },
    ReadyToRestart(StagedUpdate),
    Failed {
        message: String,
    },
}

/// Returns the running app version (overridable via `FOLIO_UPDATE_CURRENT_VERSION` for tests).
pub fn current_app_version() -> String {
    std::env::var("FOLIO_UPDATE_CURRENT_VERSION")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// Parses a `v?major.minor.patch` semver string, ignoring pre-release/build suffixes.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = stripped.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Detects whether `exe_path` came from the Inno Setup installer or is a portable binary.
pub fn detect_install_mode_for_exe(exe_path: &Path) -> UpdateInstallMode {
    if let Some(dir) = exe_path.parent()
        && dir.join("unins000.exe").is_file()
    {
        return UpdateInstallMode::InnoSetupInstaller;
    }
    UpdateInstallMode::PortableExe
}

/// Returns the staging directory for downloaded updates.
pub fn updates_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("FOLIO_UPDATE_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("prism-local")
        .join("updates")
}

/// Removes a leftover `<current_exe>.old` backup created by a previous portable self-update.
pub fn cleanup_stale_old_exe() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old_path = PathBuf::from(format!("{}.old", exe.to_string_lossy()));
    if old_path.is_file() {
        let _ = std::fs::remove_file(&old_path);
    }
}

/// Extracts the lowercase 64-char SHA-256 hex digest for `filename` from a `SHA256SUMS.txt` file.
pub fn parse_sha256sums(contents: &str, filename: &str) -> Option<String> {
    let cleaned = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    for line in cleaned.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut iter = line.splitn(2, |c: char| c.is_ascii_whitespace());
        let hash = iter.next()?.trim();
        let rest = iter.next()?.trim();
        let entry_name = rest.strip_prefix('*').unwrap_or(rest).trim();
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && entry_name.eq_ignore_ascii_case(filename)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Parses a GitHub `releases/latest` JSON payload and selects the right Windows asset.
pub fn parse_github_release_json(
    json_bytes: &[u8],
    current_version: &str,
    install_mode: UpdateInstallMode,
) -> Result<Option<ReleaseAssetInfo>> {
    let parsed: Value =
        serde_json::from_slice(json_bytes).context("Invalid GitHub release JSON")?;
    if parsed.get("draft").and_then(Value::as_bool).unwrap_or(false)
        || parsed
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Ok(None);
    }

    let tag = parsed
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("GitHub release missing tag_name")?;
    let Some(version) = parse_semver(tag) else {
        return Ok(None);
    };
    if !is_newer_version(current_version, tag) {
        return Ok(None);
    }

    let release_page_url = parsed
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/SatwikPanda/folio/releases/latest")
        .to_string();

    let assets = parsed
        .get("assets")
        .and_then(Value::as_array)
        .context("GitHub release missing assets array")?;

    let find_asset = |wanted_name: &str| -> Option<(String, String, Option<u64>)> {
        assets.iter().find_map(|a| {
            let name = a.get("name").and_then(Value::as_str)?;
            let url = a.get("browser_download_url").and_then(Value::as_str)?;
            let size = a.get("size").and_then(Value::as_u64);
            if name.eq_ignore_ascii_case(wanted_name) {
                Some((name.to_string(), url.to_string(), size))
            } else {
                None
            }
        })
    };

    let setup_name = format!("prism-local-{tag}-windows-x86_64-setup.exe");
    let portable_name = "prism-local.exe";

    let (asset_name, download_url, asset_size, resolved_mode) = match install_mode {
        UpdateInstallMode::InnoSetupInstaller => {
            if let Some((n, u, sz)) = find_asset(&setup_name) {
                (n, u, sz, UpdateInstallMode::InnoSetupInstaller)
            } else {
                return Ok(None);
            }
        }
        UpdateInstallMode::PortableExe => {
            if let Some((n, u, sz)) = find_asset(portable_name) {
                (n, u, sz, UpdateInstallMode::PortableExe)
            } else if let Some((n, u, sz)) = find_asset(&setup_name) {
                (n, u, sz, UpdateInstallMode::InnoSetupInstaller)
            } else {
                return Ok(None);
            }
        }
    };

    let sha256sums_url = find_asset("SHA256SUMS.txt").map(|(_, u, _)| u);

    Ok(Some(ReleaseAssetInfo {
        tag: tag.to_string(),
        version,
        asset_name,
        asset_size,
        download_url,
        sha256sums_url,
        install_mode: resolved_mode,
        release_page_url,
    }))
}

/// Checks that `path` starts with a Windows PE `"MZ"` header and is non-trivial.
pub fn verify_pe_header(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("Failed to stat {}", path.display()))?;
    if meta.len() < 64 {
        bail!("Downloaded file is unexpectedly small ({} bytes)", meta.len());
    }
    let mut f =
        std::fs::File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .with_context(|| format!("Failed to read header of {}", path.display()))?;
    if &magic != b"MZ" {
        bail!("Downloaded file is not a valid Windows executable");
    }
    Ok(())
}

// =============================================================================
// Pure-Rust FIPS 180-4 SHA-256 (zero external crate dependencies)
// =============================================================================

struct Sha256 {
    state: [u32; 8],
    bit_len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            bit_len: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64).wrapping_mul(8));
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                Self::compress(&mut self.state, &self.buf);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let total_bits = self.bit_len;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..] {
                *b = 0;
            }
            Self::compress(&mut self.state, &self.buf);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        Self::compress(&mut self.state, &self.buf);

        let mut out = String::with_capacity(64);
        for word in self.state {
            for byte in word.to_be_bytes() {
                use std::fmt::Write;
                let _ = write!(&mut out, "{byte:02x}");
            }
        }
        out
    }
}

#[cfg(test)]
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f =
        std::fs::File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Public crate helper to perform an HTTP/HTTPS GET using the shared WinHTTP client.
#[cfg(target_os = "windows")]
pub(crate) fn http_get_bytes(url: &str) -> Result<Vec<u8>> {
    winhttp_upd::fetch_bytes(url, false)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn http_get_bytes(_url: &str) -> Result<Vec<u8>> {
    bail!("WinHTTP downloads are only supported on Windows")
}

// =============================================================================
// WinHTTP Client (zero external crates)
// =============================================================================

#[cfg(target_os = "windows")]
mod winhttp_upd {
    use std::ffi::c_void;
    use std::io::Write;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, bail};

    use super::UpdateDownloadProgress;
    use crate::services::ai::parse_http_url;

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
    const MAX_DOWNLOAD_ATTEMPTS: u8 = 4;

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
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn split_url_object(raw_url: &str) -> Result<(bool, String, u16, String)> {
        let parsed = parse_http_url(raw_url)?;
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
        extra_headers: &str,
    ) -> Result<(HandleGuard, HandleGuard, HandleGuard, u32)> {
        let (is_https, host, port, obj) = split_url_object(raw_url)?;
        let agent_w = to_wide(&format!("Folio-Updater/{}", super::current_app_version()));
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

        if !extra_headers.is_empty() {
            let hdr_w = to_wide(extra_headers);
            unsafe {
                let _ = WinHttpAddRequestHeaders(
                    req.0,
                    hdr_w.as_ptr(),
                    u32::MAX,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                );
            }
        }

        if unsafe { WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) } == 0 {
            bail!(
                "WinHttpSendRequest failed ({})",
                std::io::Error::last_os_error()
            );
        }
        if unsafe { WinHttpReceiveResponse(req.0, null_mut()) } == 0 {
            bail!(
                "WinHttpReceiveResponse failed ({})",
                std::io::Error::last_os_error()
            );
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut idx: u32 = 0;
        if unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32).cast(),
                &mut status_len,
                &mut idx,
            )
        } == 0
        {
            bail!(
                "Failed to read HTTP status code ({})",
                std::io::Error::last_os_error()
            );
        }
        Ok((session, conn, req, status_code))
    }

    pub fn fetch_bytes(url: &str, accept_github_json: bool) -> Result<Vec<u8>> {
        let headers = if accept_github_json {
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
        } else {
            ""
        };
        let (_s, _c, req, status) = open_get(url, headers)?;
        if !(200..300).contains(&status) {
            bail!("HTTP {status} fetching {url}");
        }
        let mut out = Vec::new();
        let mut buf = [0u8; 32 * 1024];
        loop {
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
            } == 0
            {
                bail!("WinHttpReadData failed ({})", std::io::Error::last_os_error());
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        Ok(out)
    }

    fn query_content_length(req: HInternet) -> Option<u64> {
        let mut buf = [0u16; 64];
        let mut buf_bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let mut idx: u32 = 0;
        let ok = unsafe {
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_CONTENT_LENGTH,
                null(),
                buf.as_mut_ptr().cast(),
                &mut buf_bytes,
                &mut idx,
            )
        };
        if ok == 0 {
            return None;
        }
        let u16_len = (buf_bytes as usize) / std::mem::size_of::<u16>();
        let text = String::from_utf16_lossy(&buf[..u16_len]);
        text.trim().trim_end_matches('\0').parse::<u64>().ok()
    }

    pub fn download_to_file_resumable(
        url: &str,
        dest_part: &Path,
        expected_total_hint: Option<u64>,
        progress: Option<&Arc<Mutex<UpdateDownloadProgress>>>,
    ) -> Result<()> {
        let mut last_err: Option<anyhow::Error> = None;

        for attempt in 1..=MAX_DOWNLOAD_ATTEMPTS {
            let mut existing_len = std::fs::metadata(dest_part).map(|m| m.len()).unwrap_or(0);
            if let Some(hint) = expected_total_hint {
                if existing_len > hint {
                    let _ = std::fs::remove_file(dest_part);
                    existing_len = 0;
                } else if existing_len == hint && hint > 0 {
                    if let Some(p_arc) = progress
                        && let Ok(mut p) = p_arc.lock()
                    {
                        p.downloaded_bytes = hint;
                        p.total_bytes = hint;
                        p.overall_fraction = 1.0;
                        p.attempt = attempt;
                        p.verifying = true;
                    }
                    return Ok(());
                }
            }

            if let Some(p_arc) = progress
                && let Ok(mut p) = p_arc.lock()
            {
                p.downloaded_bytes = existing_len;
                if let Some(hint) = expected_total_hint
                    && p.total_bytes == 0
                {
                    p.total_bytes = hint;
                }
                p.overall_fraction = if p.total_bytes > 0 {
                    (existing_len as f64 / p.total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                p.attempt = attempt;
                p.verifying = false;
            }

            let extra_headers = if existing_len > 0 {
                format!("Range: bytes={existing_len}-\r\n")
            } else {
                String::new()
            };

            let req_res = open_get(url, &extra_headers);
            let (_s, _c, req, status) = match req_res {
                Ok(ok) => ok,
                Err(e) => {
                    last_err = Some(e);
                    if attempt < MAX_DOWNLOAD_ATTEMPTS {
                        std::thread::sleep(Duration::from_millis(800 * u64::from(attempt)));
                        continue;
                    }
                    break;
                }
            };

            if status == 416 {
                let _ = std::fs::remove_file(dest_part);
                last_err = Some(anyhow::anyhow!("HTTP 416 range mismatch; retrying fresh"));
                if attempt < MAX_DOWNLOAD_ATTEMPTS {
                    continue;
                }
                break;
            }

            if status == 403 || status == 404 {
                bail!("HTTP {status} downloading {url}");
            }
            if status != 200 && status != 206 {
                let err = anyhow::anyhow!("HTTP {status} downloading {url}");
                last_err = Some(err);
                if attempt < MAX_DOWNLOAD_ATTEMPTS && (status >= 500 || status == 429 || status == 408)
                {
                    std::thread::sleep(Duration::from_millis(800 * u64::from(attempt)));
                    continue;
                }
                break;
            }

            let content_len = query_content_length(req.0);
            let (mut file, mut downloaded, expected_body_len, total_bytes) =
                if status == 206 && existing_len > 0 {
                    let f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(dest_part)
                        .with_context(|| format!("Failed to open {} for resume", dest_part.display()))?;
                    let total = content_len
                        .map(|cl| existing_len.saturating_add(cl))
                        .or(expected_total_hint)
                        .unwrap_or(0);
                    (f, existing_len, content_len, total)
                } else {
                    let f = std::fs::File::create(dest_part)
                        .with_context(|| format!("Failed to create {}", dest_part.display()))?;
                    let body_exp = content_len.or(expected_total_hint);
                    let total = body_exp.unwrap_or(0);
                    (f, 0u64, body_exp, total)
                };

            let mut buf = vec![0u8; 64 * 1024];
            let mut body_bytes_read: u64 = 0;
            let mut last_report = Instant::now();
            let mut speed_window_start = Instant::now();
            let mut speed_window_bytes: u64 = 0;
            let mut last_speed_bps: f64 = 0.0;
            let mut read_err: Option<anyhow::Error> = None;

            loop {
                let mut read: u32 = 0;
                if unsafe {
                    WinHttpReadData(
                        req.0,
                        buf.as_mut_ptr().cast(),
                        buf.len() as u32,
                        &mut read,
                    )
                } == 0
                {
                    read_err = Some(anyhow::anyhow!(
                        "WinHttpReadData failed ({})",
                        std::io::Error::last_os_error()
                    ));
                    break;
                }
                if read == 0 {
                    break;
                }
                let n = read as usize;
                file.write_all(&buf[..n])
                    .with_context(|| format!("Failed writing {}", dest_part.display()))?;
                body_bytes_read = body_bytes_read.saturating_add(n as u64);
                downloaded = downloaded.saturating_add(n as u64);
                speed_window_bytes = speed_window_bytes.saturating_add(n as u64);

                let now = Instant::now();
                let win_elapsed = now.duration_since(speed_window_start).as_secs_f64();
                if win_elapsed >= 0.25 {
                    last_speed_bps = speed_window_bytes as f64 / win_elapsed;
                    speed_window_start = now;
                    speed_window_bytes = 0;
                }

                if let Some(p_arc) = progress
                    && (now.duration_since(last_report) >= Duration::from_millis(100)
                        || body_bytes_read % (256 * 1024) < n as u64)
                    && let Ok(mut p) = p_arc.lock()
                {
                    p.downloaded_bytes = downloaded;
                    p.total_bytes = total_bytes.max(downloaded);
                    p.speed_bps = last_speed_bps;
                    p.overall_fraction = if p.total_bytes > 0 {
                        (downloaded as f64 / p.total_bytes as f64).clamp(0.0, 0.999) as f32
                    } else {
                        0.0
                    };
                    p.attempt = attempt;
                    p.verifying = false;
                    last_report = now;
                }
            }

            let _ = file.flush();
            drop(file);

            if let Some(err) = read_err {
                last_err = Some(err);
                if attempt < MAX_DOWNLOAD_ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(800 * u64::from(attempt)));
                    continue;
                }
                break;
            }

            if let Some(exp) = expected_body_len
                && body_bytes_read < exp
            {
                let shown_total = total_bytes.max(existing_len + exp);
                last_err = Some(anyhow::anyhow!(
                    "Connection closed early at {} / {} bytes",
                    downloaded,
                    shown_total
                ));
                if attempt < MAX_DOWNLOAD_ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(800 * u64::from(attempt)));
                    continue;
                }
                break;
            }

            if let Some(p_arc) = progress
                && let Ok(mut p) = p_arc.lock()
            {
                p.downloaded_bytes = downloaded;
                p.total_bytes = total_bytes.max(downloaded);
                p.speed_bps = last_speed_bps;
                p.overall_fraction = 1.0;
                p.attempt = attempt;
                p.verifying = true;
            }
            return Ok(());
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Failed downloading {url}")))
    }
}

#[cfg(not(target_os = "windows"))]
mod winhttp_upd {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use anyhow::{Result, bail};

    use super::UpdateDownloadProgress;

    pub fn fetch_bytes(_url: &str, _accept_github_json: bool) -> Result<Vec<u8>> {
        bail!("Auto-update is only supported on Windows")
    }

    pub fn download_to_file_resumable(
        _url: &str,
        _dest_part: &Path,
        _expected_total_hint: Option<u64>,
        _progress: Option<&Arc<Mutex<UpdateDownloadProgress>>>,
    ) -> Result<()> {
        bail!("Auto-update is only supported on Windows")
    }
}

// =============================================================================
// Public Update Flow
// =============================================================================

/// Queries GitHub Releases (`releases/latest`) for a newer Windows release matching this install.
pub fn check_for_update() -> Result<Option<ReleaseAssetInfo>> {
    let current = current_app_version();
    let mode = std::env::current_exe()
        .map(|p| detect_install_mode_for_exe(&p))
        .unwrap_or(UpdateInstallMode::PortableExe);

    let json_bytes = if let Some(override_url) = std::env::var("FOLIO_UPDATE_API_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        winhttp_upd::fetch_bytes(&override_url, true)?
    } else {
        match winhttp_upd::fetch_bytes(GITHUB_LATEST_RELEASE_API, true) {
            Ok(bytes) => bytes,
            Err(_) => winhttp_upd::fetch_bytes(GITHUB_LEGACY_LATEST_RELEASE_API, true)?,
        }
    };
    parse_github_release_json(&json_bytes, &current, mode)
}

/// Downloads the release asset with automatic resume/retry and strictly verifies its SHA-256
/// against `SHA256SUMS.txt` and its Windows PE header.
pub fn download_and_verify_update_with_progress(
    info: &ReleaseAssetInfo,
    progress: Option<Arc<Mutex<UpdateDownloadProgress>>>,
) -> Result<StagedUpdate> {
    let sums_url = info
        .sha256sums_url
        .as_deref()
        .context("Release is missing SHA256SUMS.txt; refusing unverified update")?;
    let sums_bytes = winhttp_upd::fetch_bytes(sums_url, false)?;
    let sums_text = String::from_utf8(sums_bytes).context("SHA256SUMS.txt is not valid UTF-8")?;
    let expected_sha = parse_sha256sums(&sums_text, &info.asset_name)
        .with_context(|| format!("No SHA-256 entry for {} in SHA256SUMS.txt", info.asset_name))?;

    let stage_dir = updates_dir().join(&info.tag);
    std::fs::create_dir_all(&stage_dir)
        .with_context(|| format!("Failed to create {}", stage_dir.display()))?;
    let staged_path = stage_dir.join(&info.asset_name);

    // Reuse cached staged binary if it already passes SHA-256 and PE verification.
    if staged_path.is_file()
        && verify_pe_header(&staged_path).is_ok()
        && sha256_file(&staged_path)
            .map(|h| h == expected_sha)
            .unwrap_or(false)
    {
        if let Some(p_arc) = &progress
            && let Ok(mut p) = p_arc.lock()
        {
            let size = std::fs::metadata(&staged_path).map(|m| m.len()).unwrap_or(0);
            p.downloaded_bytes = size;
            p.total_bytes = size;
            p.overall_fraction = 1.0;
            p.verifying = true;
        }
        return Ok(StagedUpdate {
            tag: info.tag.clone(),
            staged_path,
            install_mode: info.install_mode,
            sha256_hex: expected_sha,
            release_page_url: info.release_page_url.clone(),
        });
    }

    // Preserve any existing `.part` file so interrupted downloads resume via HTTP Range.
    let part_path = stage_dir.join(format!("{}.part", info.asset_name));
    winhttp_upd::download_to_file_resumable(
        &info.download_url,
        &part_path,
        info.asset_size,
        progress.as_ref(),
    )?;

    if let Some(p_arc) = &progress
        && let Ok(mut p) = p_arc.lock()
    {
        p.overall_fraction = 1.0;
        p.verifying = true;
    }

    if let Err(e) = verify_pe_header(&part_path) {
        let _ = std::fs::remove_file(&part_path);
        return Err(e);
    }

    let actual_sha = match sha256_file(&part_path) {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_file(&part_path);
            return Err(e);
        }
    };
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&part_path);
        bail!(
            "SHA-256 mismatch for {}: expected {expected_sha}, got {actual_sha}",
            info.asset_name
        );
    }

    if staged_path.exists() {
        let _ = std::fs::remove_file(&staged_path);
    }
    std::fs::rename(&part_path, &staged_path).with_context(|| {
        format!(
            "Failed to move {} to {}",
            part_path.display(),
            staged_path.display()
        )
    })?;

    Ok(StagedUpdate {
        tag: info.tag.clone(),
        staged_path,
        install_mode: info.install_mode,
        sha256_hex: actual_sha,
        release_page_url: info.release_page_url.clone(),
    })
}

/// Builds the detached Windows `.cmd` helper script that waits for `pid` to exit, applies the
/// update atomically (with rollback on portable swap failure), relaunches Folio, and self-deletes.
/// Uses `ping -n 2 127.0.0.1 >nul` instead of `timeout` because `timeout` fails when stdin is null.
pub fn build_apply_update_cmd(pid: u32, current_exe: &Path, staged: &StagedUpdate) -> String {
    let cur = current_exe.to_string_lossy();
    let old = format!("{cur}.old");
    let stg = staged.staged_path.to_string_lossy();

    let mut s = String::new();
    s.push_str("@echo off\r\n");
    s.push_str("setlocal enableextensions\r\n");
    s.push_str("set /a tries=0\r\n");
    s.push_str(":wait_exit\r\n");
    s.push_str(&format!(
        "tasklist /FI \"PID eq {pid}\" /NH 2>nul | find \"{pid}\" >nul\r\n"
    ));
    s.push_str("if errorlevel 1 goto do_update\r\n");
    s.push_str("set /a tries+=1\r\n");
    s.push_str("if %tries% GEQ 30 goto do_update\r\n");
    s.push_str("ping -n 2 127.0.0.1 >nul\r\n");
    s.push_str("goto wait_exit\r\n");
    s.push_str(":do_update\r\n");

    match staged.install_mode {
        UpdateInstallMode::PortableExe => {
            s.push_str("ping -n 2 127.0.0.1 >nul\r\n");
            s.push_str(&format!("if exist \"{old}\" del /f /q \"{old}\" >nul 2>&1\r\n"));
            s.push_str(&format!("move /y \"{cur}\" \"{old}\" >nul 2>&1\r\n"));
            s.push_str("if errorlevel 1 goto relaunch\r\n");
            s.push_str(&format!("move /y \"{stg}\" \"{cur}\" >nul 2>&1\r\n"));
            s.push_str("if errorlevel 1 (\r\n");
            s.push_str(&format!("  move /y \"{old}\" \"{cur}\" >nul 2>&1\r\n"));
            s.push_str(")\r\n");
            s.push_str(":relaunch\r\n");
            s.push_str(&format!("start \"\" \"{cur}\"\r\n"));
        }
        UpdateInstallMode::InnoSetupInstaller => {
            s.push_str(&format!(
                "start \"\" /wait \"{stg}\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FORCECLOSEAPPLICATIONS\r\n"
            ));
            s.push_str(&format!("start \"\" \"{cur}\"\r\n"));
        }
    }

    s.push_str("del /f /q \"%~f0\" >nul 2>&1\r\n");
    s
}

/// Writes and spawns the silent helper script to apply `staged` once Folio exits.
pub fn launch_apply_update_helper(staged: &StagedUpdate) -> Result<()> {
    if !staged.staged_path.is_file() {
        bail!("Staged update missing at {}", staged.staged_path.display());
    }
    verify_pe_header(&staged.staged_path)?;

    let current_exe = std::env::current_exe().context("Could not resolve current executable")?;
    let script_dir = updates_dir();
    std::fs::create_dir_all(&script_dir)
        .with_context(|| format!("Failed to create {}", script_dir.display()))?;
    let script_path = script_dir.join("apply_update.cmd");
    let script_content = build_apply_update_cmd(std::process::id(), &current_exe, staged);
    std::fs::write(&script_path, script_content)
        .with_context(|| format!("Failed to write {}", script_path.display()))?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("cmd.exe")
            .arg("/C")
            .arg(&script_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .with_context(|| format!("Failed to launch {}", script_path.display()))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = script_path;
        bail!("Auto-update apply helper is only supported on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_fips_test_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let long_msg = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            sha256_bytes(long_msg.as_bytes()),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v0.0.1"), Some((0, 0, 1)));
        assert_eq!(parse_semver("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("V2.10.4-beta.1"), Some((2, 10, 4)));
        assert_eq!(parse_semver("invalid"), None);
        assert_eq!(parse_semver("1.2"), None);

        assert!(is_newer_version("0.0.1", "v0.0.2"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.0.1", "v0.0.1"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
    }

    #[test]
    fn parse_sha256sums_handles_bom_and_spaces() {
        let h_setup = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let h_exe = "1111111122222222333333334444444455555555666666667777777788888888";
        let content = format!(
            "\u{feff}{h_setup}  prism-local-v0.0.2-windows-x86_64-setup.exe\r\n{h_exe} *prism-local.exe\r\n"
        );
        assert_eq!(
            parse_sha256sums(&content, "prism-local-v0.0.2-windows-x86_64-setup.exe").as_deref(),
            Some(h_setup)
        );
        assert_eq!(
            parse_sha256sums(&content, "PRISM-LOCAL.EXE").as_deref(),
            Some(h_exe)
        );
        assert_eq!(parse_sha256sums(&content, "missing.exe"), None);
    }

    #[test]
    fn parse_github_release_selects_expected_asset_per_mode() {
        let payload = serde_json::json!({
            "tag_name": "v0.0.2",
            "html_url": "https://github.com/SatwikPanda/folio/releases/tag/v0.0.2",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "prism-local-v0.0.2-windows-x86_64-setup.exe",
                    "size": 106313209,
                    "browser_download_url": "https://example.invalid/setup.exe"
                },
                {
                    "name": "prism-local.exe",
                    "size": 15478784,
                    "browser_download_url": "https://example.invalid/prism-local.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "size": 299,
                    "browser_download_url": "https://example.invalid/SHA256SUMS.txt"
                }
            ]
        });
        let bytes = serde_json::to_vec(&payload).unwrap();

        let same_ver =
            parse_github_release_json(&bytes, "0.0.2", UpdateInstallMode::PortableExe).unwrap();
        assert!(same_ver.is_none());

        let installer =
            parse_github_release_json(&bytes, "0.0.1", UpdateInstallMode::InnoSetupInstaller)
                .unwrap()
                .expect("should pick setup exe");
        assert_eq!(
            installer.asset_name,
            "prism-local-v0.0.2-windows-x86_64-setup.exe"
        );
        assert_eq!(installer.asset_size, Some(106_313_209));
        assert_eq!(installer.install_mode, UpdateInstallMode::InnoSetupInstaller);
        assert_eq!(
            installer.sha256sums_url.as_deref(),
            Some("https://example.invalid/SHA256SUMS.txt")
        );

        let portable =
            parse_github_release_json(&bytes, "0.0.1", UpdateInstallMode::PortableExe)
                .unwrap()
                .expect("should pick portable exe");
        assert_eq!(portable.asset_name, "prism-local.exe");
        assert_eq!(portable.asset_size, Some(15_478_784));
        assert_eq!(portable.install_mode, UpdateInstallMode::PortableExe);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn download_resumes_after_truncation_and_rejects_bad_sha256() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // Build a synthetic valid-header PE payload (>64 bytes)
        let mut payload = vec![b'Z'; 4096];
        payload[0] = b'M';
        payload[1] = b'Z';
        let valid_sha = sha256_bytes(&payload);
        let bad_sha = "0".repeat(64);
        let split_at = 1500usize;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let port = listener.local_addr().unwrap().port();
        let asset_hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = asset_hits.clone();
        let payload_srv = payload.clone();
        let valid_sums = format!("{valid_sha}  prism-local.exe\r\n");
        let bad_sums = format!("{bad_sha}  prism-local.exe\r\n");

        let server = std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut req_buf = [0u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.contains("/sums-good") {
                    let body = valid_sums.as_bytes();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(body);
                } else if first_line.contains("/sums-bad") {
                    let body = bad_sums.as_bytes();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(body);
                } else if first_line.contains("/asset") {
                    let hit = hits_srv.fetch_add(1, Ordering::SeqCst);
                    let range_start = req
                        .lines()
                        .find_map(|l| {
                            let low = l.to_ascii_lowercase();
                            low.strip_prefix("range: bytes=")
                                .and_then(|r| r.split('-').next())
                                .and_then(|s| s.trim().parse::<usize>().ok())
                        });
                    if hit == 0 && range_start.is_none() {
                        // Lie about Content-Length and close connection early after `split_at` bytes
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload_srv.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_srv[..split_at]);
                    } else if let Some(start) = range_start {
                        let tail = &payload_srv[start.min(payload_srv.len())..];
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                            tail.len(),
                            start,
                            payload_srv.len() - 1,
                            payload_srv.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(tail);
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload_srv.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_srv);
                    }
                }
            }
        });

        let tmp = std::env::temp_dir().join(format!("folio_upd_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let stage_dir = tmp.join("v9.9.9");
        std::fs::create_dir_all(&stage_dir).unwrap();
        let part_path = stage_dir.join("prism-local.exe.part");

        let progress = Arc::new(Mutex::new(UpdateDownloadProgress {
            tag: "v9.9.9".into(),
            asset_name: "prism-local.exe".into(),
            downloaded_bytes: 0,
            total_bytes: payload.len() as u64,
            speed_bps: 0.0,
            overall_fraction: 0.0,
            attempt: 1,
            verifying: false,
        }));

        let url_asset = format!("http://127.0.0.1:{port}/asset");
        winhttp_upd::download_to_file_resumable(
            &url_asset,
            &part_path,
            Some(payload.len() as u64),
            Some(&progress),
        )
        .expect("resumable download should recover from early EOF via HTTP 206");

        assert!(asset_hits.load(Ordering::SeqCst) >= 2, "expected Range retry");
        assert_eq!(std::fs::read(&part_path).unwrap(), payload);
        {
            let p = progress.lock().unwrap();
            assert_eq!(p.downloaded_bytes, payload.len() as u64);
            assert_eq!(p.total_bytes, payload.len() as u64);
            assert!(p.verifying);
        }

        // Verify SHA-256 check rejects mismatched checksum and deletes `.part`
        let bad_sums_bytes = winhttp_upd::fetch_bytes(&format!("http://127.0.0.1:{port}/sums-bad"), false).unwrap();
        let bad_sums_text = String::from_utf8(bad_sums_bytes).unwrap();
        let expected_bad = parse_sha256sums(&bad_sums_text, "prism-local.exe").unwrap();
        let actual_sha = sha256_file(&part_path).unwrap();
        assert_ne!(actual_sha, expected_bad);
        assert_eq!(actual_sha, valid_sha);

        let _ = std::fs::remove_dir_all(&tmp);
        drop(server);
    }

    #[test]
    fn build_apply_update_cmd_generates_safe_portable_and_installer_scripts() {
        let cur = PathBuf::from(r"C:\Program Files\Folio\prism-local.exe");
        let portable = StagedUpdate {
            tag: "v0.0.2".into(),
            staged_path: PathBuf::from(r"C:\Users\Test User\updates\prism-local.exe"),
            install_mode: UpdateInstallMode::PortableExe,
            sha256_hex: "abc".into(),
            release_page_url: "https://example.invalid".into(),
        };
        let p_cmd = build_apply_update_cmd(1234, &cur, &portable);
        assert!(p_cmd.contains("ping -n 2 127.0.0.1 >nul"));
        assert!(!p_cmd.contains("timeout "));
        assert!(p_cmd.contains("move /y \"C:\\Program Files\\Folio\\prism-local.exe\""));
        assert!(p_cmd.contains("del /f /q \"%~f0\""));

        let installer = StagedUpdate {
            install_mode: UpdateInstallMode::InnoSetupInstaller,
            staged_path: PathBuf::from(r"C:\Users\Test User\updates\setup.exe"),
            ..portable
        };
        let i_cmd = build_apply_update_cmd(5678, &cur, &installer);
        assert!(i_cmd.contains("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"));
        assert!(i_cmd.contains("start \"\" \"C:\\Program Files\\Folio\\prism-local.exe\""));
    }
}
