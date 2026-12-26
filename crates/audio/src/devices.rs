//! Устройства Windows: список, выбор по идентификатору, поддержка RAW, Bluetooth.

use wasapi::{DeviceEnumerator, DeviceState, Direction, WasapiError, initialize_mta};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_ContainerId, PKEY_Device_EnumeratorName,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_ENDPOINT_CREATE_FAILED,
    AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Devices_AudioDevice_RawProcessingSupported;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToBoolean, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ};
use zd_core::time::SampleRate;

use crate::sound::{Device, SoundError};

#[derive(Clone, PartialEq, Debug)]
pub struct DeviceInfo {
    /// По нему устройство запоминается: имя может повторяться и меняться.
    pub id: String,
    pub name: String,
    /// Устройство Windows по умолчанию.
    pub is_default: bool,
    pub hz: u32,
    pub channels: u16,
    /// Умеет ли драйвер отдавать звук без обработки Windows. `None`: не сказал.
    pub raw: Option<bool>,
    pub bluetooth: bool,
    /// Общий номер всех частей одного прибора.
    pub container: Option<String>,
}

/// Микрофон и наушники одной Bluetooth-гарнитуры: Windows может перевести её в режим звонка.
pub fn is_one_headset(input: &DeviceInfo, output: &DeviceInfo) -> bool {
    input.bluetooth
        && output.bluetooth
        && match (&input.container, &output.container) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
}

/// Устройства, которые сейчас работают.
pub fn list(device: Device) -> Result<Vec<DeviceInfo>, SoundError> {
    let failed = |e| explain(device, "listing devices", &e);
    enter_com()?;
    let enumerator = DeviceEnumerator::new().map_err(failed)?;
    let default = enumerator
        .get_default_device(direction(device))
        .and_then(|d| d.get_id())
        .ok();
    let collection = enumerator
        .get_device_collection(direction(device))
        .map_err(failed)?;
    // Устройство, которое пропало прямо сейчас, пропускаем: остальные от этого не хуже
    Ok(collection
        .into_iter()
        .filter_map(|d| describe(&d.ok()?, default.as_deref()).ok())
        .collect())
}

fn describe(device: &wasapi::Device, default: Option<&str>) -> Result<DeviceInfo, WasapiError> {
    let id = device.get_id()?;
    let format = device.get_iaudioclient()?.get_mixformat()?;
    let enumerator = property(device, &PKEY_Device_EnumeratorName, text);
    Ok(DeviceInfo {
        name: device.get_friendlyname()?,
        is_default: default == Some(&id),
        hz: format.get_samplespersec(),
        channels: format.get_nchannels(),
        raw: property(
            device,
            &PKEY_Devices_AudioDevice_RawProcessingSupported,
            flag,
        ),
        bluetooth: enumerator.is_some_and(|name| name.to_uppercase().starts_with("BTH")),
        container: property(device, &PKEY_Device_ContainerId, text),
        id,
    })
}

fn property<T>(
    device: &wasapi::Device,
    key: &PROPERTYKEY,
    read: impl FnOnce(&PROPVARIANT) -> Option<T>,
) -> Option<T> {
    // SAFETY: устройство создано в этом же потоке, COM в нём включён; хранилище живёт до конца
    // функции и открыто только на чтение.
    let mut value = unsafe {
        let store = device.as_immdevice().OpenPropertyStore(STGM_READ).ok()?;
        store.GetValue(key).ok()?
    };
    let result = if value.is_empty() { None } else { read(&value) };
    // SAFETY: `value` получено от `GetValue`, освобождается один раз и дальше не читается.
    let _ = unsafe { PropVariantClear(&mut value) };
    result
}

