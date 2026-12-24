//! Рендер шейдера напряму через wgpu. Один і той самий код малює прев'ю та кадри відео.

use crate::shader::{Analyzed, Diagnostic, VERTEX_ENTRY};
use std::sync::Arc;

/// Шейдер повертає готові до показу (sRGB) значення, як у Shadertoy, тож формат без перетворень.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniform {
    pub resolution: [f32; 2],
    pub time: f32,
    pub delta: f32,
    pub mouse: [f32; 4],
    pub index: u32,
    pub _pad: [u32; 3],
}

/// Спільний для всіх потоків доступ до GPU (усередині лише лічильники посилань).
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    bindings: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
}

pub struct Compiled {
    pub info: Analyzed,
    pipeline: wgpu::RenderPipeline,
}

/// Uniform-буфери одного споживача: прев'ю та експорт не ділять їх між собою.
pub struct Uniforms {
    frame: wgpu::Buffer,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("studio bindings"),
            entries: &[entry(0), entry(1)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("studio layout"),
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        Self { device, queue, bindings, layout }
    }

    pub fn compile(&self, source: &str) -> Result<Compiled, Diagnostic> {
        let info = crate::shader::analyze(source)?;
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("user shader"),
            source: wgpu::ShaderSource::Wgsl(info.wgsl.as_str().into()),
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("user pipeline"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(VERTEX_ENTRY),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(&info.fragment_entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: None,
                    // Альфа лишається 1, щоб прев'ю не просвічувалося.
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let internal = pollster::block_on(internal.pop());
        let error = pollster::block_on(scope.pop()).or(internal);
        match error {
            Some(e) => Err(Diagnostic::general(e.to_string())),
            None => Ok(Compiled { info, pipeline }),
        }
    }

    pub fn uniforms(&self, params_len: usize) -> Uniforms {
        let buffer = |label, size| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame = buffer("frame uniform", size_of::<FrameUniform>() as u64);
        let params = buffer("params uniform", params_len as u64);
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("studio group"),
            layout: &self.bindings,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: params.as_entire_binding() },
            ],
        });
        Uniforms { frame, params, group }
    }

    pub fn encoder(&self) -> wgpu::CommandEncoder {
        self.device.create_command_encoder(&Default::default())
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        shader: &Compiled,
        uniforms: &Uniforms,
        frame: &FrameUniform,
        params: &[u8],
        view: &wgpu::TextureView,
    ) {
        self.queue.write_buffer(&uniforms.frame, 0, bytemuck::bytes_of(frame));
        self.queue.write_buffer(&uniforms.params, 0, params);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("user shader"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &uniforms.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub type CompileResult = (u64, Result<Arc<Compiled>, Diagnostic>);

/// Компілятор у власному потоці: важкий шейдер не пригальмовує набір тексту.
/// Якщо запити накопичилися, виконується лише найновіший.
pub struct Compiler {
    requests: std::sync::mpsc::Sender<(u64, String)>,
    results: std::sync::Mutex<std::sync::mpsc::Receiver<CompileResult>>,
}

impl Compiler {
    pub fn spawn(gpu: Gpu) -> Self {
        let (requests, inbox) = std::sync::mpsc::channel::<(u64, String)>();
        let (outbox, results) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut job) = inbox.recv() {
                while let Ok(newer) = inbox.try_recv() {
                    job = newer;
                }
                let result = gpu.compile(&job.1).map(Arc::new);
                if outbox.send((job.0, result)).is_err() {
                    break;
                }
            }
        });
        Self { requests, results: results.into() }
    }

    pub fn request(&self, id: u64, source: String) {
        let _ = self.requests.send((id, source));
    }

    pub fn poll(&self) -> Option<CompileResult> {
        self.results.lock().unwrap().try_recv().ok()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn test_gpu() -> Gpu {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).expect("потрібен GPU");
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        Gpu::new(device, queue)
    }

    #[test]
    fn compiles_every_example_on_the_real_gpu() {
        let gpu = test_gpu();
        for (name, source) in crate::EXAMPLES {
            if let Err(e) = gpu.compile(source) {
                panic!("{name}: {e:?}");
            }
        }
    }

    #[test]
    fn pipeline_errors_are_reported_not_fatal() {
        // Валідний WGSL, але вхід @location(5) вершинний етап не надає.
        let source = "@fragment fn main(@location(5) a: vec2f) -> @location(0) vec4f { return a.xyxy; }";
        assert!(test_gpu().compile(source).is_err());
    }
}
