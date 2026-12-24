//! The Bevy app: state, UI, and handing the preview over to the render world.

use crate::{EXAMPLES, EXAMPLES_UK};
use crate::editor::Editor;
use crate::export::{self, Format, Progress, Quality, Settings};
use crate::gpu::{Compiled, Compiler, FrameUniform, Gpu, TARGET_FORMAT, Uniforms};
use crate::i18n::{self, Lang, tr};
use crate::session::{Session, write_atomic};
use crate::shader::{self, Diagnostic, Param, Scalar, Widget};
use crate::theme;
use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::settings::{PowerPreference, RenderCreation, WgpuSettings};
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderPlugin, RenderSystems};
use bevy::window::{PrimaryWindow, WindowCloseRequested, WindowResizeConstraints};
use bevy_egui::egui;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, EguiTextureHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

mod ui;

const DEBOUNCE: Duration = Duration::from_millis(120);
const AUTOSAVE: Duration = Duration::from_millis(800);

pub fn run() {
    let settings = WgpuSettings { power_preference: PowerPreference::HighPerformance, ..default() };
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Shader Studio".into(),
                    resolution: (1440, 860).into(),
                    resize_constraints: WindowResizeConstraints { min_width: 1000.0, min_height: 600.0, ..default() },
                    ..default()
                }),
                ..default()
            })
            .set(RenderPlugin { render_creation: RenderCreation::Automatic(Box::new(settings)), ..default() }),
    )
    .add_plugins(EguiPlugin::default())
    .insert_resource(ClearColor(Color::BLACK))
    .add_systems(Startup, setup)
    .add_systems(EguiPrimaryContextPass, update)
    .add_systems(Update, save_on_close);

    app.sub_app_mut(RenderApp)
        .add_systems(ExtractSchedule, extract_preview)
        .add_systems(Render, render_preview.in_set(RenderSystems::PrepareBindGroups));
    // If the GPU is lost, the session marker stays, so the next launch will be careful.
    if app.run().is_success() {
        Session::open_default().finish();
    }
}

// ---------------------------------------------------------------- preview in the render world

/// Everything needed to draw one preview frame.
#[derive(Resource, Clone)]
struct Preview {
    gpu: Gpu,
    shader: Option<Arc<Compiled>>,
    params: Vec<u8>,
    frame: FrameUniform,
    image: AssetId<Image>,
}

fn extract_preview(mut commands: Commands, preview: Extract<Option<Res<Preview>>>) {
    if let Some(preview) = preview.as_ref() {
        commands.insert_resource((**preview).clone());
    }
}

fn render_preview(
    preview: Option<Res<Preview>>,
    images: Res<RenderAssets<GpuImage>>,
    mut uniforms: Local<Option<(usize, Uniforms)>>,
) {
    let Some(preview) = preview else { return };
    let (Some(shader), Some(image)) = (&preview.shader, images.get(preview.image)) else { return };
    let size = preview.params.len();
    if uniforms.as_ref().is_none_or(|(s, _)| *s != size) {
        *uniforms = Some((size, preview.gpu.uniforms(size)));
    }
    let Some((_, uniforms)) = uniforms.as_ref() else { return };
    // egui reads the texture through an sRGB view, while the shader writes values unconverted.
    let view = image.texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(TARGET_FORMAT),
        ..Default::default()
    });
    let gpu = &preview.gpu;
    let mut encoder = gpu.encoder();
    gpu.draw(&mut encoder, shader, uniforms, &preview.frame, &preview.params, &view);
    gpu.queue.submit([encoder.finish()]);
}

// ---------------------------------------------------------------- application state

#[derive(Clone)]
enum Action {
    Example(usize),
    Open,
}

enum Picked {
    Open(PathBuf),
    Save(PathBuf),
    Export(PathBuf),
}

#[derive(Resource)]
struct Studio {
    gpu: Gpu,
    compiler: Compiler,
    session: Session,
    editor: Editor,

    source: String,
    path: Option<PathBuf>,
    /// The text on disk (or the original text of an example).
    saved: String,

