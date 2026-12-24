//! Offline export: frames are rendered at a fixed time step on a background thread,
//! so the video is smooth even when the preview can't keep up.

use crate::i18n::tr;
use crate::gpu::{Compiled, FrameUniform, Gpu, TARGET_FORMAT, Uniforms};
use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::YUVSlices;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// OpenH264 limits.
pub const MAX_LONG_SIDE: u32 = 3840;
pub const MAX_SHORT_SIDE: u32 = 2160;

type Res<T> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Mp4,
    PngSequence,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    Draft,
    Good,
    Best,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration: f32,
    pub start: f32,
    pub quality: Quality,
}

impl Settings {
    pub fn frames(&self) -> u32 {
        ((self.duration as f64 * self.fps as f64).round() as u32).max(1)
    }

    pub fn bitrate(&self) -> u32 {
        let bits_per_pixel = match self.quality {
            Quality::Draft => 0.08,
            Quality::Good => 0.2,
            Quality::Best => 0.45,
        };
        let bps = self.width as f64 * self.height as f64 * self.fps as f64 * bits_per_pixel;
        bps.clamp(500_000.0, 200_000_000.0) as u32
    }

    pub fn problem(&self) -> Option<&'static str> {
        let (long, short) = (self.width.max(self.height), self.width.min(self.height));
        if short < 16 {
            Some(tr("Мінімальний розмір сторони: 16 px", "Minimum side length: 16 px"))
        } else if long > MAX_LONG_SIDE || short > MAX_SHORT_SIDE {
            Some(tr("Максимальний розмір: 3840×2160", "Maximum size: 3840×2160"))
        } else if self.format == Format::Mp4 && (self.width % 2 != 0 || self.height % 2 != 0) {
            Some(tr("Для MP4 ширина та висота мають бути парними", "MP4 needs an even width and height"))
        } else {
            None
        }
    }
}

pub struct Job {
    pub gpu: Gpu,
    pub shader: Arc<Compiled>,
    pub params: Vec<u8>,
    pub mouse: [f32; 4],
    pub settings: Settings,
    /// A file for MP4 or a folder for PNG.
    pub path: PathBuf,
}

pub struct Progress {
    pub total: u32,
    pub path: PathBuf,
    done: AtomicU32,
    cancel: AtomicBool,
    result: Mutex<Option<Result<(), String>>>,
}

