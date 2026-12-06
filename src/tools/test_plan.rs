//! How `olang test` plans a run over several processes: what each file
//! took the last time the project's tests ran (`Timings`, kept per
//! project in olang's home), the order that starts the longest first
//! (`longest_first`), and whether the machine has the memory for another
//! process (`available_memory`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The timings of one project's files, by canonical path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timings {
    /// Milliseconds a file's process took.
    pub files: HashMap<PathBuf, f64>,
}

const TIMINGS_FORMAT: u64 = 1;

impl Timings {
    /// Where a project's timings are kept: one file a project root.
    pub fn path_for(root: &Path) -> Option<PathBuf> {
        let key = crate::compile_cache::answer(&root.display().to_string());
        crate::home::state().map(|s| s.join("test-times").join(format!("{:016x}.json", key)))
    }

    /// The timings in `path`; none when it is missing or unreadable.
    pub fn read(path: &Path) -> Timings {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| Timings::parse(&text))
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Option<Timings> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        if value.get("format")?.as_u64()? != TIMINGS_FORMAT {
            return None;
        }
        let mut files = HashMap::new();
        for (path, ms) in value.get("files")?.as_object()? {
            if let Some(ms) = ms.as_f64()
                && ms.is_finite()
                && ms >= 0.0
            {
                files.insert(PathBuf::from(path), ms);
            }
        }
        Some(Timings { files })
    }

    pub fn to_text(&self) -> String {
        let mut paths: Vec<_> = self.files.keys().collect();
        paths.sort();
        let files: serde_json::Map<String, serde_json::Value> = paths
            .into_iter()
            .map(|p| {
                (
                    p.display().to_string(),
                    serde_json::json!(self.files[p].round()),
                )
            })
            .collect();
        serde_json::json!({ "format": TIMINGS_FORMAT, "files": files }).to_string()
    }

    /// Take this run's timings into what is kept at `path` (another run
    /// may have written it meanwhile), drop files that are gone, and
    /// write it back whole (a new file moved over the old: a reader never
    /// sees half of one). Failures are silent: a read-only home never
    /// fails a run.
    pub fn merge_into(&self, path: &Path) {
        let mut kept = Timings::read(path);
        kept.files.retain(|p, _| p.exists());
        for (p, t) in &self.files {
            kept.files.insert(p.clone(), *t);
        }
        let Some(dir) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let fresh = dir.join(format!(
            ".{}.{}",
            std::process::id(),
            crate::compile_cache::answer(&path.display().to_string())
        ));
        if std::fs::write(&fresh, kept.to_text()).is_ok() && std::fs::rename(&fresh, path).is_err()
        {
            let _ = std::fs::remove_file(&fresh);
        }
    }
}

/// The order to start work in: longest first by what each is expected to
/// take (`None`: not known). With nothing known, the given order; a piece
/// not known is expected to take the mean of those that are.
pub fn longest_first(expected: &[Option<f64>]) -> Vec<usize> {
    let known: Vec<f64> = expected.iter().flatten().copied().collect();
    if known.is_empty() {
        return (0..expected.len()).collect();
    }
    let mean = known.iter().sum::<f64>() / known.len() as f64;
    let mut order: Vec<usize> = (0..expected.len()).collect();
    // stable: equal estimates keep the given order
    order.sort_by(|&a, &b| {
        let ea = expected[a].unwrap_or(mean);
        let eb = expected[b].unwrap_or(mean);
        eb.total_cmp(&ea)
    });
    order
}

/// Memory the system could give a new process now, in bytes; `None`
/// where it cannot be told.
pub fn available_memory() -> Option<u64> {
    #[cfg(target_os = "macos")]
    #[allow(deprecated)]
    unsafe {
        let mut info: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let host = libc::mach_host_self();
        let rc = libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            &mut info as *mut _ as libc::host_info64_t,
            &mut count,
        );
        if rc != 0 {
            return None;
        }
        let page = libc::sysconf(libc::_SC_PAGESIZE) as u64;
        let pages = info.free_count as u64
            + info.inactive_count as u64
            + info.purgeable_count as u64
            + info.speculative_count as u64;
        Some(pages * page)
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_round_trip_and_a_bad_file_is_none() {
        let mut t = Timings::default();
        t.files.insert(PathBuf::from("/p/a_test.ol"), 1500.0);
        t.files.insert(PathBuf::from("/p/b_test.ol"), 20.0);
        assert_eq!(Timings::parse(&t.to_text()), Some(t.clone()));
        // a file's time that is no number is passed over, the rest kept
        let mixed = Timings::parse(r#"{"format": 1, "files": {"/a.ol": 5, "/b.ol": "x"}}"#);
        assert_eq!(mixed.map(|m| m.files.len()), Some(1));
        assert_eq!(Timings::parse("{not json"), None);
        assert_eq!(Timings::parse(r#"{"format": 99, "files": {}}"#), None);
        let dir = std::env::temp_dir().join(format!("olang-times-{}", std::process::id()));
        let path = dir.join("t.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(Timings::read(&path), Timings::default());
        assert_eq!(Timings::read(&dir.join("missing.json")), Timings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_longest_start_first_and_unknown_ones_count_as_the_mean() {
        assert_eq!(longest_first(&[None, None, None]), vec![0, 1, 2]);
        assert_eq!(
            longest_first(&[Some(1.0), Some(9.0), Some(5.0)]),
            vec![1, 2, 0]
        );
        // mean of the known is 5: the unknown sits between 9 and 1
        assert_eq!(longest_first(&[Some(1.0), None, Some(9.0)]), vec![2, 1, 0]);
    }
}