    shader: Option<Arc<Compiled>>,
    params: Vec<Param>,
    error: Option<Diagnostic>,
    request: u64,
    compiling: bool,
    compile_at: Option<Instant>,
    autosave_at: Option<Instant>,
    /// After a crash, the shader waits for the user's permission to run.
    held: bool,

    playing: bool,
    time: f64,
    index: u32,
    mouse: [f32; 4],
    scale: f32,
    export_aspect: bool,
    maximized: bool,

    image: Handle<Image>,
    texture: egui::TextureId,
    size: UVec2,
    fps: f32,

    settings: Settings,
    export_open: bool,
    export: Option<Arc<Progress>>,
    export_started: Instant,
    gallery_open: bool,
    thumbnails: Vec<egui::TextureHandle>,
    help_open: bool,
    confirm: Option<Action>,
    picker: (mpsc::Sender<Option<Picked>>, Mutex<mpsc::Receiver<Option<Picked>>>),
    picking: bool,
    notice: Option<Notice>,
}

struct Notice {
    text: String,
    failed: bool,
    at: Instant,
    /// A file that can be shown in the file manager.
    file: Option<PathBuf>,
}

fn setup(
    mut commands: Commands,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut images: ResMut<Assets<Image>>,
    mut contexts: EguiContexts,
) {
    commands.spawn(Camera2d);
    let gpu = Gpu::new(device.wgpu_device().clone(), (**queue).clone());
    let size = UVec2::new(640, 360);
    let image = images.add(target_image(size));
    let texture = contexts.add_image(EguiTextureHandle::Strong(image.clone()));

    let session = Session::open_default();
    i18n::set(session.language().unwrap_or_else(Lang::system));
    let restored = session.start();
    let held = restored.as_ref().is_some_and(|r| r.crashed);
    let (source, path) = restored.map_or((i18n::example(0, i18n::current()), None), |r| (r.source, r.path));
    let saved = match &path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_default(),
        None => source.clone(),
    };
    let (tx, rx) = mpsc::channel();
    commands.insert_resource(Preview {
        gpu: gpu.clone(),
        shader: None,
        params: Vec::new(),
        frame: default(),
        image: image.id(),
    });
    commands.insert_resource(Studio {
        compiler: Compiler::spawn(gpu.clone()),
        gpu,
        session,
        editor: Editor::default(),
        source,
        path,
        saved,
        shader: None,
        params: Vec::new(),
        error: None,
        request: 0,
        compiling: false,
        compile_at: Some(Instant::now()),
        autosave_at: None,
        held,
        playing: true,
        time: 0.0,
        index: 0,
        mouse: [0.5, 0.5, 0.0, 0.0],
        scale: 1.0,
        export_aspect: false,
        maximized: false,
        image,
        texture,
        size,
        fps: 60.0,
        settings: Settings {
            format: Format::Mp4,
            width: 1920,
            height: 1080,
            fps: 60,
            duration: 10.0,
            start: 0.0,
            quality: Quality::Good,
        },
        export_open: false,
        export: None,
        export_started: Instant::now(),
        gallery_open: false,
        thumbnails: Vec::new(),
        help_open: false,
        confirm: None,
        picker: (tx, rx.into()),
        picking: false,
        notice: None,
    });
}

fn target_image(size: UVec2) -> Image {
    let mut image =
        Image::new_target_texture(size.x, size.y, TARGET_FORMAT, Some(wgpu::TextureFormat::Rgba8UnormSrgb));
    image.asset_usage = RenderAssetUsages::default();
    image
}

/// The window may close before autosave fires, so write the draft right away.
fn save_on_close(mut closing: MessageReader<WindowCloseRequested>, studio: Option<Res<Studio>>) {
    if closing.read().count() > 0
        && let Some(studio) = studio
    {
        studio.session.save(&studio.source, studio.path.as_deref());
    }
}

