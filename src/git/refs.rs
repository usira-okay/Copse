use anyhow::{Context, Result, bail, ensure};
use std::path::Path;

use super::command::{GIT_UTF8_FAILED, command_at, ensure_single_line_path};

const CREATE_REF_INVALID: &str = "來源必須是本地分支、遠端追蹤分支、標籤、HEAD 或唯一的 commit SHA";
const CREATE_REF_MISSING: &str = "找不到來源 ref 或來源不是 commit";
const CREATE_REF_AMBIGUOUS: &str =
    "來源名稱有歧義，請指定完整 refs/heads/、refs/remotes/ 或 refs/tags/ 名稱";
const CREATE_REF_LIST_FAILED: &str = "無法列出本地儲存庫的 refs";
const CREATE_BRANCH_INVALID: &str = "新分支名稱無效";
const CREATE_BRANCH_EXISTS: &str = "本地同名分支已存在，無法建立新分支";
const CREATE_BRANCH_CHECK_FAILED: &str = "無法確認本地分支狀態";
const CREATE_WORKTREE_FAILED: &str = "無法建立 worktree";
const CREATE_PATH_EXISTS: &str = "建立 worktree 的目標路徑已存在";
const CREATE_PATH_CHECK_FAILED: &str = "無法確認建立 worktree 的實體路徑";
const HEADS_PREFIX: &str = "refs/heads/";
const REMOTES_PREFIX: &str = "refs/remotes/";
const TAGS_PREFIX: &str = "refs/tags/";

/// 已解析的建立來源，將 ref 選擇與 Git 寫入分開以供互動及參數模式共用。
#[derive(Debug, Clone)]
pub struct WorktreeSource {
    /// 完整 ref；直接輸入 commit 時為已驗證的物件識別碼。
    pub reference: String,
    /// 來源指向的 commit，供 detached HEAD 與明確的新分支使用。
    pub commit: String,
    /// 沿用既有目錄配置的來源名稱，遠端分支已移除遠端前綴。
    pub directory_name: String,
    /// 要附著的本地分支；遠端來源為待建立的本地分支名稱。
    pub local_branch: Option<String>,
    /// 是否需要建立本地分支並追蹤遠端來源。
    pub track_remote: bool,
}

/// 可供使用者選為建立來源的本機 Git 分支或標籤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRef {
    pub name: String,
    pub ref_type: GitRefType,
}

/// 建立來源在本地儲存庫中的種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitRefType {
    LocalBranch,
    RemoteBranch,
    LocalTag,
}

impl GitRefType {
    /// 決定建立來源在互動選單中的顯示順序。
    pub fn sort_order(self) -> u8 {
        match self {
            GitRefType::LocalBranch => 0,
            GitRefType::RemoteBranch => 1,
            GitRefType::LocalTag => 2,
        }
    }

    /// 提供選單與除錯輸出共用的來源類型名稱。
    pub fn label(self) -> &'static str {
        match self {
            GitRefType::LocalBranch => "Local Branch",
            GitRefType::RemoteBranch => "Remote Branch",
            GitRefType::LocalTag => "Local Tag",
        }
    }
}

