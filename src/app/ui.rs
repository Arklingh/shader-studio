//! Window layout, dialogs and notifications.

use super::*;
use crate::editor;
use crate::theme::{self, CARD, ERROR, GAP, Icon, MUTED, TEXT, Tone, action_button, icon_button, muted, strong};
use bevy_egui::egui::{Align, Align2, Color32, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers, Order, Panel, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

/// Height of card headers: shared, so that they line up.
const HEADER: f32 = 44.0;

const NOTICE_TIME: Duration = Duration::from_secs(8);

fn header(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin::symmetric(14, 0)).show(ui, |ui| {
        ui.set_height(HEADER);
        ui.with_layout(Layout::left_to_right(Align::Center), add);
    });
}

fn right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), add);
}

impl Studio {
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.picking || self.confirm.is_some() {
            return;
        }
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.save_as();
        } else if hit(Modifiers::COMMAND, Key::S) {
            self.save();
        } else if hit(Modifiers::COMMAND, Key::O) {
            self.attempt(Action::Open);
        } else if hit(Modifiers::COMMAND, Key::E) {
            self.export_open = true;
        }
        if hit(Modifiers::NONE, Key::F1) {
            self.help_open = !self.help_open;
        }
        if hit(Modifiers::NONE, Key::F5) {
            self.restart();
        }
        if hit(Modifiers::NONE, Key::F6) {
            self.playing = !self.playing;
        }
        if hit(Modifiers::NONE, Key::F11) {
            self.maximized = !self.maximized;
        }
    }

    pub(super) fn ui(&mut self, ctx: &egui::Context) {
        let mut root = Ui::new(
            ctx.clone(),
            "studio".into(),
            egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect()),
        );
        if self.picking {
            root.disable();
        }
        root.painter().rect_filled(root.max_rect(), 0.0, theme::BACKGROUND);
        let gap = GAP as i8;
        // The gap between cards belongs to the side panels: it is also their drag handle.
        let side = |m: Margin| Frame::new().outer_margin(Margin { bottom: gap, ..m });

        if self.maximized {
            egui::CentralPanel::default().frame(Frame::new()).show(&mut root, |ui| self.stage(ui, false));
        } else {
            Panel::top("toolbar")
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin::symmetric(gap, 7)))
                .show(&mut root, |ui| self.toolbar(ui));
            let width = root.available_width();
            Panel::left("code")
                .show_separator_line(false)
                .resizable(true)
                .default_size(width * 0.41)
                .size_range(300.0..=(width - 640.0).max(300.0))
                .frame(side(Margin { left: gap, ..Margin::ZERO }))
                .show(&mut root, |ui| theme::card().show(ui, |ui| self.code(ui)));
            Panel::right("params")
                .show_separator_line(false)
                .resizable(true)
                .default_size(280.0)
                .size_range(240.0..=400.0)
                .frame(side(Margin { right: gap, ..Margin::ZERO }))
                .show(&mut root, |ui| theme::card().show(ui, |ui| self.controls(ui)));
            egui::CentralPanel::default()
                .frame(side(Margin::symmetric(gap, 0)))
                .show(&mut root, |ui| theme::card().show(ui, |ui| self.stage(ui, true)));
        }

        self.gallery(ctx);
        self.export_dialog(ctx);
        self.help_window(ctx);
        self.confirm_dialog(ctx);
        self.toasts(ctx);
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if action_button(ui, Icon::Grid, tr("Приклади", "Examples"), Tone::Quiet).clicked() {
                self.gallery_open = true;
            }
            if action_button(ui, Icon::Folder, tr("Відкрити", "Open"), Tone::Quiet).on_hover_text("Ctrl+O").clicked() {
                self.attempt(Action::Open);
            }
            let save = action_button(ui, Icon::Save, tr("Зберегти", "Save"), Tone::Quiet);
            if save.on_hover_text(tr("Ctrl+S\nЗберегти як: Ctrl+Shift+S", "Ctrl+S\nSave as: Ctrl+Shift+S")).clicked() {
                self.save();
            }
            right(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if action_button(ui, Icon::Film, tr("Експорт", "Export"), Tone::Primary).on_hover_text("Ctrl+E").clicked() {
                    self.export_open = true;
                }
                if icon_button(ui, Icon::Help, tr("Довідка", "Help"), "F1").clicked() {
                    self.help_open = !self.help_open;
                }
                let mut lang = i18n::current();
                // Width of the two segments: a right-to-left layout needs the space reserved up front.
                ui.allocate_ui_with_layout(vec2(94.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
                    theme::segmented(ui, &mut lang, &[(Lang::Uk, "УК"), (Lang::En, "EN")]);
                });
                if lang != i18n::current() {
                    self.switch_language(lang);
                }
            });
        });
    }

    // ------------------------------------------------------------ code

    fn code(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        header(ui, |ui| {
            let (color, state) = if self.held {
                (ERROR, tr("Не запущено", "Not running"))
            } else if self.error.is_some() {
                (ERROR, tr("Помилка", "Error"))
            } else if self.shader.is_none() {
                (MUTED, tr("Компіляція", "Compiling"))
            } else {
                (theme::GOOD, tr("Працює", "Running"))
            };
            right(ui, |ui| {
                ui.scope(|ui| {
                    // Right to left: the label first, then the dot.
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(muted(state));
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, color);
                });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let path = self.path.as_ref().map_or(tr("Ще не збережено у файл", "Not saved to a file yet").into(), |p| p.display().to_string());
                    ui.add(egui::Label::new(strong(self.name())).truncate()).on_hover_text(path);
                    if self.dirty() {
                        ui.label(muted(tr("змінено", "edited")));
                    }
                });
            });
        });
        if let Some(error) = self.error.clone() {
            Panel::bottom("error")
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin::same(8)))
                .show(ui, |ui| self.error_card(ui, &error));
        }
        if self.editor.show(ui, &mut self.source, self.error.as_ref()) {
            self.touched();
        }
    }

    fn error_card(&mut self, ui: &mut Ui, error: &Diagnostic) {
        Frame::new().fill(Color32::from_rgb(56, 29, 28)).corner_radius(8).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if let Some(line) = error.line {
                    let place = strong(format!("{} {line}, {} {}", tr("Рядок", "Line"), tr("позиція", "column"), error.column)).color(ERROR);
                    if ui.link(place).on_hover_text(tr("Перейти до помилки", "Go to the error")).clicked() {
                        self.editor.jump_to = Some(line);
                    }
                }
                ui.add(egui::Label::new(RichText::new(&error.message).monospace().color(TEXT)).wrap());
            });
        });
    }

    // ------------------------------------------------------------ preview

    fn stage(&mut self, ui: &mut Ui, framed: bool) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let split = full.bottom() - HEADER;
        let picture = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), split));
        let bar = egui::Rect::from_min_max(egui::pos2(full.left(), split), full.max);
        self.picture(ui, picture, framed);
        if !framed {
            ui.painter().rect_filled(bar, 0.0, CARD);
        }
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        header(&mut ui, |ui| self.transport(ui));
    }

    fn picture(&mut self, ui: &mut Ui, area: egui::Rect, framed: bool) {
        let corners = if framed { theme::card_top() } else { egui::CornerRadius::ZERO };
        ui.painter().rect_filled(area, corners, Color32::from_gray(8));
        if self.held {
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(24.0)));
            ui.vertical_centered(|ui| {
                ui.add_space((area.height() * 0.5 - 100.0).max(0.0));
                ui.label(theme::heading(tr("Минулий сеанс завершився аварійно", "The last session crashed")));
                ui.label(muted(tr("Можливо, шейдер перевантажив відеокарту. Код відновлено: перевірте цикли, перш ніж запускати.", "The shader may have overloaded the GPU. Your code is restored: check the loops before running it.")));
                ui.add_space(8.0);
                if action_button(ui, Icon::Play, tr("Запустити шейдер", "Run shader"), Tone::Primary).clicked() {
                    self.held = false;
                    self.compile_at = Some(Instant::now());
                }
            });
            return;
        }
        let mut size = area.size().max(vec2(16.0, 16.0));
        if self.export_aspect {
            let aspect = self.settings.width as f32 / self.settings.height.max(1) as f32;
            size = vec2(size.x.min(size.y * aspect), size.y.min(size.x / aspect));
        }
        let rect = egui::Rect::from_center_size(area.center(), size);
        let pixels = size * ui.ctx().pixels_per_point() * self.scale;
        let limit = self.gpu.device.limits().max_texture_dimension_2d;
        self.size = UVec2::new(pixels.x.round() as u32, pixels.y.round() as u32).clamp(UVec2::ONE, UVec2::splat(limit));

        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let pressed = response.is_pointer_button_down_on();
        self.mouse[2] = pressed as u32 as f32;
        if let Some(at) = response.interact_pointer_pos().filter(|_| pressed) {
            self.mouse[0] = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            self.mouse[1] = (1.0 - (at.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        }
        if self.shader.is_some() {
            // Round the corners only when the picture fills the card edge to edge.
            let corners = if self.export_aspect { egui::CornerRadius::ZERO } else { corners };
            egui::Image::from_texture((self.texture, rect.size())).corner_radius(corners).paint_at(ui, rect);
        }
    }

    fn transport(&mut self, ui: &mut Ui) {
        let (roomy, narrow) = (ui.available_width() > 470.0, ui.available_width() < 360.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        let (icon, name) = if self.playing { (Icon::Pause, tr("Пауза", "Pause")) } else { (Icon::Play, tr("Грати", "Play")) };
        if icon_button(ui, icon, name, "F6").clicked() {
            self.playing = !self.playing;
        }
        if icon_button(ui, Icon::Restart, tr("Спочатку", "Restart"), "F5").clicked() {
            self.restart();
        }
        let time = egui::DragValue::new(&mut self.time)
            .range(0.0..=f64::MAX)
            .speed(0.02)
            .fixed_decimals(2)
            .suffix(tr(" с", " s"));
        ui.add_sized([if narrow { 58.0 } else { 80.0 }, 28.0], time).on_hover_text(tr("Час шейдера: тягніть, щоб перемотати", "Shader time: drag to scrub"));

        right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (icon, name) =
                if self.maximized { (Icon::Collapse, tr("Показати панелі", "Show panels")) } else { (Icon::Expand, tr("Лише прев'ю", "Preview only")) };
            if icon_button(ui, icon, name, "F11").clicked() {
                self.maximized = !self.maximized;
            }
            egui::ComboBox::from_id_salt("scale")
                .width(if narrow { 50.0 } else { 72.0 })
                .selected_text(format!("{:.0}%", self.scale * 100.0))
                .show_ui(ui, |ui| {
                    for s in [0.25, 0.5, 0.75, 1.0, 1.5, 2.0] {
                        ui.selectable_value(&mut self.scale, s, format!("{:.0}%", s * 100.0));
                    }
                })
                .response
                .on_hover_text(tr("Роздільність прев'ю: зменште для важких шейдерів", "Preview resolution: lower it for heavy shaders"));
            let hint = tr("Показувати прев'ю в пропорціях експорту", "Show the preview in the export aspect ratio");
            let ratio = if narrow {
                let slot = ui.painter().add(egui::Shape::Noop);
                let button = icon_button(ui, Icon::Film, hint, "");
                if self.export_aspect {
                    let fill = ui.visuals().selection.bg_fill;
                    ui.painter().set(slot, egui::Shape::rect_filled(button.rect, 7, fill));
                }
                button
            } else {
                ui.selectable_label(self.export_aspect, tr("Як у відео", "Match export")).on_hover_text(hint)
            };
            if ratio.clicked() {
                self.export_aspect = !self.export_aspect;
            }
            if roomy {
                ui.add_space(6.0);
                ui.label(muted(format!("{}×{}   {:.0} FPS", self.size.x, self.size.y, self.fps)));
            }
        });
    }

    // ------------------------------------------------------------ parameters

    fn controls(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let changed = self.params.iter().any(|p| p.value != p.default);
        header(ui, |ui| {
            ui.label(strong(tr("Параметри", "Parameters")));
            right(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // Parameter lines are only valid for the code they were read from.
                let current = self.error.is_none() && !self.compiling && self.compile_at.is_none();
                ui.add_enabled_ui(changed && current, |ui| {
                    if icon_button(ui, Icon::Code, tr("Записати значення у код", "Write values to the code"), "").clicked() {
                        self.source = shader::write_defaults(&self.source, &self.params);
                        self.touched();
                    }
                });
                ui.add_enabled_ui(changed, |ui| {
                    if icon_button(ui, Icon::Reset, tr("Скинути всі", "Reset all"), "").clicked() {
                        self.params.iter_mut().for_each(|p| p.value = p.default);
                    }
                });
            });
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 14, right: 14, top: 2, bottom: 14 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if self.params.is_empty() && !self.held {
                    ui.label(muted(if self.shader.is_some() {
                        tr("Оголосіть у коді структуру uniform-змінних, і тут з'являться слайдери. Зразок є в довідці.", "Declare a uniform struct in the code, and sliders will appear here. See Help for a sample.")
                    } else {
                        tr("Слайдери з'являться, щойно шейдер скомпілюється без помилок.", "Sliders will appear once the shader compiles without errors.")
                    }));
                    ui.add_space(8.0);
                    if self.shader.is_some() && ui.button(tr("Відкрити довідку", "Open help")).clicked() {
                        self.help_open = true;
                    }
                }
                for param in &mut self.params {
                    param_row(ui, param);
                    ui.add_space(10.0);
                }
                if let Some(shader) = self.shader.as_ref().filter(|s| !s.info.unsupported.is_empty()) {
                    ui.label(muted(format!("{} {}", tr("Без слайдера (завжди 0):", "No slider (always 0):"), shader.info.unsupported.join(", "))));
                }
            });
        });
    }

    // ------------------------------------------------------------ dialogs

    fn gallery(&mut self, ctx: &egui::Context) {
        if !self.gallery_open {
            return;
        }
        if self.thumbnails.is_empty() {
            self.thumbnails = THUMBNAILS.iter().enumerate().map(|(i, png)| thumbnail(ctx, i, png)).collect();
        }
        let mut picked = None;
        let mut close = false;
        let modal = dialog(ctx, "gallery", |ui| {
            close = dialog_title(ui, tr("Почати з прикладу", "Start from an example"));
            egui::Grid::new("examples").spacing([12.0, 12.0]).show(ui, |ui| {
                for (i, (en, _)) in EXAMPLES.iter().enumerate() {
                    let name = tr(EXAMPLES_UK[i], en);
                    if example_card(ui, name, &self.thumbnails[i]).clicked() {
                        picked = Some(i);
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        if close || picked.is_some() || modal.should_close() {
            self.gallery_open = false;
        }
        if let Some(i) = picked {
            self.attempt(Action::Example(i));
        }
    }

    fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_open {
            return;
        }
        let mut close = false;
        let mut go = false;
        let modal = dialog(ctx, "export", |ui| {
            ui.set_width(430.0);
            close = dialog_title(ui, tr("Експорт", "Export"));
            let s = &mut self.settings;
            egui::Grid::new("export").num_columns(2).min_col_width(96.0).spacing([16.0, 12.0]).show(ui, |ui| {
                ui.label(muted(tr("Формат", "Format")));
                theme::segmented(ui, &mut s.format, &[(Format::Mp4, tr("Відео MP4", "MP4 video")), (Format::PngSequence, tr("Кадри PNG", "PNG frames"))]);
                ui.end_row();

                ui.label(muted(tr("Пропорції", "Aspect ratio")));
                let short = s.width.min(s.height);
                let mut ratio = [(16, 9), (4, 3), (1, 1), (9, 16)]
                    .into_iter()
                    .find(|(w, h)| s.width.abs_diff(size_for((*w, *h), short).0) < 2 && s.height.abs_diff(size_for((*w, *h), short).1) < 2)
                    .unwrap_or((0, 0));
                let before = ratio;
                theme::segmented(ui, &mut ratio, &[((16, 9), "16:9"), ((4, 3), "4:3"), ((1, 1), "1:1"), ((9, 16), "9:16")]);
                if ratio != before {
                    (s.width, s.height) = size_for(ratio, short.min(export::MAX_SHORT_SIDE));
                }
                ui.end_row();

                ui.label(muted(tr("Роздільність", "Resolution")));
                let mut side = short;
                theme::segmented(ui, &mut side, &[(720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")]);
                if side != short {
                    let shape = if ratio == (0, 0) { (16, 9) } else { ratio };
                    (s.width, s.height) = size_for(shape, side);
                }
                ui.end_row();

                ui.label(muted(tr("Точний розмір", "Exact size")));
                ui.horizontal(|ui| {
                    let range = 16..=export::MAX_LONG_SIDE;
                    ui.add_sized([72.0, 28.0], egui::DragValue::new(&mut s.width).range(range.clone()));
                    ui.label(muted("×"));
                    ui.add_sized([72.0, 28.0], egui::DragValue::new(&mut s.height).range(range));
                });
                ui.end_row();

                ui.label(muted(tr("Кадрів за секунду", "Frame rate")));
                theme::segmented(ui, &mut s.fps, &[(24, "24"), (25, "25"), (30, "30"), (60, "60")]);
                ui.end_row();

                ui.label(muted(tr("Тривалість", "Duration")));
                ui.horizontal(|ui| {
                    ui.add_sized([72.0, 28.0], egui::DragValue::new(&mut s.duration).range(0.1..=600.0).speed(0.1).suffix(tr(" с", " s")));
                    ui.add_space(8.0);
                    ui.label(muted(tr("починаючи з", "starting at")));
                    ui.add_sized([72.0, 28.0], egui::DragValue::new(&mut s.start).range(0.0..=100_000.0).speed(0.1).suffix(tr(" с", " s")));
                });
                ui.end_row();

                if s.format == Format::Mp4 {
                    ui.label(muted(tr("Якість", "Quality")));
                    theme::segmented(
                        ui,
                        &mut s.quality,
                        &[(Quality::Draft, tr("Чернетка", "Draft")), (Quality::Good, tr("Добра", "Good")), (Quality::Best, tr("Найкраща", "Best"))],
                    );
                    ui.end_row();
                }
            });

            let blocked = if self.export.is_some() {
                Some(tr("Експорт уже триває", "An export is already running"))
            } else if self.shader.is_none() {
                Some(tr("Немає робочого шейдера", "No working shader"))
            } else {
                s.problem()
            };
            ui.add_space(8.0);
            if let Some(reason) = blocked {
                ui.colored_label(ERROR, reason);
            } else if self.error.is_some() {
                ui.colored_label(ERROR, tr("У коді помилка: буде експортовано останню робочу версію", "The code has an error: the last working version will be exported"));
            }
            ui.horizontal(|ui| {
                let mut summary = format!("{} {}", tr("Кадрів:", "Frames:"), s.frames());
                if s.format == Format::Mp4 {
                    let size = (s.bitrate() as f32 * s.duration / 8e6).max(1.0);
                    summary += &format!(", {} {size:.0} {}", tr("до", "up to"), tr("МБ", "MB"));
                }
                ui.label(muted(summary));
                right(ui, |ui| {
                    ui.add_enabled_ui(blocked.is_none() && !self.picking, |ui| {
                        go = action_button(ui, Icon::Film, tr("Вибрати місце й почати", "Choose location and start"), Tone::Primary).clicked();
                    });
                });
            });
        });
        // While a system dialog is open, Esc and clicks belong to it.
        if close || (modal.should_close() && !self.picking) {
            self.export_open = false;
        }
        if go {
            self.pick_export();
        }
    }

    fn help_window(&mut self, ctx: &egui::Context) {
        // Not modal: it's handy to keep the help next to the code.
        if !self.help_open {
            return;
        }
        let height = (ctx.viewport_rect().height() - 140.0).min(560.0);
        egui::Window::new("help")
            .title_bar(false)
            .resizable(false)
            .default_pos(ctx.viewport_rect().center() - vec2(245.0, height / 2.0 + 40.0))
            .frame(Frame::window(&ctx.global_style()).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(490.0);
                self.help_open = !dialog_title(ui, tr("Довідка", "Help"));
                egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                    let table = |ui: &mut Ui, id: &str, rows: &[(&str, &str)]| {
                        egui::Grid::new(id).num_columns(2).spacing([20.0, 4.0]).show(ui, |ui| {
                            for (name, meaning) in rows {
                                ui.label(RichText::new(*name).monospace().color(TEXT));
                                ui.label(muted(*meaning));
                                ui.end_row();
                            }
                        });
                    };
                    ui.label(strong(tr("Слайдери", "Sliders")));
                    ui.label(muted(tr("Поля структури з @binding(1) стають елементами керування. Вигляд задають коментарі:", "Fields of the struct at @binding(1) become controls. Comments define how they look:")));
                    Frame::new().fill(theme::BACKGROUND).corner_radius(8).inner_margin(12).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(editor::highlight(SAMPLE, egui::FontId::monospace(12.0)));
                    });
                    ui.add_space(10.0);
                    ui.label(strong(tr("Вбудовані змінні", "Built-in variables")));
                    table(
                        ui,
                        "builtins",
                        &[
                            ("@location(0) uv", tr("0..1, початок знизу ліворуч", "0..1, origin at the bottom left")),
                            ("frame.time", tr("секунди", "seconds")),
                            ("frame.delta", tr("тривалість кадру", "frame duration")),
                            ("frame.index", tr("номер кадру (u32)", "frame number (u32)")),
                            ("frame.resolution", tr("розмір у пікселях", "size in pixels")),
                            ("frame.mouse", tr("xy: позиція 0..1, z: 1, коли натиснуто", "xy: position 0..1, z: 1 while pressed")),
                        ],
                    );
                    ui.add_space(10.0);
                    ui.label(strong(tr("Клавіші", "Keyboard shortcuts")));
                    table(
                        ui,
                        "keys",
                        &[
                            ("Ctrl+O / Ctrl+S", tr("відкрити / зберегти", "open / save")),
                            ("Ctrl+Shift+S", tr("зберегти як", "save as")),
                            ("Ctrl+E", tr("експорт", "export")),
                            ("F5 / F6", tr("спочатку / пауза", "restart / pause")),
                            ("F11", tr("лише прев'ю", "preview only")),
                        ],
                    );
                    ui.add_space(10.0);
                    ui.label(muted(tr("Колір, який повертає шейдер, показується як є (sRGB), так само як у Shadertoy.", "The color a shader returns is displayed as is (sRGB), just like in Shadertoy.")));
                });
            });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm.clone() else { return };
        let mut close = false;
        let mut go = false;
        let modal = dialog(ctx, "confirm", |ui| {
            ui.set_width(340.0);
            ui.label(theme::heading(tr("Відкинути зміни?", "Discard changes?")));
            ui.label(muted(match i18n::current() {
                Lang::Uk => format!("Незбережені зміни у «{}» буде втрачено.", self.name()),
                Lang::En => format!("Unsaved changes in “{}” will be lost.", self.name()),
            }));
            ui.add_space(8.0);
            right_row(ui, |ui| {
                let discard = egui::Button::new(strong(tr("Відкинути", "Discard")).color(Color32::from_rgb(40, 10, 8))).fill(ERROR);
                go = ui.add(discard).clicked();
                close = ui.button(tr("Скасувати", "Cancel")).clicked();
            });
        });
        if close || go || modal.should_close() {
            self.confirm = None;
        }
        if go {
            self.perform(action);
        }
    }

    /// Export progress and short messages in the bottom right corner.
    fn toasts(&mut self, ctx: &egui::Context) {
        if self.notice.as_ref().is_some_and(|n| !n.failed && n.at.elapsed() > NOTICE_TIME) {
            self.notice = None;
        }
        if self.export.is_none() && self.notice.is_none() {
            return;
        }
        egui::Area::new("toasts".into())
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0 - HEADER))
            .show(ctx, |ui| {
                ui.set_width(330.0);
                if let Some(progress) = self.export.clone() {
                    toast(ui, |ui| {
                        let done = progress.done() as f32 / progress.total as f32;
                        ui.horizontal(|ui| {
                            ui.label(strong(format!("{}  {:.0}%", tr(tr("Експорт", "Export"), "Export"), done * 100.0)));
                            right(ui, |ui| {
                                if icon_button(ui, Icon::Close, tr("Скасувати експорт", "Cancel export"), "").clicked() {
                                    progress.cancel();
                                }
                            });
                        });
                        let bar = egui::ProgressBar::new(done).desired_height(6.0).fill(theme::ACCENT);
                        ui.add(bar.desired_width(ui.available_width()));
                        let spent = self.export_started.elapsed().as_secs_f32();
                        let left = if done > 0.02 {
                            {
                                let seconds = (spent / done - spent).ceil();
                                match i18n::current() {
                                    Lang::Uk => format!(", лишилося ~{seconds:.0} с"),
                                    Lang::En => format!(", ~{seconds:.0} s left"),
                                }
                            }
                        } else {
                            String::new()
                        };
                        ui.label(muted(format!(
                            "{} {} {} {}{left}",
                            progress.done(),
                            tr("із", "of"),
                            progress.total,
                            tr("кадрів", "frames")
                        )));
                    });
                    ui.add_space(8.0);
                }
                let mut dismiss = false;
                if let Some(notice) = &self.notice {
                    toast(ui, |ui| {
                        ui.horizontal(|ui| {
                            let color = if notice.failed { ERROR } else { theme::GOOD };
                            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 20.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.5, color);
                            right(ui, |ui| {
                                dismiss = icon_button(ui, Icon::Close, tr("Закрити", "Close"), "").clicked();
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(egui::Label::new(&notice.text).wrap());
                                });
                            });
                        });
                        if let Some(path) = &notice.file
                            && ui.add(egui::Button::new(tr("Показати в теці", "Show in folder")).fill(theme::HOVER)).on_hover_text(path.display().to_string()).clicked()
                        {
                            reveal(path);
                        }
                    });
                }
                if dismiss {
                    self.notice = None;
                }
            });
    }
}

