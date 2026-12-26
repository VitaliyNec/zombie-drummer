//! Чтение `testdata/`. Самому `core` ввод-вывод запрещён, тестам можно.

use std::path::{Path, PathBuf};

use zd_core::time::SampleRate;

pub fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(name)
}

pub fn text(name: &str) -> String {
    std::fs::read_to_string(testdata(name)).expect(name)
}

/// Первый канал записи: в ней всегда микрофон.
pub fn recording(name: &str) -> (Vec<f32>, SampleRate) {
    channel(name, 0)
}

pub fn channel(name: &str, number: usize) -> (Vec<f32>, SampleRate) {
    let mut reader = claxon::FlacReader::open(testdata(&format!("{name}.flac"))).expect(name);
    let info = reader.streaminfo();
    let full = (1_u32 << (info.bits_per_sample - 1)) as f32;
    let samples = reader
        .samples()
        .skip(number)
        .step_by(info.channels as usize)
        .map(|s| s.unwrap() as f32 / full)
        .collect();
    (samples, SampleRate::new(info.sample_rate).unwrap())
}
