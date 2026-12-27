mod actions;
mod app;
mod cli;
mod fuzzy_select;
mod git;
mod interactive;
mod menu_item;
mod paths;
mod prompt;
mod worktree_selection;

#[cfg(test)]
mod test_support;

use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    app::run(cli::Cli::parse())
}
