use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const INVALID_PATH: &str = "無法正規化路徑";

/// 正規化實體路徑，並在 Windows 統一延伸路徑前綴。
pub fn canonical_path(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map(strip_unc_prefix_path)
        .with_context(|| format!("{INVALID_PATH}：{path:?}"))
}

/// 在 Windows 移除 `canonicalize` 產生的 `\\?\` 延伸路徑前綴；其他平台原樣回傳。
pub fn strip_unc_prefix_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(stripped) = path.to_str().and_then(strip_windows_verbatim) {
        return stripped;
    }
    path
}

#[cfg(any(windows, test))]
fn strip_windows_verbatim(path: &str) -> Option<PathBuf> {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return Some(PathBuf::from(format!(r"\\{unc}")));
    }
    path.strip_prefix(r"\\?\").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::{canonical_path, strip_windows_verbatim};
    use crate::test_support::TestSandbox;
    use std::path::PathBuf;

    #[test]
    fn strips_windows_drive_and_unc_verbatim_prefixes() {
        assert_eq!(
            strip_windows_verbatim(r"\\?\C:\Users\dev\repo"),
            Some(PathBuf::from(r"C:\Users\dev\repo"))
        );
        assert_eq!(
            strip_windows_verbatim(r"\\?\UNC\server\share\repo"),
            Some(PathBuf::from(r"\\server\share\repo"))
        );
        assert_eq!(strip_windows_verbatim(r"C:\Users\dev\repo"), None);
        assert_eq!(strip_windows_verbatim("/home/dev/repo"), None);
    }

    #[cfg(unix)]
    #[test]
    fn canonical_path_resolves_symlinks_to_same_target() {
        let sandbox = TestSandbox::new();
        let real = sandbox.root.join("real");
        let alias = sandbox.root.join("alias");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();

        assert_eq!(
            canonical_path(&real).unwrap(),
            canonical_path(&alias).unwrap()
        );
    }
}
