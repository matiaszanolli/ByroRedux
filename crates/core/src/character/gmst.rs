//! Validation policies for authored numeric character settings.

/// Read an authored value, allowing signed coefficients and offsets.
pub(crate) fn finite_or(
    gmst: &impl Fn(&str) -> Option<f32>,
    name: &str,
    default: f32,
) -> f32 {
    gmst(name).filter(|value| value.is_finite()).unwrap_or(default)
}

/// Read an authored finite, non-negative value before conversion to another type.
pub(super) fn non_negative(gmst: &impl Fn(&str) -> Option<f32>, name: &str) -> Option<f32> {
    gmst(name).filter(|value| value.is_finite() && *value >= 0.0)
}

/// Read an authored rate or magnitude that permits zero.
pub(super) fn non_negative_or(
    gmst: &impl Fn(&str) -> Option<f32>,
    name: &str,
    default: f32,
) -> f32 {
    non_negative(gmst, name).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_value_policies_preserve_signed_values_only_when_allowed() {
        for value in [None, Some(f32::NAN), Some(f32::INFINITY), Some(f32::NEG_INFINITY)] {
            assert_eq!(finite_or(&|_| value, "base", 3.0), 3.0);
            assert_eq!(non_negative_or(&|_| value, "rate", 3.0), 3.0);
        }
        assert_eq!(finite_or(&|_| Some(-2.0), "offset", 3.0), -2.0);
        assert_eq!(non_negative_or(&|_| Some(-2.0), "rate", 3.0), 3.0);
        assert_eq!(non_negative_or(&|_| Some(0.0), "rate", 3.0), 0.0);
    }
}
