//! The numbers of `FontRevision` statements a project compile writes another way.
//!
//! The rule works on each statement as [`crate::lift`] reads it, so it covers the root file and
//! every file it includes, from disk too.

/// The highest whole part a font version holds.
pub const MAX_REVISION: u16 = 32_767;

/// What a compile makes of the `FontRevision` statements of the code. The default leaves them as
/// written: a whole part above [`MAX_REVISION`] is then an error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevisionRule {
    /// Write [`MAX_REVISION`] for a larger whole part, the decimals kept, with a warning.
    pub cap: bool,
    /// Change the version, after `cap`. A version past [`MAX_REVISION`] is not written, with a warning.
    pub bump: Option<VersionBump>,
}

/// A change to a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionBump {
    /// Raise it by this many thousandths.
    By(u32),
    /// Set it to major, minor (thousandths).
    To(u16, u16),
}

impl VersionBump {
    /// The version `major.minor` (minor in thousandths) after the change; the minor part carries
    /// into the major one past 999, and the major one stops at its largest value.
    pub fn apply(self, major: u16, minor: u16) -> (u16, u16) {
        match self {
            Self::To(major, minor) => (major, minor),
            Self::By(step) => {
                let total = u32::from(major).saturating_mul(1000).saturating_add(u32::from(minor)).saturating_add(step);
                match u16::try_from(total / 1000) {
                    Ok(major) => (major, u16::try_from(total % 1000).unwrap_or(0)),
                    Err(_) => (u16::MAX, 999),
                }
            }
        }
    }
}

impl RevisionRule {
    /// What stands for the `number` of a statement, `None` for the number as it is, and the
    /// warnings about it. Anything but digits, a point and digits is left as it is.
    pub(crate) fn rewrite(self, number: &str) -> (Option<String>, Vec<String>) {
        let mut warnings = Vec::new();
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let Some((whole, decimals)) = number.split_once('.').filter(|(whole, decimals)| digits(whole) && digits(decimals)) else {
            return (None, warnings);
        };
        let mut written = None;
        let major = match whole.parse::<u16>() {
            Ok(major) if major <= MAX_REVISION => major,
            _ if self.cap => {
                warnings.push(format!(
                    "the FontRevision {number} is above {MAX_REVISION}, the highest a font holds: {MAX_REVISION} is written for its whole part"
                ));
                written = Some(format!("{MAX_REVISION}.{decimals}"));
                MAX_REVISION
            }
            _ => return (None, warnings),
        };
        if let Some(bump) = self.bump {
            let thousandths = decimals.bytes().chain(std::iter::repeat(b'0')).take(3).fold(0u16, |n, b| n * 10 + u16::from(b.saturating_sub(b'0')));
            let (major, minor) = bump.apply(major, thousandths);
            if major > MAX_REVISION || (major == MAX_REVISION && minor > 0) {
                warnings.push(format!("the version {major}.{minor:03} is above {MAX_REVISION}.000, the highest a font holds: it was left as it is"));
            } else {
                written = Some(format!("{major}.{minor:03}"));
            }
        }
        (written, warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bumped_version_carries_into_the_major_part() {
        assert_eq!(VersionBump::By(5).apply(1, 0), (1, 5));
        assert_eq!(VersionBump::By(5).apply(1, 998), (2, 3));
        assert_eq!(VersionBump::By(5).apply(u16::MAX, 999), (u16::MAX, 999));
        assert_eq!(VersionBump::To(2, 50).apply(1, 0), (2, 50));
    }

    #[test]
    fn a_number_is_capped_then_bumped() {
        let rule = |cap, bump| RevisionRule { cap, bump };
        let by = Some(VersionBump::By(31));
        for (rule, number, want, warnings) in [
            (rule(false, None), "40000.250", None, 0),
            (rule(true, None), "32767.250", None, 0),
            (rule(true, None), "32768.2505", Some("32767.2505"), 1),
            (rule(true, None), "99999999999999999999999.0", Some("32767.0"), 1),
            (rule(true, by), "1.02", Some("1.051"), 0),
            (rule(true, by), "1.0209", Some("1.051"), 0),
            (rule(true, by), "1.5", Some("1.531"), 0),
            // The decimals of a capped number stay when the bump cannot be written.
            (rule(true, by), "40000.250", Some("32767.250"), 2),
            (rule(true, Some(VersionBump::To(3, 400))), "40000.250", Some("3.400"), 1),
            (rule(true, Some(VersionBump::To(40_000, 0))), "1.02", None, 1),
            (rule(true, by), "1", None, 0),
            (rule(true, by), "-1.5", None, 0),
            (rule(true, by), "1.2.3", None, 0),
            (rule(true, by), ".5", None, 0),
            (rule(true, by), "é.5", None, 0),
        ] {
            let (written, found) = rule.rewrite(number);
            assert_eq!((written.as_deref(), found.len()), (want, warnings), "{rule:?} {number}: {found:?}");
        }
    }
}
