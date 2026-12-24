# Shader Studio

English | [Українська](README.uk.md)

A real-time WGSL shader editor: write code, see the result as you type, tweak uniforms with sliders, and export to video. Built with Rust, Bevy 0.20 and wgpu 30.

![The Shader Studio window: code editor, live preview and parameter sliders](docs/window.jpg)

## Features

- **Live preview.** Shaders compile on a background thread shortly after you stop typing. Errors are highlighted on the offending line while the last working version stays on screen.
- **Sliders from code.** Uniform struct fields become sliders, color pickers and toggles automatically.
- **Video export.** H.264 MP4 up to 3840×2160, or a lossless PNG sequence. ffmpeg is not required.
- **Crash protection.** Drafts are saved automatically. If a shader takes down the GPU driver, it won't run again on the next launch until you allow it.
- **Bundled examples:**

| Waves | Raymarching | Julia set | Clouds |
|---|---|---|---|
| ![Waves](docs/example-1.png) | ![Raymarching](docs/example-2.png) | ![Julia set](docs/example-3.png) | ![Clouds](docs/example-4.png) |

The interface is available in English and Ukrainian. It follows the system language on first launch, and the **УК / EN** switch at the top changes it instantly.

## Getting started

```
cargo run --release
```

You need a recent stable Rust (tested with 1.100) and a C++ compiler for OpenH264 (on Windows: Visual Studio Build Tools). So far the app has only been tested on Windows 11.

- **Faster export.** If [NASM](https://nasm.us) is in `PATH` at build time, OpenH264 is built with SIMD. On the test machine, 1080p encoding went from about 25 to 80 frames per second. If you install NASM later, run `cargo clean --release -p openh264-sys2` and rebuild.
- **`LNK1104` on Windows.** The project path is too long. Move the project closer to the drive root or set a short `CARGO_TARGET_DIR`.

## Writing a shader

All you need is one `@fragment` function. The rest is already declared:

| Variable | Meaning |
|---|---|
| `@location(0) uv: vec2f` | 0..1, origin at the bottom left |
| `frame.time`, `frame.delta` | seconds |
| `frame.index` | frame number (`u32`) |
| `frame.resolution` | size in pixels |
| `frame.mouse` | `xy`: position 0..1, `z`: 1 while the button is pressed |

The names `frame`, `Frame`, `StudioVertexOutput` and `studio_vertex` are reserved. Output colors are displayed as is (sRGB), just like in Shadertoy.

### Sliders

Fields of the struct at `@binding(1)` become controls. Comments define how they look:

```wgsl
struct Params {
    speed: f32,   // @range(0, 4) @step(0.1) @default(1)
    count: i32,   // @range(1, 16) @default(8)
    shift: vec2f, // @range(-1, 1)
    tint: vec3f,  // @color @default(1, 0.5, 0.2)
    glow: u32,    // @toggle @default(1)
}
@group(0) @binding(1) var<uniform> params: Params;
```

`f32`, `i32`, `u32` and vectors of them are supported. Slider values survive recompilation, and the `<>` button in the parameters panel writes them back to the code as `@default(...)`.

## How it works

- **Rendering.** The preview state is extracted into Bevy's render world, where a custom wgpu pass draws the shader into a texture shown by `bevy_egui`. Export uses the same drawing code.
- **Reflection.** naga validates the shader and provides the uniform layout, so values are packed at the correct WGSL offsets. Built-in declarations are appended after the user's code to keep error line numbers accurate.
- **Export.** Frames are rendered at a fixed time step on a separate thread, so the video is smooth even when the preview isn't. Pixels are converted to BT.709 YUV, encoded with OpenH264 and written to MP4.

| File | Responsibility |
|---|---|
| `src/shader.rs` | naga validation, uniform reflection, annotations |
| `src/gpu.rs` | wgpu pipeline, background compilation |
| `src/export.rs` | offline rendering, H.264/MP4, PNG |
| `src/app.rs` | Bevy, application state, files |
| `src/app/ui.rs` | window layout, dialogs, notifications |
| `src/theme.rs` | palette, fonts, icons, widgets |
| `src/editor.rs` | syntax highlighting, line numbers, error markers |
| `src/session.rs` | autosave, saved language and crash detection |
| `src/i18n.rs` | English and Ukrainian interface |

Run the tests with `cargo test --release` (a GPU is required).

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | open / save / save as |
| `Ctrl+E` | export |
| `F1` | help |
| `F5` / `F6` | restart / pause |
| `F11` | preview only |

## Limitations

- Single pass only: no textures, previous-frame buffers or audio.
- An infinite loop in a shader can reset the GPU driver and close the app.
