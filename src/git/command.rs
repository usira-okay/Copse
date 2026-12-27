use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::paths::{canonical_path, strip_unc_prefix_path};

const REPO_ROOT_FAILED: &str = "無法取得 worktree 根目錄，請確認目前位於 Git 儲存庫內";
const SINGLE_LINE_PATH_REQUIRED: &str = "worktree 路徑必須是有效 UTF-8 且不得包含 CR 或 LF";
const COMMON_DIR_FAILED: &str = "無法取得儲存庫共用 Git 目錄";
const CANONICALIZE_COMMON_DIR_FAILED: &str = "無法正規化儲存庫共用 Git 目錄";
const GIT_VERSION_FAILED: &str = "無法取得 Git 版本";
const GIT_VERSION_REQUIRED: &str = "所有操作需要 Git 2.36 以上版本；請升級 Git";
const GIT_PATH_FAILED: &str = "Git 回傳無效路徑";
pub(super) const GIT_UTF8_FAILED: &str = "Git 輸出含無法安全解析的 UTF-8";

const GIT_MIN_VERSION: (u64, u64) = (2, 36);
const GIT_LOCAL_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// 在指定目錄執行 Git，隔離外部儲存庫環境並關閉一般互動輸入。
pub fn command_at(repo_dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(repo_dir)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "");
    // 呼叫端可能由 Git hook 啟動；清除儲存庫區域環境，避免跨 repo 命令誤用來源 repo。
    for name in GIT_LOCAL_ENV {
        command.env_remove(name);
    }
    command
}

