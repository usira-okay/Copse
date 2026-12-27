use crate::{git, paths::canonical_path};
use anyhow::Result;
use serde::Serialize;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HEADING: &str = "路徑 | 分支 | 主 worktree | 目前位置 | bare | locked | prunable";
const DETACHED: &str = "detached HEAD";

/// 列表的穩定 JSON 契約；空分支代表 detached HEAD 或 bare 登錄。
#[derive(Serialize)]
struct ListEntry {
    path: String,
    branch: Option<String>,
    is_main: bool,
    is_current: bool,
    is_bare: bool,
    locked: Option<String>,
    prunable: Option<String>,
}

/// 查詢 worktree 登錄，不查詢 dirty 狀態或變更 Git metadata。
pub fn run(directory: &Path, json: bool, verbose: bool) -> Result<()> {
    let entries = git::list_worktrees_at(directory, verbose)?;
    // 先嘗試正規化既有登錄路徑，再取最深根目錄，兼顧符號連結與巢狀 worktree。
    let current = entries
        .iter()
        .filter(|entry| !entry.is_bare)
        .filter_map(|entry| {
            let root = canonical_path(Path::new(&entry.path))
                .unwrap_or_else(|_| PathBuf::from(&entry.path));
            directory
                .starts_with(&root)
                .then(|| (root.components().count(), entry.path.as_str()))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, path)| path.to_owned());
    let entries: Vec<_> = entries
        .into_iter()
        .map(|entry| ListEntry {
            is_current: current.as_deref() == Some(entry.path.as_str()),
            path: entry.path,
            branch: if entry.branch.is_empty() {
                None
            } else {
                Some(entry.branch)
            },
            is_main: entry.is_main,
            is_bare: entry.is_bare,
            locked: entry.locked,
            prunable: entry.prunable,
        })
        .collect();
    let mut stdout = io::stdout().lock();
    if json {
        serde_json::to_writer(&mut stdout, &entries)?;
        writeln!(stdout)?;
    } else {
        writeln!(stdout, "{HEADING}")?;
        for entry in entries {
            writeln!(
                stdout,
                "{:?} | {:?} | {} | {} | {} | {:?} | {:?}",
                entry.path,
                entry.branch.as_deref().unwrap_or(DETACHED),
                entry.is_main,
                entry.is_current,
                entry.is_bare,
                entry.locked,
                entry.prunable
            )?;
        }
    }
    Ok(())
}
