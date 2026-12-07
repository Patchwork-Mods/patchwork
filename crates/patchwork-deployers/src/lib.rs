//! Deployers that aren't about any game in particular. Games' own deployers
//! live in their extensions' crates (`patchwork-bethesda`, `patchwork-smf`).

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The deployers' own messages, in `locales/<language>/deployers.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/deployers.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod rules;

pub use rules::RulesDeployer;

#[cfg(test)]
mod i18n_tests {
    use patchwork_core::i18n;

    #[test]
    fn messages_are_there() {
        // core's tests check the ids written out in `tr!`; these are picked
        // in code
        assert_eq!(i18n::check(super::MESSAGES), Vec::<String>::new());
        let ids = i18n::ids(super::MESSAGES);
        for id in ["rules-unmatched-all", "rules-unmatched-some"] {
            assert!(ids.iter().any(|i| i == id), "{id}");
        }
    }
}