/// 確認所有操作共用的 Git 版本與 NUL 分隔 worktree 格式可用。
pub fn require_supported_git(work_dir: &Path, verbose: bool) -> Result<()> {
    let output = command_at(work_dir)
        .arg("--version")
        .output()
        .context(GIT_VERSION_FAILED)?;
    if !output.status.success() {
        bail!(
            "{GIT_VERSION_FAILED}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    check_git_version(&output.stdout)?;
    if verbose {
        eprintln!(
            "[DEBUG] {}",
            String::from_utf8_lossy(&output.stdout).trim_end()
        );
    }
    Ok(())
}

fn check_git_version(output: &[u8]) -> Result<()> {
    let version = std::str::from_utf8(output)
        .context(GIT_UTF8_FAILED)?
        .strip_prefix("git version ")
        .and_then(|text| text.split_whitespace().next())
        .context(GIT_VERSION_FAILED)?;
    let mut components = version.split('.');
    let major = components
        .next()
        .context(GIT_VERSION_FAILED)?
        .parse::<u64>()
        .context(GIT_VERSION_FAILED)?;
    let minor = components
        .next()
        .context(GIT_VERSION_FAILED)?
        .parse::<u64>()
        .context(GIT_VERSION_FAILED)?;
    ensure!((major, minor) >= GIT_MIN_VERSION, GIT_VERSION_REQUIRED);
    Ok(())
}

/// 取得指定目錄所屬 worktree 的正規化根目錄。
pub fn get_repo_root_at(repo_dir: &Path, verbose: bool) -> Result<PathBuf> {
    let output = command_at(repo_dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .context(REPO_ROOT_FAILED)?;
    ensure!(
        output.status.success(),
        "{REPO_ROOT_FAILED}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = canonical_path(&decode_git_path(&output.stdout)?).context(REPO_ROOT_FAILED)?;
    if verbose {
        eprintln!("[DEBUG] worktree 根目錄：{root:?}");
    }
    Ok(root)
}

/// 取得指定儲存庫正規化後的共用 Git 目錄，供跨 worktree 識別儲存庫。
pub fn get_repo_common_dir_at(repo_dir: &Path, verbose: bool) -> Result<PathBuf> {
    let output = command_at(repo_dir)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .with_context(|| format!("{COMMON_DIR_FAILED}：{repo_dir:?}"))?;
    if !output.status.success() {
        bail!(
            "{COMMON_DIR_FAILED}：{repo_dir:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let path = decode_git_path(&output.stdout)?;
    ensure!(path.is_absolute(), GIT_PATH_FAILED);
    let canonical = path
        .canonicalize()
        .with_context(|| format!("{CANONICALIZE_COMMON_DIR_FAILED}：{path:?}"))?;
    ensure!(canonical.to_str().is_some(), GIT_UTF8_FAILED);
    let canonical = strip_unc_prefix_path(canonical);
    if verbose {
        eprintln!("[DEBUG] {repo_dir:?}：git common directory {canonical:?}");
    }
    Ok(canonical)
}

/// 確保 shell 包裝器可將切換路徑安全表示成單行標記。
pub fn ensure_single_line_path(path: &Path) -> Result<()> {
    let path = path.to_str().context(SINGLE_LINE_PATH_REQUIRED)?;
    ensure!(!path.contains(['\r', '\n']), SINGLE_LINE_PATH_REQUIRED);
    Ok(())
}

pub(super) fn decode_git_path(output: &[u8]) -> Result<PathBuf> {
    let path = std::str::from_utf8(output).context(GIT_UTF8_FAILED)?;
    let path = path.strip_suffix('\n').unwrap_or(path);
    ensure!(!path.is_empty() && !path.contains('\0'), GIT_PATH_FAILED);
    Ok(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    #[test]
    fn git_version_requires_236_and_accepts_platform_suffixes() {
        for supported in [
            "git version 2.36.0\n",
            "git version 2.46.0.windows.1\n",
            "git version 2.39.5 (Apple Git-154)\n",
            "git version 3.0.0\n",
        ] {
            super::check_git_version(supported.as_bytes()).unwrap();
        }

        for unsupported in [
            "git version 2.35.9\n",
            "git version 1.99.0\n",
            "git version unknown\n",
            "git version 2\n",
            "unrecognized version output\n",
        ] {
            assert!(super::check_git_version(unsupported.as_bytes()).is_err());
        }
    }

    #[test]
    fn git_path_removes_only_the_command_terminator() {
        assert_eq!(
            super::decode_git_path(b"/repo trailing \n\n").unwrap(),
            std::path::PathBuf::from("/repo trailing \n")
        );
        assert_eq!(
            super::decode_git_path(b"/repo trailing \n").unwrap(),
            std::path::PathBuf::from("/repo trailing ")
        );
        assert!(super::decode_git_path(b"/repo\xff\n").is_err());
        assert!(super::decode_git_path(b"\n").is_err());
    }

    #[test]
    fn git_ignores_foreign_repository_environment() {
        const CHILD_FLAG: &str = "COPSE_BATCH_TEST_FOREIGN_ENV";
        const TARGET_REPO: &str = "COPSE_BATCH_TEST_TARGET_REPO";
        const TARGET_WORKTREE: &str = "COPSE_BATCH_TEST_TARGET_WORKTREE";
        const TEST_NAME: &str = "git::command::tests::git_ignores_foreign_repository_environment";
        const BRANCH: &str = "shared-topic";

        if std::env::var_os(CHILD_FLAG).is_some() {
            let repo = std::path::PathBuf::from(std::env::var_os(TARGET_REPO).unwrap());
            let worktree = std::path::PathBuf::from(std::env::var_os(TARGET_WORKTREE).unwrap());
            let expected_common = crate::paths::canonical_path(&repo.join(".git")).unwrap();
            assert_eq!(
                super::get_repo_common_dir_at(&repo, false).unwrap(),
                expected_common
            );
            let entries = crate::git::list_worktrees_at(&repo, false).unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(
                std::path::Path::new(&entries[0].path)
                    .canonicalize()
                    .unwrap(),
                repo.canonicalize().unwrap()
            );
            assert!(entries.iter().any(|entry| {
                std::path::Path::new(&entry.path).canonicalize().unwrap()
                    == worktree.canonicalize().unwrap()
            }));
            assert!(!crate::git::worktree_has_changes_at(&repo, false).unwrap());
            assert!(crate::git::worktree_has_changes_at(&worktree, false).unwrap());

            crate::git::remove_worktree_at(&repo, &worktree, true, false).unwrap();
            crate::git::delete_branch_at(&repo, BRANCH, true, false).unwrap();
            assert!(!worktree.exists());
            return;
        }

        let sandbox = crate::test_support::TestSandbox::new();
        let foreign_repo = sandbox.repo("foreign");
        let target_repo = sandbox.repo("target");
        let foreign_worktree = sandbox.worktree(&foreign_repo, "worktrees/foreign", BRANCH);
        let target_worktree = sandbox.worktree(&target_repo, "worktrees/target", BRANCH);
        std::fs::write(
            target_worktree.join("untracked.txt"),
            "只允許刪除目標儲存庫",
        )
        .unwrap();

        // 子程序隔離環境污染，避免改動平行測試使用的全域環境。
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(CHILD_FLAG, "1")
            .env(TARGET_REPO, &target_repo)
            .env(TARGET_WORKTREE, &target_worktree)
            .env("GIT_DIR", foreign_repo.join(".git"))
            .env("GIT_COMMON_DIR", foreign_repo.join(".git"))
            .env("GIT_WORK_TREE", &foreign_repo)
            .env("GIT_INDEX_FILE", foreign_repo.join(".git/index"))
            .env("GIT_OBJECT_DIRECTORY", foreign_repo.join(".git/objects"))
            .env(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                foreign_repo.join(".git/objects"),
            )
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.worktree")
            .env("GIT_CONFIG_VALUE_0", &foreign_repo)
            .env("GIT_NAMESPACE", "foreign")
            .current_dir(&foreign_repo)
            .output()
            .unwrap();

        assert!(
            output.status.success(),
            "子程序驗證失敗：{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(foreign_worktree.exists());
        assert!(!target_worktree.exists());
        assert!(
            sandbox
                .git(
                    &foreign_repo,
                    &["show-ref", "--verify", "--quiet", "refs/heads/shared-topic"]
                )
                .status
                .success()
        );
        assert!(
            !std::process::Command::new("git")
                .args(["show-ref", "--verify", "--quiet", "refs/heads/shared-topic"])
                .current_dir(&target_repo)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}
