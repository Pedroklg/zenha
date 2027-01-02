use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};

use crate::icons;
use crate::state::{SharePicker, UserAction, WatchState, aspect_fit};
use crate::theme;
use crate::ui_model::{CaptureTargetView, FeedHandle, SharePresetView};

const THUMBNAIL_CARD_WIDTH: f32 = 176.0;
const THUMBNAIL_PREVIEW_SIZE: Vec2 = Vec2::new(164.0, 92.0);
const THUMBNAIL_GRID_COLS: usize = 3;
const PICKER_ID: &str = "share_picker";
const THUMBNAIL_SPINNER_TIMEOUT: Duration = Duration::from_millis(1300);

#[derive(Default)]
pub struct ThumbnailCache {
    serial: u64,
    refreshed_at: Option<Instant>,
    textures: HashMap<String, egui::TextureHandle>,
}

impl ThumbnailCache {
    fn sync(&mut self, ctx: &egui::Context, picker: &SharePicker) {
        if !picker.open {
            if !self.textures.is_empty() || self.refreshed_at.is_some() {
                self.textures.clear();
                self.refreshed_at = None;
            }
            self.serial = picker.targets_serial;
            return;
        }
        if self.serial != picker.targets_serial {
            self.serial = picker.targets_serial;
            self.textures.clear();
            self.refreshed_at = picker.loaded.then(Instant::now);
        } else if picker.loaded && self.refreshed_at.is_none() {
            self.refreshed_at = Some(Instant::now());
        }
        let max_side = ctx.input(|i| i.max_texture_side);
        for (id, thumb) in &picker.thumbnails {
            if self.textures.contains_key(id) {
                continue;
            }
            if thumb.width == 0
                || thumb.height == 0
                || thumb.width > max_side
                || thumb.height > max_side
                || thumb.rgba.len() != thumb.width * thumb.height * 4
            {
                continue;
            }
            let image =
                egui::ColorImage::from_rgba_unmultiplied([thumb.width, thumb.height], &thumb.rgba);
            let texture = ctx.load_texture(
                format!("capture-thumb:{id}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.textures.insert(id.clone(), texture);
        }
    }

    fn is_loading(&self, picker: &SharePicker) -> bool {
        picker.loaded
            && self
                .refreshed_at
                .is_some_and(|t| t.elapsed() < THUMBNAIL_SPINNER_TIMEOUT)
    }
}

#[derive(Default)]
pub struct VideoRenderer {
    texture: Option<egui::TextureHandle>,
    image: Arc<egui::ColorImage>,
    last_seen: u64,
    serial: u64,
    size: (usize, usize),
    paused: bool,
}

impl VideoRenderer {
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.image = Arc::default();
        }
    }

    pub fn reset(&mut self) {
        if self.texture.is_some() || self.last_seen != 0 || self.serial != 0 {
            let paused = self.paused;
            *self = Self {
                paused,
                ..Self::default()
            };
        }
    }

    fn sync(&mut self, ctx: &egui::Context, serial: u64, feed: &FeedHandle) {
        if self.serial != serial {
            *self = Self {
                serial,
                paused: self.paused,
                ..Self::default()
            };
        }
        let Some(frame) = feed.take_newer(&mut self.last_seen) else {
            return;
        };
        let max_side = ctx.input(|i| i.max_texture_side);
        let bytes = frame.bytes();
        let valid = frame.width > 0
            && frame.height > 0
            && frame.width <= max_side
            && frame.height <= max_side
            && bytes.len() == frame.width * frame.height * 4;
        if !valid {
            return;
        }
        let size = [frame.width, frame.height];
        // Frames are opaque, and egui lets go of the image once it is uploaded.
        match Arc::get_mut(&mut self.image) {
            Some(image) if image.resolution() == size => image.as_raw_mut().copy_from_slice(bytes),
            _ => self.image = Arc::new(egui::ColorImage::from_rgba_premultiplied(size, bytes)),
        }
        let image = Arc::clone(&self.image);
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture =
                    Some(ctx.load_texture("screen-share", image, egui::TextureOptions::LINEAR));
            }
        }
        self.size = (frame.width, frame.height);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, watch: &WatchState) {
        self.show_feed(ui, watch.serial, &watch.feed, "Aguardando vídeo…");
    }

    pub fn show_feed(
        &mut self,
        ui: &mut egui::Ui,
        serial: u64,
        feed: &FeedHandle,
        waiting_label: &str,
    ) {
        if !self.paused {
            self.sync(ui.ctx(), serial, feed);
        }
        let avail = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(avail, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, theme::VIDEO_BG);
        let Some(texture) = &self.texture else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                waiting_label,
                egui::FontId::proportional(14.0),
                theme::TEXT_WEAK,
            );
            return;
        };
        let (w, h) = aspect_fit((rect.width(), rect.height()), self.size);
        let target = egui::Rect::from_center_size(rect.center(), egui::vec2(w, h));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), target, uv, egui::Color32::WHITE);
    }
}

