//! Вход и выход Windows: WASAPI, общий режим, по событиям.
//!
//! В каждом направлении свой поток. Он только перекладывает блоки: не выделяет память, не берёт
//! блокировок, не пишет в файлы и лог. С остальными обменивается кольцевыми буферами `rtrb`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use assert_no_alloc::assert_no_alloc;
use rtrb::{Consumer, Producer, RingBuffer};
use wasapi::{
    AudioCaptureClient, AudioClient, AudioClientProperties, BufferInfo, StreamCategory, StreamMode,
    StreamOption, TimingMode, WasapiError, WaveFormat,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::AUDCLNT_E_OUT_OF_ORDER;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::w;
use zd_core::time::{Instant, SampleRate, Seconds};
use zd_sampler::Sampler;

use crate::devices::{direction, explain, find};
use crate::effects::{Processing, turn_off};
use crate::exclusive::{self, Depth};
use crate::simulated::apply;
use crate::sound::{Command, Device, Heard, Played, Sound, SoundError};

/// Короче этого период не берём: на обычном ноутбуке начинаются пропуски.
const SHORTEST_PERIOD: f64 = 0.005;
/// Сколько звука помещается в кольцевых буферах, если анализ задержался.
const RING: f64 = 2.0;
const MARKS: usize = 2048;
const COMMANDS: usize = 1024;
/// Как часто поток проверяет, не пора ли остановиться, если событий нет.
const POLL_MS: u32 = 100;
/// Дольше двух секунд без передачи блоков считаем устройство потерянным.
const STALL_LIMIT: Seconds = Seconds(2.0);
/// Столько проверок ждём первый звук от микрофона, занятого только нами.
const FIRST_POLLS: u32 = 10;

/// Время QPC, секунды.
pub fn now() -> Instant {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: обе функции только пишут в переданные локальные переменные. На Windows XP и новее
    // они всегда успешны.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    Instant(count as f64 / frequency.max(1) as f64)
}

/// Отметки WASAPI приходят в сотнях наносекунд.
fn from_hns(time: u64) -> Instant {
    Instant(time as f64 / 1e7)
}

/// Приоритет «Pro Audio» для этого потока, пока значение живо.
struct ProAudio(Option<HANDLE>);

impl ProAudio {
    fn new() -> Self {
        let mut task = 0;
        // SAFETY: имя задачи статическое и завершено нулём, `task` живёт до конца вызова.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
        // Без приоритета звук тоже работает, просто менее надёжно
        Self(handle.ok())
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: значение получено в этом же потоке и возвращается один раз.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// Блок звука в кольцевом буфере: сами отсчёты лежат рядом, в другом буфере.
struct Marked<T> {
    frames: u32,
    mark: T,
}

/// Работающий поток и его конец кольцевых буферов.
struct Stream<T> {
    device: Device,
    samples: Consumer<f32>,
    marks: Consumer<Marked<T>>,
    rate: SampleRate,
    stop: Arc<AtomicBool>,
    /// Сколько отсчётов не поместилось: анализ не успевал.
    dropped: Arc<AtomicU64>,
    thread: Option<JoinHandle<Result<(), SoundError>>>,
}

impl<T> Stream<T> {
    /// Следующий блок, а если поток кончился, причина.
    fn next(&mut self, to: &mut Vec<f32>) -> Result<Option<T>, SoundError> {
        let Ok(marked) = self.marks.pop() else {
            if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
                return Err(self.finish().err().unwrap_or(SoundError::Lost {
                    device: self.device,
                }));
            }
            return Ok(None);
        };
        // Отсчёты кладутся раньше отметки, поэтому они уже здесь
        if let Ok(chunk) = self.samples.read_chunk(marked.frames as usize) {
            to.extend(chunk);
        }
        Ok(Some(marked.mark))
    }

    /// Останавливает поток и ждёт, пока он закроет устройство.
    fn finish(&mut self) -> Result<(), SoundError> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take().map(JoinHandle::join) {
            None => Ok(()),
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(SoundError::Failed {
                doing: "sound thread",
                reason: "internal error".into(),
            }),
        }
    }
}

impl<T> Drop for Stream<T> {
    fn drop(&mut self) {
        // Недозакрытый поток когда-то подмешивал тишину в следующий запуск
        let _ = self.finish();
    }
}

/// Конец буферов на стороне потока звука.
struct Feed<T> {
    samples: Producer<f32>,
    marks: Producer<Marked<T>>,
    stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
}

impl<T> Feed<T> {
    /// Кладёт блок целиком или не кладёт вовсе.
    fn push(&mut self, frames: usize, sound: impl Iterator<Item = f32>, mark: T) {
        let room = !self.marks.is_full();
        match self.samples.write_chunk_uninit(frames) {
            Ok(chunk) if room => {
                chunk.fill_from_iter(sound);
                let frames = frames as u32;
                // Место проверено, а пишет сюда только этот поток
                let _ = self.marks.push(Marked { frames, mark });
            }
            _ => {
                self.dropped.fetch_add(frames as u64, Ordering::Relaxed);
            }
        }
    }

    fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// Запускает поток и ждёт, пока он откроет устройство. `open` возвращает частоту и то, что нужно
/// вызывающему, через `ready`, а потом работает до остановки.
fn spawn<T: Send + 'static, I: Send + 'static>(
    device: Device,
    name: &str,
    run: impl FnOnce(Feed<T>, &SyncSender<(SampleRate, I)>) -> Result<(), SoundError> + Send + 'static,
    capacity: usize,
) -> Result<(Stream<T>, I), SoundError> {
    let (samples, samples_out) = RingBuffer::new(capacity);
    let (marks, marks_out) = RingBuffer::new(MARKS);
    let stop = Arc::new(AtomicBool::new(false));
    let dropped = Arc::new(AtomicU64::new(0));
    let feed = Feed {
        samples,
        marks,
        stop: Arc::clone(&stop),
        dropped: Arc::clone(&dropped),
    };
    let (ready, opened) = sync_channel(1);
    let thread = thread::Builder::new()
        .name(name.into())
        .spawn(move || run(feed, &ready))
        .map_err(|e| SoundError::Failed {
            doing: "starting a thread",
            reason: e.to_string(),
        })?;
    match opened.recv() {
        Ok((rate, info)) => {
            let stream = Stream {
                device,
                samples: samples_out,
                marks: marks_out,
                rate,
                stop,
                dropped,
                thread: Some(thread),
            };
            Ok((stream, info))
        }
        // Поток закончился, не открыв устройство: причина в его ответе
        Err(_) => Err(match thread.join() {
            Ok(Err(e)) => e,
            Ok(Ok(())) | Err(_) => SoundError::Lost { device },
        }),
    }
}

struct Opened {
    client: AudioClient,
    format: WaveFormat,
    rate: SampleRate,
    /// Период движка, отсчёты.
    period: u32,
}

/// Открывает устройство с самым коротким стабильным периодом.
fn open(device: Device, id: Option<&str>, raw: bool) -> Result<Opened, SoundError> {
    let failed = |doing| move |e: WasapiError| explain(device, doing, &e);
    let endpoint = find(device, id)?;
    let prepare = || -> Result<(AudioClient, WaveFormat), WasapiError> {
        let client = endpoint.get_iaudioclient()?;
        let properties = AudioClientProperties::new().set_category(StreamCategory::Other);
        client.set_properties(if raw {
            properties.set_option(StreamOption::Raw)
        } else {
            properties
        })?;
        let format = client.get_mixformat()?;
        Ok((client, format))
    };
    let (mut client, format) = prepare().map_err(failed("opening"))?;
    let hz = format.get_samplespersec();
    let wrong = |reason: String| SoundError::Failed {
        doing: "sound format",
        reason,
    };
    let rate = SampleRate::new(hz).ok_or_else(|| wrong(format!("{hz} Hz")))?;
    let float = matches!(format.get_subformat(), Ok(wasapi::SampleType::Float));
    if !float || format.get_bitspersample() != 32 {
        return Err(wrong("Windows does not mix in 32-bit float".into()));
    }

    // Новый способ даёт короткие периоды, но есть не у всех драйверов
    let short = client.get_shared_mode_engine_period(&format).ok().map(|p| {
        let step = p.fundamental.max(1);
        let wanted = ((SHORTEST_PERIOD * rate.hz()) as u32).max(p.min);
        (wanted.div_ceil(step) * step).clamp(p.min, p.default.max(p.min))
    });
    if let Some(period) = short
        && client
            .initialize_shared_audio_stream(&format, TimingMode::Events, period)
            .is_ok()
    {
        return Ok(Opened {
            client,
            format,
            rate,
            period,
        });
    }
    // Неудачная попытка портит клиента, поэтому берём нового
    let (mut client, format) = prepare().map_err(failed("opening"))?;
    let mode = StreamMode::EventsShared {
        autoconvert: false,
        buffer_duration_hns: 0,
    };
    client
        .initialize_client(&format, direction(device), mode, None)
        .map_err(failed("starting"))?;
    let (default, _) = client.get_device_period().map_err(failed("period"))?;
    let period = (default as f64 / 1e7 * rate.hz()).round() as u32;
    Ok(Opened {
        client,
        format,
        rate,
        period,
    })
}

/// Драйвер может подавать события даже при пустом входе или постоянно полном выходе.
/// Блок с нулевыми отсчётами тоже считается передачей данных.
struct Progress {
    last_block: Instant,
}

impl Progress {
    fn check(&mut self, at: Instant, frames: usize) -> Result<(), WasapiError> {
        if frames > 0 {
            self.last_block = at;
        } else if at - self.last_block > STALL_LIMIT {
            return Err(WasapiError::EventTimeout);
        }
        Ok(())
    }
}

struct Pulse {
    event: wasapi::Handle,
    progress: Progress,
}

impl Pulse {
    /// `true`: пора работать, `false`: просто проверить остановку.
    fn wait(&mut self) -> Result<bool, WasapiError> {
        let ready = self.event.wait_for_event(POLL_MS).is_ok();
        if !ready {
            self.progress.check(now(), 0)?;
        }
        Ok(ready)
    }
}

/// Включённый микрофон.
struct Microphone {
    client: AudioClient,
    reader: AudioCaptureClient,
    pulse: Pulse,
    bytes: Vec<u8>,
    rate: SampleRate,
    depth: Depth,
    /// Байт в отсчёте всех каналов.
    align: usize,
    exclusive: bool,
}

impl Microphone {
    fn start(
        client: AudioClient,
        format: &WaveFormat,
        depth: Depth,
        exclusive: bool,
    ) -> Result<Self, SoundError> {
        let failed = |doing| move |e: WasapiError| explain(Device::Input, doing, &e);
        let hz = format.get_samplespersec();
        let rate = SampleRate::new(hz).ok_or_else(|| SoundError::Failed {
            doing: "sound format",
            reason: format!("{hz} Hz"),
        })?;
        let align = format.get_blockalign() as usize;
        let size = client.get_buffer_size().map_err(failed("buffer"))? as usize;
        let microphone = Self {
            pulse: Pulse {
                event: client.set_get_eventhandle().map_err(failed("events"))?,
                progress: Progress { last_block: now() },
            },
            reader: client.get_audiocaptureclient().map_err(failed("reading"))?,
            client,
            bytes: vec![0; size * align],
            rate,
            depth,
            align,
            exclusive,
        };
        let started = microphone.client.start_stream();
        started.map_err(failed("starting"))?;
        Ok(microphone)
    }

    /// Занимает микрофон и убеждается, что звук пошёл: бывает, что драйвер согласился и молчит.
    fn start_exclusive(id: Option<&str>) -> Result<(Self, bool), SoundError> {
        let failed = |e: WasapiError| explain(Device::Input, "exclusive mode", &e);
        let own = exclusive::open(id)?;
        let mut microphone = Self::start(own.client, &own.format, own.depth, true)?;
        for _ in 0..FIRST_POLLS {
            if microphone.pulse.wait().map_err(failed)?
                && microphone.read().map_err(failed)?.is_some()
            {
                return Ok((microphone, own.raw));
            }
        }
        Err(SoundError::Failed {
            doing: "exclusive mode",
            reason: "no sound came".into(),
        })
    }

    fn start_shared(id: Option<&str>) -> Result<(Self, Processing), SoundError> {
        // Без RAW Windows давит гитару шумоподавлением и автоусилением
        let (opened, raw) = match open(Device::Input, id, true) {
            Ok(opened) => (opened, true),
            Err(
                e @ (SoundError::Forbidden | SoundError::Missing { .. } | SoundError::Busy { .. }),
            ) => {
                return Err(e);
            }
            Err(_) => (open(Device::Input, id, false)?, false),
        };
        let processing = turn_off(&opened.client, raw);
        let microphone = Self::start(opened.client, &opened.format, Depth::F32, false)?;
        Ok((microphone, processing))
    }

    /// Следующий блок лежит в начале `bytes`. `None`: пока всё прочитано.
    fn read(&mut self) -> Result<Option<(usize, BufferInfo)>, WasapiError> {
        if !self.exclusive && self.reader.get_next_packet_size()?.unwrap_or(0) == 0 {
            return Ok(None);
        }
        match self.reader.read_from_device(&mut self.bytes) {
            Ok((0, _)) => Ok(None),
            Ok((frames, info)) => Ok(Some((frames as usize, info))),
            // В монопольном режиме размер блока заранее не спросить, и так отвечает пустой буфер
            Err(WasapiError::Windows(e))
                if self.exclusive && e.code() == AUDCLNT_E_OUT_OF_ORDER =>
            {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

/// Поток входа. `direct`: занять микрофон только для себя, а если не вышло, открыть как все.
fn capture(
    id: Option<&str>,
    direct: bool,
    mut feed: Feed<Heard>,
    ready: &SyncSender<(SampleRate, Processing)>,
) -> Result<(), SoundError> {
    let _priority = ProAudio::new();
    let own = direct.then(|| Microphone::start_exclusive(id));
    let (mut microphone, processing) = match own {
        Some(Ok((microphone, raw))) => {
            let processing = Processing {
                raw,
                exclusive: true,
                ..Processing::default()
            };
            (microphone, processing)
        }
        // К этому месту неудачный монопольный поток уже закрыт и общему не мешает
        refused => {
            let refused = refused.and_then(Result::err).map(|e| e.to_string());
            let (microphone, processing) = Microphone::start_shared(id)?;
            let processing = Processing {
                refused,
                ..processing
            };
            (microphone, processing)
        }
    };
    let (depth, align) = (microphone.depth, microphone.align);
    if ready.send((microphone.rate, processing)).is_err() {
        return Ok(());
    }

    let mut expected = None;
    let result = assert_no_alloc(|| {
        while !feed.should_stop() {
            if !microphone.pulse.wait()? {
                continue;
            }
            let mut received = 0;
            while let Some((frames, info)) = microphone.read()? {
                received += frames;
                let jumped = expected.is_some_and(|e| e != info.index);
                expected = Some(info.index + frames as u64);
                let bytes = &microphone.bytes[..frames * align];
                let peak = depth.samples(bytes).fold(0.0_f32, |a, x| a.max(x.abs()));
                // Гитара часто приходит только во второй канал, поэтому каналы складываем
                let mono = bytes.chunks_exact(align).map(|f| depth.samples(f).sum());
                let mark = Heard {
                    at: (!info.flags.timestamp_error).then(|| from_hns(info.timestamp)),
                    gap: jumped || info.flags.data_discontinuity,
                    peak,
                };
                feed.push(frames, mono, mark);
            }
            microphone.pulse.progress.check(now(), received)?;
        }
        microphone.client.stop_stream()
    });
    result.map_err(|e| explain(Device::Input, "recording", &e))
}

/// Поток выхода.
fn render(
    id: Option<&str>,
    mut sampler: Sampler,
    mut commands: Consumer<Command>,
    expected_rate: SampleRate,
    mut feed: Feed<Played>,
    ready: &SyncSender<(SampleRate, Seconds)>,
) -> Result<(), SoundError> {
    let device = Device::Output;
    let failed = |doing| move |e: WasapiError| explain(device, doing, &e);
    let opened = open(device, id, false)?;
    // Частоту сменили между вопросом и открытием: установка пересчитана не под неё
    if opened.rate != expected_rate {
        return Err(SoundError::Lost { device });
    }
    let client = opened.client;
    let rate = opened.rate;
    let channels = opened.format.get_nchannels() as usize;
    let align = opened.format.get_blockalign() as usize;
    let mut pulse = Pulse {
        event: client.set_get_eventhandle().map_err(failed("events"))?,
        progress: Progress { last_block: now() },
    };
    let writer = client.get_audiorenderclient().map_err(failed("playback"))?;
    let clock = client.get_audioclock().map_err(failed("clock"))?;
    let units = clock.get_frequency().map_err(failed("clock"))? as f64;
    let size = client.get_buffer_size().map_err(failed("buffer"))? as usize;
    let mut frames = vec![[0.0_f32; 2]; size];
    let mut bytes = vec![0_u8; size * align];
    // Буфер заполняется до запуска, иначе первый период прозвучит с пропуском
    writer
        .write_to_device(&bytes, None)
        .map_err(failed("playback"))?;
    let mut written = size as u64;
    feed.push(
        size,
        std::iter::repeat_n(0.0, size),
        Played {
            position: None,
            starved: false,
        },
    );
    let _priority = ProAudio::new();
    client.start_stream().map_err(failed("starting"))?;
    let lead = (size as u32).saturating_sub(opened.period);
    let lead = Seconds(f64::from(lead) / rate.hz());
    if ready.send((rate, lead)).is_err() {
        return Ok(());
    }

    let result = assert_no_alloc(|| {
        while !feed.should_stop() {
            if !pulse.wait()? {
                continue;
            }
            while let Ok(command) = commands.pop() {
                apply(&mut sampler, command);
            }
            let free = client.get_available_space_in_frames()? as usize;
            pulse.progress.check(now(), free)?;
            if free == 0 {
                continue;
            }
            let starved = free == size;
            let (position, at) = clock.get_position()?;
            let block = &mut frames[..free];
            sampler.render(written, block);
            let bytes = &mut bytes[..free * align];
            for (to, frame) in bytes.chunks_exact_mut(align).zip(block.iter()) {
                spread(frame, channels, to);
            }
            writer.write_to_device(bytes, None)?;
            let sample = (position as f64 / units * rate.hz()).round() as u64;
            let mark = Played {
                position: (position > 0).then(|| (sample, from_hns(at))),
                starved,
            };
            feed.push(free, block.iter().map(|x| (x[0] + x[1]) / 2.0), mark);
            written += free as u64;
        }
        client.stop_stream()
    });
    result.map_err(failed("playback"))
}

/// Раскладывает стерео по каналам устройства: лишние молчат, единственный получает среднее.
fn spread(frame: &[f32; 2], channels: usize, to: &mut [u8]) {
    let (to, _) = to.as_chunks_mut::<4>();
    for (channel, bytes) in to.iter_mut().enumerate() {
        let x = match channel {
            _ if channels == 1 => (frame[0] + frame[1]) / 2.0,
            0 | 1 => frame[channel],
            _ => 0.0,
        };
        *bytes = x.to_le_bytes();
    }
}

/// Настоящие вход и выход. Когда значение уничтожается, оба потока остановлены и закрыты.
pub struct Live {
    input: Option<Stream<Heard>>,
    output: Stream<Played>,
    commands: Producer<Command>,
    lead: Seconds,
    processing: Processing,
    _awake: Awake,
}

/// Не даёт экрану погаснуть: руки заняты гитарой.
struct Awake;

impl Awake {
    fn new() -> Self {
        // SAFETY: вызов только меняет признаки этого потока.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED) };
        Self
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: вызов только снимает признаки этого потока.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// Что открыть. `None` у идентификатора: устройство, выбранное в Windows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Devices {
    pub input: Option<String>,
    pub output: Option<String>,
    /// Занять микрофон только для себя: так Windows не глушит гитару вместе с барабанами.
    pub direct: bool,
}

impl Live {
    /// Открывает оба устройства. `sampler` должен быть рассчитан на [`crate::devices::output_rate`].
    pub fn open(devices: &Devices, sampler: Sampler, rate: SampleRate) -> Result<Self, SoundError> {
        // Если микрофона нет, выход незачем и трогать
        find(Device::Input, devices.input.as_deref())?;
        let mut live = Self::open_output(devices, sampler, rate)?;
        let id = devices.input.clone();
        // Частоту входа узнаём, только открыв его, поэтому место берём с запасом
        let capacity = (RING * 192_000.0) as usize;
        let direct = devices.direct;
        let run = move |feed: Feed<Heard>, ready: &_| capture(id.as_deref(), direct, feed, ready);
        let (input, processing) = spawn(Device::Input, "sound: input", run, capacity)?;
        live.input = Some(input);
        live.processing = processing;
        Ok(live)
    }

    /// Только выход: для показа партии.
    pub fn open_output(
        devices: &Devices,
        sampler: Sampler,
        rate: SampleRate,
    ) -> Result<Self, SoundError> {
        let (commands, inbox) = RingBuffer::new(COMMANDS);
        let id = devices.output.clone();
        let run = move |feed: Feed<Played>, ready: &_| {
            render(id.as_deref(), sampler, inbox, rate, feed, ready)
        };
        let capacity = (RING * rate.hz()) as usize;
        let (output, lead) = spawn(Device::Output, "sound: output", run, capacity)?;
        Ok(Self {
            input: None,
            output,
            commands,
            lead,
            processing: Processing::default(),
            _awake: Awake::new(),
        })
    }
}

impl Sound for Live {
    fn processing(&self) -> Processing {
        self.processing.clone()
    }

    fn dropped(&self) -> u64 {
        let count = |d: &AtomicU64| d.load(Ordering::Relaxed);
        self.input.as_ref().map_or(0, |i| count(&i.dropped)) + count(&self.output.dropped)
    }

    fn now(&self) -> Instant {
        now()
    }

    fn mic_rate(&self) -> SampleRate {
        self.input.as_ref().map_or(self.output.rate, |i| i.rate)
    }

    fn output_rate(&self) -> SampleRate {
        self.output.rate
    }

    fn output_lead(&self) -> Seconds {
        self.lead
    }

    fn hear(&mut self, samples: &mut Vec<f32>) -> Result<Option<Heard>, SoundError> {
        match &mut self.input {
            Some(input) => input.next(samples),
            None => Ok(None),
        }
    }

    fn played(&mut self, copy: &mut Vec<f32>) -> Result<Option<Played>, SoundError> {
        self.output.next(copy)
    }

    fn send(&mut self, command: Command) {
        // Буфер на тысячу команд переполнится, только если выход встал: тогда играть и негде
        let _ = self.commands.push(command);
    }

    fn wait(&mut self) {
        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_events_cannot_keep_a_stalled_device_alive() {
        let mut progress = Progress {
            last_block: Instant(0.0),
        };
        assert!(progress.check(Instant(1.0), 480).is_ok());
        for i in 1..=200 {
            assert!(
                progress
                    .check(Instant(1.0 + f64::from(i) / 100.0), 0)
                    .is_ok()
            );
        }
        for device in [Device::Input, Device::Output] {
            let Err(error) = progress.check(Instant(3.01), 0) else {
                panic!("пустые события скрыли остановку устройства");
            };
            assert_eq!(
                explain(device, "stream", &error),
                SoundError::Lost { device }
            );
        }
    }

    #[test]
    fn short_gaps_and_silent_blocks_keep_the_stream_alive() {
        let mut progress = Progress {
            last_block: Instant(0.0),
        };
        for second in 1..=12 {
            let at = f64::from(second);
            assert!(progress.check(Instant(at - 0.1), 0).is_ok());
            assert!(progress.check(Instant(at), 480).is_ok());
        }
    }

    #[test]
    fn stereo_fits_any_number_of_channels() {
        let spread_to = |channels: usize| {
            let mut bytes = vec![0xAA; channels * 4];
            spread(&[0.5, -0.25], channels, &mut bytes);
            Depth::F32.samples(&bytes).collect::<Vec<_>>()
        };
        assert_eq!(spread_to(1), [0.125]);
        assert_eq!(spread_to(2), [0.5, -0.25]);
        assert_eq!(spread_to(4), [0.5, -0.25, 0.0, 0.0]);
    }

    #[test]
    fn clock_goes_forward() {
        let first = now();
        thread::sleep(Duration::from_millis(20));
        let passed = (now() - first).0;
        assert!((0.015..1.0).contains(&passed), "{passed}");
    }

    #[test]
    fn a_missing_device_is_an_error_not_a_panic() {
        let devices = Devices {
            input: Some("нет такого".into()),
            output: Some("нет такого".into()),
            direct: true,
        };
        assert!(crate::devices::output_rate(devices.output.as_deref()).is_err());
    }
}