/// 依本地分支、遠端追蹤分支、本地標籤排序互動清單；僅查詢本機既有 refs，不連線遠端。
pub fn get_all_refs_at(repo_dir: &Path, verbose: bool) -> Result<Vec<GitRef>> {
    let output = command_at(repo_dir)
        .args([
            "for-each-ref",
            "--format=%(refname)%00%(symref)",
            "--",
            HEADS_PREFIX,
            REMOTES_PREFIX,
            TAGS_PREFIX,
        ])
        .output()
        .context(CREATE_REF_LIST_FAILED)?;
    ensure!(
        output.status.success(),
        "{CREATE_REF_LIST_FAILED}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = std::str::from_utf8(&output.stdout).context(GIT_UTF8_FAILED)?;
    let mut refs = Vec::new();
    for line in stdout.lines() {
        let (reference, symbolic_target) = line.split_once('\0').context(CREATE_REF_LIST_FAILED)?;
        if !symbolic_target.is_empty() {
            continue;
        }
        if let Some(name) = reference.strip_prefix(HEADS_PREFIX) {
            if !name.is_empty() {
                refs.push(GitRef {
                    name: name.to_string(),
                    ref_type: GitRefType::LocalBranch,
                });
            }
        } else if let Some(name) = reference.strip_prefix(REMOTES_PREFIX) {
            if local_branch_name_for_ref(name, GitRefType::RemoteBranch).is_some() {
                refs.push(GitRef {
                    name: name.to_string(),
                    ref_type: GitRefType::RemoteBranch,
                });
            }
        } else if let Some(name) = reference.strip_prefix(TAGS_PREFIX)
            && !name.is_empty()
        {
            refs.push(GitRef {
                name: name.to_string(),
                ref_type: GitRefType::LocalTag,
            });
        }
    }

    refs.sort_by(|a, b| {
        a.ref_type
            .sort_order()
            .cmp(&b.ref_type.sort_order())
            .then_with(|| a.name.cmp(&b.name))
    });

    if verbose {
        eprintln!("[DEBUG] 找到 {} 個 refs：", refs.len());
        for r in &refs {
            eprintln!("  {} ({})", r.name, r.ref_type.label());
        }
    }

    Ok(refs)
}

/// 從遠端追蹤分支名稱移除遠端前綴，保留分支本身的子路徑。
pub fn local_branch_name_for_ref(ref_name: &str, ref_type: GitRefType) -> Option<String> {
    match ref_type {
        GitRefType::RemoteBranch => {
            let name = ref_name.trim();
            if name.is_empty() || name == "HEAD" {
                return None;
            }

            let local_name: String = name.split('/').skip(1).collect::<Vec<_>>().join("/");

            if local_name.is_empty() || local_name == name {
                None
            } else {
                Some(local_name)
            }
        }
        _ => None,
    }
}

/// 僅解析已存在於本地的 ref 或 commit，不接受 revision expression，也不執行 fetch。
pub fn resolve_worktree_source_at(repo_dir: &Path, reference: &str) -> Result<WorktreeSource> {
    ensure!(
        !reference.is_empty()
            && !reference.starts_with('-')
            && !reference.contains(['\0', '\r', '\n']),
        CREATE_REF_INVALID
    );
    if reference == "HEAD" {
        return detached_source(repo_dir, reference, reference);
    }

    let output = command_at(repo_dir)
        .args([
            "for-each-ref",
            "--format=%(refname)",
            "--",
            HEADS_PREFIX,
            REMOTES_PREFIX,
            TAGS_PREFIX,
        ])
        .output()
        .context(CREATE_REF_LIST_FAILED)?;
    ensure!(
        output.status.success(),
        "{CREATE_REF_LIST_FAILED}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let refs = std::str::from_utf8(&output.stdout).context(GIT_UTF8_FAILED)?;
    let matches: Vec<&str> = refs
        .lines()
        .filter(|name| {
            *name == reference
                || (!reference.starts_with("refs/")
                    && [HEADS_PREFIX, REMOTES_PREFIX, TAGS_PREFIX]
                        .iter()
                        .any(|prefix| name.strip_prefix(*prefix) == Some(reference)))
        })
        .collect();
    ensure!(matches.len() <= 1, "{CREATE_REF_AMBIGUOUS}：{reference:?}");
    let Some(full_ref) = matches.first().copied() else {
        ensure!(
            reference.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{CREATE_REF_MISSING}：{reference:?}"
        );
        return detached_source(repo_dir, reference, reference);
    };
    let commit = resolve_commit_at(repo_dir, full_ref)?;
    if let Some(branch) = full_ref.strip_prefix(HEADS_PREFIX) {
        return Ok(WorktreeSource {
            reference: full_ref.to_string(),
            commit,
            directory_name: branch.to_string(),
            local_branch: Some(branch.to_string()),
            track_remote: false,
        });
    }
    if let Some(remote_branch) = full_ref.strip_prefix(REMOTES_PREFIX) {
        let branch = local_branch_name_for_ref(remote_branch, GitRefType::RemoteBranch)
            .context(CREATE_REF_INVALID)?;
        validate_branch_name_at(repo_dir, &branch)?;
        return Ok(WorktreeSource {
            reference: full_ref.to_string(),
            commit,
            directory_name: branch.clone(),
            local_branch: Some(branch),
            track_remote: true,
        });
    }
    Ok(WorktreeSource {
        reference: full_ref.to_string(),
        commit,
        directory_name: full_ref
            .strip_prefix(TAGS_PREFIX)
            .context(CREATE_REF_INVALID)?
            .to_string(),
        local_branch: None,
        track_remote: false,
    })
}

fn detached_source(
    repo_dir: &Path,
    reference: &str,
    directory_name: &str,
) -> Result<WorktreeSource> {
    let commit = resolve_commit_at(repo_dir, reference)?;
    Ok(WorktreeSource {
        reference: commit.clone(),
        commit,
        directory_name: directory_name.to_string(),
        local_branch: None,
        track_remote: false,
    })
}

fn resolve_commit_at(repo_dir: &Path, reference: &str) -> Result<String> {
    let output = command_at(repo_dir)
        .args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])
        .output()
        .context(CREATE_REF_MISSING)?;
    ensure!(
        output.status.success(),
        "{CREATE_REF_MISSING}：{reference:?}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let commit = std::str::from_utf8(&output.stdout)
        .context(GIT_UTF8_FAILED)?
        .trim_end_matches('\n');
    ensure!(
        !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        CREATE_REF_MISSING
    );
    Ok(commit.to_string())
}

fn validate_branch_name_at(repo_dir: &Path, branch: &str) -> Result<()> {
    ensure!(
        !branch.is_empty() && !branch.starts_with('-') && !branch.contains('\0'),
        CREATE_BRANCH_INVALID
    );
    let output = command_at(repo_dir)
        .args(["check-ref-format", &format!("{HEADS_PREFIX}{branch}")])
        .output()
        .context(CREATE_BRANCH_INVALID)?;
    ensure!(
        output.status.success(),
        "{CREATE_BRANCH_INVALID}：{branch:?}"
    );
    Ok(())
}

fn ensure_new_branch_at(repo_dir: &Path, branch: &str) -> Result<()> {
    validate_branch_name_at(repo_dir, branch)?;
    let output = command_at(repo_dir)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            "--",
            &format!("{HEADS_PREFIX}{branch}"),
        ])
        .output()
        .context(CREATE_BRANCH_CHECK_FAILED)?;
    match output.status.code() {
        Some(1) => Ok(()),
        Some(0) => bail!("{CREATE_BRANCH_EXISTS}：{branch:?}"),
        _ => bail!(
            "{CREATE_BRANCH_CHECK_FAILED}：{branch:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        ),
    }
}

