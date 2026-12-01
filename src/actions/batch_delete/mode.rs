use crate::menu_item::MenuTone::{self, Delete, Force, Plain};

/// 整批共用的 worktree 與本地分支刪除策略。
#[derive(Debug, Clone, Copy)]
pub struct DeleteMode {
    pub force: bool,
    pub delete_branch: bool,
}

/// 與選單順序一致，預設保留分支且不強制刪除。
pub const MODES: [DeleteMode; 4] = [
    DeleteMode {
        force: false,
        delete_branch: false,
    },
    DeleteMode {
        force: true,
        delete_branch: false,
    },
    DeleteMode {
        force: false,
        delete_branch: true,
    },
    DeleteMode {
        force: true,
        delete_branch: true,
    },
];

const DELETE: (MenuTone, &str) = (Delete, "刪除");
const FORCE_DELETE: (MenuTone, &str) = (Force, "強制刪除");
const KEEP_BRANCH: (MenuTone, &str) = (Plain, " worktree，保留本地分支");
const REMOVE_BRANCH: (MenuTone, &str) = (Plain, " worktree 與本地分支");

/// 對應各模式的畫面文字，僅標示刪除動作與未合併分支的風險。
pub(super) const MODE_LABELS: [&[(MenuTone, &str)]; MODES.len()] = [
    &[(Plain, "❌  "), DELETE, KEEP_BRANCH],
    &[(Plain, "⚡  "), FORCE_DELETE, KEEP_BRANCH],
    &[(Plain, "❌🌿 "), DELETE, REMOVE_BRANCH],
    &[
        (Plain, "⚡🌿 "),
        FORCE_DELETE,
        REMOVE_BRANCH,
        (Plain, "（"),
        (Force, "包含未合併分支"),
        (Plain, "）"),
    ],
];
