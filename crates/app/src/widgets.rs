//! Editor widgets: star rating and tag/author chips.

use eframe::egui::{self, Color32, CornerRadius, Id, RichText, Sense, Stroke, Vec2};
use headercrab_core::{ListSummary, Shared};

/// Five clickable stars. Clicking the current rating clears it.
/// Returns the new rating if the user clicked.
pub fn stars(ui: &mut egui::Ui, rating: &Shared<u8>) -> Option<u8> {
    let current = rating.same().copied().unwrap_or(0);
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for star in 1..=5u8 {
            let filled = star <= current;
            let color = if filled {
                Color32::from_rgb(0xF2, 0xB0, 0x1E)
            } else {
                ui.visuals().weak_text_color()
            };
            let text = RichText::new(if filled { "★" } else { "☆" })
                .size(22.0)
                .color(color);
            let response = ui
                .add(egui::Label::new(text).sense(Sense::click()))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{star} star{}", if star == 1 { "" } else { "s" }));
            if response.clicked() {
                clicked = Some(if star == current { 0 } else { star });
            }
        }
        if matches!(rating, Shared::Mixed) {
            ui.label(RichText::new("(multiple values)").weak().italics());
        }
    });
    clicked
}

/// What the user did to a chip list.
pub enum ListEdit {
    Add(Vec<String>),
    Remove(String),
    /// New order for the whole list (only offered with one file selected).
    Reorder(Vec<String>),
}

/// A list of chips with a text box to add more. `partial` entries (on some
/// selected files but not all) are drawn faded, with a "+" to add them to
/// every selected file.
pub fn chip_list(
    ui: &mut egui::Ui,
    id: Id,
    list: &ListSummary,
    input: &mut String,
    hint: &str,
    allow_reorder: bool,
) -> Option<ListEdit> {
    let mut edit = None;
    let accent = ui.visuals().selection.bg_fill;

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (index, item) in list.common.iter().enumerate() {
            let fill = accent.gamma_multiply(0.35);
            let draw = |ui: &mut egui::Ui| chip(ui, item, fill, Stroke::NONE, false);
            let click = if allow_reorder {
                let inner = ui.dnd_drag_source(id.with(("chip", index)), index, draw);
                if let Some(from) = inner.response.dnd_release_payload::<usize>() {
                    if *from != index {
                        let mut order = list.common.clone();
                        let moved = order.remove(*from);
                        order.insert(index, moved);
                        edit = Some(ListEdit::Reorder(order));
                    }
                }
                inner.inner
            } else {
                draw(ui)
            };
            if click == ChipClick::Remove {
                edit = Some(ListEdit::Remove(item.clone()));
            }
        }
        for item in &list.partial {
            let stroke = Stroke::new(1.0, ui.visuals().weak_text_color());
            match chip(ui, item, Color32::TRANSPARENT, stroke, true) {
                ChipClick::Remove => edit = Some(ListEdit::Remove(item.clone())),
                ChipClick::Add => edit = Some(ListEdit::Add(vec![item.clone()])),
                ChipClick::None => {}
            }
        }
    });

    let response = ui.add(
        egui::TextEdit::singleline(input)
            .id(id.with("input"))
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    // Enter or a comma adds what was typed; the box keeps focus for the next one.
    let typed_comma = input.contains(',') || input.contains(';');
    let pressed_enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if typed_comma || pressed_enter {
        let items: Vec<String> = input
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        input.clear();
        if !items.is_empty() {
            edit = Some(ListEdit::Add(items));
        }
        response.request_focus();
    } else if response.has_focus()
        && input.is_empty()
        && ui.input(|i| i.key_pressed(egui::Key::Backspace))
    {
        if let Some(last) = list.common.last() {
            edit = Some(ListEdit::Remove(last.clone()));
        }
    }
    edit
}

#[derive(PartialEq, Eq)]
enum ChipClick {
    None,
    Remove,
    Add,
}

/// Draws one chip as a single widget of known size, so a row of them wraps
/// instead of widening the panel. `partial` chips are faded and get a "+"
/// (add to every selected file) besides the "×".
fn chip(ui: &mut egui::Ui, text: &str, fill: Color32, stroke: Stroke, partial: bool) -> ChipClick {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text_color = if partial {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().text_color()
    };
    let weak = ui.visuals().weak_text_color();
    let painter = ui.painter();
    let label = painter.layout_no_wrap(text.to_string(), font.clone(), text_color);
    let cross = painter.layout_no_wrap("×".into(), font.clone(), weak);
    let plus = partial.then(|| painter.layout_no_wrap("+".into(), font, weak));

    let pad = Vec2::new(6.0, 2.0);
    let gap = 5.0;
    let icon_w = cross.size().x + plus.as_ref().map_or(0.0, |p| p.size().x + gap);
    let size = Vec2::new(
        pad.x * 2.0 + label.size().x + gap + icon_w,
        pad.y * 2.0 + label.size().y,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let mut x = rect.left() + pad.x;
    let y = rect.center().y;
    let label_pos = egui::pos2(x, y - label.size().y / 2.0);
    x += label.size().x + gap;
    let mut plus_rect = None;
    if let Some(plus) = &plus {
        plus_rect = Some(egui::Rect::from_min_size(
            egui::pos2(x, y - plus.size().y / 2.0),
            plus.size(),
        ));
        x += plus.size().x + gap;
    }
    let cross_rect =
        egui::Rect::from_min_size(egui::pos2(x, y - cross.size().y / 2.0), cross.size());

    // Generous hit areas: each icon owns its slice of the chip, full height,
    // from halfway to its neighbour to the chip's edge.
    let label_end = label_pos.x + label.size().x;
    let cross_start = match plus_rect {
        Some(p) => (p.right() + cross_rect.left()) / 2.0,
        None => label_end + gap / 2.0,
    };
    let cross_zone = egui::Rect::from_x_y_ranges(cross_start..=rect.right(), rect.y_range());
    let plus_zone = plus_rect
        .map(|_| egui::Rect::from_x_y_ranges(label_end + gap / 2.0..=cross_start, rect.y_range()));
    let pointer = response.interact_pointer_pos().or(response.hover_pos());
    let over_cross = pointer.is_some_and(|p| cross_zone.contains(p));
    let over_plus = pointer.is_some_and(|p| plus_zone.is_some_and(|z| z.contains(p)));

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(label_pos, label, text_color);
    let highlight = ui.visuals().strong_text_color();
    if let (Some(plus), Some(r)) = (plus, plus_rect) {
        painter.galley(r.min, plus, if over_plus { highlight } else { weak });
    }
    painter.galley(
        cross_rect.min,
        cross,
        if over_cross { highlight } else { weak },
    );

    let response = if over_cross {
        response
            .on_hover_text("Remove")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    } else if over_plus {
        response
            .on_hover_text("Add to all selected files")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    } else if partial {
        response.on_hover_text("On some of the selected files, not all")
    } else {
        response
    };

    if response.clicked() {
        if over_cross {
            return ChipClick::Remove;
        }
        if over_plus {
            return ChipClick::Add;
        }
    }
    ChipClick::None
}
