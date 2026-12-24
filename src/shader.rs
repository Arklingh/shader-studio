//! WGSL analysis: naga validation, uniform struct reflection and slider annotations.

use crate::i18n::tr;
use naga::{AddressSpace, ScalarKind, ShaderStage, TypeInner};

/// Appended AFTER the user's code, so that line numbers in errors match the editor
/// (declaration order doesn't matter in WGSL).
const PRELUDE: &str = r#"
struct Frame {
    resolution: vec2<f32>,
    time: f32,
    delta: f32,
    mouse: vec4<f32>,
    index: u32,
}
@group(0) @binding(0) var<uniform> frame: Frame;

struct StudioVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn studio_vertex(@builtin(vertex_index) i: u32) -> StudioVertexOutput {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return StudioVertexOutput(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), p);
}
"#;

pub const VERTEX_ENTRY: &str = "studio_vertex";

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    /// 1-based line number; `None` if the error isn't tied to the user's code.
    pub line: Option<usize>,
    pub column: usize,
    pub message: String,
}

impl Diagnostic {
    pub fn general(message: impl Into<String>) -> Self {
        Self { line: None, column: 0, message: message.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    F32,
    I32,
    U32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Widget {
    Slider { min: f64, max: f64, step: f64 },
    Color,
    Toggle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub scalar: Scalar,
    /// Number of components, 1..=4.
    pub size: usize,
    pub offset: usize,
    pub widget: Widget,
    pub default: [f64; 4],
    pub value: [f64; 4],
    /// Line (0-based) where `@default(...)` can be written.
    line: Option<usize>,
}

/// A validated shader, ready for pipeline creation.
#[derive(Clone, Debug)]
pub struct Analyzed {
    pub wgsl: String,
    pub fragment_entry: String,
    pub params: Vec<Param>,
    pub params_size: usize,
    /// Fields that have no widget (matrices, arrays, nested structs).
    pub unsupported: Vec<String>,
}

pub fn analyze(source: &str) -> Result<Analyzed, Diagnostic> {
    let wgsl = format!("{source}\n{PRELUDE}");
    let user_lines = source.lines().count().max(1);
    let locate = |loc: Option<naga::SourceLocation>, message: String| {
        let line = loc.map(|l| l.line_number as usize);
        Diagnostic {
            line: line.filter(|l| *l <= user_lines),
            column: loc.map_or(0, |l| l.line_position as usize),
            message,
        }
    };

    let module = naga::front::wgsl::parse_str(&wgsl).map_err(|e| {
        let mut message = e.message().to_string();
        for note in e.notes() {
            message.push_str("\n");
            message.push_str(note);
        }
        // A name clash may point at the prelude: take the first label inside the user's code.
        let loc = e
            .labels()
            .map(|(span, _)| span.location(&wgsl))
            .find(|l| l.line_number as usize <= user_lines)
            .or_else(|| e.location(&wgsl));
        locate(loc, message)
    })?;

    use naga::valid::{Capabilities, ValidationFlags, Validator};
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .map_err(|e| {
            let mut message = e.as_inner().to_string();
            let mut cause = std::error::Error::source(e.as_inner());
            while let Some(c) = cause {
                message.push_str(&format!("\n{c}"));
                cause = c.source();
            }
            // The narrowest span usually points at the actual error.
            let loc = e
                .spans()
                .filter(|(span, _)| span.is_defined())
                .min_by_key(|(span, _)| span.to_range().map_or(usize::MAX, |r| r.len()))
                .map(|(span, _)| span.location(&wgsl));
            locate(loc, message)
        })?;

    let fragment_entry = module
        .entry_points
        .iter()
        .find(|e| e.stage == ShaderStage::Fragment)
        .map(|e| e.name.clone())
        .ok_or_else(|| Diagnostic::general(tr("Немає точки входу: додайте функцію з атрибутом @fragment", "No entry point: add a function with the @fragment attribute")))?;

    let mut params = Vec::new();
    let mut unsupported = Vec::new();
    let mut params_size = 0;
    for (handle, var) in module.global_variables.iter() {
        let Some(binding) = &var.binding else { continue };
        if (binding.group, binding.binding) == (0, 0) && var.name.as_deref() == Some("frame") {
            continue;
        }
        let loc = module.global_variables.get_span(handle).location(&wgsl);
        if (binding.group, binding.binding) != (0, 1) || var.space != AddressSpace::Uniform {
            return Err(locate(
                Some(loc),
                format!(
                    "{} @group({}) @binding({}). {}",
                    tr("Не підтримується ресурс", "Unsupported resource"),
                    binding.group,
                    binding.binding,
                    tr(
                        "Доступний лише @group(0) @binding(1) var<uniform>; @binding(0) зайнятий вбудованим frame",
                        "Only @group(0) @binding(1) var<uniform> is available; @binding(0) is taken by the built-in frame"
                    )
                ),
            ));
        }
        let ty = &module.types[var.ty];
        let TypeInner::Struct { members, span } = &ty.inner else {
            return Err(locate(Some(loc), tr("Uniform-параметри мають бути структурою", "Uniform parameters must be a struct").into()));
        };
        if !params.is_empty() || params_size != 0 {
            return Err(locate(Some(loc), tr("Дозволено лише одну структуру параметрів", "Only one parameter struct is allowed").into()));
        }
        params_size = *span as usize;
        let fields = scan_fields(source, ty.name.as_deref().unwrap_or(""));
        for member in members {
            let name = member.name.clone().unwrap_or_default();
            let (scalar, size) = match module.types[member.ty].inner {
                TypeInner::Scalar(s) => (s, 1),
                TypeInner::Vector { size, scalar } => (scalar, size as usize),
                _ => {
                    unsupported.push(name);
                    continue;
                }
            };
            let scalar = match (scalar.kind, scalar.width) {
                (ScalarKind::Float, 4) => Scalar::F32,
                (ScalarKind::Sint, 4) => Scalar::I32,
                (ScalarKind::Uint, 4) => Scalar::U32,
                _ => {
                    unsupported.push(name);
                    continue;
                }
            };
            let field = fields.iter().find(|f| f.name == name);
            params.push(build_param(name, scalar, size, member.offset as usize, field));
        }
    }

    Ok(Analyzed { wgsl, fragment_entry, params, params_size, unsupported })
}

struct Field {
    name: String,
    line: usize,
    /// Whether this is the only field on its line (then an annotation can be appended safely).
    alone: bool,
    directives: Vec<(String, Vec<f64>)>,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Finds the fields of struct `name` in the text, with annotations from `// @range(..)` comments.
fn scan_fields(source: &str, name: &str) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut inside = false;
    for (line, text) in source.lines().enumerate() {
        let (mut code, comment) = text.split_once("//").unwrap_or((text, ""));
        if !inside {
            let header = code.trim_start().strip_prefix("struct").map(str::trim_start);
            let Some(rest) = header.and_then(|h| h.strip_prefix(name)) else { continue };
            if rest.starts_with(is_ident) {
                continue;
            }
            inside = true;
            code = rest.trim_start().trim_start_matches('{');
        }
        let (body, end) = match code.split_once('}') {
            Some((body, _)) => (body, true),
            None => (code, false),
        };
        let names: Vec<&str> = body
            .split(',')
            .filter_map(|segment| segment.split_once(':'))
            .filter_map(|(left, _)| left.trim_end().rsplit(|c| !is_ident(c)).next())
            .filter(|n| !n.is_empty())
            .collect();
        for n in &names {
            fields.push(Field {
                name: n.to_string(),
                line,
                alone: names.len() == 1 && !end,
                directives: parse_directives(comment),
            });
        }
        if end {
            break;
        }
    }
    fields
}

/// `@range(0, 4) @default(1)` → `[("range", [0, 4]), ("default", [1])]`.
fn parse_directives(comment: &str) -> Vec<(String, Vec<f64>)> {
    comment
        .split('@')
        .skip(1)
        .map(|chunk| {
            let name: String = chunk.chars().take_while(|c| is_ident(*c)).collect();
            let args = chunk[name.len()..]
                .trim_start()
                .strip_prefix('(')
                .and_then(|a| a.split_once(')'))
                .map(|(a, _)| a.split(',').filter_map(|n| n.trim().parse().ok()).collect())
                .unwrap_or_default();
            (name, args)
        })
        .collect()
}

fn build_param(name: String, scalar: Scalar, size: usize, offset: usize, field: Option<&Field>) -> Param {
    let directives = field.map_or(&[][..], |f| &f.directives);
    let args = |key: &str| directives.iter().find(|(n, _)| n == key).map(|(_, a)| a.as_slice());

    let (min, max) = match args("range") {
        Some([a, b, ..]) if a.is_finite() && b.is_finite() && a < b => (*a, *b),
        _ if scalar == Scalar::F32 => (0.0, 1.0),
        _ => (0.0, 10.0),
    };
    let step = match args("step") {
        Some([s, ..]) if *s > 0.0 => *s,
        _ => 0.0,
    };
    let widget = if args("color").is_some() && scalar == Scalar::F32 && size >= 3 {
        Widget::Color
    } else if args("toggle").is_some() && size == 1 {
        Widget::Toggle
    } else {
        Widget::Slider { min, max, step }
    };
    let mut default = match widget {
        Widget::Color => [1.0; 4],
        Widget::Toggle => [0.0; 4],
        Widget::Slider { .. } => [0f64.clamp(min, max); 4],
    };
    match args("default") {
        Some([single]) => default = [*single; 4],
        Some(many) => default.iter_mut().zip(many).for_each(|(d, v)| *d = *v),
        None => {}
    }
    Param {
        name,
        scalar,
        size,
        offset,
        widget,
        default,
        value: default,
        line: field.filter(|f| f.alone).map(|f| f.line),
    }
}

/// Carries the values set by the user over to a freshly compiled parameter set.
/// If `@default` was changed in the code, the code wins.
pub fn carry_values(old: &[Param], new: &mut [Param]) {
    for param in new {
        let previous = old
            .iter()
            .find(|o| o.name == param.name && o.scalar == param.scalar && o.size == param.size);
        if let Some(o) = previous.filter(|o| o.default == param.default) {
            param.value = o.value;
        }
    }
}

/// Packs values into uniform buffer bytes according to the WGSL layout.
pub fn pack(params: &[Param], size: usize) -> Vec<u8> {
    let mut bytes = vec![0; size.max(16).next_multiple_of(16)];
    for p in params {
        for i in 0..p.size {
            let raw = match p.scalar {
                Scalar::F32 => (p.value[i] as f32).to_le_bytes(),
                Scalar::I32 => (p.value[i].round() as i32).to_le_bytes(),
                Scalar::U32 => (p.value[i].round() as u32).to_le_bytes(),
            };
            let at = p.offset + i * 4;
            bytes[at..at + 4].copy_from_slice(&raw);
        }
    }
    bytes
}

/// Writes the current slider values to the code as `@default(...)`.
pub fn write_defaults(source: &str, params: &[Param]) -> String {
    let mut lines: Vec<String> = source.split('\n').map(str::to_string).collect();
    for p in params {
        let Some(line) = p.line.and_then(|l| lines.get_mut(l)) else { continue };
        if p.value == p.default {
            continue;
        }
        let same = p.value[..p.size].iter().all(|v| *v == p.value[0]);
        let shown = if same { 1 } else { p.size };
        let values: Vec<String> = p.value[..shown].iter().map(|v| format_number(*v)).collect();
        let directive = format!("@default({})", values.join(", "));

        let comment_at = line.find("//");
        let existing = comment_at.and_then(|c| line[c..].find("@default(").map(|d| c + d));
        if let Some(start) = existing {
            if let Some(end) = line[start..].find(')') {
                line.replace_range(start..=start + end, &directive);
            }
        } else {
            let carriage = line.ends_with('\r');
            let text = line.trim_end().to_string();
            let separator = if comment_at.is_some() { " " } else { " // " };
            *line = format!("{text}{separator}{directive}{}", if carriage { "\r" } else { "" });
        }
    }
    lines.join("\n")
}

fn format_number(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "struct Params {
    speed: f32, // @range(0, 4) @default(1.5)
    tint: vec3f, // @color @default(1, 0.5, 0.25)
    count: i32, // @range(-3, 8) @default(-2)
    on: u32, // @toggle @default(1)
    plain: vec2<f32>,
    m: mat2x2f,
}
@group(0) @binding(1) var<uniform> params: Params;
@fragment fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    return vec4f(params.tint * params.speed, 1.0);
}";

    #[test]
    fn reflects_params_with_annotations() {
        let a = analyze(SRC).unwrap();
        assert_eq!(a.fragment_entry, "main");
        assert_eq!(a.unsupported, ["m"]);
        let names: Vec<_> = a.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["speed", "tint", "count", "on", "plain"]);
        assert_eq!(a.params[0].widget, Widget::Slider { min: 0.0, max: 4.0, step: 0.0 });
        assert_eq!(a.params[1].widget, Widget::Color);
        assert_eq!(a.params[1].offset, 16); // vec3 is aligned to 16
        assert_eq!(a.params[3].widget, Widget::Toggle);
    }

