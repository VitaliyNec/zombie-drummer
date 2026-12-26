//! Микрофон в монопольном режиме. Звук идёт мимо движка Windows, а вместе с ним мимо
//! эхоподавления и шумодава, которые глушат гитару, пока играют барабаны.
//!
//! Другие программы в это время микрофона не слышат, а умеет такое не каждое устройство, поэтому
//! вызывающий обязан уметь вернуться к общему режиму.

use wasapi::{
    AudioClient, AudioClientProperties, SampleType, StreamCategory, StreamMode, StreamOption,
    WasapiError, WaveFormat, calculate_period_100ns,
};
use windows::Win32::Media::Audio::AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED;

use crate::devices::{direction, explain, find};
use crate::sound::{Device, SoundError};

/// Короче блоки не просим: их всего два, и опоздавший поток потерял бы звук.
const SHORTEST_PERIOD: i64 = 100_000;
/// Многие звуковые карты принимают только блоки, кратные 128 байтам.
const ALIGN: u32 = 128;

/// Как записан один отсчёт.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Depth {
    F32,
    /// Сюда же входят 24 бита в четырёх байтах: они прижаты к старшему краю.
    I32,
    I24,
    I16,
}

impl Depth {
    /// В каком порядке спрашиваем устройство.
    const ALL: [Self; 4] = [Self::I32, Self::I24, Self::I16, Self::F32];

    pub(crate) fn of(format: &WaveFormat) -> Option<Self> {
        match (format.get_bitspersample(), format.get_subformat().ok()?) {
            (32, SampleType::Float) => Some(Self::F32),
            (32, SampleType::Int) => Some(Self::I32),
            (24, SampleType::Int) => Some(Self::I24),
            (16, SampleType::Int) => Some(Self::I16),
            _ => None,
        }
    }

    fn width(self) -> usize {
        match self {
            Self::F32 | Self::I32 => 4,
            Self::I24 => 3,
            Self::I16 => 2,
        }
    }

    fn format(self, hz: usize, channels: usize) -> WaveFormat {
        let bits = self.width() * 8;
        let kind = if self == Self::F32 {
            SampleType::Float
        } else {
            SampleType::Int
        };
        WaveFormat::new(bits, bits, kind, hz, channels, None)
    }

