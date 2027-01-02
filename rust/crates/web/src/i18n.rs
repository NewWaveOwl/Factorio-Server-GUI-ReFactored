//! Only translate interface strings. Keep user content and protocol identifiers intact.
use leptos::prelude::*;
use std::{collections::HashMap, sync::LazyLock};

const STORAGE: &str = "refactored.language";
pub const LANGUAGES: [(&str, &str); 3] = [("en", "English"), ("ru", "Русский"), ("zh", "简体中文")];

#[derive(Clone, Copy)]
struct Locale(RwSignal<String>);

type Dictionary = HashMap<&'static str, [&'static str; 2]>;
static WORDS: LazyLock<Dictionary> =
    LazyLock::new(|| parse(include_str!("../locales/dashboard.tsv")));
static GAME: LazyLock<Dictionary> = LazyLock::new(|| parse(include_str!("../locales/game.tsv")));

fn parse(catalog: &'static str) -> Dictionary {
    let mut words = HashMap::new();
    for line in catalog.lines() {
        let mut columns = line.split('\t');
        let [Some(en), Some(ru), Some(zh), None] = std::array::from_fn(|_| columns.next()) else {
            panic!("Invalid dashboard translation: {line}");
        };
        assert!(!en.is_empty() && !ru.is_empty() && !zh.is_empty());
        assert!(
            words.insert(en, [ru, zh]).is_none(),
            "Duplicate translation: {en}"
        );
    }
    words
}

// Discovery, previews and save operations always use the original IDs.
pub fn game_label(id: &str) -> Option<&'static str> {
    let i = language()?;
    let mut key = id.replace(['-', '_'], " ");
    key.get_mut(0..1)?.make_ascii_uppercase();
    GAME.get(key.as_str()).map(|row| row[i])
}

pub fn builtin(code: &str) -> bool {
    LANGUAGES.iter().any(|(key, _)| *key == code)
}

pub fn preferred() -> String {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|s| s.get_item(STORAGE).ok().flatten())
        .filter(|code| builtin(code))
        .unwrap_or_else(|| "en".into())
}

pub fn install(language: RwSignal<String>) {
    provide_context(Locale(language));
    Effect::new(move |_| {
        let code = language.get();
        if let Some(el) = document().document_element() {
            let _ = el.set_attribute("lang", if code == "zh" { "zh-Hans" } else { &code });
        }
        // Uploaded languages are private to the signed-in server.
        if builtin(&code)
            && let Ok(Some(storage)) = window().local_storage()
        {
            let _ = storage.set_item(STORAGE, &code);
        }
    });
}

pub fn language() -> Option<usize> {
    use_context::<Locale>()?.0.with(|s| match s.as_str() {
        "ru" => Some(0),
        "zh" => Some(1),
        _ => None,
    })
}

pub fn tr(key: &str) -> &str {
    language()
        .and_then(|i| WORDS.get(key).map(|pair| pair[i]))
        .unwrap_or(key)
}

// Keep Rust's compile-time checks for arguments and numeric precision in all three languages.
macro_rules! localized {
    ($en:literal,$ru:literal,$zh:literal $(,$arg:expr)* $(,)?) => {
        match $crate::i18n::language(){
            Some(0)=>format!($ru $(,$arg)*),
            Some(1)=>format!($zh $(,$arg)*),
            _=>format!($en $(,$arg)*),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_builtin_catalog() {
        assert!(WORDS.len() > 500);
        assert!(GAME.contains_key("Iron ore"));
        for (en, translations) in WORDS.iter() {
            assert!(translations.iter().all(|s| !s.trim().is_empty()), "{en}");
        }
    }
}
