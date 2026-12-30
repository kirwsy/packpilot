//! Prefer the current prefix, keeping legacy scripts and non-Unicode paths working.
use std::ffi::OsString;

fn lookup<T>(suffix: &str, read: impl Fn(&str) -> Option<T>) -> Option<T> {
    read(&format!("PACKPILOT_{suffix}")).or_else(|| read(&format!("MBL_{suffix}")))
}

pub(crate) fn env_var(suffix: &str) -> Option<String> {
    lookup(suffix, |key| std::env::var(key).ok())
}

pub(crate) fn env_os(suffix: &str) -> Option<OsString> {
    lookup(suffix, |key| std::env::var_os(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packpilot_takes_precedence_and_mbl_remains_a_fallback() {
        // Use an isolated environment so concurrent tests never see these overrides.
        let mut vars = std::collections::HashMap::from([("MBL_VIEW", "legacy")]);
        assert_eq!(lookup("VIEW", |k| vars.get(k).copied()), Some("legacy"));
        vars.insert("PACKPILOT_VIEW", "current");
        assert_eq!(lookup("VIEW", |k| vars.get(k).copied()), Some("current"));
        for suffix in ["MCDIR", "DATA_DIR", "THEME", "HIGH_CONTRAST", "ONBOARDING"] {
            let old = format!("MBL_{suffix}");
            let new = format!("PACKPILOT_{suffix}");
            assert_eq!(lookup(suffix, |k| (k == old).then_some("old")), Some("old"));
            assert_eq!(lookup(suffix, |k| Some(k == new)), Some(true));
        }
        assert_eq!(lookup("THEME", |k| vars.get(k).copied()), None);
    }
}
