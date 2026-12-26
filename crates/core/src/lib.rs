//! Барабанщик без звуковой карты: блоки гитары на входе, удары с точным временем на выходе.
//!
//! Перенос `reference/web/` (`tracker.js`, `session.js`, `echo.js`, `song.js`). Константы те же.

pub mod analyzer;
pub mod bass;
pub mod chords;
pub mod clock;
mod dsp;
pub mod echo;
pub mod gate;
pub mod metronome;
pub mod midi;
pub mod performer;
pub mod replay;
pub mod session;
pub mod song;
pub mod time;
pub mod tracker;
pub mod trial;
