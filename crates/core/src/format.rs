//! SkyUI `{N}` slider format formatting, shared between the scripting
//! MCM host (`crates/scripting/src/mcm.rs`) and the native-UI MCM page
//! (`crates/native-ui/src/mcm.rs`).
//!
//! One definition so the two copies cannot drift apart: the scripting
//! copy's decimal cap (<= 6) and its "format text as-is when there is
//! no placeholder" rule both win. See issue #8060.

/// Format a slider's value through SkyUI's `{N}` format string: `{0}` is
/// the whole value, `{1}` one decimal, `{2}` two, … up to 6 decimals.
/// A format without a placeholder shows the format text as-is (SkyUI's
/// contract). Non-numeric content inside `{…}` is passed through
/// unchanged.
pub fn format_slider_value(format: &str, value: f32) -> String {
    let mut out = String::new();
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        let digits = &rest[open + 1..open + close];
        match digits.parse::<usize>() {
            Ok(decimals) if decimals <= 6 => {
                out.push_str(&rest[..open]);
                out.push_str(&format!("{value:.decimals$}"));
            }
            _ => out.push_str(&rest[..=open + close]),
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_value_has_no_decimals() {
        assert_eq!(format_slider_value("{0} units", 12.4), "12 units");
    }

    #[test]
    fn one_decimal_is_rounded() {
        assert_eq!(format_slider_value("{1}x", 1.25), "1.2x");
    }

    #[test]
    fn two_decimals_are_padded() {
        assert_eq!(format_slider_value("{2}", 3.0), "3.00");
    }

    #[test]
    fn repeated_placeholder_reuses_the_value() {
        assert_eq!(format_slider_value("{0} of {0}", 4.0), "4 of 4");
    }

    #[test]
    fn empty_format_returns_empty() {
        assert_eq!(format_slider_value("", 7.0), "");
    }

    #[test]
    fn no_placeholder_shows_format_text_as_is() {
        assert_eq!(format_slider_value("seconds", 7.0), "seconds");
    }

    #[test]
    fn non_numeric_placeholder_passes_through() {
        assert_eq!(format_slider_value("{x}", 7.0), "{x}");
    }

    #[test]
    fn decimals_above_six_fall_back_to_the_raw_token() {
        // #8060 — the cap prevents `{4000000000}` from asking format! for
        // four billion fractional digits on every dialog draw.
        assert_eq!(format_slider_value("{7}", 3.14159), "{7}");
    }

    #[test]
    fn decimals_at_six_are_allowed() {
        assert_eq!(format_slider_value("{6}", 1.234567), "1.234567");
    }
}
