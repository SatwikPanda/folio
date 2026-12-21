# `packaging/` — Windows Installer & Release Bundling

Produces the Windows desktop installer (`setup.exe`), portable `.zip` archive, standalone `.exe`, and `SHA256SUMS.txt` under `dist/`.

## Files

- **`prism-local.iss`**: Inno Setup 6 script targeting `x64compatible` Windows.
  - Accepts `/DMyAppVersion=<semver>` and `/DMyAppTag=<tag>` (defaults to `0.0.1` / `v0.0.1`).
  - Uses fixed `AppId={{9E5C8A2B-7B4D-4F1E-A8C3-2D1F6E9A4B7C}}` so future installer versions upgrade cleanly in place.
  - Installs per-user by default (`PrivilegesRequired=lowest`, overridable in dialog), registers Start Menu + optional Desktop shortcut, embeds `assets/prism_logo.ico`, bundles `assets/videos/*.mp4` into `{app}\assets\videos\` (`nocompression`), and writes `dist/prism-local-<tag>-windows-x86_64-setup.exe`.
- **`build-release.ps1`**: PowerShell 5.1 / 7+ release packager.
  - Parameters: `[-Tag <string>] [-SkipBuild] [-SkipTests]`.
  - Reads version from `Cargo.toml` (defaults tag to `v<version>`), optionally runs `cargo test --locked` and `cargo build --release --locked`, locates Inno Setup `ISCC.exe`, builds the installer (bundling `assets/videos/*.mp4` and `runtime/eloquent/` when present via `skipifsourcedoesntexist`), packages `prism-local-<tag>-windows-x86_64.zip` (including `assets/videos/*.mp4`, plus `eloquent/` if present, `-CompressionLevel Fastest`), copies `prism-local.exe`, and writes `dist/SHA256SUMS.txt`.
- **`install-eloquent.ps1`**: Downloads `litert-lm-api` `0.21.0` Windows x64 wheel DLLs (`litert-lm.dll`, `dxcompiler.dll`, `dxil.dll`) and `gemma-4-E2B-it.litertlm` (~2.48 GB, resumable via `curl.exe -C -`) into `runtime/eloquent/` (gitignored) for offline GPU-only voice dictation.

## Output Artifacts (`dist/`, gitignored)

- `prism-local-<tag>-windows-x86_64-setup.exe` (Windows Inno Setup installer)
- `prism-local-<tag>-windows-x86_64.zip` (portable `prism-local.exe` + `README.md`)
- `prism-local.exe` (standalone release binary)
- `SHA256SUMS.txt` (lowercase SHA-256 checksums for all three artifacts)

## Maintenance Rule

Keep `AppId` in `prism-local.iss` unchanged across releases. Update this `AGENTS.md` and [.github/AGENTS.md](../.github/AGENTS.md) whenever installer inputs, outputs, or artifact filenames change.