// ---------------------------------------------------------------- building blocks

const SAMPLE: &str = "struct Params {
    speed: f32,   // @range(0, 4) @step(0.1) @default(1)
    count: i32,   // @range(1, 16) @default(8)
    shift: vec2f, // @range(-1, 1)
    tint: vec3f,  // @color @default(1, 0.5, 0.2)
    glow: u32,    // @toggle @default(1)
}
@group(0) @binding(1) var<uniform> params: Params;";

const THUMBNAILS: [&[u8]; EXAMPLES.len()] = [
    include_bytes!("../../docs/example-1.png"),
    include_bytes!("../../docs/example-2.png"),
    include_bytes!("../../docs/example-3.png"),
    include_bytes!("../../docs/example-4.png"),
    include_bytes!("../../docs/example-5.png"),
];

/// Frame size with even sides, the shorter of which equals `short`.
fn size_for((w, h): (u32, u32), short: u32) -> (u32, u32) {
    let scale = |side: u32| (side * short).div_ceil(w.min(h)).next_multiple_of(2);
    (scale(w), scale(h))
}

fn dialog(ctx: &egui::Context, id: &'static str, add: impl FnOnce(&mut Ui)) -> egui::ModalResponse<()> {
    egui::Modal::new(id.into())
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(Frame::window(&ctx.global_style()).inner_margin(20))
        .show(ctx, add)
}

