// У release-збірці на Windows не відкриваємо зайве вікно консолі.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod editor;
mod export;
mod gpu;
mod i18n;
mod session;
mod shader;
mod theme;

/// Перший приклад відкривається під час найпершого запуску.
pub const EXAMPLES: &[(&str, &str)] = &[
    ("Waves", include_str!("../shaders/waves.wgsl")),
    ("Raymarching", include_str!("../shaders/raymarch.wgsl")),
    ("Julia set", include_str!("../shaders/julia.wgsl")),
    ("Clouds", include_str!("../shaders/clouds.wgsl")),
    ("Blank template", include_str!("../shaders/blank.wgsl")),
];

pub const EXAMPLES_UK: [&str; EXAMPLES.len()] = ["Хвилі", "Raymarching", "Фрактал Жюліа", "Хмари", "Порожній шаблон"];

fn main() {
    app::run();
}
