//! The language of the Steam client. Retail takes the language of its menu texts and fonts from
//! `HKCU\Software\Valve\Steam\Language`, or English without it (`vgui2.dll:0x100058a0`,
//! `0x1000b160`, `0x1000fa60`).

use cs_cvar::{CVarFlags, CVarRegistry};

/// Make Steam's language the default of `cl_language`. A value that the user sets still wins; it
/// is not archived, because `config.cfg` would then keep the old language after a change in Steam.
pub fn use_as_default(cvars: &mut CVarRegistry) {
    let language = read().unwrap_or_else(|| "english".to_string());
    register(cvars, &language);
}

fn register(cvars: &mut CVarRegistry, language: &str) {
    cvars.register(
        "cl_language",
        &language.trim().to_ascii_lowercase(),
        CVarFlags::NONE,
        "Client localization language (english, russian, german, ...); Steam's by default",
    );
}

#[cfg(windows)]
fn read() -> Option<String> {
    use winsafe::{HKEY, RegistryValue, co};
    let value = HKEY::CURRENT_USER
        .RegGetValue(
            Some("Software\\Valve\\Steam"),
            Some("Language"),
            co::RRF::RT_REG_SZ,
        )
        .ok()?;
    match value {
        // The name becomes part of file names.
        RegistryValue::Sz(name) => Some(name)
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        _ => None,
    }
}

#[cfg(not(windows))]
fn read() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_set_by_the_user_wins_over_steam() {
        let mut cvars = CVarRegistry::new_with_defaults();
        register(&mut cvars, "Russian");
        assert_eq!(cvars.get_str("cl_language"), "russian");
        let _ = cvars.execute_script("cl_language \"german\"\n");
        assert_eq!(cvars.get_str("cl_language"), "german");
    }

    /// Not every text is translated: a language can lack `cstrike_<language>.txt`.
    #[test]
    fn missing_translations_stay_english() {
        let config = cs_vfs::VfsConfig {
            language: Some("russian".to_string()),
            ..Default::default()
        };
        let Ok(vfs) = cs_vfs::Vfs::discover(None, config) else {
            assert_ne!(std::env::var("CS16_REQUIRE_RETAIL").as_deref(), Ok("1"));
            return;
        };
        let texts = cs_assets::scheme::LocalizationTable::load_language(&vfs, "russian");
        if vfs.exists("resource/valve_russian.txt") {
            assert_eq!(texts.resolve("#PlayerScore"), "Счет");
        }
        if !vfs.exists("resource/cstrike_russian.txt") {
            assert_eq!(texts.resolve("#Cstrike_ScoreBoard_Ter"), "Terrorists");
        }
    }
}
