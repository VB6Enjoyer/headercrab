//! Editor widgets: star rating and tag/author chips.

use eframe::egui::{self, Color32, CornerRadius, Id, RichText, Sense, Stroke, Vec2};
use headercrab_core::{ListSummary, Shared};

use crate::suggest::Vocabulary;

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
    /// Enter in the empty box: save.
    Save,
}

/// The id of a chip list's text box, so other code can focus it.
pub fn input_id(id: Id) -> Id {
    id.with("input")
}

/// A list of chips with a text box to add more. `partial` entries (on some
/// selected files but not all) are drawn faded, with a "+" to add them to
/// every selected file. Typing offers matching names from `vocab`; with the
/// box empty, up to `suggest_count` frequently used names are offered below.
/// `color_of` gives a chip its color (from the tag sets), if it has one.
#[allow(clippy::too_many_arguments)]
pub fn chip_list(
    ui: &mut egui::Ui,
    id: Id,
    list: &ListSummary,
    input: &mut String,
    hint: &str,
    allow_reorder: bool,
    vocab: &Vocabulary,
    suggest_count: usize,
    color_of: &dyn Fn(&str) -> Option<Color32>,
) -> Option<ListEdit> {
    let mut edit = None;
    let accent = ui.visuals().selection.bg_fill;
    let has = |items: &[String], name: &str| items.iter().any(|i| same_name(i, name));
    let on_all = |name: &str| has(&list.common, name);
    let listed = |name: &str| has(&list.common, name) || has(&list.partial, name);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (index, item) in list.common.iter().enumerate() {
            let color = color_of(item);
            let fill = color.unwrap_or(accent.gamma_multiply(0.35));
            let ink = color.map(ink_on);
            let (click, response) = chip(ui, item, fill, Stroke::NONE, ink, false, allow_reorder);
            if click == ChipClick::Remove {
                edit = Some(ListEdit::Remove(item.clone()));
            }
            if allow_reorder {
                if let Some(order) = reorder_by_drag(ui, &response, index, item, &list.common) {
                    edit = Some(ListEdit::Reorder(order));
                }
            }
        }
        for item in &list.partial {
            let border = color_of(item).unwrap_or(ui.visuals().weak_text_color());
            let stroke = Stroke::new(1.0, border);
            match chip(ui, item, Color32::TRANSPARENT, stroke, None, true, false).0 {
                ChipClick::Remove => edit = Some(ListEdit::Remove(item.clone())),
                ChipClick::Add => edit = Some(ListEdit::Add(vec![item.clone()])),
                ChipClick::None => {}
            }
        }
    });

    // Typing shows matching names in a popup: Up/Down to pick one, Enter or
    // Tab to add it. The first entry is always what was typed, so Enter
    // without picking adds exactly that.
    let output = egui::CompletionPopup::new(input_id(id))
        .word_boundary(|c| c == ',' || c == ';')
        .align(egui::RectAlign::BOTTOM_START)
        .show(
            ui,
            egui::TextEdit::singleline(input)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
            |query| {
                let typed = query.word.trim();
                if typed.is_empty() {
                    return Vec::new();
                }
                let first = vocab.known(typed).unwrap_or(typed).to_string();
                let others: Vec<String> =
                    vocab.matches(typed, |name| on_all(name) || same_name(name, &first), 8);
                if others.is_empty() {
                    return Vec::new();
                }
                let typed_entry = if vocab.known(typed).is_some() {
                    egui::Suggestion::new(first)
                } else {
                    egui::Suggestion::new(first).description("new")
                };
                std::iter::once(typed_entry)
                    .chain(others.into_iter().map(egui::Suggestion::new))
                    .collect()
            },
        );
    let response = output.text_edit.response.response;

    // Enter, Tab on a suggestion, or a comma adds what's in the box; it keeps
    // focus for the next one.
    let typed_comma = input.contains(',') || input.contains(';');
    let pressed_enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if pressed_enter && input.trim().is_empty() && output.accepted.is_none() {
        input.clear();
        edit = Some(ListEdit::Save);
        response.request_focus();
    } else if output.accepted.is_some() || typed_comma || pressed_enter {
        let items: Vec<String> = input
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| vocab.known(s).unwrap_or(s).to_string())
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

    if input.is_empty() && suggest_count > 0 {
        let frequent = vocab.top(listed, suggest_count);
        if !frequent.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                ui.label(RichText::new("Suggested:").weak().small());
                for name in frequent {
                    let button = ui
                        .small_button(format!("+ {name}"))
                        .on_hover_text("Add to the selected files");
                    if button.clicked() {
                        edit = Some(ListEdit::Add(vec![name]));
                    }
                }
            });
        }
    }
    edit
}

