// У release-збірці на Windows не відкриваємо зайве вікно консолі.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod editor;
mod export;
mod gpu;
mod session;
mod shader;
mod theme;

/// Перший приклад відкривається під час найпершого запуску.
pub const EXAMPLES: &[(&str, &str)] = &[
    ("Хвилі", include_str!("../shaders/waves.wgsl")),
    ("Raymarching", include_str!("../shaders/raymarch.wgsl")),
    ("Фрактал Жюліа", include_str!("../shaders/julia.wgsl")),
    ("Хмари", include_str!("../shaders/clouds.wgsl")),
    ("Порожній шаблон", include_str!("../shaders/blank.wgsl")),
];

fn main() {
    app::run();
}
