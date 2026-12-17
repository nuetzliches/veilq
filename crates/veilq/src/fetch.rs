//! Downloads a component's pinned files (ADR-0005) with `curl`, which every
//! supported system ships, and installs them after their SHA-256 matched.
//! Shared by `veilq models fetch` and the web UI's model page.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use veilq_core::models;

/// Where a download stands, for a progress display.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Progress {
    /// The file being fetched, and which of how many.
    pub file: String,
    pub index: usize,
    pub of: usize,
    /// Bytes of that file on disk so far.
    pub bytes: u64,
}

/// Whether `f` is installed in `dir` as this release pins it. A file taken
/// whole is hashed again: an older one at the same path (a pin that kept
/// its path, a restored cache) is fetched anew. A file taken from an archive
/// is pinned by the archive's hash and kept at a path with its version.
fn is_current(f: &models::PinnedFile, dir: &Path) -> bool {
    let path = dir.join(f.file);
    path.is_file() && (f.member.is_some() || models::sha256_of(&path).is_ok_and(|h| h == f.sha256))
}

/// Where `f` is downloaded to: beside the path it is installed at, under
/// `.downloads`. Two components' files of one name (`model.onnx` of `htr`
/// and of `face-verify`) never share a download.
fn download_path(f: &models::PinnedFile, downloads: &Path) -> PathBuf {
    let at = Path::new(f.file).parent().unwrap_or(Path::new(""));
    downloads.join(at).join(f.name)
}

/// Holds `f` for one fetch: an exclusive lock on a file beside its
/// download, so that two fetches at once (two components sharing the
/// runtime, the web UI and `veilq models fetch`) take turns on it instead
/// of writing one file together. Released when dropped.
fn hold(f: &models::PinnedFile, downloads: &Path) -> anyhow::Result<std::fs::File> {
    let path = download_path(f, downloads).with_extension("lock");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("{}", path.display()))?;
    lock.lock().with_context(|| format!("{}", path.display()))?;
    Ok(lock)
}

/// Whether the download of `f` is kept for one of `rest`, the files after
/// it: several files out of one archive (the GPU build's runtime and its
/// providers, ADR-0094) download it once, and it stays until the last of
/// them that still needs installing. A later file already in place needs
/// nothing, or the archive would never be removed.
fn needed_later(
    rest: &[&models::PinnedFile],
    f: &models::PinnedFile,
    dir: &Path,
    downloads: &Path,
) -> bool {
    let tmp = download_path(f, downloads);
    rest.iter()
        .any(|g| g.name == f.name && download_path(g, downloads) == tmp && !is_current(g, dir))
}

