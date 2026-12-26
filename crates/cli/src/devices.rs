//! `zd devices`: что видит Windows. Сами устройства не открываются.

use zd_audio::devices::{DeviceInfo, list};
use zd_audio::exclusive::promise;
use zd_audio::sound::Device;

pub fn run() -> Result<(), String> {
    for (kind, title) in [(Device::Input, "Входы"), (Device::Output, "Выходы")] {
        println!("{title}:");
        let devices = list(kind).map_err(|e| e.to_string())?;
        if devices.is_empty() {
            println!("  ничего не подключено");
        }
        for (i, device) in devices.iter().enumerate() {
            println!("  {}: {}", i + 1, describe(device));
            if kind == Device::Input {
                let own = promise(Some(&device.id));
                println!(
                    "     монопольно: {}",
                    own.unwrap_or_else(|| "не умеет".into())
                );
            }
        }
    }
    println!("Номер подходит для zd soundcheck и zd play: --input 1 --output 2");
    Ok(())
}

fn describe(d: &DeviceInfo) -> String {
    let raw = match d.raw {
        Some(true) => "RAW есть",
        Some(false) => "RAW нет",
        None => "про RAW драйвер молчит",
    };
    let bluetooth = if d.bluetooth { ", Bluetooth" } else { "" };
    let default = if d.is_default {
        ", по умолчанию"
    } else {
        ""
    };
    format!(
        "{}, {} Гц, каналов {}, {raw}{bluetooth}{default}",
        d.name, d.hz, d.channels
    )
}

/// Устройство по номеру из списка. Без номера: то, что выбрано в Windows.
pub fn pick(kind: Device, number: Option<usize>) -> Result<Option<String>, String> {
    let Some(number) = number else {
        return Ok(None);
    };
    let devices = list(kind).map_err(|e| e.to_string())?;
    let device = number.checked_sub(1).and_then(|i| devices.get(i));
    device
        .map(|d| Some(d.id.clone()))
        .ok_or_else(|| format!("нет устройства с номером {number}, смотри zd devices"))
}
