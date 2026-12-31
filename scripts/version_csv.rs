//! Win32 numeric version conversion shared by `scripts/build.rs`.
//!
//! Keep this logic identical to `versionCsv` in
//! `scripts/check-release-version.mjs`: strip a leading `v`, drop prerelease
//! and build suffixes at the first `-` or `+`, then pad or truncate to four
//! dot-separated numeric fields.

pub fn version_csv(version: &str) -> String {
    let version = version.strip_prefix('v').unwrap_or(version);
    let core = version.split(['-', '+']).next().unwrap_or(version);
    core.split('.')
        .chain(std::iter::repeat("0"))
        .take(4)
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::version_csv;

    #[test]
    fn strips_prerelease_and_build_suffixes() {
        assert_eq!(version_csv("1.2.3-beta.1"), "1,2,3,0");
        assert_eq!(version_csv("4.1.0+build.7"), "4,1,0,0");
        assert_eq!(version_csv("v1.2.3-beta.1"), "1,2,3,0");
    }

    #[test]
    fn pads_and_truncates_to_four_fields() {
        assert_eq!(version_csv("3.7.0"), "3,7,0,0");
        assert_eq!(version_csv("1.2"), "1,2,0,0");
        assert_eq!(version_csv("1.2.3.4.5"), "1,2,3,4");
    }
}