/// Dialog title; returns `true` if Close was clicked.
fn dialog_title(ui: &mut Ui, title: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(theme::heading(title));
        right(ui, |ui| close = icon_button(ui, Icon::Close, tr("Закрити", "Close"), "Esc").clicked());
    });
    ui.add_space(6.0);
    close
}

fn right_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| right(ui, add));
}

fn toast(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::popup(ui.style()).fill(theme::RAISED).corner_radius(10).inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn thumbnail(ctx: &egui::Context, index: usize, png: &[u8]) -> egui::TextureHandle {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().expect("embedded PNG");
    let mut data = vec![0; reader.output_buffer_size().expect("embedded PNG")];
    reader.next_frame(&mut data).expect("embedded PNG");
    let (w, h) = (reader.info().width as usize, reader.info().height as usize);
    // Halve the size by averaging: egui builds no mip levels, and the picture would shimmer without this.
    let mut small = Vec::with_capacity(w * h);
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            for c in 0..4 {
                let at = |dx: usize, dy: usize| data[((y * 2 + dy) * w + x * 2 + dx) * 4 + c] as u32;
                small.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
            }
        }
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([w / 2, h / 2], &small);
    ctx.load_texture(format!("example {index}"), image, egui::TextureOptions::LINEAR)
}

fn example_card(ui: &mut Ui, name: &str, image: &egui::TextureHandle) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(200.0, 142.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let lit = response.hovered() || response.has_focus();
    let picture = egui::Rect::from_min_size(rect.min, vec2(200.0, 112.5));
    egui::Image::from_texture((image.id(), picture.size())).corner_radius(8).paint_at(ui, picture);
    let border = if lit { Stroke::new(2.0, theme::ACCENT) } else { Stroke::new(1.0, theme::LINE) };
    ui.painter().rect_stroke(picture, 8, border, StrokeKind::Inside);
    let color = if lit { Color32::WHITE } else { TEXT };
    ui.painter().text(rect.left_bottom() + vec2(2.0, -11.0), Align2::LEFT_CENTER, name, egui::FontId::proportional(13.5), color);
    response
}