/// A one-line text box that offers values from `vocab` as you type (e.g.
/// series names for Subject). Returns whether the text changed, and whether
/// Enter was pressed in it.
pub fn completing_text(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    hint: &str,
    vocab: &Vocabulary,
) -> (bool, bool) {
    let output = egui::CompletionPopup::new(id)
        .word_boundary(|_| false)
        .align(egui::RectAlign::BOTTOM_START)
        .show(
            ui,
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
            |query| {
                let typed = query.text.trim();
                if typed.is_empty() {
                    return Vec::new();
                }
                let first = vocab.known(typed).unwrap_or(typed).to_string();
                let others = vocab.matches(typed, |name| same_name(name, &first), 8);
                // Nothing to offer beyond what's already typed.
                if others.is_empty() {
                    return Vec::new();
                }
                std::iter::once(egui::Suggestion::new(first))
                    .chain(others.into_iter().map(egui::Suggestion::new))
                    .collect()
            },
        );
    let response = &output.text_edit.response.response;
    let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if entered {
        // Enter means "save" here; keep the cursor in the box.
        response.request_focus();
    }
    (
        response.changed() || output.accepted.is_some(),
        entered && output.accepted.is_none(),
    )
}

/// A one-line box for a single name that offers matches from `vocab` as you
/// type. Returns the box's response, and whether a suggestion was just
/// picked (the box then holds it).
pub fn completing_input(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    hint: &str,
    vocab: &Vocabulary,
    width: f32,
) -> (egui::Response, bool) {
    let output = egui::CompletionPopup::new(id)
        .word_boundary(|_| false)
        .align(egui::RectAlign::BOTTOM_START)
        .show(
            ui,
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(width),
            |query| {
                let typed = query.text.trim();
                if typed.is_empty() {
                    return Vec::new();
                }
                // What was typed comes first, so Enter without picking keeps it.
                let first = vocab.known(typed).unwrap_or(typed).to_string();
                let others = vocab.matches(typed, |name| same_name(name, &first), 8);
                if others.is_empty() {
                    return Vec::new();
                }
                std::iter::once(egui::Suggestion::new(first))
                    .chain(others.into_iter().map(egui::Suggestion::new))
                    .collect()
            },
        );
    let accepted = output.accepted.is_some();
    (output.text_edit.response.response, accepted)
}

/// How many of the selected files have a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    All,
    Part,
    Absent,
}

