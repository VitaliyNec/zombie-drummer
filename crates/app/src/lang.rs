//! Язык надписей. Перевод стоит рядом с местом, где он нужен, поэтому забыть его нельзя.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    /// Незнакомый язык в файле, например русский от прошлых версий, тоже становится украинским.
    #[default]
    #[serde(other)]
    Uk,
}

impl Lang {
    pub const ALL: [Self; 2] = [Self::Uk, Self::En];

    /// Название языка на нём самом: его узнает и тот, кто не читает на текущем.
    pub fn name(self) -> &'static str {
        self.pick("Українська", "English")
    }

    /// Вариант для этого языка: украинский, английский.
    pub fn pick<T>(self, uk: T, en: T) -> T {
        match self {
            Self::Uk => uk,
            Self::En => en,
        }
    }
}
