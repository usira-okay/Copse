use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use super::command::command_at;

const COPY_DIFF_FAILED: &str = "無法取得來源 worktree 的最終內容差異";
const COPY_APPLY_FAILED: &str = "無法套用來源 worktree 的變更";
const COPY_APPLY_CONFLICT: &str = "變更無法直接套用；確認需要三方合併後可指定 --3way";
const COPY_THREE_WAY_FAILED: &str = "三方合併未成功；可能已留下衝突，請檢查目的 worktree";
const COPY_PATCH_INPUT_FAILED: &str = "無法將完整 patch 傳送給 Git";
const COPY_UNTRACKED_LIST_FAILED: &str = "無法列出未追蹤檔案";
const COPY_UNTRACKED_PATH_INVALID: &str = "未追蹤檔案清單包含無法安全使用的路徑";

/// 取得來源相對 HEAD 的最終內容差異，保留二進位內容且不拆分 index 與工作目錄。
pub fn get_worktree_diff_at(path: &Path, verbose: bool) -> Result<Vec<u8>> {
    let output = command_at(path)
        .args([
            "--no-optional-locks",
            "diff",
            "--binary",
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-relative",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "HEAD",
            "--",
        ])
        .output()
        .with_context(|| format!("{COPY_DIFF_FAILED}：{path:?}"))?;
    ensure!(
        output.status.success(),
        "{COPY_DIFF_FAILED}：{path:?}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if verbose {
        eprintln!("[DEBUG] 來源 {path:?}：patch {} bytes", output.stdout.len());
    }
    Ok(output.stdout)
}

/// 一般套用必須通過零寫入預檢；只有明確允許時才在失敗後改用三方合併。
pub fn apply_worktree_diff_at(
    destination: &Path,
    diff: &[u8],
    three_way: bool,
    verbose: bool,
) -> Result<()> {
    if diff.is_empty() {
        return Ok(());
    }
    let checked = run_apply_at(destination, diff, &["--check"])?;
    let use_three_way = !checked.status.success();
    ensure!(
        !use_three_way || three_way,
        "{COPY_APPLY_CONFLICT}：{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let options: &[&str] = if use_three_way { &["--3way"] } else { &[] };
    let output = run_apply_at(destination, diff, options)?;
    if verbose && !output.stderr.is_empty() {
        eprintln!("[DEBUG] {}", String::from_utf8_lossy(&output.stderr));
    }
    let failure = if use_three_way {
        COPY_THREE_WAY_FAILED
    } else {
        COPY_APPLY_FAILED
    };
    ensure!(
        output.status.success(),
        "{failure}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn run_apply_at(destination: &Path, diff: &[u8], options: &[&str]) -> Result<Output> {
    use std::io::Write;

    let mut child = command_at(destination)
        .args([
            "-c",
            "apply.ignoreWhitespace=no",
            "apply",
            "--whitespace=nowarn",
            "-p1",
        ])
        .args(options)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context(COPY_APPLY_FAILED)?;
    let mut stdin = child.stdin.take().context(COPY_PATCH_INPUT_FAILED)?;
    // 大型 patch 的輸入與診斷輸出需同時處理，避免雙方等待管線緩衝區。
    std::thread::scope(|scope| -> Result<Output> {
        let writer = scope.spawn(move || stdin.write_all(diff));
        let output = child.wait_with_output();
        let written = writer
            .join()
            .map_err(|_| anyhow::anyhow!(COPY_PATCH_INPUT_FAILED))?;
        let output = output.context(COPY_APPLY_FAILED)?;
        // Git 提早拒絕 patch 時會關閉 stdin；保留其 stderr 供上層回報真正失敗原因。
        if output.status.success() {
            written.context(COPY_PATCH_INPUT_FAILED)?;
        }
        Ok(output)
    })
}

/// 以 NUL 分隔讀取未追蹤檔案，保留空白與換行並限制為 worktree 內相對路徑。
pub fn list_untracked_files_at(source: &Path, verbose: bool) -> Result<Vec<PathBuf>> {
    let output = command_at(source)
        .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
        .output()
        .with_context(|| format!("{COPY_UNTRACKED_LIST_FAILED}：{source:?}"))?;
    ensure!(
        output.status.success(),
        "{COPY_UNTRACKED_LIST_FAILED}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if output.stdout.is_empty() {
        return Ok(Vec::new());
    }
    let names = std::str::from_utf8(&output.stdout)
        .context(COPY_UNTRACKED_PATH_INVALID)?
        .strip_suffix('\0')
        .context(COPY_UNTRACKED_PATH_INVALID)?;
    let mut paths = Vec::new();
    for name in names.split('\0') {
        let path = PathBuf::from(name);
        ensure!(
            !name.is_empty()
                && path
                    .components()
                    .all(|component| matches!(component, std::path::Component::Normal(_))),
            "{COPY_UNTRACKED_PATH_INVALID}：{path:?}"
        );
        paths.push(path);
    }
    if verbose {
        eprintln!("[DEBUG] 來源 {source:?}：{} 個未追蹤檔案", paths.len());
    }
    Ok(paths)
}
