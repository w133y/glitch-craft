//! The Formula effect in the inspector: its code over the whole width, the mistake under it
//! (translated, with the line) and a short guide to the language.
use crate::i18n::I18n;
use eframe::egui::{self, RichText};
use gc_algos::formula::{self, lang};
use gc_core::{EffectInstance, ParamValue};

/// A mistake in the code, in the interface language: "Line 2: unknown name "q"".
pub fn error_text(t: &I18n, e: &lang::Error) -> String {
    use lang::ErrorKind as K;
    let one = |key: &str, k: &str, v: String| t.tr_args(key, &[(k, v.into())]);
    let what = match &e.kind {
        K::BadChar(c) => one("fx-err-char", "c", c.to_string()),
        K::Expected(w) => {
            let thing = match *w {
                "a value" => t.tr("fx-exp-value"),
                "a name" => t.tr("fx-exp-name"),
                "a number" => t.tr("fx-exp-number"),
                "the end of the line" => t.tr("fx-exp-end"),
                quoted => quoted.to_string(),
            };
            one("fx-err-expected", "what", thing)
        }
        K::UnknownName(n) => one("fx-err-name", "name", n.clone()),
        K::UnknownFunction(n) => one("fx-err-function", "name", n.clone()),
        K::Args { usage } => one("fx-err-args", "usage", usage.to_string()),
        K::ReadOnly(n) => one("fx-err-read-only", "name", n.clone()),
        K::Taken(n) => one("fx-err-taken", "name", n.clone()),
        K::TooBig => t.tr("fx-err-too-big"),
    };
    t.tr_args(
        "fx-err-line",
        &[("line", (e.line as i64).into()), ("what", what.into())],
    )
}

/// The label of slider `p1`…`p4`: its name from "Slider names", else its own.
pub fn slider_label(e: &EffectInstance, id: &str, own: String) -> String {
    let i = match id {
        "p1" => 0,
        "p2" => 1,
        "p3" => 2,
        "p4" => 3,
        _ => return own,
    };
    let names = formula::slider_names(&e.params);
    if names[i].is_empty() {
        own
    } else {
        names[i].clone()
    }
}

/// The code field, the mistake under it and the guide.
pub fn editor(ui: &mut egui::Ui, t: &I18n, e: &mut EffectInstance) {
    ui.label(super::widgets::ctl_label(t, "Code"));
    let mut code = e.params.text("code").to_string();
    let r = ui.add(
        egui::TextEdit::multiline(&mut code)
            .code_editor()
            .desired_rows(7)
            .desired_width(f32::INFINITY)
            .char_limit(lang::MAX_LEN),
    );
    if r.changed() {
        e.params
            .0
            .insert("code".into(), ParamValue::Text(code.clone()));
    }
    if let Some(err) = formula::check(&code) {
        ui.label(
            RichText::new(format!("⚠ {}", error_text(t, &err))).color(ui.visuals().error_fg_color),
        );
    }
    egui::CollapsingHeader::new(t.tr("fx-formula-help"))
        .id_salt("formula-help")
        .default_open(false)
        .show(ui, |ui| {
            ui.label(RichText::new(t.tr("fx-formula-guide")).small());
        });
}