fn reveal(path: &Path) {
    use std::process::Command;
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    let _ = if cfg!(windows) && path.is_file() {
        // explorer expects exactly this format: /select,"path"
        let mut command = Command::new("explorer");
        #[cfg(windows)]
        std::os::windows::process::CommandExt::raw_arg(&mut command, format!("/select,\"{}\"", path.display()));
        command.spawn()
    } else if cfg!(windows) {
        Command::new("explorer").arg(folder).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(folder).spawn()
    } else {
        Command::new("xdg-open").arg(folder).spawn()
    };
}

fn param_row(ui: &mut Ui, param: &mut Param) {
    let changed = param.value != param.default;
    // A single number, a color and a toggle fit on the same line as the name.
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match param.widget {
                Widget::Toggle => {
                    let mut on = param.value[0] != 0.0;
                    if theme::switch(ui, &mut on, &param.name).changed() {
                        param.value[0] = on as u32 as f64;
                    }
                }
                Widget::Color => color_value(ui, param),
                Widget::Slider { min, max, step } if param.size == 1 => number(ui, param, 0, min, max, step),
                Widget::Slider { .. } => {}
            }
            if changed && icon_button(ui, Icon::Reset, tr("Повернути початкове значення", "Restore the default value"), "").clicked() {
                param.value = param.default;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&param.name).monospace().size(13.0).color(TEXT)).truncate());
            });
        });
    });
    let Widget::Slider { min, max, step } = param.widget else { return };
    for i in 0..param.size {
        if param.size == 1 {
            track(ui, param, 0, min, max, step);
        } else {
            ui.horizontal(|ui| {
                ui.label(muted(["x", "y", "z", "w"][i]).monospace());
                right(ui, |ui| {
                    number(ui, param, i, min, max, step);
                    track(ui, param, i, min, max, step);
                });
            });
        }
    }
}