fn update(
    // On macOS, file dialogs can only be created on the main thread.
    _main_thread: NonSendMarker,
    mut contexts: EguiContexts,
    studio: Option<ResMut<Studio>>,
    preview: Option<ResMut<Preview>>,
    mut images: ResMut<Assets<Image>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    clock: Res<Time<Real>>,
    mut warmup: Local<u8>,
) -> Result {
    let (Some(mut studio), Some(mut preview)) = (studio, preview) else { return Ok(()) };
    let studio = &mut *studio;
    let ctx = contexts.ctx_mut()?.clone();
    // For the first few frames egui doesn't know the display scale, and panels would remember a wrong width.
    if *warmup < 3 {
        *warmup += 1;
        if *warmup == 1 {
            theme::install(&ctx);
        }
        return Ok(());
    }

    let delta = clock.delta_secs();
    if delta > 0.0 {
        studio.fps += (1.0 / delta - studio.fps) * 0.05;
    }
    if studio.playing {
        studio.time += delta as f64;
        studio.index = studio.index.wrapping_add(1);
    }

    studio.poll();
    studio.shortcuts(&ctx);
    studio.ui(&ctx);
    studio.schedule();

    if let Some(mut image) = images.get_mut(&studio.image)
        && image.size() != studio.size
    {
        *image = target_image(studio.size);
    }
    preview.shader = studio.shader.clone();
    preview.params = studio.packed();
    preview.frame = FrameUniform {
        resolution: studio.size.as_vec2().to_array(),
        time: studio.time as f32,
        delta: if studio.playing { delta } else { 0.0 },
        mouse: studio.mouse,
        index: studio.index,
        ..default()
    };

    let title = format!("{}{} — Shader Studio", if studio.dirty() { "● " } else { "" }, studio.name());
    if window.title != title {
        window.title = title;
    }
    Ok(())
}

impl Studio {
    fn dirty(&self) -> bool {
        self.source != self.saved
    }

    fn name(&self) -> String {
        let name = self.path.as_deref().and_then(Path::file_name);
        name.map_or(tr("Без назви", "Untitled").into(), |n| n.to_string_lossy().into_owned())
    }

    fn packed(&self) -> Vec<u8> {
        shader::pack(&self.params, self.shader.as_ref().map_or(0, |s| s.info.params_size))
    }

    fn notify(&mut self, text: impl Into<String>, failed: bool) {
        self.notice = Some(Notice { text: text.into(), failed, at: Instant::now(), file: None });
    }

    fn touched(&mut self) {
        self.compile_at = Some(Instant::now() + DEBOUNCE);
        self.autosave_at = Some(Instant::now() + AUTOSAVE);
    }

    fn load(&mut self, source: String, path: Option<PathBuf>) {
        self.saved = source.clone();
        self.source = source;
        self.path = path;
        self.editor.document += 1;
        self.params.clear();
        self.shader = None;
        self.error = None;
        self.held = false;
        self.restart();
        self.touched();
        self.compile_at = Some(Instant::now());
    }

    fn switch_language(&mut self, lang: Lang) {
        // In an untouched example, translate the comments too.
        let example = (0..EXAMPLES.len()).find(|i| self.path.is_none() && self.source == i18n::example(*i, i18n::current()));
        i18n::set(lang);
        self.session.save_language(lang);
        if let Some(i) = example {
            self.source = i18n::example(i, lang);
            self.saved = self.source.clone();
            self.editor.document += 1;
            self.touched();
        } else if self.error.is_some() {
            // The error text comes from the compiler, so ask it again.
            self.compile_at = Some(Instant::now());
        }
    }

    fn restart(&mut self) {
        self.time = 0.0;
        self.index = 0;
    }

    /// Collects results from the background threads.
    fn poll(&mut self) {
        while let Some((id, result)) = self.compiler.poll() {
            if id != self.request {
                continue;
            }
            self.compiling = false;
            match result {
                Ok(compiled) => {
                    let mut params = compiled.info.params.clone();
                    shader::carry_values(&self.params, &mut params);
                    self.params = params;
                    self.shader = Some(compiled);
                    self.error = None;
                }
                // The last working version of the shader stays on screen.
                Err(error) => self.error = Some(error),
            }
        }

        let picked = self.picker.1.lock().unwrap().try_recv();
        if let Ok(picked) = picked {
            self.picking = false;
            match picked {
                Some(Picked::Open(path)) => match std::fs::read_to_string(&path) {
                    Ok(text) => self.load(text, Some(path)),
                    Err(e) => self.notify(format!("{}: {e}", tr("Не вдалося відкрити файл", "Could not open the file")), true),
                },
                Some(Picked::Save(path)) => self.save_to(path),
                Some(Picked::Export(path)) => self.start_export(path),
                None => {}
            }
        }

        let finished = self.export.as_ref().and_then(|p| p.take_result().map(|r| (r, p.clone())));
        if let Some((result, progress)) = finished {
            self.export = None;
            match result {
                Ok(()) if progress.cancelled() => self.notify(tr("Експорт скасовано", "Export canceled"), false),
                Ok(()) => {
                    self.notify(tr("Експорт завершено", "Export finished"), false);
                    self.notice.as_mut().unwrap().file = Some(progress.path.clone());
                }
                Err(e) => self.notify(format!("{}: {e}", tr("Експорт не вдався", "Export failed")), true),
            }
        }
    }