    #[test]
    fn packs_with_wgsl_layout() {
        let a = analyze(SRC).unwrap();
        let bytes = pack(&a.params, a.params_size);
        assert_eq!(bytes[0..4], 1.5f32.to_le_bytes());
        assert_eq!(bytes[20..24], 0.5f32.to_le_bytes());
        assert_eq!(bytes[28..32], (-2i32).to_le_bytes());
        assert_eq!(bytes[32..36], 1u32.to_le_bytes());
    }

    #[test]
    fn error_lines_match_the_editor() {
        let parse = analyze("// один\n// два\nfn broken( {}\n").unwrap_err();
        assert_eq!(parse.line, Some(3));
        let types = "@fragment fn main() -> @location(0) vec4f {\n    let x: f32 = 1u;\n    return vec4f(x);\n}";
        assert_eq!(analyze(types).unwrap_err().line, Some(2));
        let clash = "var<private> a: f32;\nstruct Frame { x: f32 }\n@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }";
        assert_eq!(analyze(clash).unwrap_err().line, Some(2));
    }

    #[test]
    fn rejects_missing_entry_and_foreign_bindings() {
        assert!(analyze("fn f() {}").unwrap_err().message.contains("@fragment"));
        let src = "@group(1) @binding(0) var t: texture_2d<f32>;\n@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }";
        assert_eq!(analyze(src).unwrap_err().line, Some(1));
    }

