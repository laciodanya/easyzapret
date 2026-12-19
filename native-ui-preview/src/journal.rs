use crate::prefs::Lang;
pub const COUNT: usize = 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}
impl Level {
    pub fn title(self, l: Lang) -> &'static str {
        match self {
            Self::Info => l.t("Инфо", "Info"),
            Self::Warn => l.t("Внимание", "Warning"),
            Self::Error => l.t("Ошибка", "Error"),
        }
    }
}
const EVENTS: [(Level, &str, &str); 8] = [
    (Level::Info, "Открыто окно примера", "Example window opened"),
    (
        Level::Info,
        "Загружена светлая палитра",
        "Light palette loaded",
    ),
    (
        Level::Warn,
        "Название примера не задано",
        "Example name is missing",
    ),
    (
        Level::Info,
        "Выбран русский язык",
        "Russian language selected",
    ),
    (
        Level::Info,
        "Очищен фильтр журнала",
        "Journal filter cleared",
    ),
    (
        Level::Error,
        "Неизвестный формат демонстрационной записи",
        "Unknown format in a sample entry",
    ),
    (
        Level::Info,
        "Открыта страница настроек",
        "Settings page opened",
    ),
    (
        Level::Warn,
        "Пример заметки обрезан для просмотра",
        "Example note truncated for display",
    ),
];
pub fn event(index: usize, lang: Lang) -> (Level, &'static str) {
    let (level, ru, en) = EVENTS[index % EVENTS.len()];
    (level, lang.t(ru, en))
}

#[derive(Default)]
pub struct Journal {
    pub query: String,
    pub level: Option<Level>,
    key: Option<(Lang, Option<Level>, String)>,
    pub matches: Vec<usize>,
}
impl Journal {
    /// Lowercase the eight unique labels once per filter change, not per row or idle frame.
    pub fn refresh(&mut self, lang: Lang) -> bool {
        if self
            .key
            .as_ref()
            .is_some_and(|(l, lv, q)| *l == lang && *lv == self.level && q == &self.query)
        {
            return false;
        }
        let needle = self.query.trim().to_lowercase();
        let mut include = [false; EVENTS.len()];
        for (i, yes) in include.iter_mut().enumerate() {
            let (level, text) = event(i, lang);
            *yes = self.level.is_none_or(|selected| selected == level)
                && (needle.is_empty() || text.to_lowercase().contains(&needle));
        }
        self.matches.clear();
        self.matches
            .extend((0..COUNT).filter(|i| include[i % include.len()]));
        self.key = Some((lang, self.level, self.query.clone()));
        true
    }
    pub fn clear(&mut self) {
        self.level = None;
        self.query.clear();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_cache_and_order() {
        let mut j = Journal::default();
        assert!(j.refresh(Lang::Ru));
        assert_eq!(j.matches.len(), COUNT);
        assert!(!j.refresh(Lang::Ru));
        assert!(j.matches.windows(2).all(|p| p[0] < p[1]));
        assert_eq!(j.matches[COUNT - 1], COUNT - 1);
    }
    #[test]
    fn language_filter_and_unicode() {
        let mut j = Journal {
            query: "  НАЗВАНИЕ  ".into(),
            level: Some(Level::Warn),
            ..Default::default()
        };
        j.refresh(Lang::Ru);
        assert_eq!(j.matches.len(), COUNT / 8);
        assert!(j.matches.iter().all(|i| i % 8 == 2));
        j.refresh(Lang::En);
        assert!(j.matches.is_empty());
        j.query = " NAME ".into();
        j.refresh(Lang::En);
        assert_eq!(j.matches.len(), COUNT / 8);
        j.level = Some(Level::Error);
        j.refresh(Lang::En);
        assert!(j.matches.is_empty());
    }
    #[test]
    fn reset_recovers_from_empty_state() {
        let mut j = Journal {
            query: "123???".into(),
            level: Some(Level::Error),
            ..Default::default()
        };
        j.refresh(Lang::En);
        assert!(j.matches.is_empty());
        j.clear();
        j.refresh(Lang::En);
        assert_eq!(j.matches.len(), COUNT);
    }
}
