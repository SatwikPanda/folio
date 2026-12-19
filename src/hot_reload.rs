#[cfg(feature = "hot-reload")]
mod imp {
    // Workaround for dioxus-cli v0.7.10 Windows x86_64 stub generation:
    // stub.o uses `movabs rax, <addr>; jmp rax`, which clobbers RAX before entering `__chkstk`.
    // Defining `__chkstk` in the tip crate keeps it in `defined_symbols` so patch DLLs probe
    // stack frames safely without overflowing.
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    core::arch::global_asm!(
        ".global __chkstk",
        "__chkstk:",
        "push rcx",
        "push rax",
        "cmp rax, 0x1000",
        "lea rcx, [rsp + 24]",
        "jb 2f",
        "1:",
        "sub rcx, 0x1000",
        "test qword ptr [rcx], rcx",
        "sub rax, 0x1000",
        "cmp rax, 0x1000",
        "ja 1b",
        "2:",
        "sub rcx, rax",
        "test qword ptr [rcx], rcx",
        "pop rax",
        "pop rcx",
        "ret",
    );

    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, SystemTime};

    use gpui::App;

    static RELOAD_SIGNAL: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();

    fn signal() -> &'static (Mutex<u64>, Condvar) {
        RELOAD_SIGNAL.get_or_init(|| (Mutex::new(0), Condvar::new()))
    }

    fn bump_generation() {
        let (lock, cvar) = signal();
        if let Ok(mut generation) = lock.lock() {
            *generation = generation.wrapping_add(1);
            cvar.notify_all();
        }
    }

    fn wait_for_next_generation(seen: u64) -> u64 {
        let (lock, cvar) = signal();
        let mut generation = match lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        while *generation == seen {
            generation = match cvar.wait(generation) {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
        *generation
    }

    fn snapshot_assets(dir: &Path, out: &mut HashMap<PathBuf, (SystemTime, u64)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                snapshot_assets(&path, out);
            } else if meta.is_file()
                && let Ok(mtime) = meta.modified()
            {
                out.insert(path, (mtime, meta.len()));
            }
        }
    }

    fn spawn_asset_watcher() {
        let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        std::thread::Builder::new()
            .name("prism-asset-hot-reload".to_string())
            .spawn(move || {
                let mut prev = HashMap::new();
                snapshot_assets(&assets_dir, &mut prev);
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    let mut curr = HashMap::new();
                    snapshot_assets(&assets_dir, &mut curr);
                    if curr != prev {
                        prev = curr;
                        bump_generation();
                    }
                }
            })
            .ok();
    }

    pub fn init(cx: &mut App) {
        dioxus_devtools::connect_subsecond();
        subsecond::register_handler(Arc::new(|| {
            bump_generation();
        }));
        spawn_asset_watcher();

        cx.spawn(async move |cx| {
            let mut seen = {
                let (lock, _) = signal();
                lock.lock().map(|g| *g).unwrap_or(0)
            };
            loop {
                let next = cx
                    .background_executor()
                    .spawn(async move { wait_for_next_generation(seen) })
                    .await;
                seen = next;
                if cx.update(|cx| cx.refresh_windows()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[inline]
    pub fn call<R>(f: impl FnMut() -> R) -> R {
        subsecond::call(f)
    }
}

#[cfg(not(feature = "hot-reload"))]
mod imp {
    use gpui::App;

    #[inline]
    pub fn init(_cx: &mut App) {}

    #[inline]
    pub fn call<R>(mut f: impl FnMut() -> R) -> R {
        f()
    }
}

pub use imp::{call, init};
