//! Interface language: both versions of every string sit side by side in the code.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Uk,
    En,
}

static UKRAINIAN: AtomicBool = AtomicBool::new(false);

pub fn set(lang: Lang) {
    UKRAINIAN.store(lang == Lang::Uk, Ordering::Relaxed);
}

pub fn current() -> Lang {
    if UKRAINIAN.load(Ordering::Relaxed) { Lang::Uk } else { Lang::En }
}

pub fn tr(uk: &'static str, en: &'static str) -> &'static str {
    match current() {
        Lang::Uk => uk,
        Lang::En => en,
    }
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Uk => "uk",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Lang::Uk, Lang::En].into_iter().find(|l| l.code() == code.trim())
    }

    /// Ukrainian if the system uses it, English otherwise.
    pub fn system() -> Self {
        if system_is_ukrainian() { Lang::Uk } else { Lang::En }
    }
}

#[cfg(windows)]
fn system_is_ukrainian() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetUserDefaultUILanguage() -> u16;
    }
    // The low 10 bits of a LANGID are the primary language, 0x22 = LANG_UKRAINIAN.
    GetUserDefaultUILanguage() & 0x3ff == 0x22
}

#[cfg(not(windows))]
fn system_is_ukrainian() -> bool {
    let set = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).is_some_and(|v| v.starts_with("uk"))
}

/// Comments of the examples: the shader files have them in English.
const COMMENTS: &[(&str, &str)] = &[
    (
        "// Waves: move the sliders on the right or edit the code, and the result updates itself.",
        "// Хвилі: рухайте слайдери праворуч або змінюйте код, результат оновиться сам.",
    ),
    (
        "// Raymarching: a smooth blend of spheres and a torus. Hold the mouse on the preview to orbit the camera.",
        "// Raymarching: плавне злиття сфер і тор. Затисніть мишу на прев'ю, щоб обертати камеру.",
    ),
    (
        "// Lighting is computed in linear space, while slider colors are in sRGB.",
        "// Освітлення рахуємо в лінійному просторі, а колір зі слайдера заданий у sRGB.",
    ),
    ("// Julia set with smooth coloring.", "// Фрактал Жюліа зі згладженим кольором."),
    ("// Clouds made of domain-warped fractal noise (fbm).", "// Хмари з фрактального шуму (fbm) з викривленням координат."),
    (
        "// Blank template. Add a field to Params, and its slider appears by itself.",
        "// Порожній шаблон. Додайте поле в Params, і слайдер з'явиться сам.",
    ),
];

pub fn example(index: usize, lang: Lang) -> String {
    let source = crate::EXAMPLES[index].1.to_string();
    match lang {
        Lang::En => source,
        Lang::Uk => COMMENTS.iter().fold(source, |text, (en, uk)| text.replace(en, uk)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_comments_match_the_language() {
        let cyrillic = |s: &str| s.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
        for i in 0..crate::EXAMPLES.len() {
            let (en, uk) = (example(i, Lang::En), example(i, Lang::Uk));
            assert!(!cyrillic(&en), "{en}");
            assert_eq!(en.lines().count(), uk.lines().count());
            for line in uk.lines().filter(|l| l.trim_start().starts_with("//")) {
                assert!(cyrillic(line), "{line}");
            }
        }
    }

    #[test]
    fn codes_round_trip() {
        for lang in [Lang::Uk, Lang::En] {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("??"), None);
    }
}
