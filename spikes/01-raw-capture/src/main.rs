//! Пробник 1: вход в обычном режиме и в RAW, время каждого блока на шкале QPC.
//! Запуск: raw-capture.exe [номер входа] [секунды]. Звук не сохраняется, только времена и уровень.
use std::{error::Error, fs::File, io::Write, time::{Duration, Instant}};
use wasapi::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

type Res<T> = Result<T, Box<dyn Error>>;
struct Block { index: u64, qpc: f64, age: f64, frames: u32, gap: bool, bad_time: bool, rms: f32 }

fn now_qpc() -> Res<f64> {
    let (mut count, mut freq) = (0, 0);
    // SAFETY: обе функции только пишут в переданные локальные i64.
    unsafe { QueryPerformanceCounter(&mut count)?; QueryPerformanceFrequency(&mut freq)?; }
    Ok(count as f64 / freq as f64)
}

fn ask(prompt: &str) -> Res<String> {
    print!("{prompt}"); std::io::stdout().flush()?;
    let mut line = String::new(); std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn capture(device: &Device, raw: bool, seconds: u64, out: &mut impl FnMut(String)) -> Res<Vec<Block>> {
    let mut client = device.get_iaudioclient()?;
    let props = AudioClientProperties::new().set_category(StreamCategory::Other);
    client.set_properties(if raw { props.set_option(StreamOption::Raw) } else { props })?;
    let fmt = client.get_mixformat()?;
    let period = client.get_shared_mode_engine_period(&fmt).ok();
    match &period {
        Some(p) => client.initialize_shared_audio_stream(&fmt, TimingMode::Events, p.min)?,
        None => client.initialize_client(&fmt, Direction::Capture, StreamMode::EventsShared { autoconvert: false, buffer_duration_hns: 0 }, None)?,
    }
    let (rate, align, float) = (fmt.get_samplespersec(), fmt.get_blockalign() as usize, fmt.get_bitspersample() == 32);
    out(format!("  формат: {rate} Гц, каналов {}, {} бит", fmt.get_nchannels(), fmt.get_bitspersample()));
    match period {
        Some(p) => out(format!("  период движка, отсчётов: обычный {}, минимальный {}, шаг {}, взят {}", p.default, p.min, p.fundamental, p.min)),
        None => out("  IAudioClient3 недоступен, период выбрал движок".into()),
    }
    match client.get_audio_effects_manager().and_then(|m| m.get_audio_effects()) {
        Ok(list) => out(format!("  обработка Windows: {}", list.map_or("нет".into(), |l| l.iter().map(|e| format!("{:?} ({:?})", e.id, e.state)).collect::<Vec<_>>().join(", ")))),
        Err(e) => out(format!("  обработка Windows: список недоступен ({e})")),
    }
    let (event, reader) = (client.set_get_eventhandle()?, client.get_audiocaptureclient()?);
    let mut buf = vec![0u8; client.get_buffer_size()? as usize * align];
    let mut blocks = Vec::with_capacity(seconds as usize * 1000);
    client.start_stream()?;
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        event.wait_for_event(2000)?;
        while reader.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (frames, info) = reader.read_from_device(&mut buf)?;
            let qpc = info.timestamp as f64 / 1e7;
            let samples = buf[..frames as usize * align].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let rms = if float { (samples.map(|x| x * x).sum::<f32>() / (frames as f32 * align as f32 / 4.0).max(1.0)).sqrt() } else { f32::NAN };
            blocks.push(Block { index: info.index, qpc, age: now_qpc()? - qpc, frames, gap: info.flags.data_discontinuity, bad_time: info.flags.timestamp_error, rms });
        }
    }
    client.stop_stream()?;
    Ok(blocks)
}

fn summary(rate: f64, b: &[Block], out: &mut impl FnMut(String)) {
    if b.len() < 3 { return out("  блоков почти нет".into()); }
    let mut err: Vec<f64> = b.windows(2).map(|w| ((w[1].qpc - w[0].qpc) * 1e6 - w[0].frames as f64 / rate * 1e6).abs()).collect();
    err.sort_by(f64::total_cmp);
    let lost: i64 = b.windows(2).map(|w| w[1].index as i64 - w[0].index as i64 - w[0].frames as i64).sum();
    let mut age: Vec<f64> = b.iter().map(|x| x.age * 1e3).collect(); age.sort_by(f64::total_cmp);
    out(format!("  блоков {}, пропущено отсчётов {lost}, разрывов {}, плохих отметок {}", b.len(), b.iter().skip(1).filter(|x| x.gap).count(), b.iter().filter(|x| x.bad_time).count()));
    out(format!("  дрожание времени блока, мкс: медиана {:.1}, p99 {:.1}, макс {:.1}", err[err.len() / 2], err[err.len() * 99 / 100], err[err.len() - 1]));
    out(format!("  возраст первого отсчёта при получении, мс: медиана {:.2}, макс {:.2}; средний уровень {:.5}", age[age.len() / 2], age[age.len() - 1], b.iter().map(|x| x.rms).sum::<f32>() / b.len() as f32));
}

fn main() -> Res<()> {
    initialize_mta().ok()?;
    let mut file = File::create("raw-capture.txt")?;
    let mut out = |s: String| { println!("{s}"); let _ = writeln!(file, "{s}"); };
    let inputs: Vec<Device> = DeviceEnumerator::new()?.get_device_collection(Direction::Capture)?.into_iter().collect::<Result<_, _>>()?;
    for (i, d) in inputs.iter().enumerate() { out(format!("{i}: {}", d.get_friendlyname()?)); }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pick = match args.first() { Some(a) => a.clone(), None => ask("Номер входа: ")? };
    let (device, seconds) = (inputs.get(pick.parse::<usize>()?).ok_or("нет такого входа")?, args.get(1).map_or(Ok(8), |s| s.parse())?);
    out(format!("Вход: {}", device.get_friendlyname()?));
    for raw in [false, true] {
        out(format!("--- режим {}", if raw { "RAW" } else { "обычный" }));
        let rate = device.get_iaudioclient()?.get_mixformat()?.get_samplespersec() as f64;
        match capture(device, raw, seconds, &mut out) {
            Ok(b) => { summary(rate, &b, &mut out); if raw { for x in &b { out(format!("{:.7} с  отсчёт {:>9}  +{:<5} rms {:.5}{}", x.qpc, x.index, x.frames, x.rms, if x.gap { "  РАЗРЫВ" } else { "" })); } } }
            Err(e) => out(format!("  не открылся: {e}")),
        }
    }
    if args.is_empty() { ask("Готово, результат в raw-capture.txt. Enter, чтобы закрыть.")?; }
    Ok(())
}
