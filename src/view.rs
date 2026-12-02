use eframe::egui::{Rect, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Physical screen pixels per source pixel (1.0 means actual size at any DPI).
    pub scale: f32,
    pub offset: Vec2,
    pub fitted: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            scale: 1.0,
            offset: Vec2::ZERO,
            fitted: true,
        }
    }
}

impl View {
    pub fn fit(&mut self, image: Vec2, area: Vec2, pixels_per_point: f32) {
        let available = (area - Vec2::splat(48.0)).max(Vec2::splat(1.0));
        self.scale = (available.x * pixels_per_point / image.x)
            .min(available.y * pixels_per_point / image.y)
            .clamp(0.0001, 1.0);
        self.offset = Vec2::ZERO;
        self.fitted = true;
    }

    pub fn actual(&mut self) {
        self.scale = 1.0;
        self.offset = Vec2::ZERO;
        self.fitted = false;
    }

    pub fn zoom(&mut self, factor: f32, anchor: Vec2) {
        let scale = (self.scale * factor).clamp(0.0001, 32.0);
        self.offset = anchor - (anchor - self.offset) * (scale / self.scale);
        self.scale = scale;
        self.fitted = false;
    }

    pub fn image_rect(&self, source: Vec2, canvas: Rect, pixels_per_point: f32) -> Rect {
        Rect::from_center_size(
            canvas.center() + self.offset,
            source * self.scale / pixels_per_point,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_cursor_over_the_same_image_pixel() {
        let mut view = View {
            scale: 0.8,
            offset: Vec2::new(24.0, -10.0),
            fitted: false,
        };
        let cursor = Vec2::new(100.0, 40.0);
        let before = (cursor - view.offset) / view.scale;
        view.zoom(1.5, cursor);
        assert!(((cursor - view.offset) / view.scale - before).length() < 0.001);
        view.zoom(1e9, cursor);
        assert_eq!(view.scale, 32.0);
        view.zoom(1e-9, cursor);
        assert_eq!(view.scale, 0.0001);
    }
    #[test]
    fn actual_size_and_fit_respect_display_dpi() {
        let canvas = Rect::from_min_size(Default::default(), Vec2::new(800.0, 600.0));
        let mut view = View::default();
        view.actual();
        assert_eq!(
            view.image_rect(Vec2::new(200.0, 100.0), canvas, 2.0).size(),
            Vec2::new(100.0, 50.0)
        );
        view.fit(Vec2::new(2000.0, 1000.0), canvas.size(), 2.0);
        let fitted = view.image_rect(Vec2::new(2000.0, 1000.0), canvas, 2.0);
        assert!(fitted.width() <= canvas.width() - 48.0 + 0.001);
        assert_eq!(fitted.center(), canvas.center());
    }
}
