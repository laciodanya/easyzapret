#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod journal;
mod prefs;
use eframe::egui;
use journal::{Journal, Level};
use prefs::{Lang, Prefs, Theme};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Journal,
    Settings,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Notice {
    Clean,
    Saved,
    ReadFailed,
    SaveFailed,
    NoProfile,
}
struct App {
    prefs: Prefs,
    path: Option<PathBuf>,
    ephemeral: bool,
    notice: Notice,
    page: Page,
    journal: Journal,
    focus_search: bool,
}
impl App {
    fn new(ctx: &egui::Context, ephemeral: bool, path: Option<PathBuf>) -> Self {
        let path = if ephemeral { None } else { path };
        let (prefs, notice) = match &path {
            Some(p) => match prefs::load(p) {
                Ok(prefs) => (prefs, Notice::Clean),
                Err(_) => (Prefs::default(), Notice::ReadFailed),
            },
            None => (
                Prefs::default(),
                if ephemeral {
                    Notice::Clean
                } else {
                    Notice::NoProfile
                },
            ),
        };
        apply_theme(ctx, prefs.theme);
        Self {
            prefs,
            path,
            ephemeral,
            notice,
            page: Page::Journal,
            journal: Journal::default(),
            focus_search: false,
        }
    }
    fn save(&mut self) {
        if let Some(p) = &self.path {
            self.notice = match prefs::save(p, self.prefs) {
                Ok(()) => Notice::Saved,
                Err(_) => Notice::SaveFailed,
            };
        }
    }
    fn render(&mut self, ctx: &egui::Context) {
        let search = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        if search {
            self.page = Page::Journal;
            self.focus_search = true;
        }
        let l = self.prefs.lang;
        egui::TopBottomPanel::top("nav").show(ctx, |ui| {
            ui.add_space(7.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong("EasyZapret");
                ui.weak("UI / 0.7.0");
                ui.separator();
                ui.selectable_value(&mut self.page, Page::Journal, l.t("Журнал", "Journal"));
                ui.selectable_value(&mut self.page, Page::Settings, l.t("Настройки", "Settings"));
            });
            ui.add_space(7.0);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.weak(l.t(
                "Автономная оболочка  ·  Без подключения к движку",
                "Standalone shell  ·  No engine connection",
            ));
            ui.add_space(2.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Journal => self.journal_ui(ui),
            Page::Settings => self.settings_ui(ui),
        });
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.prefs.lang;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(12.0); ui.heading(l.t("Настройки", "Settings")); ui.add_space(4.0);
            if self.ephemeral { ui.label(l.t("Временный режим: параметры хранятся только в памяти.", "Ephemeral mode: preferences stay in memory.")); }
            else { ui.label(l.t("Эти параметры относятся только к оболочке. Настройки установленной версии не меняются.", "These preferences are only for this shell. The installed version is not changed.")); }
            ui.add_space(18.0);
            let before = self.prefs;
            ui.strong(l.t("Язык интерфейса","Interface language"));
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.prefs.lang,Lang::Ru,"Русский");
                ui.radio_value(&mut self.prefs.lang,Lang::En,"English");
            });
            ui.add_space(12.0);
            ui.strong(l.t("Оформление","Appearance"));
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.prefs.theme,Theme::System,l.t("Как в системе","System"));
                ui.radio_value(&mut self.prefs.theme,Theme::Dark,l.t("Тёмное","Dark"));
                ui.radio_value(&mut self.prefs.theme,Theme::Light,l.t("Светлое","Light"));
            });
            if before.theme != self.prefs.theme {apply_theme(ui.ctx(),self.prefs.theme);}
            if before != self.prefs { self.save(); ui.ctx().request_repaint(); }
            ui.add_space(12.0);
            match self.notice {
                Notice::Clean if !self.ephemeral => {ui.weak(l.t("Изменения сохраняются автоматически.", "Changes are saved automatically."));}
                Notice::Saved => {ui.weak(l.t("Изменения сохранены.", "Changes saved."));}
                Notice::ReadFailed => {ui.label(l.t("Не удалось прочитать профиль. Используются исходные настройки; файл заменится только при следующем изменении.", "Could not read the profile. Defaults are in use. Changing a preference replaces the file."));}
                Notice::SaveFailed => {ui.label(l.t("Не удалось сохранить. До закрытия окна изменения останутся в памяти.", "Could not save. Changes remain in memory until you close this window."));
                    if ui.button(l.t("Повторить сохранение","Retry save")).clicked() { self.save(); }}
                Notice::NoProfile => {ui.label(l.t("Папка профиля недоступна. Настройки действуют до закрытия окна.", "Profile directory is unavailable. Preferences apply only to this session."));}
                _ => {}
            }
            ui.add_space(20.0); ui.separator(); ui.add_space(6.0);
            ui.strong(l.t("О сборке","About this build"));
            ui.label(l.t("Тестовый журнал использует вымышленные записи. Оболочка не читает системные журналы и не запускает службы.", "The sample journal uses generated entries. The shell reads no system logs and starts no services."));
            ui.monospace(env!("CARGO_PKG_VERSION"));
        });
    }
    fn journal_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.prefs.lang;
        ui.add_space(12.0);
        ui.heading(l.t("Журнал", "Journal"));
        ui.label(l.t(
            "Демонстрационные записи для проверки поиска и прокрутки.",
            "Generated entries for trying out search and scrolling.",
        ));
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(l.t("Поиск", "Search"));
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.journal.query)
                        .id(egui::Id::new("ez_preview_search"))
                        .desired_width(210.0)
                        .char_limit(128)
                        .hint_text(l.t("Найти сообщение…", "Find a message…")),
                )
                .labelled_by(label.id);
            if self.focus_search {
                edit.request_focus();
                self.focus_search = false;
            }
            ui.weak("Ctrl+F");
        });
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.journal.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(l.t("Уровень", "Level"));
            ui.selectable_value(&mut self.journal.level, None, l.t("Все", "All"));
            for level in [Level::Info, Level::Warn, Level::Error] {
                ui.selectable_value(&mut self.journal.level, Some(level), level.title(l));
            }
            if ui
                .add_enabled(
                    !self.journal.query.is_empty() || self.journal.level.is_some(),
                    egui::Button::new(l.t("Сбросить", "Reset")),
                )
                .clicked()
            {
                self.journal.clear();
            }
        });
        let changed = self.journal.refresh(l);
        ui.add_space(4.0);
        ui.weak(format!(
            "{}: {} / {}",
            l.t("Показано", "Showing"),
            self.journal.matches.len(),
            journal::COUNT
        ));
        ui.separator();
        if self.journal.matches.is_empty() {
            ui.add_space(16.0);
            ui.strong(l.t("Совпадений нет", "No matches"));
            ui.label(l.t(
                "Измени запрос или сбрось фильтры (Esc).",
                "Try another term or reset filters (Esc).",
            ));
            return;
        }
        let row_height = ui.text_style_height(&egui::TextStyle::Body).max(21.0);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("sample_entries")
            .auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_rows(ui, row_height, self.journal.matches.len(), |ui, range| {
            for n in range {
                let idx = self.journal.matches[n];
                let (level, text) = journal::event(idx, l);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add_sized(
                            [48.0, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:04}", idx + 1))
                                    .monospace()
                                    .weak(),
                            ),
                        );
                        let label = match level {
                            Level::Warn => egui::RichText::new(level.title(l))
                                .color(ui.visuals().warn_fg_color),
                            Level::Error => egui::RichText::new(level.title(l))
                                .color(ui.visuals().error_fg_color),
                            Level::Info => egui::RichText::new(level.title(l)).weak(),
                        };
                        ui.add_sized([78.0, row_height], egui::Label::new(label));
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(text);
                    },
                );
            }
        });
    }
}
fn apply_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    });
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.render(ctx);
    }
}