/// Fetches and installs the files of `component` into `dir` that are not
/// there yet or not as this release pins them; `progress` is called as the
/// download grows.
pub fn component(
    component: &str,
    dir: &Path,
    progress: &(dyn Fn(&Progress) + Sync),
) -> anyhow::Result<()> {
    let files = models::pinned_for(component);
    if files.is_empty() {
        anyhow::bail!("this release pins no files for `{component}` on this platform");
    }
    let downloads = dir.join(".downloads");
    std::fs::create_dir_all(&downloads)?;
    for (i, f) in files.iter().enumerate() {
        if is_current(f, dir) {
            continue;
        }
        let _held = hold(f, &downloads)?;
        // Another fetch may have installed it while this one waited.
        if is_current(f, dir) {
            continue;
        }
        let tmp = download_path(f, &downloads);
        let later = needed_later(&files[i + 1..], f, dir, &downloads);
        if tmp.is_file() && models::sha256_of(&tmp).is_ok_and(|h| h == f.sha256) {
            let result = models::install(f, &tmp, dir);
            if !later {
                let _ = std::fs::remove_file(&tmp);
            }
            result?;
            continue;
        }
        let mut p = Progress {
            file: f.name.to_owned(),
            index: i + 1,
            of: files.len(),
            bytes: 0,
        };
        progress(&p);
        let mut child = Command::new("curl")
            .args(["-fsSL", "--proto", "=https", "--tlsv1.2", "-o"])
            .arg(&tmp)
            .arg(f.url())
            .spawn()
            .context("curl is needed to download (or use `veilq models install --from`)")?;
        // The file's size on disk is the progress; curl writes as it reads.
        let done = Arc::new(AtomicBool::new(false));
        let last = Mutex::new(0u64);
        let status = std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                    if let Ok(mut l) = last.lock()
                        && *l != size
                    {
                        *l = size;
                        p.bytes = size;
                        progress(&p);
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            });
            let status = child.wait();
            done.store(true, Ordering::Relaxed);
            status
        })?;
        if !status.success() {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("{}: download failed ({status})", f.url());
        }
        let result = models::install(f, &tmp, dir);
        if !later {
            let _ = std::fs::remove_file(&tmp);
        }
        result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_archive_is_kept_only_for_a_file_still_missing() {
        // Three files out of one wheel: the first is fetched again, the two
        // after it are in place. Kept for them, the wheel would stay in
        // `.downloads` for good.
        let file = |file: &'static str| models::PinnedFile {
            detector: "gpu",
            file,
            base: "https://files.pythonhosted.org/packages/00",
            name: "runtime.whl",
            sha256: "0",
            member: Some("lib/x"),
            target: None,
        };
        let (a, b, c) = (file("rt/a.dll"), file("rt/b.dll"), file("rt/c.dll"));
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".downloads");
        std::fs::create_dir_all(dir.path().join("rt")).unwrap();
        assert!(needed_later(&[&b, &c], &a, dir.path(), &downloads));
        std::fs::write(dir.path().join("rt/b.dll"), b"b").unwrap();
        assert!(needed_later(&[&b, &c], &a, dir.path(), &downloads));
        std::fs::write(dir.path().join("rt/c.dll"), b"c").unwrap();
        assert!(!needed_later(&[&b, &c], &a, dir.path(), &downloads));
    }

    #[test]
    fn two_fetches_at_once_never_share_a_download() {
        // `htr` and `face-verify` both download a `model.onnx`: fetched at
        // once into one `.downloads/model.onnx`, each got the other's bytes
        // mixed in and neither matched its pin.
        let dir = tempfile::tempdir().unwrap();
        let model = |c: &str| {
            models::pinned_for(c)
                .into_iter()
                .find(|f| f.name == "model.onnx")
                .unwrap()
        };
        let (htr, verify) = (model("htr"), model("face-verify"));
        assert_ne!(
            download_path(htr, dir.path()),
            download_path(verify, dir.path())
        );
        // A file both need (the runtime) is held by one fetch at a time.
        let runtime = models::pinned_for("htr")
            .into_iter()
            .find(|f| f.member.is_some())
            .unwrap();
        let held = hold(runtime, dir.path()).unwrap();
        let path = download_path(runtime, dir.path()).with_extension("lock");
        let other = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(matches!(
            other.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(held);
        assert!(other.try_lock().is_ok());
    }

    #[test]
    fn a_file_at_its_path_counts_only_with_the_pinned_hash() {
        let dir = tempfile::tempdir().unwrap();
        let whole = models::pinned_for("face")
            .into_iter()
            .find(|f| f.member.is_none())
            .unwrap();
        assert!(!is_current(whole, dir.path()));
        // An older model at the same path is fetched anew.
        let path = dir.path().join(whole.file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"an older model").unwrap();
        assert!(!is_current(whole, dir.path()));
        // A file from an archive is pinned by the archive and kept by its
        // path, which names its version.
        if let Some(member) = models::PINNED.iter().find(|f| f.member.is_some()) {
            let path = dir.path().join(member.file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"a runtime").unwrap();
            assert!(is_current(member, dir.path()));
        }
    }
}
