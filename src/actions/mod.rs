pub mod batch_delete;
pub mod copy_changes;
pub mod create;
pub mod delete;
pub mod list;
pub mod move_to;

use crate::{
    git::Worktree,
    menu_item::{MenuItem, MenuTone},
};

/// 切換與複製選單都以路徑識別 worktree，並標示其本地分支。
fn worktree_menu_item(worktree: &Worktree) -> MenuItem {
    let branch_tone = if worktree.branch.is_empty() {
        MenuTone::Plain
    } else {
        MenuTone::LocalBranch
    };
    MenuItem::from_parts(&[
        (MenuTone::Plain, &format!("{:?} ", worktree.path)),
        (branch_tone, &format!("[{}]", worktree.branch)),
    ])
}
