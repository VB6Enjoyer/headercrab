//! The image preview: fits the pane by default; scroll to zoom around the
//! cursor, drag to pan, double-click to switch between fit and 100%.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, TextureHandle, Vec2};

#[derive(Default)]
pub struct PreviewView {
    /// `None` = fit to the pane. Otherwise the scale relative to the
    /// original image, where 1.0 means one image pixel per screen pixel.
    zoom: Option<f32>,
    /// Offset of the image centre from the pane centre, in points.
    pan: Vec2,
}

const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 32.0;

impl PreviewView {
    pub fn reset(&mut self) {
        *self = PreviewView::default();
    }

    pub fn zoom_label(&self) -> String {
        match self.zoom {
            None => "Fit".into(),
            Some(z) => format!("{:.0}%", z * 100.0),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, texture: &TextureHandle, original_size: [u32; 2]) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let original = Vec2::new(original_size[0] as f32, original_size[1] as f32);

        // Scale in points per original pixel.
        let fit = (rect.width() / original.x)
            .min(rect.height() / original.y)
            .min(1.0 / ppp)
            .max(f32::MIN_POSITIVE);
        let mut scale = self.zoom.map_or(fit, |z| z / ppp);

        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let new_scale =
                    (scale * (scroll * 0.0025).exp()).clamp(MIN_ZOOM / ppp, MAX_ZOOM / ppp);
                // Keep the point under the cursor in place.
                if let Some(cursor) = response.hover_pos() {
                    let from_centre = cursor - (rect.center() + self.pan);
                    self.pan += from_centre - from_centre * (new_scale / scale);
                }
                scale = new_scale;
                self.zoom = Some(scale * ppp);
            }
        }
        if response.dragged() {
            self.pan += response.drag_delta();
            if self.zoom.is_none() {
                self.zoom = Some(scale * ppp);
            }
        }
        if response.double_clicked() {
            if self.zoom.is_none() {
                self.zoom = Some(1.0);
                // Zoom in on the spot that was double-clicked.
                if let Some(pos) = response.interact_pointer_pos() {
                    let from_centre = pos - rect.center();
                    self.pan = from_centre - from_centre * ((1.0 / ppp) / scale);
                }
            } else {
                self.reset();
            }
            scale = self.zoom.map_or(fit, |z| z / ppp);
        }
        if self.zoom.is_none() {
            self.pan = Vec2::ZERO;
        }

        let image_rect = Rect::from_center_size(rect.center() + self.pan, original * scale);
        let painter = ui.painter_at(rect);
        painter.image(
            texture.id(),
            image_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        if response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }
}