impl Progress {
    pub fn done(&self) -> u32 {
        self.done.load(Ordering::Relaxed)
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn take_result(&self) -> Option<Result<(), String>> {
        self.result.lock().unwrap().take()
    }
}

pub fn start(job: Job) -> Arc<Progress> {
    let progress = Arc::new(Progress {
        total: job.settings.frames(),
        path: job.path.clone(),
        done: AtomicU32::new(0),
        cancel: AtomicBool::new(false),
        result: Mutex::new(None),
    });
    let shared = progress.clone();
    std::thread::spawn(move || {
        let run = std::panic::AssertUnwindSafe(|| run(&job, &shared));
        let result = std::panic::catch_unwind(run).unwrap_or_else(|_| Err(tr("Внутрішня помилка експорту", "Internal export error").into()));
        *shared.result.lock().unwrap() = Some(result);
    });
    progress
}

fn run(job: &Job, progress: &Progress) -> Res<()> {
    match job.settings.format {
        Format::Mp4 => {
            // Write to a temporary file alongside: a failure or cancellation won't damage an existing video.
            let mut partial = job.path.clone().into_os_string();
            partial.push(".part");
            let partial = PathBuf::from(partial);
            let written = write_mp4(job, progress, &partial);
            if written.is_ok() && !progress.cancelled() {
                fs::rename(&partial, &job.path).map_err(text)
            } else {
                let _ = fs::remove_file(&partial);
                written
            }
        }
        Format::PngSequence => {
            fs::create_dir_all(&job.path).map_err(text)?;
            render_frames(job, progress, |index, rgba| {
                let path = job.path.join(format!("frame_{:05}.png", index + 1));
                write_png(&path, job.settings.width, job.settings.height, rgba)
            })
        }
    }
}

fn write_mp4(job: &Job, progress: &Progress, path: &Path) -> Res<()> {
    let s = &job.settings;
    let mut video = Mp4Video::create(path, s)?;
    let mut yuv = vec![0u8; (s.width * s.height * 3 / 2) as usize];
    render_frames(job, progress, |_, rgba| {
        rgba_to_i420(rgba, s.width as usize, s.height as usize, &mut yuv);
        video.push(&yuv)
    })?;
    video.finish()
}

/// Renders all frames and yields tightly packed RGBA pixels.
fn render_frames(job: &Job, progress: &Progress, mut sink: impl FnMut(u32, &[u8]) -> Res<()>) -> Res<()> {
    let s = &job.settings;
    let device = &job.gpu.device;
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let size = wgpu::Extent3d { width: s.width, height: s.height, depth_or_array_layers: 1 };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("export target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = (s.width * 4) as usize;
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("export readback"),
        size: (padded * s.height as usize) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let uniforms = job.gpu.uniforms(job.params.len());
    let validation = pollster::block_on(validation.pop());
    if let Some(e) = pollster::block_on(memory.pop()).or(validation) {
        return Err(format!("{}: {e}", tr("GPU не зміг виділити ресурси", "The GPU could not allocate resources")));
    }

    let view = target.create_view(&Default::default());
    let mut pixels = vec![0u8; row * s.height as usize];
    for index in 0..s.frames() {
        if progress.cancelled() {
            return Ok(());
        }
        let frame = FrameUniform {
            resolution: [s.width as f32, s.height as f32],
            time: (s.start as f64 + index as f64 / s.fps as f64) as f32,
            delta: 1.0 / s.fps as f32,
            mouse: job.mouse,
            index,
            ..Default::default()
        };
        read_frame(job, &uniforms, &frame, &view, &target, &readback, padded, size)?;
        {
            let mapped = readback.slice(..).get_mapped_range().map_err(text)?;
            for (out, line) in pixels.chunks_exact_mut(row).zip(mapped.chunks_exact(padded)) {
                out.copy_from_slice(&line[..row]);
            }
        }
        readback.unmap();
        sink(index, &pixels)?;
        progress.done.store(index + 1, Ordering::Relaxed);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn read_frame(
    job: &Job,
    uniforms: &Uniforms,
    frame: &FrameUniform,
    view: &wgpu::TextureView,
    target: &wgpu::Texture,
    readback: &wgpu::Buffer,
    padded: usize,
    size: wgpu::Extent3d,
) -> Res<()> {
    let gpu = &job.gpu;
    let mut encoder = gpu.encoder();
    gpu.draw(&mut encoder, &job.shader, uniforms, frame, &job.params, view);
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded as u32),
                rows_per_image: None,
            },
        },
        size,
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: None })
        .map_err(text)?;
    rx.recv().map_err(text)?.map_err(text)
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Res<()> {
    let file = BufWriter::new(File::create(path).map_err(text)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().map_err(text)?;
    writer.write_image_data(rgba).map_err(text)?;
    writer.finish().map_err(text)
}

/// RGBA → I420, BT.709, limited range (as declared in the stream's VUI). Rows are split between threads.
fn rgba_to_i420(rgba: &[u8], width: usize, height: usize, out: &mut [u8]) {
    let (y_plane, chroma) = out.split_at_mut(width * height);
    let (u_plane, v_plane) = chroma.split_at_mut(width * height / 4);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let pairs = (height / 2).div_ceil(threads); // row pairs per thread
    let half = width / 2;
    std::thread::scope(|scope| {
        let bands = rgba
            .chunks(pairs * 2 * width * 4)
            .zip(y_plane.chunks_mut(pairs * 2 * width))
            .zip(u_plane.chunks_mut(pairs * half).zip(v_plane.chunks_mut(pairs * half)));
        for ((src, ys), (us, vs)) in bands {
            scope.spawn(move || {
                for (px, y) in src.chunks_exact(4).zip(ys.iter_mut()) {
                    let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
                    *y = ((11966 * r + 40254 * g + 4064 * b + (16 << 16) + 32768) >> 16) as u8;
                }
                for (i, (u, v)) in us.iter_mut().zip(vs.iter_mut()).enumerate() {
                    let at = (i / half * 2 * width + i % half * 2) * 4;
                    let sum = |c: usize| {
                        let below = at + width * 4;
                        src[at + c] as i32 + src[at + 4 + c] as i32 + src[below + c] as i32 + src[below + 4 + c] as i32
                    };
                    let (r, g, b) = (sum(0), sum(1), sum(2)); // sum of four pixels, hence the shift by 18
                    let bias = (128 << 18) + (1 << 17);
                    *u = ((-6596 * r - 22189 * g + 28785 * b + bias) >> 18) as u8;
                    *v = ((28785 * r - 26146 * g - 2639 * b + bias) >> 18) as u8;
                }
            });
        }
    });
}

/// Ticks per frame: the track timescale is fps × TICKS, so frame times are exact.
const TICKS: u32 = 512;

struct Mp4Video {
    encoder: Encoder,
    file: Option<BufWriter<File>>,
    writer: Option<mp4::Mp4Writer<BufWriter<File>>>,
    width: usize,
    height: usize,
    fps: u32,
    index: u64,
}

impl Mp4Video {
    fn create(path: &Path, s: &Settings) -> Res<Self> {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(s.bitrate()))
            .max_frame_rate(FrameRate::from_hz(s.fps as f32))
            .rate_control_mode(RateControlMode::Bitrate)
            .usage_type(UsageType::CameraVideoRealTime)
            .skip_frames(false)
            .background_detection(false)
            .intra_frame_period(IntraFramePeriod::from_num_frames(s.fps * 2))
            .vui(VuiConfig::bt709());
        Ok(Self {
            encoder: Encoder::with_api_config(OpenH264API::from_source(), config).map_err(text)?,
            file: Some(BufWriter::new(File::create(path).map_err(text)?)),
            writer: None,
            width: s.width as usize,
            height: s.height as usize,
            fps: s.fps,
            index: 0,
        })
    }

    fn push(&mut self, yuv: &[u8]) -> Res<()> {
        let (w, h) = (self.width, self.height);
        let (y, chroma) = yuv.split_at(w * h);
        let (u, v) = chroma.split_at(w * h / 4);
        let millis = self.index * 1000 / self.fps as u64;
        let stream = self
            .encoder
            .encode_at(&YUVSlices::new((y, u, v), (w, h), (w, w / 2, w / 2)), openh264::Timestamp::from_millis(millis))
            .map_err(text)?;

        // Annex B → AVCC: SPS/PPS go to the file header, other NAL units get a length prefix.
        let (mut sps, mut pps, mut sample) = (Vec::new(), Vec::new(), Vec::new());
        for layer in (0..stream.num_layers()).filter_map(|i| stream.layer(i)) {
            for nal in (0..layer.nal_count()).filter_map(|i| layer.nal_unit(i)) {
                let zeros = nal.iter().take_while(|b| **b == 0).count();
                let body = &nal[(zeros + 1).min(nal.len())..];
                match body.first().map(|b| b & 0x1f) {
                    Some(7) => sps = body.to_vec(),
                    Some(8) => pps = body.to_vec(),
                    Some(_) => {
                        sample.extend_from_slice(&(body.len() as u32).to_be_bytes());
                        sample.extend_from_slice(body);
                    }
                    None => {}
                }
            }
        }
        let is_sync = stream.frame_type() == FrameType::IDR;
        if sample.is_empty() {
            return Err(format!("{} {}", tr("Кодувальник пропустив кадр", "The encoder skipped frame"), self.index + 1));
        }

        if let Some(file) = self.file.take() {
            self.writer = Some(self.header(file, sps, pps)?);
        }
        let sample = mp4::Mp4Sample {
            start_time: self.index * TICKS as u64,
            duration: TICKS,
            rendering_offset: 0,
            is_sync,
            bytes: sample.into(),
        };
        self.index += 1;
        self.writer.as_mut().unwrap().write_sample(1, &sample).map_err(text)
    }

    fn header(&self, file: BufWriter<File>, sps: Vec<u8>, pps: Vec<u8>) -> Res<mp4::Mp4Writer<BufWriter<File>>> {
        let brand = |b: &[u8; 4]| mp4::FourCC::from(*b);
        let config = mp4::Mp4Config {
            major_brand: brand(b"isom"),
            minor_version: 512,
            compatible_brands: vec![brand(b"isom"), brand(b"iso2"), brand(b"avc1"), brand(b"mp41")],
            timescale: 1000,
        };
        let mut writer = mp4::Mp4Writer::write_start(file, &config).map_err(text)?;
        writer
            .add_track(&mp4::TrackConfig {
                track_type: mp4::TrackType::Video,
                timescale: self.fps * TICKS,
                language: "und".into(),
                media_conf: mp4::MediaConfig::AvcConfig(mp4::AvcConfig {
                    width: self.width as u16,
                    height: self.height as u16,
                    seq_param_set: sps,
                    pic_param_set: pps,
                }),
            })
            .map_err(text)?;
        Ok(writer)
    }

    fn finish(self) -> Res<()> {
        let Some(mut writer) = self.writer else { return Ok(()) };
        writer.write_end().map_err(text)?;
        let file = writer.into_writer().into_inner().map_err(text)?;
        file.sync_all().map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::decoder::Decoder;

    fn job(name: &str, source: &str, settings: Settings) -> Job {
        let gpu = crate::gpu::tests::test_gpu();
        let shader = Arc::new(gpu.compile(source).unwrap_or_else(|e| panic!("{e:?}")));
        let params = crate::shader::pack(&shader.info.params, shader.info.params_size);
        let path = std::env::temp_dir().join(format!("shader-studio-{}-{name}", std::process::id()));
        Job { gpu, shader, params, mouse: [0.0; 4], settings, path }
    }

    fn settings(format: Format) -> Settings {
        Settings { format, width: 322, height: 180, fps: 30, duration: 1.0, start: 0.0, quality: Quality::Good }
    }

    fn wait(p: &Progress) -> Result<(), String> {
        loop {
            if let Some(r) = p.take_result() {
                return r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    // The color depends on time and a uniform: red grows, the rest is constant.
    const RAMP: &str = "struct P { blue: f32, // @default(0.25)
}
@group(0) @binding(1) var<uniform> p: P;
@fragment fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    return vec4f(frame.time, 0.5, p.blue, 1.0);
}";

    #[test]
    fn mp4_round_trip_keeps_timing_and_colour() {
        let job = job("ramp.mp4", RAMP, settings(Format::Mp4));
        let path = job.path.clone();
        wait(&start(job)).unwrap();

        let mut reader = mp4::read_mp4(File::open(&path).unwrap()).unwrap();
        let track = reader.tracks().get(&1).unwrap();
        assert_eq!((track.width(), track.height(), track.sample_count()), (322, 180, 30));
        assert!((track.frame_rate() - 30.0).abs() < 0.01);
        assert_eq!(track.duration().as_millis(), 1000);
        let mut annexb = vec![0, 0, 0, 1];
        annexb.extend(track.sequence_parameter_set().unwrap());
        annexb.extend([0, 0, 0, 1]);
        annexb.extend(track.picture_parameter_set().unwrap());

        let mut decoder = Decoder::new().unwrap();
        let _ = decoder.decode(&annexb);
        for i in 0..30u32 {
            let sample = reader.read_sample(1, i + 1).unwrap().unwrap();
            assert_eq!(sample.is_sync, i == 0);
            let (mut nals, mut rest) = (Vec::new(), &sample.bytes[..]);
            while rest.len() > 4 {
                let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
                nals.extend([0, 0, 0, 1]);
                nals.extend(&rest[4..4 + len]);
                rest = &rest[4 + len..];
            }
            use openh264::formats::YUVSource;
            let image = decoder.decode(&nals).unwrap().expect("the frame must decode");
            let (sy, su, sv) = image.strides();
            let y = (image.y()[90 * sy + 160] as f32 - 16.0) / 219.0;
            let u = (image.u()[45 * su + 80] as f32 - 128.0) / 224.0;
            let v = (image.v()[45 * sv + 80] as f32 - 128.0) / 224.0;
            let rgb = [y + 1.5748 * v, y - 0.1873 * u - 0.4681 * v, y + 1.8556 * u];
            for (got, want) in rgb.iter().zip([i as f32 / 30.0, 0.5, 0.25]) {
                assert!((got - want).abs() < 0.03, "frame {i}: {rgb:?}");
            }
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn png_sequence_is_exact() {
        let mut s = settings(Format::PngSequence);
        (s.width, s.height, s.duration, s.start) = (33, 17, 0.1, 0.5);
        let job = job("png", RAMP, s);
        let path = job.path.clone();
        wait(&start(job)).unwrap();
        assert_eq!(fs::read_dir(&path).unwrap().count(), 3);
        let file = std::io::BufReader::new(File::open(path.join("frame_00001.png")).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        assert_eq!(data.len(), 33 * 17 * 4);
        assert!((data[0] as i32 - 128).abs() <= 1 && (data[2] as i32 - 64).abs() <= 1 && data[3] == 255);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn cancel_leaves_existing_file_untouched() {
        let mut s = settings(Format::Mp4);
        s.duration = 60.0;
        let job = job("cancel.mp4", RAMP, s);
        let path = job.path.clone();
        fs::write(&path, b"old").unwrap();
        let progress = start(job);
        progress.cancel();
        wait(&progress).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert!(!PathBuf::from(format!("{}.part", path.display())).exists());
        fs::remove_file(path).unwrap();
    }

    /// `cargo test --release -- --ignored gallery` renders the example images in docs/.
    #[test]
    #[ignore]
    fn gallery() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
        fs::create_dir_all(&docs).unwrap();
        for (i, (_, source)) in crate::EXAMPLES.iter().enumerate() {
            let mut s = settings(Format::PngSequence);
            (s.width, s.height, s.duration, s.start) = (640, 360, 0.01, 4.0);
            let mut job = job(&format!("gallery-{i}"), source, s);
            job.mouse = [0.5, 0.4, 0.0, 0.0];
            let path = job.path.clone();
            wait(&start(job)).unwrap();
            fs::copy(path.join("frame_00001.png"), docs.join(format!("example-{}.png", i + 1))).unwrap();
            fs::remove_dir_all(path).unwrap();
        }
    }

    /// `cargo test --release -- --ignored --nocapture speed` measures 1080p speed.
    #[test]
    #[ignore]
    fn speed_1080p() {
        let mut s = settings(Format::Mp4);
        (s.width, s.height, s.fps, s.duration) = (1920, 1080, 60, 3.0);
        let job = job("speed.mp4", crate::EXAMPLES[1].1, s);
        let path = job.path.clone();
        let started = std::time::Instant::now();
        wait(&start(job)).unwrap();
        println!("180 frames in {:?}, {} bytes: {}", started.elapsed(), fs::metadata(&path).unwrap().len(), path.display());
    }
}
