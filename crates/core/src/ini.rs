//! Shared parsing for sectioned INI files.

/// Iterate over `(section, key, value)` in file order. A key before any
/// section has `None` as its section. Key and value whitespace is trimmed.
/// Section spelling and inner whitespace are preserved for the caller.
///
/// A leading UTF-8 BOM and lines starting with `;` or `#` are skipped.
/// The first `=` separates the key and value.
pub fn ini_entries(text: &str) -> impl Iterator<Item = (Option<&str>, &str, &str)> {
    let mut section = None;
    text.strip_prefix('\u{feff}').unwrap_or(text).lines().filter_map(move |line| {
        let line = line.trim();
        if line.starts_with([';', '#']) {
            return None;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            section = Some(name);
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((section, key.trim(), value.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_preserve_section_spelling_and_assignment_order() {
        let text = "\u{feff} global = 1\r\n[ Main ]\r\n ; hidden=2\r\n # hidden=3\r\n key = a=b\r\n key =\r\n[]\r\nother=4";
        assert_eq!(
            ini_entries(text).collect::<Vec<_>>(),
            [
                (None, "global", "1"),
                (Some(" Main "), "key", "a=b"),
                (Some(" Main "), "key", ""),
                (Some(""), "other", "4"),
            ],
        );
    }
}