/// 從已解析來源建立 worktree，明確控制分支附著、追蹤與 detached HEAD。
pub fn create_worktree_at(
    repo_dir: &Path,
    path: &Path,
    source: &WorktreeSource,
    new_branch: Option<&str>,
    verbose: bool,
) -> Result<()> {
    ensure_single_line_path(path)?;
    ensure!(
        !path.try_exists().context(CREATE_PATH_EXISTS)? && !path.is_symlink(),
        "{CREATE_PATH_EXISTS}：{path:?}"
    );
    // 既存祖先可能透過符號連結指向含換行的路徑，必須在建立分支或目錄前確認。
    let mut ancestor = path.parent().context(CREATE_PATH_CHECK_FAILED)?;
    while !ancestor.try_exists().context(CREATE_PATH_CHECK_FAILED)? {
        ancestor = ancestor.parent().context(CREATE_PATH_CHECK_FAILED)?;
    }
    ensure_single_line_path(&ancestor.canonicalize().context(CREATE_PATH_CHECK_FAILED)?)?;
    let mut command = command_at(repo_dir);
    command.args(["worktree", "add"]);
    let reference = if let Some(branch) = new_branch {
        ensure_new_branch_at(repo_dir, branch)?;
        command.args(["--no-track", "-b", branch]);
        &source.commit
    } else if source.track_remote {
        let branch = source.local_branch.as_deref().context(CREATE_REF_INVALID)?;
        ensure_new_branch_at(repo_dir, branch)?;
        command.args(["--track", "-b", branch]);
        &source.reference
    } else if let Some(branch) = &source.local_branch {
        branch
    } else {
        command.arg("--detach");
        &source.commit
    };
    let output = command
        .arg("--")
        .arg(path)
        .arg(reference)
        .output()
        .with_context(|| format!("{CREATE_WORKTREE_FAILED}：{path:?}"))?;
    ensure!(
        output.status.success(),
        "{CREATE_WORKTREE_FAILED}：{path:?}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if verbose {
        eprintln!("[DEBUG] 已建立 worktree：{path:?}，來源：{reference:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        GitRef, GitRefType, create_worktree_at, get_all_refs_at, local_branch_name_for_ref,
        resolve_worktree_source_at,
    };

    #[test]
    fn strips_remote_prefix_when_resolving_remote_branch_name() {
        let branch =
            local_branch_name_for_ref("origin/feature/mask-code", GitRefType::RemoteBranch);

        assert_eq!(branch, Some("feature/mask-code".to_string()));
    }

    #[test]
    fn create_worktree_from_remote_branch_checks_out_named_branch() {
        let sandbox = crate::test_support::TestSandbox::new();
        let repo = sandbox.repo("repo");
        let worktree_path = sandbox.root.join("feature-worktree");
        sandbox.git(&repo, &["remote", "add", "origin", repo.to_str().unwrap()]);
        sandbox.git(
            &repo,
            &[
                "update-ref",
                "refs/remotes/origin/feature/mask-code",
                "HEAD",
            ],
        );
        let source = resolve_worktree_source_at(&repo, "origin/feature/mask-code").unwrap();
        create_worktree_at(&repo, &worktree_path, &source, None, false).unwrap();

        let output = sandbox.git(&worktree_path, &["branch", "--show-current"]);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "feature/mask-code"
        );
        let upstream = sandbox.git(
            &worktree_path,
            &["rev-parse", "--symbolic-full-name", "@{upstream}"],
        );
        assert_eq!(
            String::from_utf8(upstream.stdout).unwrap().trim(),
            "refs/remotes/origin/feature/mask-code"
        );
    }

    #[test]
    fn lists_only_resolvable_local_refs_without_querying_unfetched_remote_tags() {
        let sandbox = crate::test_support::TestSandbox::new();
        let repo = sandbox.repo("repo");
        let remote = sandbox.repo("remote");
        sandbox.git(&remote, &["tag", "unfetched-remote-tag"]);
        sandbox.git(
            &repo,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        sandbox.git(&repo, &["branch", "feature/local"]);
        sandbox.git(&repo, &["tag", "v1.0.0"]);
        sandbox.git(&repo, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
        sandbox.git(
            &repo,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/topic",
            ],
        );

        let refs = get_all_refs_at(&repo, false).unwrap();

        assert_eq!(
            refs,
            vec![
                GitRef {
                    name: "feature/local".to_string(),
                    ref_type: GitRefType::LocalBranch,
                },
                GitRef {
                    name: "main".to_string(),
                    ref_type: GitRefType::LocalBranch,
                },
                GitRef {
                    name: "origin/topic".to_string(),
                    ref_type: GitRefType::RemoteBranch,
                },
                GitRef {
                    name: "v1.0.0".to_string(),
                    ref_type: GitRefType::LocalTag,
                },
            ]
        );
        for item in &refs {
            let full_ref = match item.ref_type {
                GitRefType::LocalBranch => format!("refs/heads/{}", item.name),
                GitRefType::RemoteBranch => format!("refs/remotes/{}", item.name),
                GitRefType::LocalTag => format!("refs/tags/{}", item.name),
            };
            assert!(resolve_worktree_source_at(&repo, &full_ref).is_ok());
        }
        assert!(get_all_refs_at(&sandbox.root, false).is_err());
    }
}
