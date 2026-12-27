use std::path::PathBuf;

use crate::git::Worktree;

/// 以共用 Git 目錄識別儲存庫，並保留不會被批次刪除的主工作樹根目錄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub common_dir: PathBuf,
    pub root: PathBuf,
}

/// 將刪除目標與其儲存庫及經確認的實際路徑綁定。
#[derive(Debug, Clone)]
pub struct DeleteTarget {
    pub repository: Repository,
    pub worktree: Worktree,
    pub path: PathBuf,
}

/// 保存最終確認時的狀態，防止強制模式刪除確認後才出現的變更。
#[derive(Debug)]
pub struct PreparedTarget {
    pub target: DeleteTarget,
    /// `Ok(true)` 表示確認當時有未提交變更；錯誤項目禁止刪除。
    pub status: Result<bool, String>,
}

/// 區分刪除完成、保護性跳過及已無法回復的部分完成。
#[derive(Debug)]
pub enum Outcome {
    Removed,
    Skipped(String),
    RemoveFailed(String),
    BranchFailed(String),
}

/// 保留每個選取目標的結果，供摘要與退出狀態使用。
#[derive(Debug)]
pub struct ItemResult {
    pub target: DeleteTarget,
    pub outcome: Outcome,
}
