//! Code editor: WGSL highlighting, line numbers, error markers, auto-indent.

use crate::shader::Diagnostic;
use crate::theme::{ACCENT, ERROR, TEXT};
use bevy_egui::egui::{self, Color32, FontId, TextFormat, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

const COMMENT: Color32 = Color32::from_rgb(134, 132, 127);
const KEYWORD: Color32 = Color32::from_rgb(203, 166, 236);
const TYPE: Color32 = Color32::from_rgb(130, 192, 228);
const NUMBER: Color32 = Color32::from_rgb(238, 160, 122);
const CALL: Color32 = Color32::from_rgb(168, 210, 158);
const ATTRIBUTE: Color32 = Color32::from_rgb(236, 146, 170);

const KEYWORDS: &[&str] = &[
    "alias", "break", "case", "const", "const_assert", "continue", "continuing", "default", "diagnostic", "discard",
    "else", "enable", "false", "fn", "for", "if", "let", "loop", "override", "requires", "return", "struct", "switch",
    "true", "var", "while",
];

fn is_type(word: &str) -> bool {
    matches!(word, "f32" | "f16" | "i32" | "u32" | "bool" | "array" | "atomic" | "ptr" | "sampler")
        || ["vec2", "vec3", "vec4", "mat2x", "mat3x", "mat4x", "texture_"].iter().any(|p| word.starts_with(p))
}

/// Splits code into colored fragments. Joined together, they give exactly the input text.
fn tokens(source: &str) -> Vec<(&str, Color32)> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let run = |f: &dyn Fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let (len, color) = if rest.starts_with("//") {
            let comment = &rest[..rest.find('\n').unwrap_or(rest.len())];
            // Slider annotations inside comments get their own color.
            let mut tail = comment;
            while let Some(at) = tail.find('@') {
                let name = tail[at + 1..].find(|c| !word(c)).map_or(tail.len(), |n| at + 1 + n);
                out.push((&tail[..at], COMMENT));
                out.push((&tail[at..name], ACCENT));
                tail = &tail[name..];
            }
            out.push((tail, COMMENT));
            rest = &rest[comment.len()..];
            continue;
        } else if rest.starts_with("/*") {
            // Block comments can be nested in WGSL.
            let (mut depth, mut at) = (0, 0);
            loop {
                if rest[at..].starts_with("/*") {
                    depth += 1;
                    at += 2;
                } else if rest[at..].starts_with("*/") {
                    depth -= 1;
                    at += 2;
                } else if let Some(c) = rest[at..].chars().next() {
                    at += c.len_utf8();
                }
                if depth == 0 || at >= rest.len() {
                    break (at, COMMENT);
                }
            }
        } else if first == '@' {
            (1 + rest[1..].find(|c| !word(c)).unwrap_or(rest.len() - 1), ATTRIBUTE)
        } else if first.is_ascii_digit() {
            (run(&|c| word(c) || c == '.'), NUMBER)
        } else if word(first) {
            let len = run(&word);
            let color = match &rest[..len] {
                w if KEYWORDS.contains(&w) => KEYWORD,
                w if is_type(w) => TYPE,
                _ if rest[len..].starts_with('(') => CALL,
                _ => TEXT,
            };
            (len, color)
        } else {
            (run(&|c| !word(c) && !matches!(c, '@' | '/')).max(first.len_utf8()), TEXT)
        };
        out.push((&rest[..len], color));
        rest = &rest[len..];
    }
    out
}

pub fn highlight(source: &str, font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (text, color) in tokens(source) {
        job.append(text, 0.0, TextFormat::simple(font.clone(), color));
    }
    job.wrap.max_width = f32::INFINITY;
    job
}

/// Indentation for a new line: same as the previous one, plus a level after `{`.
fn indent_after(source: &str, cursor: usize) -> String {
    let before: String = source.chars().take(cursor).collect();
    let previous = before.trim_end_matches(['\n', '\r']).rsplit('\n').next().unwrap_or("");
    // If Enter was pressed on an empty line, `previous` may be further up, which is fine too.
    let mut indent: String = previous.chars().take_while(|c| c.is_whitespace()).collect();
    let code = previous.split("//").next().unwrap_or("").trim_end();
    if code.ends_with('{') || code.ends_with('(') {
        indent.push_str("    ");
    }
    indent
}

#[derive(Default)]
pub struct Editor {
    /// Changes with every opened document, so that undo doesn't bring back another file's text.
    pub document: u64,
    /// Line (1-based) to scroll to.
    pub jump_to: Option<usize>,
    cache: Option<(String, Arc<egui::Galley>, f32)>,
}

