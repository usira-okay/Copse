use crate::{
    actions,
    fuzzy_select::fuzzy_select,
    git,
    menu_item::{MenuItem, MenuTone},
};
use anyhow::Result;
use std::path::{Path, PathBuf};

const ACTIONS: [(&str, &str, MenuTone); 5] = [
    ("📂  ", "create", MenuTone::Plain),
    ("❌  ", "delete", MenuTone::Delete),
    ("📍  ", "move-to", MenuTone::Plain),
    ("📋  ", "copy-changes", MenuTone::Plain),
    ("❌  ", "batch-delete", MenuTone::Delete),
];
const ACTION_PROMPT: &str = "選擇操作";
const CANCELLED: &str = "已取消操作。";

/// 保留沒有子命令時的互動選單與取消行為。
pub fn run(
    directory: &Path,
    verbose: bool,
    absolute_path: bool,
    protected_dirs: &[PathBuf],
) -> Result<()> {
    git::get_repo_root_at(directory, verbose)?;
    let items = ACTIONS.map(|(icon, command, tone)| {
        MenuItem::from_parts(&[(MenuTone::Plain, icon), (tone, command)])
    });
    let selection = fuzzy_select(ACTION_PROMPT, &items)?;
    match selection {
        Some(0) => actions::create::run(directory, verbose, absolute_path),
        Some(1) => actions::delete::run(directory, verbose, protected_dirs),
        Some(2) => actions::move_to::run(directory, verbose),
        Some(3) => actions::copy_changes::run(directory, verbose),
        Some(4) => actions::batch_delete::run(directory, verbose, protected_dirs),
        None => {
            println!("{CANCELLED}");
            Ok(())
        }
        _ => unreachable!(),
    }
}
