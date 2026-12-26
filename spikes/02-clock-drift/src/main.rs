//! Пробник 2: вход и выход одновременно, расхождение их часов в ppm.
//! Запуск: clock-drift.exe [номер входа] [номер выхода] [секунды]. На выход идёт тишина, звук не сохраняется.
use std::{error::Error, fs::File, io::Write, thread, time::{Duration, Instant}};
use wasapi::*;
use windows::{Win32::System::Threading::AvSetMmThreadCharacteristicsW, core::w};

type Res<T> = Result<T, Box<dyn Error + Send + Sync>>;
type Point = (f64, f64); // время по QPC и по кварцу устройства, секунды
struct Track { rate: u32, mmcss: bool, gaps: usize, points: Vec<Point> }

fn ask(prompt: &str) -> Res<String> {
    print!("{prompt}"); std::io::stdout().flush()?;
    let mut line = String::new(); std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn devices(dir: Direction) -> Res<Vec<(String, String)>> {
    DeviceEnumerator::new()?.get_device_collection(dir)?.into_iter().map(|d| { let d = d?; Ok((d.get_id()?, d.get_friendlyname()?)) }).collect()
}

fn run(id: &str, dir: Direction, seconds: u64) -> Res<Track> {
    initialize_mta().ok()?;
    let mut task = 0;
    // SAFETY: имя задачи статическое, task живёт до конца вызова; поток завершается вместе с пробником.
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }.is_ok();
    let mut client = DeviceEnumerator::new()?.get_device(id)?.get_iaudioclient()?;
    if dir == Direction::Capture {
        if client.set_properties(AudioClientProperties::new().set_option(StreamOption::Raw)).is_err() { eprintln!("вход не умеет RAW, работаю в обычном режиме"); }
    }
    let fmt = client.get_mixformat()?;
    client.initialize_client(&fmt, dir, StreamMode::EventsShared { autoconvert: false, buffer_duration_hns: 200_000 }, None)?;
    let (rate, align, event) = (fmt.get_samplespersec(), fmt.get_blockalign() as usize, client.set_get_eventhandle()?);
    let mut buf = vec![0u8; client.get_buffer_size()? as usize * align];
    let mut track = Track { rate, mmcss, gaps: 0, points: Vec::with_capacity(seconds as usize * 400) };
    let end = Instant::now() + Duration::from_secs(seconds + 1);
    if dir == Direction::Capture {
        let reader = client.get_audiocaptureclient()?;
        client.start_stream()?;
        while Instant::now() < end {
            event.wait_for_event(2000)?;
            while reader.get_next_packet_size()?.unwrap_or(0) > 0 {
                let (_, info) = reader.read_from_device(&mut buf)?;
                track.gaps += usize::from(info.flags.data_discontinuity && info.index > 0);
                if !info.flags.timestamp_error { track.points.push((info.timestamp as f64 / 1e7, info.index as f64 / rate as f64)); }
            }
        }
    } else {
        let (writer, clock) = (client.get_audiorenderclient()?, client.get_audioclock()?);
        let freq = clock.get_frequency()? as f64;
        writer.write_to_device(&buf, None)?;
        client.start_stream()?;
        while Instant::now() < end {
            event.wait_for_event(2000)?;
            let free = client.get_available_space_in_frames()? as usize;
            track.gaps += usize::from(free * align == buf.len());
            writer.write_to_device(&buf[..free * align], None)?;
            let (pos, qpc) = clock.get_position()?;
            if pos > 0 { track.points.push((qpc as f64 / 1e7, pos as f64 / freq)); }
        }
    }
    client.stop_stream()?;
    let from = track.points.first().map_or(0.0, |p| p.0 + 1.0); // первую секунду поток разгоняется
    track.points.retain(|p| p.0 >= from);
    Ok(track)
}

/// Наклон прямой «кварц устройства от QPC» как отклонение в ppm и разброс точек вокруг неё, мкс.
fn fit(p: &[Point]) -> (f64, f64) {
    let n = p.len() as f64;
    let (mx, my) = (p.iter().map(|a| a.0).sum::<f64>() / n, p.iter().map(|a| a.1).sum::<f64>() / n);
    let (sxy, sxx) = p.iter().fold((0.0, 0.0), |(a, b), q| (a + (q.0 - mx) * (q.1 - my), b + (q.0 - mx).powi(2)));
    let k = sxy / sxx;
    let rest = p.iter().map(|q| (q.1 - my - k * (q.0 - mx)).powi(2)).sum::<f64>() / n;
    ((k - 1.0) * 1e6, rest.sqrt() * 1e6)
}

fn main() -> Res<()> {
    initialize_mta().ok()?;
    let mut file = File::create("clock-drift.txt")?;
    let mut out = |s: String| { println!("{s}"); let _ = writeln!(file, "{s}"); };
    let (inputs, outputs) = (devices(Direction::Capture)?, devices(Direction::Render)?);
    for (kind, list) in [("Входы", &inputs), ("Выходы", &outputs)] { out(format!("{kind}:")); for (i, d) in list.iter().enumerate() { out(format!("  {i}: {}", d.1)); } }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pick = |n: usize, prompt: &str| args.get(n).map_or_else(|| ask(prompt), |a| Ok(a.clone()));
    let input = inputs.get(pick(0, "Номер входа: ")?.parse::<usize>()?).ok_or("нет такого входа")?;
    let output = outputs.get(pick(1, "Номер выхода: ")?.parse::<usize>()?).ok_or("нет такого выхода")?;
    let seconds: u64 = args.get(2).map_or(Ok(60), |s| s.parse())?;
    out(format!("Вход: {}\nВыход: {}\nМеряю {seconds} с, ничего не трогай.", input.1, output.1));
    let (a, b) = thread::scope(|s| { let i = s.spawn(|| run(&input.0, Direction::Capture, seconds)); let o = run(&output.0, Direction::Render, seconds); (i.join(), o) });
    let (a, b) = (a.map_err(|_| "поток входа упал")??, b?);
    for (name, t) in [("вход", &a), ("выход", &b)] {
        let (ppm, noise) = fit(&t.points);
        out(format!("{name}: {} Гц, {ppm:+.2} ppm к QPC, разброс {noise:.1} мкс, точек {}, сбоев {}, MMCSS Pro Audio: {}", t.rate, t.points.len(), t.gaps, if t.mmcss { "да" } else { "нет" }));
    }
    let drift = |r: std::ops::Range<f64>| { let cut = |p: &[Point]| p[(p.len() as f64 * r.start) as usize..(p.len() as f64 * r.end) as usize].to_vec(); fit(&cut(&a.points)).0 - fit(&cut(&b.points)).0 };
    let d = drift(0.0..1.0);
    out(format!("РАСХОЖДЕНИЕ вход минус выход: {d:+.2} ppm (первая половина {:+.2}, вторая {:+.2}), за песню 5:06 это {:+.2} мс", drift(0.0..0.5), drift(0.5..1.0), d * 306.0 / 1000.0));
    if args.is_empty() { ask("Готово, результат в clock-drift.txt. Enter, чтобы закрыть.")?; }
    Ok(())
}