pub fn picker(
    ctx: &egui::Context,
    picker: &SharePicker,
    cache: &mut ThumbnailCache,
) -> Vec<UserAction> {
    cache.sync(ctx, picker);
    let mut actions = Vec::new();
    if !picker.open {
        return actions;
    }
    let screen = ctx.content_rect().size();
    let fit = PickerFit {
        cols: (((screen.x - 64.0) / (THUMBNAIL_CARD_WIDTH + 8.0)) as usize)
            .clamp(1, THUMBNAIL_GRID_COLS),
        list_height: (screen.y - 240.0).clamp(110.0, 360.0),
    };
    let picker_w =
        ((THUMBNAIL_CARD_WIDTH + 8.0) * fit.cols as f32 + 24.0).min((screen.x - 64.0).max(260.0));
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16));
    let modal = egui::Modal::new(egui::Id::unique(PICKER_ID))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(picker_w);
            ui.set_max_height((screen.y - 48.0).max(200.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Transmitir tela")
                        .font(theme::semibold(15.0))
                        .color(theme::TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, 32.0, icons::close, false, "Fechar").clicked() {
                        actions.push(UserAction::CloseSharePicker);
                    }
                });
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            content(ui, picker, cache, fit, &mut actions);
        });
    if modal.should_close() {
        actions.push(UserAction::CloseSharePicker);
    }
    actions
}

#[derive(Clone, Copy)]
struct PickerFit {
    cols: usize,
    list_height: f32,
}

fn content(
    ui: &mut egui::Ui,
    picker: &SharePicker,
    cache: &ThumbnailCache,
    fit: PickerFit,
    actions: &mut Vec<UserAction>,
) {
    let min_width = (THUMBNAIL_CARD_WIDTH + 8.0) * fit.cols as f32 + 24.0;
    ui.set_min_width(min_width);
    if !picker.loaded {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Procurando telas e janelas…");
        });
    } else if picker.targets.is_empty() {
        ui.weak("Nenhuma tela ou janela encontrada.");
    }
    let loading = cache.is_loading(picker);
    if loading
        && picker
            .targets
            .iter()
            .any(|t| !cache.textures.contains_key(&t.id))
    {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    egui::ScrollArea::vertical()
        .max_height(fit.list_height)
        .show(ui, |ui| {
            group(
                ui,
                "Telas",
                picker.screens(),
                picker,
                cache,
                loading,
                actions,
            );
            group(
                ui,
                "Janelas",
                picker.windows(),
                picker,
                cache,
                loading,
                actions,
            );
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label("Qualidade");
        egui::ComboBox::from_id_salt("share_preset")
            .selected_text(picker.preset.label())
            .show_ui(ui, |ui| {
                for preset in SharePresetView::ALL {
                    if ui
                        .selectable_label(picker.preset == preset, preset.label())
                        .clicked()
                    {
                        actions.push(UserAction::SelectSharePreset(preset));
                    }
                }
            });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let start = theme::add_accent(ui, picker.can_start(), theme::accent_button("Iniciar"))
            .on_disabled_hover_text("Selecione uma tela ou janela para transmitir.");
        if start.clicked() {
            actions.push(UserAction::StartShare);
        }
        if ui.button("Atualizar").clicked() {
            actions.push(UserAction::RefreshCaptureTargets);
        }
        if ui.button("Cancelar").clicked() {
            actions.push(UserAction::CloseSharePicker);
        }
    });
}

fn group<'a>(
    ui: &mut egui::Ui,
    title: &str,
    targets: impl Iterator<Item = &'a CaptureTargetView>,
    picker: &SharePicker,
    cache: &ThumbnailCache,
    loading: bool,
    actions: &mut Vec<UserAction>,
) {
    let targets: Vec<_> = targets.collect();
    if targets.is_empty() {
        return;
    }
    ui.strong(title);
    ui.add_space(4.0);
    let cols = (((ui.available_width() + 8.0) / (THUMBNAIL_CARD_WIDTH + 8.0)) as usize)
        .clamp(1, THUMBNAIL_GRID_COLS);
    for row in targets.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            for target in row {
                target_tile(ui, target, picker, cache, loading, actions);
            }
        });
        ui.add_space(8.0);
    }
}

