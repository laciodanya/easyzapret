#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Ru,
    En,
}

impl Lang {
    fn text(self, ru: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Ru => ru,
            Self::En => en,
        }
    }
}

struct Row {
    warning: bool,
    ru: &'static str,
    en: &'static str,
}

const SAMPLE: &[Row] = &[
    Row {
        warning: false,
        ru: "Демонстрационное окно открыто",
        en: "Demo window opened",
    },
    Row {
        warning: true,
        ru: "Пример предупреждения: название не задано",
        en: "Sample warning: name not set",
    },
    Row {
        warning: false,
        ru: "Пример журнала загружен",
        en: "Sample log loaded",
    },
];

fn search_key(text: &str) -> String {
    text.trim().to_lowercase()
}

fn visible(row: &Row, lang: Lang, warnings_only: bool, key: &str) -> bool {
    (!warnings_only || row.warning)
        && (key.is_empty() || lang.text(row.ru, row.en).to_lowercase().contains(key))
}

struct Preview {
    lang: Lang,
    dark: bool,
    warnings_only: bool,
    query: String,
}

impl eframe::App for Preview {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("EasyZapret · 0.7.0 Preview");
            ui.horizontal(|ui| {
                ui.label(self.lang.text("Язык", "Language"));
                ui.selectable_value(&mut self.lang, Lang::Ru, "Русский");
                ui.selectable_value(&mut self.lang, Lang::En, "English");
            });
            let l = self.lang;
            if ui
                .checkbox(&mut self.dark, l.text("Тёмная тема", "Dark theme"))
                .changed()
            {
                ctx.set_visuals(if self.dark {
                    egui::Visuals::dark()
                } else {
                    egui::Visuals::light()
                });
            }
            ui.separator();
            ui.heading(l.text("Демонстрационный журнал", "Sample log"));
            ui.label(l.text(
                "Записи вымышлены. Настройки не сохраняются после закрытия.",
                "These are example entries. Settings reset when the window closes.",
            ));
            ui.checkbox(
                &mut self.warnings_only,
                l.text("Только предупреждения", "Warnings only"),
            );
            ui.horizontal(|ui| {
                let label = ui.label(l.text("Поиск по тексту", "Search messages"));
                ui.text_edit_singleline(&mut self.query)
                    .labelled_by(label.id);
                if ui.button(l.text("Очистить", "Clear")).clicked() {
                    self.query.clear();
                }
            });
            ui.separator();
            let key = search_key(&self.query);
            let mut shown = 0;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for row in SAMPLE
                    .iter()
                    .filter(|r| visible(r, l, self.warnings_only, &key))
                {
                    let level = if row.warning {
                        l.text("Предупреждение", "Warning")
                    } else {
                        l.text("Информация", "Info")
                    };
                    ui.label(format!("{level}: {}", l.text(row.ru, row.en)));
                    shown += 1;
                }
                if shown == 0 {
                    ui.label(l.text("Ничего не найдено", "No matching entries"));
                }
            });
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "EasyZapret · UI Preview",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(Preview {
                lang: Lang::Ru,
                dark: true,
                warnings_only: false,
                query: String::new(),
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn russian_search_ignores_case_and_outer_space() {
        let key = search_key("  ПРЕДУПРЕЖДЕНИЯ  ");
        assert!(visible(&SAMPLE[1], Lang::Ru, true, &key));
        assert!(!visible(&SAMPLE[1], Lang::En, true, &key));
    }
    #[test]
    fn level_and_text_both_have_to_match() {
        assert!(!visible(&SAMPLE[0], Lang::En, true, "window"));
        assert!(!visible(&SAMPLE[1], Lang::En, true, "window"));
        assert!(visible(&SAMPLE[0], Lang::En, false, "window"));
    }
    #[test]
    fn empty_query_shows_all_rows_at_selected_level() {
        assert_eq!(
            SAMPLE
                .iter()
                .filter(|r| visible(r, Lang::Ru, false, ""))
                .count(),
            SAMPLE.len()
        );
        assert_eq!(
            SAMPLE
                .iter()
                .filter(|r| visible(r, Lang::Ru, true, ""))
                .count(),
            1
        );
    }
}
