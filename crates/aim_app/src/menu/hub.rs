use super::RecentSessionEntry;
use crate::theme;

pub(super) fn draw_accuracy_chart(ui: &mut egui::Ui, recent: &[RecentSessionEntry]) {
    let mut entries: Vec<&RecentSessionEntry> = recent.iter().take(7).collect();
    entries.reverse();
    let delta_text = if entries.len() >= 2 {
        let d = entries[entries.len() - 1].accuracy_pct - entries[0].accuracy_pct;
        format!("{:+.1}%", d)
    } else if let Some(last) = entries.last() {
        format!("{:.1}%", last.accuracy_pct)
    } else {
        "NO DATA".to_string()
    };
    ui.horizontal(|ui| {
        ui.label(theme::headline_sm("Recent accuracy"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = if entries.len() >= 2
                && entries[entries.len() - 1].accuracy_pct >= entries[0].accuracy_pct
            {
                theme::SUCCESS
            } else {
                theme::ON_SURFACE_VARIANT
            };
            ui.label(theme::label_sm(delta_text).color(color));
        });
    });
    ui.add_space(theme::SP_XS);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 88.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let slots = 7_usize;
    let gap = 6.0;
    let bar_w = ((rect.width() - gap * (slots as f32 - 1.0)) / slots as f32).max(8.0);
    let pad_start = slots.saturating_sub(entries.len());
    for i in 0..slots {
        let x = rect.left() + i as f32 * (bar_w + gap);
        let slot_entry = if i >= pad_start && !entries.is_empty() {
            Some(entries[i - pad_start])
        } else {
            None
        };
        let is_latest = slot_entry.is_some() && i == slots - 1;
        let label = match slot_entry {
            Some(e) => e.kind.display_name().chars().take(4).collect::<String>(),
            None => "—".to_string(),
        };
        if let Some(entry) = slot_entry {
            let v = entry.accuracy_pct.clamp(0.0, 100.0) as f32;
            let frac = (v / 100.0).clamp(0.08, 1.0);
            let bar_h = (rect.height() - 20.0) * frac;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - 18.0 - bar_h),
                egui::pos2(x + bar_w, rect.bottom() - 18.0),
            );
            let fill = if is_latest {
                theme::PRIMARY
            } else {
                theme::SURFACE_CONTAINER_HIGH
            };
            p.rect_filled(bar_rect, 4.0, fill);
            let hit_resp = ui.interact(
                bar_rect,
                ui.scope_id().with(("acc_bar", i)),
                egui::Sense::hover(),
            );
            hit_resp.on_hover_text(format!(
                "{}: {:.1}% (Score {})",
                entry.kind.display_name(),
                entry.accuracy_pct,
                entry.score
            ));
        } else {
            let empty_h = (rect.height() - 20.0) * 0.25;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - 18.0 - empty_h),
                egui::pos2(x + bar_w, rect.bottom() - 18.0),
            );
            p.rect_stroke(
                bar_rect,
                4.0,
                egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
                egui::StrokeKind::Inside,
            );
            let hit_resp = ui.interact(
                bar_rect,
                ui.scope_id().with(("acc_bar_empty", i)),
                egui::Sense::hover(),
            );
            hit_resp.on_hover_text("No session recorded");
        }
        p.text(
            egui::pos2(x + bar_w * 0.5, rect.bottom() - 1.0),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::proportional(12.0),
            if is_latest {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
    }
}
