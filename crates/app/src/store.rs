//! Файлы программы в `%APPDATA%\ZombieDrummer\`: настройки, правки партии и лог.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use log::{LevelFilter, Log, Metadata, Record, warn};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Лог длиннее этого откладывается в сторону при запуске.
const LOG_LIMIT: u64 = 1 << 20;

/// То, что лежит в отдельном файле JSON.
pub trait Saved: Serialize + DeserializeOwned + Default {
    const NAME: &'static str;
    const VERSION: u32;

    fn version(&self) -> u32;
}

#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
}

impl Store {
    /// Папка программы, созданная при необходимости.
    pub fn open() -> io::Result<Self> {
        let roaming = std::env::var_os("APPDATA").ok_or(ErrorKind::NotFound)?;
        Self::at(Path::new(&roaming).join("ZombieDrummer"))
    }

    pub fn at(folder: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        Ok(Self { folder })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn log_path(&self) -> PathBuf {
        self.folder.join("log.txt")
    }

    /// Читает файл. Испорченный откладывается под другим именем, и программа начинает с начала.
    pub fn load<T: Saved>(&self) -> T {
        let path = self.path::<T>();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return T::default(),
            // Не текст: тоже испорчен
            Err(e) if e.kind() == ErrorKind::InvalidData => String::new(),
            Err(e) => {
                warn!("{} can't be read: {e}", path.display());
                return T::default();
            }
        };
        let problem = match serde_json::from_str::<T>(&text) {
            Ok(value) if value.version() == T::VERSION => return value,
            Ok(value) => format!("version {}, but {} is needed", value.version(), T::VERSION),
            Err(e) => e.to_string(),
        };
        let aside = self
            .folder
            .join(format!("{}.broken-{}.json", T::NAME, seconds()));
        match fs::rename(&path, &aside) {
            Ok(()) => warn!(
                "{}: {problem}. Put aside as {}",
                path.display(),
                aside.display()
            ),
            Err(e) => warn!("{}: {problem}. Could not put aside: {e}", path.display()),
        }
        T::default()
    }

    /// Пишет рядом и подменяет: обрыв посередине не испортит старый файл.
    pub fn save<T: Saved>(&self, value: &T) -> io::Result<()> {
        let path = self.path::<T>();
        let fresh = path.with_extension("json.new");
        fs::write(&fresh, serde_json::to_string_pretty(value)?)?;
        fs::rename(&fresh, &path)
    }

    fn path<T: Saved>(&self) -> PathBuf {
        self.folder.join(format!("{}.json", T::NAME))
    }

    /// Включает лог. Без него программа работает так же.
    pub fn start_log(&self) -> io::Result<()> {
        let path = self.log_path();
        if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            fs::rename(&path, self.folder.join("log.old.txt"))?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let journal = Box::new(Journal(Mutex::new(file)));
        log::set_boxed_logger(journal).map_err(io::Error::other)?;
        log::set_max_level(LevelFilter::Info);
        Ok(())
    }
}

struct Journal(Mutex<File>);

impl Log for Journal {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // Чужие крейты пишут много и по-английски, от них нужны только ошибки
        let own = metadata.target().starts_with("zd_") || metadata.target().starts_with("zombie");
        own || metadata.level() <= log::Level::Error
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {} {}\r\n",
            stamp(seconds()),
            record.level(),
            record.args()
        );
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Диск полон: лог потерять не страшно
        let _ = file.write_all(line.as_bytes());
    }

    fn flush(&self) {}
}

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Дата и время по Гринвичу. Перевод дней в дату: алгоритм `civil_from_days` Говарда Хиннанта.
fn stamp(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::settings::Settings;

    struct Folder(Store);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("zd-{name}-{}", std::process::id()));
            Self(Store::at(path).unwrap())
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0.folder)
                .unwrap()
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    #[test]
    fn settings_come_back() {
        let folder = Folder::new("back");
        assert_eq!(folder.0.load::<Settings>(), Settings::default());
        let mut settings = Settings::default();
        settings.tempo = 97;
        settings.language = Lang::En;
        folder.0.save(&settings).unwrap();
        assert_eq!(folder.0.load::<Settings>(), settings);
        assert_eq!(folder.files(), ["settings.json"]);
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        for (name, broken) in [
            ("half", &b"{\"version\":1,\"tem"[..]),
            ("future", b"{\"version\":99}"),
            ("binary", b"\xff\xfe\x00"),
        ] {
            let folder = Folder::new(name);
            let path = folder.0.path::<Settings>();
            fs::write(&path, broken).unwrap();
            assert_eq!(folder.0.load::<Settings>(), Settings::default());
            let files = folder.files();
            assert!(
                files.len() == 1 && files[0].starts_with("settings.broken-"),
                "{files:?}"
            );
            let aside = folder.0.folder.join(&files[0]);
            assert_eq!(fs::read(aside).unwrap(), broken);
        }
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(stamp(0), "1970-01-01 00:00:00Z");
        assert_eq!(stamp(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(stamp(1_798_131_906), "2026-12-24 17:05:06Z");
    }
}