fn target_tile(
    ui: &mut egui::Ui,
    target: &CaptureTargetView,
    picker: &SharePicker,
    cache: &ThumbnailCache,
    loading: bool,
    actions: &mut Vec<UserAction>,
) {
    let selected = picker.selected.as_deref() == Some(target.id.as_str());
    let mut frame = egui::Frame::new()
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(6))
        .begin(ui);
    {
        let ui = &mut frame.content_ui;
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(THUMBNAIL_PREVIEW_SIZE.x);
            let (thumb_rect, _) = ui.allocate_exact_size(THUMBNAIL_PREVIEW_SIZE, Sense::hover());
            ui.painter()
                .rect_filled(thumb_rect, CornerRadius::same(4), theme::VIDEO_BG);
            if let Some(texture) = cache.textures.get(&target.id) {
                let size = texture.resolution_vec2();
                let (w, h) = aspect_fit(
                    (thumb_rect.width(), thumb_rect.height()),
                    (size.x as usize, size.y as usize),
                );
                let dst = egui::Rect::from_center_size(thumb_rect.center(), Vec2::new(w, h));
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ui.painter()
                    .image(texture.id(), dst, uv, egui::Color32::WHITE);
            } else if loading {
                ui.place(thumb_rect, egui::Spinner::new().size(20.0));
            } else {
                ui.painter().text(
                    thumb_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Sem prévia",
                    egui::FontId::proportional(11.0),
                    theme::TEXT_WEAK,
                );
            }
            ui.add_space(6.0);
            ui.add_sized(
                Vec2::new(THUMBNAIL_PREVIEW_SIZE.x, 18.0),
                egui::Label::new(RichText::new(&target.name).size(12.5).color(theme::TEXT))
                    .truncate()
                    .selectable(false),
            );
        });
    }
    let allocated = frame.allocate_space(ui);
    let response = ui
        .interact(
            allocated.rect,
            ui.make_persistent_id(("capture-target", &target.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let (fill, stroke) = if selected {
        if response.is_pointer_button_down_on() {
            (theme::ACTIVE_ROOM_BG, Stroke::new(2.0, theme::ACCENT))
        } else {
            (theme::CONTROL_HOVER, Stroke::new(2.0, theme::ACCENT))
        }
    } else if response.is_pointer_button_down_on() {
        (theme::CONTROL_HOVER, Stroke::new(1.0, theme::ACCENT))
    } else if response.hovered() {
        (theme::CONTROL_HOVER, Stroke::new(1.0, theme::BORDER))
    } else {
        (theme::CONTROL, Stroke::new(1.0, theme::BORDER))
    };
    frame.frame.fill = fill;
    frame.frame.stroke = stroke;
    frame.paint(ui);
    if response.double_clicked() {
        actions.push(UserAction::SelectCaptureTarget(target.id.clone()));
        actions.push(UserAction::StartShare);
    } else if response.clicked() {
        actions.push(UserAction::SelectCaptureTarget(target.id.clone()));
    }
    response.on_hover_text(&target.name);
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;

    use super::*;
    use crate::ui_model::TargetKindView;

    #[test]
    fn picker_fits_a_small_window_with_many_targets() {
        let target = |i: usize, kind| CaptureTargetView {
            id: format!("t{i}"),
            name: format!("Janela com um nome bem comprido {i}"),
            kind,
        };
        let picker = SharePicker {
            open: true,
            loaded: true,
            targets: (0..3)
                .map(|i| target(i, TargetKindView::Screen))
                .chain((3..9).map(|i| target(i, TargetKindView::Window)))
                .collect(),
            ..SharePicker::default()
        };
        let mut harness = Harness::builder()
            .with_size(Vec2::new(960.0, 620.0))
            .build_ui_state(
                |ui, (state, cache): &mut (SharePicker, ThumbnailCache)| {
                    theme::install(ui.ctx());
                    super::picker(ui.ctx(), state, cache);
                },
                (picker, ThumbnailCache::default()),
            );
        harness.run_steps(3);
        let screen = harness.ctx.content_rect();
        let window = harness
            .ctx
            .memory(|m| m.area_rect(egui::Id::unique(PICKER_ID)))
            .expect("picker window");
        assert!(
            screen.contains_rect(window),
            "{window:?} outside {screen:?}"
        );
    }

    #[test]
    fn picker_close_button_is_a_named_icon_button() {
        use egui_kittest::kittest::Queryable;

        let mut harness = Harness::builder()
            .with_size(Vec2::new(960.0, 620.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (state, cache, sent): &mut (SharePicker, ThumbnailCache, Vec<UserAction>)| {
                    theme::install(ui.ctx());
                    sent.extend(super::picker(ui.ctx(), state, cache));
                },
                (
                    SharePicker {
                        open: true,
                        loaded: true,
                        ..SharePicker::default()
                    },
                    ThumbnailCache::default(),
                    Vec::new(),
                ),
            );
        harness.run_steps(3);

        assert!(harness.query_by_label("×").is_none());
        let close = harness.get_by_label("Fechar");
        assert_eq!(close.rect().size(), Vec2::splat(32.0));
        close.click();
        harness.run_steps(2);
        assert!(harness.state().2.contains(&UserAction::CloseSharePicker));
    }

    #[test]
    fn picker_closes_on_escape_and_starts_share_on_double_click() {
        use egui_kittest::kittest::Queryable;

        let targets = vec![CaptureTargetView {
            id: "s1".to_owned(),
            name: "Monitor principal".to_owned(),
            kind: TargetKindView::Screen,
        }];
        let mut harness = Harness::builder()
            .with_size(Vec2::new(960.0, 620.0))
            .with_step_dt(0.05)
            .build_ui_state(
                |ui, (state, cache, sent): &mut (SharePicker, ThumbnailCache, Vec<UserAction>)| {
                    theme::install(ui.ctx());
                    let actions = super::picker(ui.ctx(), state, cache);
                    for action in actions {
                        if matches!(action, UserAction::CloseSharePicker) {
                            state.open = false;
                        }
                        sent.push(action);
                    }
                },
                (
                    SharePicker {
                        open: true,
                        loaded: true,
                        targets,
                        ..SharePicker::default()
                    },
                    ThumbnailCache::default(),
                    Vec::new(),
                ),
            );
        harness.run_steps(2);
        let tile_center = harness
            .ctx
            .memory(|m| m.area_rect(egui::Id::unique(PICKER_ID)))
            .expect("modal rect");
        let label = harness
            .query_all_by_label("Monitor principal")
            .next()
            .expect("target tile label");
        let pos = label.rect().center();
        assert!(tile_center.contains(pos));
        harness.hover_at(pos);
        harness.run_steps(1);

        // Double click emits SelectCaptureTarget + StartShare.
        harness
            .query_all_by_label("Monitor principal")
            .next()
            .expect("target tile label")
            .click();
        harness.step();
        harness
            .query_all_by_label("Monitor principal")
            .next()
            .expect("target tile label")
            .click();
        harness.run_steps(2);
        assert!(harness.state().2.contains(&UserAction::StartShare));

        // Esc closes modal.
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        assert!(!harness.state().0.open);
    }

    struct NewFrameEveryTime;

    impl crate::ui_model::FrameFeed for NewFrameEveryTime {
        fn take_newer(&self, last_seen: &mut u64) -> Option<crate::ui_model::UiFrame> {
            *last_seen += 1;
            Some(crate::ui_model::UiFrame {
                width: 2,
                height: 1,
                rgba: Arc::new(vec![*last_seen as u8, 2, 3, 255, 5, 6, 7, 255]),
            })
        }
    }

    #[test]
    fn video_frames_share_one_buffer_until_the_window_is_hidden() {
        let feed = FeedHandle(Arc::new(NewFrameEveryTime));
        let mut renderer = VideoRenderer::default();
        let ctx = egui::Context::default();
        let draw = |renderer: &mut VideoRenderer| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                renderer.show_feed(ui, 1, &feed, "");
            });
            out.textures_delta.clear();
            (
                Arc::as_ptr(&renderer.image),
                renderer.image.as_raw().to_vec(),
            )
        };
        let (first, pixels) = draw(&mut renderer);
        assert_eq!(pixels, [1, 2, 3, 255, 5, 6, 7, 255]);
        let (second, pixels) = draw(&mut renderer);
        assert_eq!(pixels, [2, 2, 3, 255, 5, 6, 7, 255]);
        assert_eq!(first, second);
        renderer.set_paused(true);
        assert!(renderer.image.as_raw().is_empty());
    }
}
