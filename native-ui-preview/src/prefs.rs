use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Ru,
    En,
}
impl Lang {
    pub fn t(self, ru: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Ru => ru,
            Self::En => en,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    pub lang: Lang,
    pub theme: Theme,
}

impl Prefs {
    fn encode(self) -> String {
        let lang = match self.lang {
            Lang::Ru => "ru",
            Lang::En => "en",
        };
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Dark => "dark",
            Theme::Light => "light",
        };
        format!("EZ-UI-PREFS-1\n{lang}\n{theme}\n")
    }
    fn decode(raw: &str) -> Option<Self> {
        let mut lines = raw.lines();
        if lines.next()? != "EZ-UI-PREFS-1" {
            return None;
        }
        let lang = match lines.next()? {
            "ru" => Lang::Ru,
            "en" => Lang::En,
            _ => return None,
        };
        let theme = match lines.next()? {
            "system" => Theme::System,
            "dark" => Theme::Dark,
            "light" => Theme::Light,
            _ => return None,
        };
        if lines.next().is_some() {
            return None;
        }
        Some(Self { lang, theme })
    }
}

pub fn profile_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    }?;
    base.is_absolute()
        .then(|| base.join("EasyZapret-Shell-Preview").join("ui.prefs"))
}

pub fn load(path: &Path) -> io::Result<Prefs> {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Prefs::default()),
        Err(e) => return Err(e),
    };
    let mut raw = String::new();
    file.take(257).read_to_string(&mut raw)?;
    if raw.len() <= 256 {
        if let Some(prefs) = Prefs::decode(&raw) {
            return Ok(prefs);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "Unknown preferences format",
    ))
}

pub fn save(path: &Path, prefs: Prefs) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No profile directory"))?;
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(prefs.encode().as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_all_options() {
        for lang in [Lang::Ru, Lang::En] {
            for theme in [Theme::System, Theme::Dark, Theme::Light] {
                let prefs = Prefs { lang, theme };
                assert_eq!(Prefs::decode(&prefs.encode()), Some(prefs));
            }
        }
    }
    #[test]
    fn read_missing_does_not_create_directory() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("preview/ui.prefs");
        assert_eq!(load(&p).unwrap(), Prefs::default());
        assert!(!p.parent().unwrap().exists());
    }
    #[test]
    fn replace_only_preview_preferences() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("preview/ui.prefs");
        let other = d.path().join("sibling.txt");
        fs::write(&other, "unchanged").unwrap();
        save(&p, Prefs::default()).unwrap();
        let newer = Prefs {
            lang: Lang::En,
            theme: Theme::Light,
        };
        save(&p, newer).unwrap();
        assert_eq!(load(&p).unwrap(), newer);
        assert_eq!(fs::read_to_string(other).unwrap(), "unchanged");
        assert_eq!(fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }
    #[test]
    fn reject_damaged_files_without_mutating_them() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("prefs");
        for raw in [
            "EZ-UI-PREFS-2\nen\ndark\n",
            "EZ-UI-PREFS-1\nen\n",
            "EZ-UI-PREFS-1\nen\nlight\nextra",
            &"X".repeat(300),
        ] {
            fs::write(&p, raw).unwrap();
            assert_eq!(load(&p).unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read_to_string(&p).unwrap(), raw);
        }
    }
    #[test]
    fn unwritable_destination_reports_error() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("file");
        fs::write(&f, "kept").unwrap();
        assert!(save(&f.join("ui.prefs"), Prefs::default()).is_err());
        assert_eq!(fs::read_to_string(f).unwrap(), "kept");
    }
}
