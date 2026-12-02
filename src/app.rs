use crate::{loader::Loader, platform::Instance, view::View};
use eframe::egui::{
    self, Align, Color32, Context, FontId, Key, Layout, Margin, Modifiers, Pos2, Rect, Sense,
    Stroke, TextureHandle, Vec2,
};
use std::{path::PathBuf, sync::mpsc, time::Duration};
use viewer_core::{DecodedImage, Gallery};

const APP_NAME: &str = "Simple Image Viewer";
const BACKGROUND: Color32 = Color32::from_rgb(16, 18, 22);
const PANEL: Color32 = Color32::from_rgb(26, 29, 35);
const ACCENT: Color32 = Color32::from_rgb(170, 190, 255);

struct Tile {
    texture: TextureHandle,
    origin: Vec2,
    size: Vec2,
}
struct Picture {
    size: Vec2,
    tiles: Vec<Tile>,
}
impl Picture {
    fn upload(ctx: &Context, image: DecodedImage) -> Self {
        // Tiles preserve full resolution even when an image exceeds the GPU's
        // maximum texture edge. Only one tile's conversion buffer is needed.
        let side = ctx.input(|i| i.max_texture_side).clamp(1, 2048);
        let width = image.width as usize;
        let height = image.height as usize;
        let mut tiles = Vec::new();
        for y in (0..height).step_by(side) {
            for x in (0..width).step_by(side) {
                let tw = side.min(width - x);
                let th = side.min(height - y);
                let mut bytes = Vec::with_capacity(tw * th * 4);
                for row in y..y + th {
                    let start = (row * width + x) * 4;
                    bytes.extend_from_slice(&image.pixels[start..start + tw * 4]);
                }
                let texture = ctx.load_texture(
                    format!("image-{x}-{y}"),
                    egui::ColorImage::from_rgba_unmultiplied([tw, th], &bytes),
                    egui::TextureOptions::LINEAR,
                );
                tiles.push(Tile {
                    texture,
                    origin: Vec2::new(x as f32, y as f32),
                    size: Vec2::new(tw as f32, th as f32),
                });
            }
        }
        Self {
            size: Vec2::new(width as f32, height as f32),
            tiles,
        }
    }
}

pub struct ViewerApp {
    instance: Option<Instance>,
    loader: Loader,
    request: u64,
    gallery: Option<Gallery>,
    picture: Option<Picture>,
    view: View,
    canvas: Rect,
    loading: bool,
    error: Option<String>,
    last_path: Option<PathBuf>,
    dialog: Option<mpsc::Receiver<Option<PathBuf>>>,
    help: bool,
    last_title: String,
}

