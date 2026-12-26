//! Чтение записи с диска.

use std::path::Path;

use zd_core::time::SampleRate;

pub struct Recording {
    /// Первый канал: в записях программы это микрофон.
    pub mic: Vec<f32>,
    pub rate: SampleRate,
    pub channels: u32,
}

pub fn read(path: &Path) -> Result<Recording, String> {
    let failed =
        |e: &dyn std::fmt::Display| format!("{}: не читается как FLAC: {e}", path.display());
    let mut reader = claxon::FlacReader::open(path).map_err(|e| failed(&e))?;
    let info = reader.streaminfo();
    let rate = SampleRate::new(info.sample_rate)
        .ok_or_else(|| failed(&format!("частота {} Гц не подходит", info.sample_rate)))?;
    let full = 2_f64.powi(info.bits_per_sample as i32 - 1);
    let mic = reader
        .samples()
        .step_by(info.channels.max(1) as usize)
        .map(|s| s.map(|s| (f64::from(s) / full) as f32))
        .collect::<Result<Vec<f32>, _>>()
        .map_err(|e| failed(&e))?;
    Ok(Recording {
        mic,
        rate,
        channels: info.channels,
    })
}