impl Editor {
    /// Returns `true` if the text has changed.
    pub fn show(&mut self, ui: &mut egui::Ui, source: &mut String, error: Option<&Diagnostic>) -> bool {
        let font = FontId::monospace(13.0);
        let lines = source.split('\n').count();
        let gutter_width = 22.0 + 8.5 * lines.to_string().len().max(2) as f32;
        let full = ui.available_rect_before_wrap();
        let gutter = egui::Rect::from_min_max(full.min, pos2(full.left() + gutter_width, full.bottom()));
        let area = egui::Rect::from_min_max(pos2(gutter.right(), full.top()), full.max);
        ui.allocate_rect(full, egui::Sense::hover());
        let mut changed = false;

        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let id = egui::Id::new(("wgsl editor", self.document));
        let cache = &mut self.cache;
        let jump = self.jump_to.take();
        let scroll = egui::ScrollArea::both().id_salt(id).auto_shrink(false).show(&mut child, |ui| {
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                let scale = ui.ctx().pixels_per_point();
                if let Some((cached, galley, at)) = cache.as_ref()
                    && cached == text.as_str()
                    && *at == scale
                {
                    return galley.clone();
                }
                let galley = ui.painter().layout_job(highlight(text.as_str(), font.clone()));
                *cache = Some((text.as_str().to_string(), galley.clone(), scale));
                galley
            };
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.any());
            let mut output = egui::TextEdit::multiline(source)
                .id(id)
                .code_editor()
                .frame(egui::Frame::NONE.inner_margin(4))
                .desired_width(f32::INFINITY)
                .min_size(area.size())
                .layouter(&mut layouter)
                .show(ui);
            changed = output.response.response.changed();

            if changed
                && enter
                && let Some(range) = output.state.cursor.char_range()
                && range.primary == range.secondary
            {
                let indent = indent_after(source, range.primary.index.into());
                if !indent.is_empty() {
                    let at: usize = range.primary.index.into();
                    egui::TextBuffer::insert_text(source, &indent, at.into());
                    let cursor = egui::text::CCursor::new(at + indent.chars().count());
                    output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                    output.state.clone().store(ui.ctx(), id);
                }
            }

            let row = |line: usize| {
                output.galley.rows.get(line - 1).map(|r| r.rect().translate(output.galley_pos.to_vec2()))
            };
            if let Some(rect) = jump.and_then(row) {
                ui.scroll_to_rect(rect.expand2(vec2(0.0, 60.0)), None);
                ui.memory_mut(|m| m.request_focus(id));
                let line = jump.unwrap();
                let offset: usize = source.split('\n').take(line - 1).map(|l| l.chars().count() + 1).sum();
                let column = error.filter(|e| e.line == Some(line)).map_or(0, |e| {
                    let text = source.split('\n').nth(line - 1).unwrap_or("");
                    text.char_indices().take_while(|(at, _)| at + 1 < e.column).count()
                });
                let cursor = egui::text::CCursor::new(offset + column);
                output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                output.state.clone().store(ui.ctx(), id);
            }
            if let Some(rect) = error.and_then(|e| e.line).and_then(row) {
                let band = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
                ui.painter().rect_filled(band, 0.0, ERROR.gamma_multiply(0.13));
            }
            // The line with the cursor gets a barely visible highlight.
            let focused = ui.memory(|m| m.has_focus(id));
            let current = output.state.cursor.char_range().filter(|_| focused).map(|r| {
                let index: usize = r.primary.index.into();
                source.chars().take(index).filter(|c| *c == '\n').count() + 1
            });
            if let Some(rect) = current.and_then(row) {
                let band = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
                ui.painter().rect_filled(band, 0.0, Color32::from_white_alpha(9));
            }
            (output.galley, output.galley_pos, current)
        });

        // Line numbers stay in place during horizontal scrolling.
        let (galley, origin, current) = scroll.inner;
        let painter = ui.painter().with_clip_rect(gutter.intersect(ui.clip_rect()));
        for (i, row) in galley.rows.iter().enumerate() {
            let rect = row.rect().translate(origin.to_vec2());
            if rect.bottom() < gutter.top() || rect.top() > gutter.bottom() {
                continue;
            }
            let failed = error.is_some_and(|e| e.line == Some(i + 1));
            let color = match current {
                _ if failed => ERROR,
                Some(line) if line == i + 1 => TEXT,
                _ => COMMENT.gamma_multiply(0.75),
            };
            let at = pos2(gutter.right() - 8.0, rect.center().y);
            painter.text(at, egui::Align2::RIGHT_CENTER, i + 1, FontId::monospace(11.5), color);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_cover_the_text_exactly() {
        let tricky = "a/b /* x /* y */ z */ // @range(0,1) кінець\n@fragment fn main() { 1.5e3 / 2u } /* незакритий ї";
        let all = crate::EXAMPLES.iter().map(|e| e.1).chain([tricky, "", "@", "/", "/*", "ї"]);
        for source in all {
            let joined: String = tokens(source).iter().map(|t| t.0).collect();
            assert_eq!(joined, source);
        }
        assert!(tokens(tricky).contains(&("/* x /* y */ z */", COMMENT)));
        assert!(tokens(tricky).contains(&("@range", ACCENT)));
    }

    #[test]
    fn indentation_follows_braces() {
        let source = "fn main() {\n";
        assert_eq!(indent_after(source, source.chars().count()), "    ");
        let source = "    let ї = 1;\n";
        assert_eq!(indent_after(source, source.chars().count()), "    ");
    }
}
