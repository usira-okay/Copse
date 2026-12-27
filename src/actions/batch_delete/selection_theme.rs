use std::fmt;

use console::{Term, measure_text_width};
use dialoguer::{
    MultiSelect,
    theme::{ColorfulTheme, SimpleTheme, Theme},
};

use crate::menu_item::{MenuItem, colors_enabled};

/// 以項目索引連結勾選狀態與標籤，讓 dialoguer 依實際繪出的換行數清除選單。
pub(super) fn select(prompt: &str, items: &[MenuItem]) -> dialoguer::Result<Option<Vec<usize>>> {
    let term = Term::stderr();
    let colors = colors_enabled();
    let colorful = ColorfulTheme::default();
    let theme = SelectionTheme {
        items,
        term: &term,
        base: if colors { &colorful } else { &SimpleTheme },
        colors,
    };
    // dialoguer 另以原始 item 的位元組數估算換行；短索引不會把色碼或中文重複計入。
    MultiSelect::with_theme(&theme)
        .with_prompt(prompt)
        .items(0..items.len())
        .interact_on_opt(&term)
}

struct SelectionTheme<'a> {
    items: &'a [MenuItem],
    term: &'a Term,
    base: &'a dyn Theme,
    colors: bool,
}

impl SelectionTheme<'_> {
    fn item(&self, key: &str) -> Result<&MenuItem, fmt::Error> {
        let index = key.parse::<usize>().map_err(|_| fmt::Error)?;
        self.items.get(index).ok_or(fmt::Error)
    }
}

impl Theme for SelectionTheme<'_> {
    fn format_multi_select_prompt(&self, f: &mut dyn fmt::Write, prompt: &str) -> fmt::Result {
        self.base.format_multi_select_prompt(f, prompt)
    }

    fn format_multi_select_prompt_item(
        &self,
        f: &mut dyn fmt::Write,
        key: &str,
        checked: bool,
        active: bool,
    ) -> fmt::Result {
        let mut prefix = String::new();
        SimpleTheme.format_multi_select_prompt_item(&mut prefix, "", checked, active)?;
        let width = usize::from(self.term.size().1);
        let row = self
            .item(key)?
            .render(width, measure_text_width(&prefix), self.colors);
        write!(f, "{prefix}{row}")
    }

    fn format_multi_select_prompt_selection(
        &self,
        f: &mut dyn fmt::Write,
        prompt: &str,
        selections: &[&str],
    ) -> fmt::Result {
        let labels = selections
            .iter()
            .map(|key| Ok(self.item(key)?.text()))
            .collect::<Result<Vec<_>, fmt::Error>>()?;
        self.base
            .format_multi_select_prompt_selection(f, prompt, &labels)
    }
}