impl ViewerApp {
    pub fn new(
        ctx: &Context,
        instance: Option<Instance>,
        initial: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        ctx.set_visuals(egui::Visuals::dark());
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.spacing.item_spacing = Vec2::new(10.0, 8.0);
            style.spacing.button_padding = Vec2::new(10.0, 7.0);
            style.visuals.selection.bg_fill = Color32::from_rgb(58, 73, 116);
        });
        let repaint = ctx.clone();
        let mut app = Self {
            instance,
            loader: Loader::new(move || repaint.request_repaint())?,
            request: 0,
            gallery: None,
            picture: None,
            view: View::default(),
            canvas: Rect::NOTHING,
            loading: false,
            error: None,
            last_path: None,
            dialog: None,
            help: false,
            last_title: APP_NAME.into(),
        };
        if let Some(instance) = &mut app.instance {
            let context = ctx.clone();
            instance.set_wakeup(move || context.request_repaint());
        }
        if let Some(path) = initial {
            app.open_path(path);
        }
        Ok(app)
    }

    fn open_path(&mut self, path: PathBuf) {
        self.last_path = Some(path.clone());
        self.gallery = None;
        self.begin_load();
        self.request = self.loader.request_open(path);
    }
    fn begin_load(&mut self) {
        self.picture = None;
        self.error = None;
        self.loading = true;
        self.view = View::default();
    }
    fn load_selection(&mut self) {
        let Some(entry) = self.gallery.as_ref().and_then(|g| g.files.get(g.index)) else {
            return;
        };
        let path = PathBuf::from(&entry.path);
        self.begin_load();
        self.request = self.loader.request_decode(path);
    }
    fn navigate(&mut self, delta: isize) {
        let Some(gallery) = self.gallery.as_mut() else {
            return;
        };
        let index = gallery
            .index
            .saturating_add_signed(delta)
            .min(gallery.files.len().saturating_sub(1));
        if index != gallery.index {
            gallery.index = index;
            self.load_selection();
        }
    }
    fn choose_file(&mut self, ctx: &Context) {
        if self.dialog.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let directory = self.gallery.as_ref().map(|g| g.directory.clone());
        let context = ctx.clone();
        match std::thread::Builder::new()
            .name("file-dialog".into())
            .spawn(move || {
                let mut dialog = rfd::FileDialog::new()
                    .set_title("이미지 열기")
                    .add_filter("이미지", viewer_core::supported_extensions());
                if let Some(directory) = directory {
                    dialog = dialog.set_directory(directory);
                }
                let _ = sender.send(dialog.pick_file());
                context.request_repaint();
            }) {
            Ok(_) => self.dialog = Some(receiver),
            Err(error) => self.error = Some(error.to_string()),
        }
    }
    fn poll(&mut self, ctx: &Context) {
        let incoming: Vec<_> = self
            .instance
            .as_ref()
            .map(|i| i.receiver.try_iter().collect())
            .unwrap_or_default();
        for path in incoming {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let Some(path) = path {
                self.open_path(path);
            }
        }
        if let Some(result) = self.dialog.as_ref().and_then(|r| match r.try_recv() {
            Ok(value) => Some(value),
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
            Err(mpsc::TryRecvError::Empty) => None,
        }) {
            self.dialog = None;
            if let Some(path) = result {
                self.open_path(path);
            }
        }
        if let Some(result) = self.loader.poll() {
            if result.id != self.request {
                return;
            }
            if let Some(gallery) = result.gallery {
                self.gallery = Some(gallery);
            }
            self.loading = false;
            match result.image {
                Ok(image) => {
                    self.picture = Some(Picture::upload(ctx, image));
                    self.view = View::default();
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
    }
    fn fullscreen(ctx: &Context, exit: bool) {
        let enabled = !exit && !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(enabled));
    }
    fn shortcuts(&mut self, ctx: &Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.help {
                self.help = false;
            } else {
                Self::fullscreen(ctx, true);
            }
        }
        if self.help || self.dialog.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.choose_file(ctx);
        }
        for key in [Key::ArrowLeft, Key::ArrowUp] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.navigate(-1);
            }
        }
        for key in [Key::ArrowRight, Key::ArrowDown] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.navigate(1);
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Num0)) {
            self.view.fitted = true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Num1)) {
            self.view.actual();
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Plus) || i.consume_key(Modifiers::NONE, Key::Equals)
        }) {
            self.view.zoom(1.2, Vec2::ZERO);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Minus)) {
            self.view.zoom(1.0 / 1.2, Vec2::ZERO);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F11)) {
            Self::fullscreen(ctx, false);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            self.help = true;
        }
    }
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("toolbar")
            .exact_size(56.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Simple Image Viewer")
                            .strong()
                            .color(ACCENT),
                    );
                    ui.separator();
                    let (index, total) = self
                        .gallery
                        .as_ref()
                        .map_or((0, 0), |g| (g.index, g.files.len()));
                    if ui
                        .add_enabled(index > 0, egui::Button::new("‹"))
                        .on_hover_text("이전 이미지 (← / ↑)")
                        .clicked()
                    {
                        self.navigate(-1);
                    }
                    ui.label(if total == 0 {
                        "— / —".into()
                    } else {
                        format!("{} / {total}", index + 1)
                    });
                    if ui
                        .add_enabled(index + 1 < total, egui::Button::new("›"))
                        .on_hover_text("다음 이미지 (→ / ↓)")
                        .clicked()
                    {
                        self.navigate(1);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(self.dialog.is_none(), egui::Button::new("열기"))
                            .on_hover_text("Ctrl+O")
                            .clicked()
                        {
                            self.choose_file(&ctx);
                        }
                        if ui.button("?").on_hover_text("단축키 (F1)").clicked() {
                            self.help = !self.help;
                        }
                        if ui.button("전체 화면").on_hover_text("F11 / Esc").clicked() {
                            Self::fullscreen(&ctx, false);
                        }
                        if ui
                            .add_enabled(self.picture.is_some(), egui::Button::new("100%"))
                            .clicked()
                        {
                            self.view.actual();
                        }
                        if ui
                            .add_enabled(
                                self.picture.is_some(),
                                egui::Button::new("맞춤").selected(self.view.fitted),
                            )
                            .clicked()
                        {
                            self.view.fitted = true;
                        }
                    });
                });
            });
    }
    fn status(&self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .exact_size(32.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(picture) = &self.picture {
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", self.view.scale * 100.0))
                                    .color(ACCENT),
                            );
                            ui.label(format!(
                                "{} × {}",
                                picture.size.x as u32, picture.size.y as u32
                            ));
                        } else {
                            ui.weak("휠로 확대 · 방향키로 이동");
                        }
                        let entry = self.gallery.as_ref().and_then(|g| g.files.get(g.index));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if let Some(entry) = entry {
                                ui.add(egui::Label::new(&entry.name).truncate())
                                    .on_hover_text(&entry.path);
                            } else {
                                ui.weak("열린 이미지 없음");
                            }
                        });
                    });
                });
            });
    }
    fn draw_canvas(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (canvas, response) =
            ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.canvas = canvas;
        let pixels_per_point = ctx.pixels_per_point();
        if let Some(picture) = &self.picture {
            if self.view.fitted {
                self.view.fit(picture.size, canvas.size(), pixels_per_point);
            }
            if response.hovered()
                && !self.help
                && self.dialog.is_none()
                && let Some(pointer) = ctx.input(|i| i.pointer.hover_pos())
            {
                let scroll: f32 = ctx.input(|i| {
                    i.events
                        .iter()
                        .map(|event| match event {
                            egui::Event::MouseWheel { unit, delta, .. } => {
                                delta.y
                                    * match unit {
                                        egui::MouseWheelUnit::Point => 1.0,
                                        egui::MouseWheelUnit::Line => 40.0,
                                        egui::MouseWheelUnit::Page => canvas.height(),
                                    }
                            }
                            _ => 0.0,
                        })
                        .sum()
                });
                if scroll != 0.0 {
                    self.view.zoom(
                        (scroll.clamp(-240.0, 240.0) * 0.002).exp(),
                        pointer - canvas.center(),
                    );
                }
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && !self.help
                && self.dialog.is_none()
            {
                self.view.offset += response.drag_delta();
                self.view.fitted = false;
            }
            if response.double_clicked() && !self.help && self.dialog.is_none() {
                if self.view.fitted {
                    self.view.actual();
                } else {
                    self.view.fit(picture.size, canvas.size(), pixels_per_point);
                }
            }
            let image = self.view.image_rect(picture.size, canvas, pixels_per_point);
            let painter = ui.painter().with_clip_rect(canvas);
            let visible = image.intersect(canvas);
            if visible.is_positive() {
                painter.rect_filled(visible, 0.0, Color32::from_gray(32));
                // Checkerboard is anchored to the image, but clipped before generating cells.
                let cell = 12.0;
                let x0 = ((visible.left() - image.left()) / cell).floor() as i32;
                let y0 = ((visible.top() - image.top()) / cell).floor() as i32;
                let nx = (visible.width() / cell).ceil() as i32 + 1;
                let ny = (visible.height() / cell).ceil() as i32 + 1;
                for y in y0..y0 + ny {
                    for x in x0..x0 + nx {
                        if (x + y) % 2 == 0 {
                            let rect = Rect::from_min_size(
                                image.min + Vec2::new(x as f32 * cell, y as f32 * cell),
                                Vec2::splat(cell),
                            )
                            .intersect(visible);
                            painter.rect_filled(rect, 0.0, Color32::from_gray(43));
                        }
                    }
                }
            }
            let scale = self.view.scale / pixels_per_point;
            for tile in &picture.tiles {
                let rect = Rect::from_min_size(image.min + tile.origin * scale, tile.size * scale);
                if rect.intersects(canvas) {
                    painter.image(
                        tile.texture.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
            response.on_hover_cursor(if ui.input(|i| i.pointer.primary_down()) {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        } else {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(canvas.shrink(32.0))
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| {
                    ui.vertical_centered(|ui| {
                        if self.loading {
                            ui.spinner();
                            ui.add_space(12.0);
                            ui.label("이미지를 여는 중…");
                        } else if let Some(error) = &self.error {
                            ui.heading("이미지를 열 수 없습니다");
                            ui.add_space(12.0);
                            ui.colored_label(Color32::from_rgb(235, 170, 165), error);
                            ui.weak("다른 파일을 열거나 방향키로 이동할 수 있습니다.");
                            if ui.button("다시 시도").clicked() {
                                if self.gallery.is_some() {
                                    self.load_selection();
                                } else if let Some(path) = self.last_path.clone() {
                                    self.open_path(path);
                                }
                            }
                        } else {
                            ui.label(egui::RichText::new("이미지에 집중하세요.").size(25.0));
                            ui.add_space(12.0);
                            ui.weak("이미지를 끌어 놓거나 파일을 열어 시작하세요.");
                            ui.weak("같은 폴더의 이미지만 함께 탐색합니다.");
                            ui.add_space(18.0);
                            if ui
                                .add_enabled(
                                    self.dialog.is_none(),
                                    egui::Button::new("이미지 열기    Ctrl+O"),
                                )
                                .clicked()
                            {
                                self.choose_file(&ctx);
                            }
                            ui.add_space(12.0);
                            ui.weak("JPG · PNG · WebP · GIF · BMP · TIFF 외");
                        }
                    });
                },
            );
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ui.painter().with_clip_rect(canvas);
            painter.rect_filled(
                canvas.shrink(8.0),
                8.0,
                Color32::from_rgba_unmultiplied(30, 42, 66, 235),
            );
            painter.rect_stroke(
                canvas.shrink(12.0),
                8.0,
                Stroke::new(2.0, ACCENT),
                egui::StrokeKind::Inside,
            );
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                "이미지를 놓아 열기",
                FontId::proportional(22.0),
                ACCENT,
            );
        }
    }
    fn update_title(&mut self, ctx: &Context) {
        let filename = self
            .gallery
            .as_ref()
            .and_then(|g| g.files.get(g.index))
            .map(|entry| entry.name.clone())
            .or_else(|| {
                self.last_path
                    .as_ref()?
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            });
        let state = if self.picture.is_some() {
            format!("{:.0}%", self.view.scale * 100.0)
        } else if self.error.is_some() {
            "열기 실패".into()
        } else {
            "여는 중…".into()
        };
        let title = filename.map_or_else(
            || APP_NAME.into(),
            |name| format!("{name} — {APP_NAME} · {state}"),
        );
        if title != self.last_title {
            self.last_title.clone_from(&title);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.shortcuts(&ctx);
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.open_path(path);
        }
        self.toolbar(ui);
        self.status(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BACKGROUND))
            .show(ui, |ui| self.draw_canvas(ui));
        self.update_title(&ctx);
        egui::Window::new("단축키")
            .open(&mut self.help)
            .resizable(false)
            .collapsible(false)
            .show(&ctx, |ui| {
                egui::Grid::new("shortcuts")
                    .spacing(Vec2::new(30.0, 12.0))
                    .show(ui, |ui| {
                        for (label, key) in [
                            ("이미지 열기", "Ctrl+O"),
                            ("이전 / 다음", "← ↑ / → ↓"),
                            ("확대 / 축소", "휠 · + / −"),
                            ("이미지 이동", "마우스 드래그"),
                            ("화면 맞춤 / 실제 크기", "0 / 1"),
                            ("전체 화면 / 나가기", "F11 / Esc"),
                        ] {
                            ui.label(label);
                            ui.label(key);
                            ui.end_row();
                        }
                    });
                ui.separator();
                ui.weak("움직이는 이미지와 다중 페이지 이미지는 첫 프레임을 표시합니다.");
            });
        if self.loading || self.dialog.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
}

impl eframe::App for ViewerApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

#[cfg(test)]
mod tests;
