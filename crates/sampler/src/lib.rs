//! Ударная установка из записанных сэмплов: слой по силе удара, своя обработка у каждого
//! барабана, общая комната, компрессор и лимитер. Перенос `reference/web/drums.js`.
//!
//! После загрузки [`Sampler::render`] не выделяет память: его зовёт поток звуковой карты.

mod bass;
mod clicks;
mod convolver;
mod dynamics;
mod filters;
mod kit;
mod mixer;
mod room;
mod voices;

pub use convolver::Convolver;
pub use kit::{KitError, KitName, Kits};
pub use mixer::{Sampler, volume_gain};