    #[test]
    fn values_survive_recompile_until_default_changes() {
        let mut old = analyze(SRC).unwrap().params;
        old[0].value[0] = 3.0;
        old[2].value[0] = 5.0;
        let mut new = analyze(&SRC.replace("@default(-2)", "@default(4)")).unwrap().params;
        carry_values(&old, &mut new);
        assert_eq!(new[0].value[0], 3.0);
        assert_eq!(new[2].value[0], 4.0);
    }

    #[test]
    fn writes_values_back_and_reads_them_again() {
        let mut params = analyze(SRC).unwrap().params;
        params[0].value[0] = 2.25;
        params[1].value = [0.1, 0.2, 0.3, 1.0];
        params[4].value = [0.5, 0.75, 0.0, 0.0];
        let text = write_defaults(SRC, &params);
        assert_eq!(text.lines().count(), SRC.lines().count());
        let again = analyze(&text).unwrap().params;
        assert_eq!(again[0].value[0], 2.25);
        assert_eq!(again[1].value[..3], [0.1, 0.2, 0.3]);
        assert_eq!(again[4].value[..2], [0.5, 0.75]);
        assert_eq!(again[2].value[0], -2.0);
    }

    #[test]
    fn bundled_shaders_are_valid() {
        for (name, source) in crate::EXAMPLES {
            let result = analyze(source);
            assert!(result.is_ok(), "{name}: {result:?}");
        }
    }
}
