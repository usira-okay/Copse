use std::env;
use std::ffi::OsStr;
use std::fmt::Write;
use std::io::{self, IsTerminal};

use console::Style;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const NO_COLOR: &str = "NO_COLOR";
const CLICOLOR: &str = "CLICOLOR";
const DEFAULT_COLUMNS: usize = 80;

/// 選單欄位的用途，決定使用的終端前景色。
#[derive(Clone, Copy)]
pub(crate) enum MenuTone {
    Plain,
    LocalBranch,
    RemoteBranch,
    Tag,
    Delete,
    Force,
}

impl MenuTone {
    fn style(self) -> Style {
        let style = Style::new().for_stderr();
        match self {
            Self::Plain => style,
            Self::LocalBranch => style.green(),
            Self::RemoteBranch => style.cyan(),
            Self::Tag => style.magenta().bright(),
            Self::Delete => style.yellow(),
            Self::Force => style.red(),
        }
    }
}

/// 依選單所在的標準錯誤終端及使用者的色彩設定決定是否上色。
pub(crate) fn colors_enabled() -> bool {
    if !io::stderr().is_terminal()
        || console::is_dumb()
        || env::var_os(CLICOLOR).as_deref() == Some(OsStr::new("0"))
    {
        return false;
    }
    match env::var_os(NO_COLOR) {
        None => console::colors_enabled_stderr(),
        // console 連空的 NO_COLOR 也會停用色彩；選單只將非空值視為停用。
        Some(value) => value.is_empty(),
    }
}

/// 存放可搜尋的完整標籤，並以位元組邊界記錄各顯示欄位。
pub(crate) struct MenuItem {
    text: String,
    ends: Vec<(MenuTone, usize)>,
}

impl MenuItem {
    /// 建立使用終端預設文字色的選項。
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        let ends = vec![(MenuTone::Plain, text.len())];
        Self { text, ends }
    }

    /// 依欄位順序組成一筆選項，供兩種互動選單共用。
    pub(crate) fn from_parts(parts: &[(MenuTone, &str)]) -> Self {
        let mut text = String::new();
        let mut ends = Vec::with_capacity(parts.len());
        for &(tone, part) in parts {
            text.push_str(part);
            ends.push((tone, text.len()));
        }
        Self { text, ends }
    }

    /// 供搜尋、排序及確認回顯使用的原始文字。
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// 扣除首行游標欄寬後排版，每一實體行均可獨立重繪。
    pub(crate) fn render(&self, columns: usize, prefix_width: usize, colors: bool) -> String {
        let columns = if columns == 0 {
            DEFAULT_COLUMNS
        } else {
            columns
        };
        let mut column = if prefix_width > columns {
            (prefix_width - 1) % columns + 1
        } else {
            prefix_width
        };
        let mut rendered = String::with_capacity(self.text.len());
        let mut start = 0;
        for &(tone, end) in &self.ends {
            let chunk = &self.text[start..end];
            let style = tone.style().force_styling(colors);
            let mut line_start = 0;
            for (offset, grapheme) in chunk.grapheme_indices(true) {
                // 終端以字素顯示，inquire 逐字元計寬。兩者都放得下才留在本行。
                let frame_width = grapheme.chars().filter_map(UnicodeWidthChar::width).sum();
                let width = grapheme.width().max(frame_width);
                if column > 0 && width > columns.saturating_sub(column) {
                    append_styled(&mut rendered, &style, &chunk[line_start..offset]);
                    rendered.push('\n');
                    line_start = offset;
                    column = 0;
                }
                column += width;
            }
            append_styled(&mut rendered, &style, &chunk[line_start..]);
            start = end;
        }
        rendered
    }
}

fn append_styled(output: &mut String, style: &Style, text: &str) {
    if !text.is_empty() {
        write!(output, "{}", style.apply_to(text)).expect("寫入字串必定成功");
    }
}

#[cfg(test)]
mod tests {
    use super::{MenuItem, MenuTone};

    #[test]
    fn wrapped_highlight_is_self_contained_on_each_terminal_row() {
        let item = MenuItem::from_parts(&[
            (MenuTone::Plain, "路"),
            (MenuTone::LocalBranch, "[中文]"),
            (MenuTone::Plain, " ok"),
        ]);

        assert_eq!(item.text(), "路[中文] ok");
        assert_eq!(
            item.render(6, 2, true),
            "路\x1b[32m[\x1b[0m\n\x1b[32m中文]\x1b[0m \nok"
        );
        assert_eq!(item.render(6, 2, false), "路[\n中文] \nok");
    }

    #[test]
    fn full_cursor_prefix_puts_the_first_colored_text_on_the_next_row() {
        let item = MenuItem::from_parts(&[(MenuTone::Force, "刪除")]);

        assert_eq!(item.render(4, 4, true), "\n\x1b[31m刪除\x1b[0m");
    }
}