fn number(ui: &mut Ui, param: &mut Param, i: usize, min: f64, max: f64, step: f64) {
    let whole = param.scalar != Scalar::F32;
    let speed = if whole { 0.05 } else if step > 0.0 { step } else { (max - min) / 300.0 };
    let mut value = egui::DragValue::new(&mut param.value[i]).range(min..=max).clamp_existing_to_range(false).speed(speed);
    value = if whole { value.max_decimals(0) } else { value.min_decimals(2).max_decimals(3) };
    ui.add_sized([60.0, 26.0], value);
}

fn track(ui: &mut Ui, param: &mut Param, i: usize, min: f64, max: f64, step: f64) {
    ui.scope(|ui| {
        let width = ui.available_width();
        let style = ui.style_mut();
        style.visuals.selection.bg_fill = theme::ACCENT;
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(58);
        style.spacing.interact_size.y = 18.0;
        style.spacing.slider_width = width;
        let mut slider = egui::Slider::new(&mut param.value[i], min..=max)
            .show_value(false)
            .clamping(egui::SliderClamping::Edits);
        if param.scalar != Scalar::F32 {
            slider = slider.integer();
        }
        if step > 0.0 {
            slider = slider.step_by(step);
        }
        ui.add(slider);
    });
}

fn color_value(ui: &mut Ui, param: &mut Param) {
    ui.spacing_mut().interact_size = vec2(44.0, 24.0);
    let mut rgb = [0, 1, 2].map(|i| (param.value[i].clamp(0.0, 1.0) * 255.0).round() as u8);
    if ui.color_edit_button_srgb(&mut rgb).changed() {
        for i in 0..3 {
            param.value[i] = rgb[i] as f64 / 255.0;
        }
    }
    if param.size == 4 {
        ui.add(egui::DragValue::new(&mut param.value[3]).range(0.0..=1.0).speed(0.01).prefix("a "));
    }
    ui.label(muted(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])).monospace());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_sizes_fit_the_encoder() {
        assert_eq!(size_for((16, 9), 1080), (1920, 1080));
        assert_eq!(size_for((9, 16), 2160), (2160, 3840));
        assert_eq!(size_for((4, 3), 720), (960, 720));
        for ratio in [(16, 9), (4, 3), (1, 1), (9, 16)] {
            for short in [720, 1080, 1440, 2160, 17, 333] {
                let (w, h) = size_for(ratio, short);
                assert!(w % 2 == 0 && h % 2 == 0 && w.max(h) <= export::MAX_LONG_SIDE, "{ratio:?} {short}");
            }
        }
    }
}
