use anyhow::{Context, Result, bail, ensure};
use std::path::Path;

use super::command::{GIT_UTF8_FAILED, command_at};

const GIT_LIST_FAILED: &str = "無法讀取 worktree 登錄";
const GIT_PARSE_FAILED: &str = "worktree 登錄格式不完整或無法安全解析";
const GIT_REMOVE_FAILED: &str = "無法刪除 worktree";
const GIT_BRANCH_FAILED: &str = "無法刪除本地分支";
const GIT_STATUS_FAILED: &str = "無法確認 worktree 的變更狀態";

/// 代表單一 worktree 登錄項目。
#[derive(Debug, Clone)]
pub struct Worktree {
    pub path: String,
    pub branch: String,
    pub is_main: bool,
    pub is_bare: bool,
    /// Git 登錄的鎖定原因；空字串表示未提供原因。
    pub locked: Option<String>,
    /// Git 登錄已失效的原因；空字串表示未提供原因。
    pub prunable: Option<String>,
}

/// 從指定儲存庫以 NUL 分隔格式讀取完整且未經路徑跳脫的 worktree 登錄。
pub fn list_worktrees_at(repo_dir: &Path, verbose: bool) -> Result<Vec<Worktree>> {
    let output = command_at(repo_dir)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
        .with_context(|| format!("{GIT_LIST_FAILED}：{repo_dir:?}"))?;
    if !output.status.success() {
        bail!(
            "{GIT_LIST_FAILED}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let worktrees = parse_worktrees_z(&output.stdout)?;
    if verbose {
        eprintln!("[DEBUG] {repo_dir:?}：{} worktrees", worktrees.len());
    }
    Ok(worktrees)
}

fn parse_worktrees_z(output: &[u8]) -> Result<Vec<Worktree>> {
    if output.is_empty() {
        return Ok(Vec::new());
    }
    let output = std::str::from_utf8(output).context(GIT_UTF8_FAILED)?;
    let records = output.strip_suffix("\0\0").context(GIT_PARSE_FAILED)?;
    let mut worktrees = Vec::new();
    for record in records.split("\0\0") {
        let mut fields = record.split('\0');
        let path = fields
            .next()
            .and_then(|field| field.strip_prefix("worktree "))
            .context(GIT_PARSE_FAILED)?;
        ensure!(
            !path.is_empty() && Path::new(path).is_absolute(),
            GIT_PARSE_FAILED
        );
        let mut worktree = Worktree {
            path: path.to_string(),
            branch: String::new(),
            is_main: worktrees.is_empty(),
            is_bare: false,
            locked: None,
            prunable: None,
        };
        let mut has_head = false;
        let mut has_branch = false;
        let mut detached = false;
        for field in fields {
            if let Some(head) = field.strip_prefix("HEAD ") {
                ensure!(
                    !has_head
                        && !head.is_empty()
                        && head.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    GIT_PARSE_FAILED
                );
                has_head = true;
            } else if let Some(branch) = field.strip_prefix("branch ") {
                ensure!(!has_branch, GIT_PARSE_FAILED);
                let branch = branch
                    .strip_prefix("refs/heads/")
                    .filter(|branch| !branch.is_empty())
                    .context(GIT_PARSE_FAILED)?;
                worktree.branch = branch.to_string();
                has_branch = true;
            } else if field == "detached" {
                ensure!(!detached, GIT_PARSE_FAILED);
                detached = true;
            } else if field == "bare" {
                ensure!(!worktree.is_bare, GIT_PARSE_FAILED);
                worktree.is_bare = true;
            } else if field == "locked" || field.starts_with("locked ") {
                ensure!(worktree.locked.is_none(), GIT_PARSE_FAILED);
                worktree.locked = Some(field.strip_prefix("locked ").unwrap_or("").to_string());
            } else if field == "prunable" || field.starts_with("prunable ") {
                ensure!(worktree.prunable.is_none(), GIT_PARSE_FAILED);
                worktree.prunable = Some(field.strip_prefix("prunable ").unwrap_or("").to_string());
            } else {
                bail!("{GIT_PARSE_FAILED}：{field:?}");
            }
        }
        if worktree.is_bare {
            ensure!(!has_head && !has_branch && !detached, GIT_PARSE_FAILED);
        } else {
            ensure!(has_head && has_branch != detached, GIT_PARSE_FAILED);
        }
        worktrees.push(worktree);
    }
    Ok(worktrees)
}

/// 從指定儲存庫移除 worktree，不變更程序的目前目錄。
pub fn remove_worktree_at(repo_dir: &Path, path: &Path, force: bool, verbose: bool) -> Result<()> {
    if verbose {
        eprintln!("[DEBUG] {repo_dir:?}：git worktree remove {path:?} (force={force})");
    }
    let mut command = command_at(repo_dir);
    command.args(["worktree", "remove"]);
    if force {
        command.arg("--force");
    }
    let output = command
        .arg("--")
        .arg(path)
        .output()
        .with_context(|| format!("{GIT_REMOVE_FAILED}：{path:?}"))?;
    if !output.status.success() {
        bail!(
            "{GIT_REMOVE_FAILED}：{path:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

/// 在指定儲存庫刪除本地分支，強制模式會略過合併狀態檢查。
pub fn delete_branch_at(repo_dir: &Path, branch: &str, force: bool, verbose: bool) -> Result<()> {
    let flag = if force { "-D" } else { "-d" };
    if verbose {
        eprintln!("[DEBUG] {repo_dir:?}：git branch {flag} -- {branch:?}");
    }
    let output = command_at(repo_dir)
        .args(["branch", flag, "--", branch])
        .output()
        .with_context(|| format!("{GIT_BRANCH_FAILED}：{branch:?}"))?;
    if !output.status.success() {
        bail!(
            "{GIT_BRANCH_FAILED}：{branch:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

/// 檢查指定 worktree 的變更，包含使用者設定隱藏的未追蹤檔案與子模組變更。
pub fn worktree_has_changes_at(path: &Path, verbose: bool) -> Result<bool> {
    let output = command_at(path)
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ])
        .output()
        .with_context(|| format!("{GIT_STATUS_FAILED}：{path:?}"))?;
    if !output.status.success() {
        bail!(
            "{GIT_STATUS_FAILED}：{path:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let has_changes = !output.stdout.is_empty();
    if verbose {
        eprintln!("[DEBUG] {path:?}：has_changes={has_changes}");
    }
    Ok(has_changes)
}

#[cfg(test)]
mod tests {
    use crate::git::get_repo_common_dir_at;

    #[test]
    fn parser_preserves_special_characters_and_status_reasons() {
        let output = concat!(
            "worktree /repo main \n\0HEAD 0123456789abcdef\0branch refs/heads/main\0\0",
            "worktree /worktrees/\"tab\tnewline\ntrailing \n\0",
            "HEAD abcdef0123456789\0branch refs/heads/feature/topic\0",
            "locked 管理員\n鎖定 \0prunable gitdir file points to non-existent location\0\0",
            "worktree /worktrees/detached\0HEAD abcdef\0detached\0locked\0\0",
            "worktree /bare.git\0bare\0\0",
        );
        let path_prefix = if cfg!(windows) { "C:" } else { "" };
        let output = output.replace("worktree /", &format!("worktree {path_prefix}/"));

        let entries = super::parse_worktrees_z(output.as_bytes()).unwrap();

        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].path, format!("{path_prefix}/repo main \n"));
        assert_eq!(entries[0].branch, "main");
        assert!(entries[0].is_main);
        assert_eq!(
            entries[1].path,
            format!("{path_prefix}/worktrees/\"tab\tnewline\ntrailing \n")
        );
        assert_eq!(entries[1].branch, "feature/topic");
        assert!(!entries[1].is_main);
        assert_eq!(entries[1].locked.as_deref(), Some("管理員\n鎖定 "));
        assert_eq!(
            entries[1].prunable.as_deref(),
            Some("gitdir file points to non-existent location")
        );
        assert!(entries[2].branch.is_empty());
        assert_eq!(entries[2].locked.as_deref(), Some(""));
        assert!(entries[2].prunable.is_none());
        assert!(entries[3].is_bare);
        assert!(entries[3].branch.is_empty());
    }

    #[test]
    fn parser_rejects_invalid_utf8_and_incomplete_records() {
        let malformed: &[&[u8]] = &[
            b"worktree /repo\xff\0HEAD abcdef\0branch refs/heads/main\0\0",
            b"worktree /repo\0HEAD abcdef\0branch refs/heads/main\0",
            b"HEAD abcdef\0branch refs/heads/main\0\0",
            b"worktree \0HEAD abcdef\0branch refs/heads/main\0\0",
            b"worktree /repo\0HEAD abcdef\0\0",
            b"worktree /repo\0branch refs/heads/main\0\0",
            b"worktree /repo\0HEAD abcdef\0branch refs/heads/main\0detached\0\0",
            b"worktree /repo\0HEAD abcdef\0branch refs/heads/main\0branch refs/heads/other\0\0",
        ];

        for output in malformed {
            assert!(super::parse_worktrees_z(output).is_err(), "{output:?}");
        }
        assert!(super::parse_worktrees_z(b"").unwrap().is_empty());
    }

    #[test]
    fn git_operations_keep_two_repositories_with_the_same_branch_separate() {
        let sandbox = crate::test_support::TestSandbox::new();
        let first = sandbox.repo("first");
        let second = sandbox.repo("second");
        let first_worktree = sandbox.worktree(&first, "worktrees/first", "shared-topic");
        let second_worktree = sandbox.worktree(&second, "worktrees/second", "shared-topic");

        let first_common = get_repo_common_dir_at(&first, false).unwrap();
        assert_eq!(
            first_common,
            get_repo_common_dir_at(&first_worktree, false).unwrap()
        );
        assert_ne!(
            first_common,
            get_repo_common_dir_at(&second, false).unwrap()
        );
        assert!(
            super::list_worktrees_at(&first, false)
                .unwrap()
                .iter()
                .any(|worktree| std::path::Path::new(&worktree.path) == first_worktree)
        );
        assert!(
            !super::list_worktrees_at(&first, false)
                .unwrap()
                .iter()
                .any(|worktree| std::path::Path::new(&worktree.path) == second_worktree)
        );

        super::remove_worktree_at(&first, &first_worktree, false, false).unwrap();
        super::delete_branch_at(&first, "shared-topic", false, false).unwrap();

        assert!(!first_worktree.exists());
        assert!(second_worktree.exists());
        assert!(
            !std::process::Command::new("git")
                .args(["show-ref", "--verify", "--quiet", "refs/heads/shared-topic"])
                .current_dir(&first)
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(
            sandbox
                .git(
                    &second,
                    &["show-ref", "--verify", "--quiet", "refs/heads/shared-topic"]
                )
                .status
                .success()
        );
    }

    #[test]
    fn force_removes_dirty_worktrees_but_never_unlocks_them() {
        let sandbox = crate::test_support::TestSandbox::new();
        let repo = sandbox.repo("repo");
        let dirty = sandbox.worktree(&repo, "worktrees/dirty", "dirty-topic");
        let locked = sandbox.worktree(&repo, "worktrees/locked", "locked-topic");
        std::fs::write(dirty.join("untracked.txt"), "保留直到強制刪除").unwrap();
        let output = sandbox.git(
            &repo,
            &[
                "worktree",
                "lock",
                "--reason",
                "測試保護",
                locked.to_str().unwrap(),
            ],
        );
        assert!(output.status.success());

        assert!(super::remove_worktree_at(&repo, &dirty, false, false).is_err());
        assert!(dirty.exists());
        super::remove_worktree_at(&repo, &dirty, true, false).unwrap();
        assert!(!dirty.exists());
        assert!(super::remove_worktree_at(&repo, &locked, true, false).is_err());
        assert!(locked.exists());
        let entries = super::list_worktrees_at(&repo, false).unwrap();
        let entry = entries
            .iter()
            .find(|entry| std::path::Path::new(&entry.path) == locked)
            .unwrap();
        assert_eq!(entry.locked.as_deref(), Some("測試保護"));
    }

    #[test]
    fn branch_cleanup_uses_the_requested_merge_safety() {
        let sandbox = crate::test_support::TestSandbox::new();
        let repo = sandbox.repo("repo");
        let worktree = sandbox.worktree(&repo, "worktrees/unmerged", "unmerged-topic");
        std::fs::write(worktree.join("feature.txt"), "尚未合併").unwrap();
        assert!(
            sandbox
                .git(&worktree, &["add", "feature.txt"])
                .status
                .success()
        );
        assert!(
            sandbox
                .git(&worktree, &["commit", "-m", "feature"])
                .status
                .success()
        );
        super::remove_worktree_at(&repo, &worktree, false, false).unwrap();

        assert!(super::delete_branch_at(&repo, "unmerged-topic", false, false).is_err());
        assert!(
            sandbox
                .git(
                    &repo,
                    &[
                        "show-ref",
                        "--verify",
                        "--quiet",
                        "refs/heads/unmerged-topic"
                    ]
                )
                .status
                .success()
        );
        super::delete_branch_at(&repo, "unmerged-topic", true, false).unwrap();
        assert!(
            !std::process::Command::new("git")
                .args([
                    "show-ref",
                    "--verify",
                    "--quiet",
                    "refs/heads/unmerged-topic"
                ])
                .current_dir(&repo)
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn detects_untracked_files_even_when_user_configuration_hides_them() {
        let sandbox = crate::test_support::TestSandbox::new();
        let repo = sandbox.repo("repo");
        let worktree = sandbox.worktree(&repo, "worktrees/hidden-untracked", "hidden-untracked");
        assert!(
            sandbox
                .git(&repo, &["config", "status.showUntrackedFiles", "no"])
                .status
                .success()
        );
        assert!(!super::worktree_has_changes_at(&worktree, false).unwrap());

        std::fs::write(worktree.join("hidden-untracked.txt"), "不可隱藏的變更").unwrap();

        assert!(super::worktree_has_changes_at(&worktree, false).unwrap());
    }
}