fn main() -> eframe::Result {
    let ephemeral = std::env::args_os().skip(1).any(|s| s == "--ephemeral");
    let path = if ephemeral {
        None
    } else {
        prefs::profile_file()
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("easyzapret-shell-preview")
            .with_inner_size([840.0, 560.0])
            .with_min_inner_size([420.0, 320.0]),
        ..Default::default()
    };
    eframe::run_native(
        "EasyZapret · UI Preview",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, ephemeral, path)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(840., 560.),
            )),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.render(ctx))
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    #[test]
    fn ephemeral_mode_does_not_read_or_write_profile() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("prefs");
        let saved = Prefs {
            lang: Lang::En,
            theme: Theme::Dark,
        };
        prefs::save(&p, saved).unwrap();
        let mut app = App::new(&egui::Context::default(), true, Some(p.clone()));
        assert_eq!(app.prefs, Prefs::default());
        app.prefs.theme = Theme::Light;
        app.save();
        assert_eq!(prefs::load(&p).unwrap(), saved);
    }
    #[test]
    fn actual_render_handles_keyboard_navigation_and_escape() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, true, None);
        app.page = Page::Settings;
        let _ = frame(&mut app, &ctx, vec![]);
        assert_eq!(app.page, Page::Settings);
        let out = frame(
            &mut app,
            &ctx,
            vec![key(
                egui::Key::F,
                egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
            )],
        );
        assert!(!out.shapes.is_empty());
        assert_eq!(app.page, Page::Journal);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("ez_preview_search"))));
        let _ = frame(&mut app, &ctx, vec![egui::Event::Text("окно".into())]);
        assert_eq!(app.journal.matches.len(), journal::COUNT / 8);
        let _ = frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(app.journal.query.is_empty());
        assert_eq!(app.journal.matches.len(), journal::COUNT);
    }
}
