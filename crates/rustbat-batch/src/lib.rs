//! Bounded-concurrency batch job processing engine.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Status of an individual item in a batch run.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum JobStatus {
    Succeeded,
    Failed(String),
    Cancelled,
}

/// Per-item batch result.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BatchItemResult {
    pub id: String,
    pub status: JobStatus,
}

/// Summary returned after a batch queue finishes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BatchReport {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub items: Vec<BatchItemResult>,
    pub progress: BatchProgress,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BatchProgress {
    pub completed: usize,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ConflictPolicy {
    Rename,
    Overwrite,
    Skip,
}

/// Choose an unused path by adding `-1`, `-2`, and so on before its extension.
/// The returned path does not exist at the time it is checked; callers should still
/// create the destination with an exclusive create operation to avoid races.
#[must_use]
pub fn unique_output_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|ext| ext.to_string_lossy());
    for suffix in 1u64.. {
        let filename = match &extension {
            Some(ext) => format!("{stem}-{suffix}.{ext}"),
            None => format!("{stem}-{suffix}"),
        };
        let candidate = parent.join(filename);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("u64 path suffix space exhausted")
}

/// Render `{stem}`, `{index}`, and `{op}` in an output filename template, then
/// resolve collisions by selecting the next available path.
///
/// `index` is rendered as provided (callers can use one-based numbering), and
/// `stem` comes from the input file name without its extension.
#[must_use]
pub fn unique_output_path_from_template(
    output_dir: impl AsRef<Path>,
    template: &str,
    input_path: impl AsRef<Path>,
    index: usize,
    op: &str,
) -> PathBuf {
    let stem = input_path
        .as_ref()
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let rendered = template
        .replace("{stem}", &stem)
        .replace("{index}", &index.to_string())
        .replace("{op}", op);
    unique_output_path(output_dir.as_ref().join(rendered))
}

/// Execute `work` across `items` using a bounded `rayon` thread pool and cancellation flag.
pub fn run_batch<T, F>(
    items: &[(String, T)],
    max_threads: usize,
    cancel: &AtomicBool,
    work: F,
) -> BatchReport
where
    T: Send + Sync,
    F: Fn(&T) -> std::result::Result<(), String> + Send + Sync,
{
    run_batch_with_cancel(items, max_threads, cancel, |item, _| work(item))
}

/// Execute `work` across `items`, passing the shared cancellation flag into
/// each work item so long-running operations can stop cooperatively.
pub fn run_batch_with_cancel<T, F>(
    items: &[(String, T)],
    max_threads: usize,
    cancel: &AtomicBool,
    work: F,
) -> BatchReport
where
    T: Send + Sync,
    F: Fn(&T, &AtomicBool) -> std::result::Result<(), String> + Send + Sync,
{
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(max_threads.clamp(1, 8))
        .build()
        .ok();

    let exec = |list: &[(String, T)]| -> Vec<BatchItemResult> {
        list.par_iter()
            .map(|(id, item)| {
                if cancel.load(Ordering::Relaxed) {
                    return BatchItemResult {
                        id: id.clone(),
                        status: JobStatus::Cancelled,
                    };
                }
                let status = match work(item, cancel) {
                    Ok(()) => JobStatus::Succeeded,
                    Err(e) => JobStatus::Failed(e),
                };
                BatchItemResult {
                    id: id.clone(),
                    status,
                }
            })
            .collect()
    };

    let results = match pool {
        Some(p) => p.install(|| exec(items)),
        None => exec(items),
    };

    let succeeded = results
        .iter()
        .filter(|r| matches!(r.status, JobStatus::Succeeded))
        .count();
    let failed = results
        .iter()
        .filter(|r| matches!(r.status, JobStatus::Failed(_)))
        .count();
    let cancelled = results
        .iter()
        .filter(|r| matches!(r.status, JobStatus::Cancelled))
        .count();
    let total = results.len();
    BatchReport {
        total,
        succeeded,
        failed,
        cancelled,
        items: results,
        progress: BatchProgress {
            completed: total,
            total,
        },
    }
}

