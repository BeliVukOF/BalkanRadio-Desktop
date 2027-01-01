//! Strings from l10n/app_*.arb, shared with the Android app. Desktop-only strings live in l10n.json.
use serde_json::{Map, Value};
use windows::core::PWSTR;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

/// Codes in the order Settings shows them.
pub const LANGUAGES: [&str; 9] = ["en", "sr", "bs", "hr", "cnr", "mk", "sq", "bg", "el"];

const DESKTOP: &str = include_str!("../l10n.json");

fn arb(code: &str) -> &'static str {
    match code {
        "sr" => include_str!("../l10n/app_sr.arb"),
        "bs" => include_str!("../l10n/app_bs.arb"),
        "hr" => include_str!("../l10n/app_hr.arb"),
        "cnr" => include_str!("../l10n/app_cnr.arb"),
        "mk" => include_str!("../l10n/app_mk.arb"),
        "sq" => include_str!("../l10n/app_sq.arb"),
        "bg" => include_str!("../l10n/app_bg.arb"),
        "el" => include_str!("../l10n/app_el.arb"),
        _ => include_str!("../l10n/app_en.arb"),
    }
}

fn object(json: &str) -> Map<String, Value> {
    serde_json::from_str(json).unwrap_or_default()
}

pub struct L10n {
    /// English overlaid with the chosen language.
    strings: Map<String, Value>,
}

impl L10n {
    /// "system" resolves through the Windows UI language, falling back to English.
    pub fn new(code: &str) -> Self {
        let code = if code == "system" {
            system_language()
        } else {
            code
        };
        let mut desktop = object(DESKTOP);
        let mut strings = Map::new();
        for lang in ["en", code] {
            strings.extend(object(arb(lang)));
            if let Some(Value::Object(extra)) = desktop.remove(lang) {
                strings.extend(extra);
            }
        }
        Self { strings }
    }
    /// Looks up an ARB key ("titleSettings"); falls back to English, then to the key.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).and_then(Value::as_str).unwrap_or(key)
    }
    /// Same, replacing one `{name}` placeholder.
    pub fn with(&self, key: &str, name: &str, value: &str) -> String {
        self.t(key).replace(&format!("{{{name}}}"), value)
    }
    pub fn region<'a>(&'a self, region: &'a str) -> &'a str {
        self.strings
            .get(&format!("menu{region}"))
            .and_then(Value::as_str)
            .unwrap_or(region)
    }
}

/// The first of the user's Windows display languages that the app has.
fn system_language() -> &'static str {
    let (mut count, mut len) = (0, 0);
    let mut buffer = Vec::new();
    // SAFETY: the first call only asks for the length, the second gets a buffer that long.
    let ok = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_ok() && {
            buffer.resize(len as usize, 0u16);
            let out = Some(PWSTR(buffer.as_mut_ptr()));
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, out, &mut len).is_ok()
        }
    };
    let names = String::from_utf16_lossy(&buffer);
    ok.then(|| names.split('\0').find_map(language_of))
        .flatten()
        .unwrap_or("en")
}

fn language_of(locale: &str) -> Option<&'static str> {
    // Windows has no Montenegrin of its own: it is Serbian with the region ME.
    if locale.starts_with("sr-") && locale.ends_with("-ME") {
        return Some("cnr");
    }
    let code = locale.split('-').next()?;
    LANGUAGES.into_iter().find(|l| *l == code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<&str> {
        let mut found: Vec<_> = text
            .split('{')
            .skip(1)
            .filter_map(|p| Some(p.split_once('}')?.0))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn every_language_is_complete() {
        let desktop: Map<String, Value> = serde_json::from_str(DESKTOP).unwrap();
        assert_eq!(desktop.len(), LANGUAGES.len());
        let sources = |lang: &str| {
            let arb: Map<String, Value> = serde_json::from_str(arb(lang)).unwrap();
            [arb, desktop[lang].as_object().unwrap().clone()]
        };
        for lang in LANGUAGES {
            for (english, translated) in sources("en").iter().zip(sources(lang)) {
                let keys = |m: &Map<String, Value>| {
                    m.keys()
                        .filter(|k| !k.starts_with('@'))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                assert_eq!(keys(english).len(), keys(&translated).len(), "{lang}");
                for key in keys(english) {
                    let text = translated.get(&key).and_then(Value::as_str);
                    let text = text.unwrap_or_else(|| panic!("{lang} lacks {key}"));
                    assert!(!text.trim().is_empty(), "{lang} {key}");
                    let expected = placeholders(english[&key].as_str().unwrap());
                    assert_eq!(placeholders(text), expected, "{lang} {key}");
                }
            }
        }
    }

    #[test]
    fn lookup() {
        let sr = L10n::new("sr");
        assert_eq!(sr.t("titleSettings"), "Podešavanja");
        assert_eq!(sr.t("no such key"), "no such key");
        assert_eq!(sr.region("Greece"), "Grčka");
        assert_eq!(sr.region("Mars"), "Mars");
        assert_eq!(
            L10n::new("en").with("sleepMinutes", "minutes", "15"),
            "15 min"
        );
        assert_eq!(L10n::new("??").t("titleSettings"), "Settings");
    }

    #[test]
    fn windows_locales() {
        assert_eq!(language_of("sr-Latn-RS"), Some("sr"));
        assert_eq!(language_of("sr-Cyrl-ME"), Some("cnr"));
        assert_eq!(language_of("bs-Latn-BA"), Some("bs"));
        assert_eq!(language_of("de-DE"), None);
        assert_eq!(language_of(""), None);
        assert!(LANGUAGES.contains(&system_language()));
    }
}
