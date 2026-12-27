use std::io::{self, IsTerminal};

use anyhow::{Result, ensure};
use console::Term;
use dialoguer::{
    Confirm, Input,
    theme::{ColorfulTheme, SimpleTheme, Theme},
};

use crate::menu_item::colors_enabled;

const TERMINAL_REQUIRED: &str =
    "互動提示需要互動式終端，請將標準錯誤連接至終端或使用完整命令參數。";

fn ensure_terminal() -> Result<Term> {
    ensure!(io::stderr().is_terminal(), TERMINAL_REQUIRED);
    Ok(Term::stderr())
}

/// 在標準錯誤顯示支援 Esc 取消與 NO_COLOR 設定的確認提示。
pub(crate) fn confirm(prompt: &str, default: bool) -> Result<Option<bool>> {
    let term = ensure_terminal()?;
    let colorful = ColorfulTheme::default();
    let theme: &dyn Theme = if colors_enabled() {
        &colorful
    } else {
        &SimpleTheme
    };
    Ok(Confirm::with_theme(theme)
        .with_prompt(prompt)
        .default(default)
        .interact_on_opt(&term)?)
}

/// 在標準錯誤顯示遵守 NO_COLOR 設定的單行文字輸入提示。
pub(crate) fn input_text(
    prompt: &str,
    initial_text: Option<&str>,
    allow_empty: bool,
) -> Result<String> {
    let term = ensure_terminal()?;
    let colorful = ColorfulTheme::default();
    let theme: &dyn Theme = if colors_enabled() {
        &colorful
    } else {
        &SimpleTheme
    };
    let mut input = Input::with_theme(theme)
        .with_prompt(prompt)
        .allow_empty(allow_empty);
    if let Some(text) = initial_text {
        input = input.with_initial_text(text);
    }
    Ok(input.interact_text_on(&term)?)
}