fn text(value: &PROPVARIANT) -> Option<String> {
    // SAFETY: `value` живёт до конца вызова. Строка завершена нулём, выделена `CoTaskMemAlloc`,
    // копируется и освобождается один раз.
    unsafe {
        let text = PropVariantToStringAlloc(value).ok()?;
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

fn flag(value: &PROPVARIANT) -> Option<bool> {
    // SAFETY: `value` живёт до конца вызова, функция его только читает.
    unsafe { PropVariantToBoolean(value) }
        .ok()
        .map(|b| b.as_bool())
}

/// Устройство по идентификатору, а без него то, что выбрано в Windows.
/// Пропавшее устройство не подменяется другим молча.
pub(crate) fn find(device: Device, id: Option<&str>) -> Result<wasapi::Device, SoundError> {
    enter_com()?;
    let failed = |e| explain(device, "finding a device", &e);
    let enumerator = DeviceEnumerator::new().map_err(failed)?;
    let found = match id {
        None => enumerator.get_default_device(direction(device)),
        Some(id) => enumerator.get_device(id),
    }
    .map_err(failed)?;
    // Отключённое устройство Windows помнит, но открыть его нельзя
    match found.get_state().map_err(failed)? {
        DeviceState::Active => Ok(found),
        _ => Err(SoundError::Lost { device }),
    }
}

/// Частота, на которой Windows сейчас сводит звук этого выхода.
pub fn output_rate(id: Option<&str>) -> Result<SampleRate, SoundError> {
    let doing = "output rate";
    let format = find(Device::Output, id)?
        .get_iaudioclient()
        .and_then(|client| client.get_mixformat())
        .map_err(|e| explain(Device::Output, doing, &e))?;
    let hz = format.get_samplespersec();
    SampleRate::new(hz).ok_or_else(|| SoundError::Failed {
        doing,
        reason: format!("{hz} Hz"),
    })
}

pub(crate) fn direction(device: Device) -> Direction {
    match device {
        Device::Input => Direction::Capture,
        Device::Output => Direction::Render,
    }
}

/// Включает COM в этом потоке. Повторный вызов безвреден.
pub(crate) fn enter_com() -> Result<(), SoundError> {
    let result = initialize_mta();
    // Поток окна уже может жить в другом режиме COM: перечислять устройства это не мешает
    if result.is_ok() || result == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
        return Ok(());
    }
    Err(SoundError::Failed {
        doing: "starting COM",
        reason: result.message(),
    })
}

/// Переводит ответ Windows на человеческий язык.
pub(crate) fn explain(device: Device, doing: &'static str, error: &WasapiError) -> SoundError {
    if matches!(error, WasapiError::EventTimeout) {
        return SoundError::Lost { device };
    }
    let WasapiError::Windows(error) = error else {
        return SoundError::Failed {
            doing,
            reason: error.to_string(),
        };
    };
    match error.code() {
        AUDCLNT_E_DEVICE_INVALIDATED
        | AUDCLNT_E_RESOURCES_INVALIDATED
        | AUDCLNT_E_SERVICE_NOT_RUNNING
        | AUDCLNT_E_ENDPOINT_CREATE_FAILED => SoundError::Lost { device },
        AUDCLNT_E_DEVICE_IN_USE => SoundError::Busy { device },
        E_ACCESSDENIED if device == Device::Input => SoundError::Forbidden,
        code if code == ERROR_NOT_FOUND.to_hresult() => SoundError::Missing { device },
        _ => SoundError::Failed {
            doing,
            reason: error.message(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(bluetooth: bool, container: Option<&str>) -> DeviceInfo {
        DeviceInfo {
            id: String::new(),
            name: String::new(),
            is_default: false,
            hz: 48_000,
            channels: 2,
            raw: None,
            bluetooth,
            container: container.map(String::from),
        }
    }

    #[test]
    fn recognises_one_bluetooth_headset() {
        let headset = device(true, Some("{A}"));
        assert!(is_one_headset(&headset, &headset));
        assert!(is_one_headset(&headset, &device(true, None)));
        assert!(!is_one_headset(&headset, &device(true, Some("{B}"))));
        assert!(!is_one_headset(&device(false, Some("{A}")), &headset));
    }

    #[test]
    fn listing_devices_does_not_open_them() {
        // На сервере сборки устройств может не быть вовсе: важно, что нет ни сбоя, ни паники
        for kind in [Device::Input, Device::Output] {
            if let Ok(devices) = list(kind) {
                assert!(devices.iter().all(|d| !d.id.is_empty()));
                assert!(devices.iter().filter(|d| d.is_default).count() <= 1);
            }
        }
    }
}
