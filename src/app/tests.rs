use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

use eframe::egui::{
    self, Context, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    RawInput, Rect, TouchPhase, Vec2,
};

use super::ViewerApp;
use crate::loader::Loader;

#[derive(Debug)]
struct DroppedPath(PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

struct Harness {
    ctx: Context,
    app: ViewerApp,
    completed: mpsc::Receiver<()>,
    time: f64,
}

impl Harness {
    fn new() -> Self {
        let ctx = Context::default();
        let mut app = ViewerApp::new(&ctx, None, None).unwrap();
        // Observe real loader completions without sleeps or polling a deadline.
        let (sender, completed) = mpsc::channel();
        app.loader = Loader::new(move || {
            let _ = sender.send(());
        })
        .unwrap();
        let mut harness = Self {
            ctx,
            app,
            completed,
            time: 0.0,
        };
        harness.frame(RawInput::default());
        harness
    }

    fn frame(&mut self, mut input: RawInput) {
        self.time += 1.0 / 60.0;
        input.time = Some(self.time);
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0)));
        self.ctx
            .run_ui(input, |ui| self.app.draw(ui))
            .drop_without_applying_deltas();
    }

    fn events(&mut self, events: Vec<Event>) {
        self.frame(RawInput {
            events,
            ..Default::default()
        });
    }

    fn key(&mut self, key: Key) {
        self.events(
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .into(),
        );
    }

    fn drop_path(&mut self, path: &Path) {
        self.frame(RawInput {
            dropped_files: vec![Arc::new(DroppedPath(path.to_owned()))],
            ..Default::default()
        });
        self.wait_loaded();
    }

    fn wait_loaded(&mut self) {
        while self.app.loading {
            self.completed
                .recv_timeout(Duration::from_secs(10))
                .expect("the image worker did not complete its request");
            self.frame(RawInput::default());
        }
    }

    fn selected(&self) -> &str {
        let gallery = self.app.gallery.as_ref().unwrap();
        &gallery.files[gallery.index].name
    }

    fn wheel(&mut self, position: Pos2, delta: f32, unit: MouseWheelUnit) {
        self.events(vec![
            Event::PointerMoved(position),
            Event::MouseWheel {
                unit,
                delta: Vec2::new(0.0, delta),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn button(&mut self, position: Pos2, pressed: bool) {
        self.events(vec![
            Event::PointerMoved(position),
            Event::PointerButton {
                pos: position,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn double_click(&mut self, position: Pos2) {
        // Keep separate double-click gestures outside egui's triple-click interval.
        self.time += 1.0;
        for _ in 0..2 {
            self.button(position, true);
            self.button(position, false);
        }
    }

    fn pixel_at(&self, position: Pos2) -> Vec2 {
        let picture = self.app.picture.as_ref().unwrap();
        let rectangle =
            self.app
                .view
                .image_rect(picture.size, self.app.canvas, self.ctx.pixels_per_point());
        (position - rectangle.min) * self.ctx.pixels_per_point() / self.app.view.scale
    }
}

fn write_image(path: &Path, width: usize, height: usize) {
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes.resize(bytes.len() + width * height * 3, 160);
    fs::write(path, bytes).unwrap();
}

fn assert_close(actual: Vec2, expected: Vec2) {
    assert!(
        (actual - expected).length() < 0.01,
        "expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn arrow_keys_follow_natural_sibling_order_and_stop_at_both_ends() {
    let directory = tempfile::tempdir().unwrap();
    for name in ["image10.ppm", "image2.ppm", "image1.ppm"] {
        write_image(&directory.path().join(name), 2, 1);
    }
    fs::write(directory.path().join("notes.txt"), "not an image").unwrap();
    let nested = directory.path().join("nested");
    fs::create_dir(&nested).unwrap();
    write_image(&nested.join("image3.ppm"), 2, 1);
    let mut ui = Harness::new();
    ui.drop_path(&directory.path().join("image2.ppm"));
    assert_eq!(ui.app.gallery.as_ref().unwrap().files.len(), 3);
    assert_eq!(ui.selected(), "image2.ppm");

    ui.key(Key::ArrowRight);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "image10.ppm");
    let last_request = ui.app.request;
    ui.key(Key::ArrowDown);
    assert_eq!(ui.selected(), "image10.ppm");
    assert_eq!(
        ui.app.request, last_request,
        "the last image must not wrap or reload"
    );

    ui.key(Key::ArrowUp);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "image2.ppm");
    ui.key(Key::ArrowLeft);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "image1.ppm");
    let first_request = ui.app.request;
    ui.key(Key::ArrowLeft);
    assert_eq!(ui.selected(), "image1.ppm");
    assert_eq!(
        ui.app.request, first_request,
        "the first image must not wrap or reload"
    );

    ui.key(Key::ArrowDown);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "image2.ppm");
    assert!(ui.app.error.is_none());
    assert!(ui.app.picture.is_some());
}

#[test]
fn wheel_zoom_anchors_the_cursor_and_only_handles_the_canvas() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("large.ppm");
    write_image(&path, 1200, 800);
    let mut ui = Harness::new();
    ui.drop_path(&path);
    let pointer = ui.app.canvas.center() + Vec2::new(100.0, -60.0);
    ui.events(vec![Event::PointerMoved(pointer)]);
    let pixel = ui.pixel_at(pointer);
    let initial_scale = ui.app.view.scale;

    ui.wheel(pointer, 1.0, MouseWheelUnit::Line);
    assert!(ui.app.view.scale > initial_scale, "wheel up must zoom in");
    assert!(!ui.app.view.fitted);
    assert_close(ui.pixel_at(pointer), pixel);

    let enlarged_scale = ui.app.view.scale;
    ui.wheel(pointer, -40.0, MouseWheelUnit::Point);
    assert!(
        ui.app.view.scale < enlarged_scale,
        "wheel down must zoom out"
    );
    assert!((ui.app.view.scale - initial_scale).abs() < 0.0001);
    assert_close(ui.pixel_at(pointer), pixel);

    let outside = Pos2::new(5.0, 5.0);
    assert!(!ui.app.canvas.contains(outside));
    ui.events(vec![Event::PointerMoved(outside)]);
    ui.wheel(outside, 3.0, MouseWheelUnit::Line);
    assert!((ui.app.view.scale - initial_scale).abs() < 0.0001);
}

#[test]
fn pointer_drag_pans_and_double_click_toggles_fit_and_actual_size() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("large.ppm");
    write_image(&path, 1200, 800);
    let mut ui = Harness::new();
    ui.drop_path(&path);
    let start = ui.app.canvas.center();
    let first_move = Vec2::new(35.0, 20.0);
    let second_move = Vec2::new(10.0, -5.0);
    ui.events(vec![Event::PointerMoved(start)]);
    ui.button(start, true);
    ui.events(vec![Event::PointerMoved(start + first_move)]);
    assert!(!ui.app.view.fitted);
    assert_close(ui.app.view.offset, first_move);
    ui.events(vec![Event::PointerMoved(start + first_move + second_move)]);
    assert_close(ui.app.view.offset, first_move + second_move);
    ui.frame(RawInput::default());
    assert_close(ui.app.view.offset, first_move + second_move);
    ui.button(start + first_move + second_move, false);

    ui.double_click(start);
    assert!(ui.app.view.fitted);
    assert_close(ui.app.view.offset, Vec2::ZERO);
    assert!(ui.app.view.scale < 1.0);
    ui.double_click(start);
    assert!(!ui.app.view.fitted);
    assert_eq!(ui.app.view.scale, 1.0);
    assert_close(ui.app.view.offset, Vec2::ZERO);
}

#[test]
fn corrupt_images_keep_navigation_and_dropping_a_file_replaces_the_gallery() {
    let original = tempfile::tempdir().unwrap();
    let broken = original.path().join("image1.png");
    fs::write(&broken, "broken PNG").unwrap();
    write_image(&original.path().join("image2.ppm"), 2, 1);
    let replacement = tempfile::tempdir().unwrap();
    write_image(&replacement.path().join("other1.ppm"), 3, 2);
    write_image(&replacement.path().join("other2.ppm"), 4, 2);
    let mut ui = Harness::new();
    ui.drop_path(&broken);
    assert!(!ui.app.loading);
    assert!(ui.app.error.is_some());
    assert!(ui.app.picture.is_none());
    assert_eq!(ui.app.gallery.as_ref().unwrap().files.len(), 2);
    assert!(ui.app.last_title.starts_with("image1.png —"));
    assert!(!ui.app.last_title.ends_with('%'));

    ui.key(Key::ArrowRight);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "image2.ppm");
    assert!(ui.app.error.is_none());
    assert!(ui.app.picture.is_some());
    assert!(ui.app.last_title.starts_with("image2.ppm —"));
    assert!(ui.app.last_title.ends_with('%'));
    ui.key(Key::Plus);
    assert!(!ui.app.view.fitted);

    ui.drop_path(&replacement.path().join("other2.ppm"));
    assert_eq!(ui.selected(), "other2.ppm");
    let gallery = ui.app.gallery.as_ref().unwrap();
    assert_eq!(gallery.files.len(), 2);
    assert!(
        gallery
            .files
            .iter()
            .all(|file| file.name.starts_with("other"))
    );
    assert!(
        ui.app.view.fitted,
        "opening a new file must reset the previous zoom"
    );
    assert!(ui.app.error.is_none());
    assert_eq!(ui.app.picture.as_ref().unwrap().size, Vec2::new(4.0, 2.0));
    ui.key(Key::ArrowLeft);
    ui.wait_loaded();
    assert_eq!(ui.selected(), "other1.ppm");
}