    fn read(self, bytes: &[u8]) -> f32 {
        match (self, bytes) {
            (Self::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
            (Self::I32, &[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]) as f32 / 2_147_483_648.0,
            (Self::I24, &[a, b, c]) => i32::from_le_bytes([0, a, b, c]) as f32 / 2_147_483_648.0,
            (Self::I16, &[a, b]) => f32::from(i16::from_le_bytes([a, b])) / 32_768.0,
            _ => 0.0,
        }
    }

    pub(crate) fn samples(self, bytes: &[u8]) -> impl Iterator<Item = f32> {
        let width = self.width();
        bytes.chunks_exact(width).map(move |bytes| self.read(bytes))
    }
}

pub(crate) struct Exclusive {
    pub client: AudioClient,
    pub format: WaveFormat,
    pub depth: Depth,
    pub raw: bool,
}

/// Занимает микрофон, но ещё не включает его.
pub(crate) fn open(id: Option<&str>) -> Result<Exclusive, SoundError> {
    let endpoint = find(Device::Input, id)?;
    // Часть обработки живёт в самом драйвере, RAW просит выключить и её
    attempt(&endpoint, true)
        .or_else(|_| attempt(&endpoint, false))
        .map_err(|e| explain(Device::Input, "exclusive mode", &e))
}

/// Что устройство обещает в монопольном режиме. Само устройство не открывается.
pub fn promise(id: Option<&str>) -> Option<String> {
    let endpoint = find(Device::Input, id).ok()?;
    let (raw, (format, depth)) = [true, false].into_iter().find_map(|raw| {
        let client = client(&endpoint, raw).ok()?;
        Some((raw, choose(&endpoint, &client).ok()?))
    })?;
    let raw = if raw { ", RAW" } else { "" };
    let (hz, channels) = (format.get_samplespersec(), format.get_nchannels());
    Some(format!("{depth:?}, {hz} Hz, {channels} ch{raw}"))
}

fn client(endpoint: &wasapi::Device, raw: bool) -> Result<AudioClient, WasapiError> {
    let client = endpoint.get_iaudioclient()?;
    let properties = AudioClientProperties::new().set_category(StreamCategory::Other);
    client.set_properties(if raw {
        properties.set_option(StreamOption::Raw)
    } else {
        properties
    })?;
    Ok(client)
}

/// Формат, который берёт само устройство. Движка между нами нет, переделывать звук некому.
fn choose(
    endpoint: &wasapi::Device,
    client: &AudioClient,
) -> Result<(WaveFormat, Depth), WasapiError> {
    let usual = endpoint
        .get_device_format()
        .or_else(|_| client.get_mixformat())?;
    let (hz, channels) = (usual.get_samplespersec(), usual.get_nchannels());
    let others = Depth::ALL.map(|depth| depth.format(hz as usize, channels as usize));
    std::iter::once(usual)
        .chain(others)
        .find_map(|wanted| {
            let depth = Depth::of(&wanted)?;
            let taken = client.is_supported_exclusive_with_quirks(&wanted).ok()?;
            Some((taken, depth))
        })
        .ok_or(WasapiError::UnsupportedFormat)
}

fn attempt(endpoint: &wasapi::Device, raw: bool) -> Result<Exclusive, WasapiError> {
    let mut own = client(endpoint, raw)?;
    let (format, depth) = choose(endpoint, &own)?;
    let (usual, _) = own.get_device_period()?;
    let wanted = usual.max(SHORTEST_PERIOD);
    let period = own.calculate_aligned_period_near(wanted, Some(ALIGN), &format)?;
    match start(&mut own, &format, period) {
        // Устройство само называет ближайший подходящий размер, но клиент после отказа испорчен
        Err(WasapiError::Windows(e)) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            let frames = i64::from(own.get_buffer_size()?);
            let period = calculate_period_100ns(frames, i64::from(format.get_samplespersec()));
            own = client(endpoint, raw)?;
            start(&mut own, &format, period)?;
        }
        result => result?,
    }
    Ok(Exclusive {
        client: own,
        format,
        depth,
        raw,
    })
}

fn start(client: &mut AudioClient, format: &WaveFormat, period: i64) -> Result<(), WasapiError> {
    let mode = StreamMode::EventsExclusive { period_hns: period };
    client.initialize_client(format, direction(Device::Input), mode, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_depth_reads_the_same_sound() {
        let half = 0.5_f32;
        for (depth, bytes) in [
            (Depth::F32, half.to_le_bytes().to_vec()),
            (Depth::I32, 0x4000_0000_i32.to_le_bytes().to_vec()),
            (Depth::I24, vec![0x00, 0x00, 0x40]),
            (Depth::I16, 0x4000_i16.to_le_bytes().to_vec()),
        ] {
            let twice = [&bytes[..], &bytes[..]].concat();
            let read: Vec<f32> = depth.samples(&twice).collect();
            assert_eq!(read, [half, half], "{depth:?}");
        }
        let lowest: Vec<f32> = Depth::I24.samples(&[0x00, 0x00, 0x80]).collect();
        assert_eq!(lowest, [-1.0]);
    }

    #[test]
    fn a_format_and_its_depth_agree() {
        for depth in Depth::ALL {
            let format = depth.format(48_000, 2);
            assert_eq!(Depth::of(&format), Some(depth));
            assert_eq!(format.get_blockalign() as usize, depth.width() * 2);
        }
    }

    #[test]
    fn a_missing_microphone_is_an_error_not_a_panic() {
        assert!(open(Some("нет такого")).is_err());
        assert_eq!(promise(Some("нет такого")), None);
    }
}