/// A tag in a tag set, to click on or off: filled when every selected file
/// has it, outlined when some do, plain when none do. `None`: nothing is
/// selected. `color` is the tag's own color (blue if it has none). Can be
/// dragged.
pub fn toggle_chip(
    ui: &mut egui::Ui,
    text: &str,
    coverage: Option<Coverage>,
    color: Option<Color32>,
) -> egui::Response {
    let visuals = ui.visuals().clone();
    let accent = visuals.selection.bg_fill;
    let border = visuals.widgets.noninteractive.bg_stroke.color;
    let (fill, stroke, color) = match (coverage, color) {
        (Some(Coverage::All), Some(c)) => (c, Stroke::NONE, ink_on(c)),
        (Some(Coverage::All), None) => (
            accent.gamma_multiply(0.7),
            Stroke::NONE,
            visuals.strong_text_color(),
        ),
        (Some(Coverage::Part), c) => {
            let c = c.unwrap_or(accent);
            (
                c.gamma_multiply(0.18),
                Stroke::new(1.5, c),
                visuals.text_color(),
            )
        }
        (_, Some(c)) => (
            visuals.faint_bg_color,
            Stroke::new(1.0, c.gamma_multiply(0.8)),
            visuals.text_color(),
        ),
        (_, None) => (
            visuals.faint_bg_color,
            Stroke::new(1.0, border),
            visuals.text_color(),
        ),
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let pad = Vec2::new(7.0, 2.0);
    let (rect, response) =
        ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::click_and_drag());
    let stroke = if response.hovered() && coverage.is_some() {
        Stroke::new(1.0, visuals.strong_text_color())
    } else {
        stroke
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, color);
    let tip = match coverage {
        Some(Coverage::All) => "On every selected file: click to remove it from them",
        Some(Coverage::Part) => "On some of the selected files: click to add it to all of them",
        Some(Coverage::Absent) => "Click to add it to the selected files",
        None => "Select files to add or remove this tag",
    };
    let response = response.on_hover_text(tip);
    if coverage.is_some() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Black or white, whichever reads better on `color`.
pub fn ink_on(color: Color32) -> Color32 {
    let [r, g, b, _] = color.to_array();
    let luma = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
    if luma > 150.0 {
        Color32::from_gray(20)
    } else {
        Color32::WHITE
    }
}

/// Tags and authors are compared ignoring case, as Windows search does.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[derive(PartialEq, Eq)]
enum ChipClick {
    None,
    Remove,
    Add,
}

/// Draws one chip as a single widget of known size, so a row of them wraps
/// instead of widening the panel. `partial` chips are faded and get a "+"
/// (add to every selected file) besides the "×". `draggable` chips can be
/// dragged to reorder them. `ink` is the text color on a colored chip.
fn chip(
    ui: &mut egui::Ui,
    text: &str,
    fill: Color32,
    stroke: Stroke,
    ink: Option<Color32>,
    partial: bool,
    draggable: bool,
) -> (ChipClick, egui::Response) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text_color = match ink {
        Some(ink) => ink,
        None if partial => ui.visuals().weak_text_color(),
        None => ui.visuals().text_color(),
    };
    let weak = ink.map_or(ui.visuals().weak_text_color(), |ink| {
        ink.gamma_multiply(0.7)
    });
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
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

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
    let highlight = ink.unwrap_or(ui.visuals().strong_text_color());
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
    } else if draggable {
        response.on_hover_cursor(egui::CursorIcon::Grab)
    } else {
        response
    };

    let click = match (response.clicked(), over_cross, over_plus) {
        (true, true, _) => ChipClick::Remove,
        (true, _, true) => ChipClick::Add,
        _ => ChipClick::None,
    };
    (click, response)
}

/// Drag-to-reorder for one chip: shows the dragged name under the pointer
/// and a bar where it would land, and returns the new order when dropped.
fn reorder_by_drag(
    ui: &egui::Ui,
    response: &egui::Response,
    index: usize,
    item: &str,
    items: &[String],
) -> Option<Vec<String>> {
    if response.dragged() {
        response.dnd_set_drag_payload(index);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            let layer = egui::LayerId::new(egui::Order::Tooltip, response.id);
            let painter = ui.ctx().layer_painter(layer);
            let galley = painter.layout_no_wrap(
                item.to_string(),
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().strong_text_color(),
            );
            let rect =
                egui::Rect::from_center_size(pos, galley.size()).expand2(Vec2::new(6.0, 2.0));
            painter.rect_filled(rect, CornerRadius::same(6), ui.visuals().selection.bg_fill);
            painter.galley(rect.min + Vec2::new(6.0, 2.0), galley, Color32::WHITE);
        }
    }
    let from = *response.dnd_hover_payload::<usize>()?;
    if from == index {
        return None;
    }
    // Dropping on a chip puts the dragged one in its place: before it when
    // moving left, after it when moving right.
    let x = if from > index {
        response.rect.left() - 2.0
    } else {
        response.rect.right() + 2.0
    };
    ui.painter().vline(
        x,
        response.rect.y_range(),
        Stroke::new(2.0, ui.visuals().selection.stroke.color),
    );
    response.dnd_release_payload::<usize>()?;
    let mut order = items.to_vec();
    let moved = order.remove(from);
    order.insert(index, moved);
    Some(order)
}