    fn schedule(&mut self) {
        let now = Instant::now();
        if !self.held && self.compile_at.is_some_and(|t| t <= now) {
            self.compile_at = None;
            self.request += 1;
            self.compiling = true;
            self.compiler.request(self.request, self.source.clone());
        }
        if self.autosave_at.is_some_and(|t| t <= now) {
            self.autosave_at = None;
            self.session.save(&self.source, self.path.as_deref());
        }
    }

    // ------------------------------------------------------------ files

    fn pick<F>(&mut self, dialog: F, wrap: fn(PathBuf) -> Picked)
    where
        F: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    {
        self.picking = true;
        let tx = self.picker.0.clone();
        std::thread::spawn(move || {
            let file = pollster::block_on(dialog);
            let _ = tx.send(file.map(|f| wrap(f.path().to_path_buf())));
        });
    }

    fn attempt(&mut self, action: Action) {
        if self.dirty() {
            self.confirm = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Example(i) => self.load(i18n::example(i, i18n::current()), None),
            Action::Open => {
                let dialog = rfd::AsyncFileDialog::new().set_title(tr("Відкрити шейдер", "Open shader")).add_filter("WGSL", &["wgsl"]);
                self.pick(dialog.pick_file(), Picked::Open);
            }
        }
    }

    fn save(&mut self) {
        match self.path.clone() {
            Some(path) => self.save_to(path),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) {
        let name = if self.path.is_some() { self.name() } else { "shader.wgsl".into() };
        let dialog = rfd::AsyncFileDialog::new().set_title(tr("Зберегти шейдер", "Save shader")).add_filter("WGSL", &["wgsl"]);
        self.pick(dialog.set_file_name(name).save_file(), Picked::Save);
    }

    fn save_to(&mut self, path: PathBuf) {
        match write_atomic(&path, &self.source) {
            Ok(()) => {
                self.saved = self.source.clone();
                self.notify(tr("Збережено", "Saved"), false);
                self.path = Some(path);
                self.autosave_at = Some(Instant::now());
            }
            Err(e) => self.notify(format!("{}: {e}", tr("Не вдалося зберегти", "Could not save")), true),
        }
    }

    fn pick_export(&mut self) {
        let stem = self.path.as_deref().and_then(Path::file_stem);
        let stem = stem.map_or("shader".into(), |s| s.to_string_lossy().into_owned());
        let dialog = rfd::AsyncFileDialog::new();
        match self.settings.format {
            Format::Mp4 => {
                let dialog = dialog.set_title(tr("Куди зберегти відео", "Save video as")).add_filter("MP4", &["mp4"]);
                self.pick(dialog.set_file_name(format!("{stem}.mp4")).save_file(), Picked::Export);
            }
            Format::PngSequence => {
                self.pick(dialog.set_title(tr("Тека для кадрів PNG", "Folder for PNG frames")).pick_folder(), Picked::Export);
            }
        }
    }

    fn start_export(&mut self, path: PathBuf) {
        let Some(shader) = self.shader.clone() else { return };
        self.export = Some(export::start(export::Job {
            gpu: self.gpu.clone(),
            shader,
            params: self.packed(),
            mouse: [self.mouse[0], self.mouse[1], 0.0, 0.0],
            settings: self.settings.clone(),
            path,
        }));
        self.export_started = Instant::now();
        self.export_open = false;
    }
}