/// Retry only failed items from a previous report.
pub fn retry_failed<T, F>(
    items: &[(String, T)],
    previous: &BatchReport,
    max_threads: usize,
    cancel: &AtomicBool,
    work: F,
) -> BatchReport
where
    T: Send + Sync,
    F: Fn(&T) -> std::result::Result<(), String> + Send + Sync,
{
    let failed: std::collections::HashSet<&str> = previous
        .items
        .iter()
        .filter_map(|r| matches!(r.status, JobStatus::Failed(_)).then_some(r.id.as_str()))
        .collect();
    let selected: Vec<(String, &T)> = items
        .iter()
        .filter(|(id, _)| failed.contains(id.as_str()))
        .map(|(id, value)| (id.clone(), value))
        .collect();
    run_batch(&selected, max_threads, cancel, |value| work(*value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_output_path_never_selects_existing_files() {
        let dir = std::env::temp_dir().join(format!("rustbat-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let original = dir.join("report.pdf");
        let first = dir.join("report-1.pdf");
        let second = dir.join("report-2.pdf");
        std::fs::write(&original, b"original").unwrap();
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        let chosen = unique_output_path(&original);
        assert_eq!(chosen, dir.join("report-3.pdf"));
        assert_eq!(std::fs::read(original).unwrap(), b"original");
        assert_eq!(std::fs::read(first).unwrap(), b"first");
        assert_eq!(std::fs::read(second).unwrap(), b"second");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn runs_bounded_batch_and_reports_errors() {
        let cancel = AtomicBool::new(false);
        let items = vec![("a".into(), 1), ("b".into(), 0), ("c".into(), 2)];
        let report = run_batch(&items, 2, &cancel, |v| {
            if *v == 0 { Err("zero".into()) } else { Ok(()) }
        });
        assert_eq!(report.total, 3);
        assert_eq!(report.succeeded, 2);
        assert_eq!(report.failed, 1);
        assert_eq!(report.progress.completed, 3);
        assert_eq!(report.progress.total, 3);
        let retried = retry_failed(&items, &report, 1, &cancel, |_| Ok(()));
        assert_eq!(retried.total, 1);
        assert_eq!(retried.succeeded, 1);
    }

    #[test]
    fn cancellation_marks_unstarted_work() {
        let cancel = AtomicBool::new(true);
        let items = vec![("a".into(), 1), ("b".into(), 2)];
        let report = run_batch(&items, 1, &cancel, |_| Ok(()));
        assert_eq!(report.cancelled, 2);
    }

    #[test]
    fn output_template_renders_tokens_and_resolves_collisions() {
        let dir = std::env::temp_dir().join(format!("rustbat-template-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let output = unique_output_path_from_template(
            &dir,
            "{stem}-{index}-{op}.pdf",
            "source.xlsx",
            3,
            "convert",
        );
        assert_eq!(output, dir.join("source-3-convert.pdf"));
        std::fs::write(&output, b"occupied").unwrap();
        assert_eq!(
            unique_output_path_from_template(
                &dir,
                "{stem}-{index}-{op}.pdf",
                "source.xlsx",
                3,
                "convert"
            ),
            dir.join("source-3-convert-1.pdf")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn retry_recovers_failed_files_without_reprocessing_successes() {
        let cancel = AtomicBool::new(false);
        let items = vec![
            ("kept".into(), 1),
            ("retry".into(), 0),
            ("also-kept".into(), 2),
        ];
        let first = run_batch(&items, 2, &cancel, |value| {
            if *value == 0 {
                Err("temporary failure".into())
            } else {
                Ok(())
            }
        });
        let retried = retry_failed(&items, &first, 1, &cancel, |value| {
            assert_eq!(*value, 0, "only the failed item should be retried");
            Ok(())
        });
        assert_eq!(retried.total, 1);
        assert_eq!(retried.succeeded, 1);
        assert_eq!(retried.items[0].id, "retry");
    }

    #[test]
    fn in_progress_work_can_cancel_cooperatively() {
        let cancel = AtomicBool::new(false);
        let items = vec![("a".into(), 1), ("b".into(), 2)];
        let report = run_batch_with_cancel(&items, 1, &cancel, |value, flag| {
            assert_eq!(*value, 1);
            flag.store(true, Ordering::Relaxed);
            Ok(())
        });
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.cancelled, 1);
    }
}
