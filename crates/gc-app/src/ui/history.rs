//! The "History" panel: steps, click — go to that state.
use crate::state::history_key;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};

/// The translated step name; AI steps get the "AI: " prefix.
pub fn label(s: &Shell, l: &str) -> String {
    let (prefix, l) = match l.strip_prefix("AI: ") {
        Some(rest) => (format!("{}: ", s.tr("hist-ai")), rest),
        None => (String::new(), l),
    };
    let key = history_key(l);
    let tr = s.tr(&key);
    format!("{prefix}{}", if tr == key { l.to_string() } else { tr })
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        ui.label(RichText::new(s.tr("history-empty")).color(theme::TEXT_DIM));
        return;
    };
    let pos = t.history.position();
    let labels = t.history.labels();
    let mut jump = None;
    let w = ui.available_width();
    let rows = std::iter::once(s.tr("history-open")).chain(labels.iter().map(|l| label(s, l)));
    for (i, text) in rows.enumerate() {
        let mut rt = RichText::new(text);
        if i > pos {
            rt = rt.color(theme::TEXT_DIM).italics();
        }
        if ui
            .add_sized(
                [w, 20.0],
                egui::Button::new(rt)
                    .right_text("")
                    .selected(i == pos)
                    .frame(false),
            )
            .clicked()
        {
            jump = Some(i);
        }
    }
    if let Some(n) = jump {
        s.with_tab(|t| t.jump(n));
    }
}
