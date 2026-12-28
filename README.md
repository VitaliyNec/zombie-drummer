# Zombie Drummer

**English** · [Українська](README.uk.md)

Play *Zombie* by The Cranberries on guitar with a drummer that follows your tempo.
Zombie Drummer listens through your microphone, speeds up and slows down with you,
and follows the song from the intro to the outro.

[Download ZombieDrummer.exe for Windows](https://github.com/VitaliyNec/zombie-drummer/releases/latest)

![Zombie Drummer following a guitar performance, with the drum grid and song sections visible](docs/screenshots/playing-light-100.png)

## Get started

Run `ZombieDrummer.exe` on 64-bit Windows 10 22H2 or Windows 11. No installation is required.

The app opens in Ukrainian by default. To switch to English, choose **English** from the
**Мова** (Language) menu on the right below the song rounds. The app remembers your choice.
Scroll down to reach the audio settings on smaller screens.

- **Windows protected your PC.** Windows SmartScreen may flag the unsigned executable.
  Verify where the file came from before choosing **More info** → **Run anyway**.
- **No microphone input.** Open the microphone privacy settings in Windows and allow
  desktop apps to access the microphone.

## Play along

1. Click **Listen to guitar**. Wait for four clicks while the app measures audio latency.
2. When the guitar lights up, play **Em** on beat one. Continue with **C**, **G** and **D/F#**,
   one bar per chord. Each four-bar sequence is one round.
3. If you start from the intro, play the first three bars on your own. The drums come in during bar four.

If the drums lose their place, play Em and press **Enter** or click **Beat one now** on the downbeat.

### Count-in and metronome

Set the tempo below the song rounds. After the four clicks, the metronome goes silent.
The pendulum next to the drummer shows the tempo, and the lights count the beats.
The metronome keeps a steady pulse while the drums follow your guitar.
Turning the metronome off still gives you the four-click count-in.

![Metronome counting off the beats before you start](docs/screenshots/count-light.png)

![The guitar lights up when it is time to play](docs/screenshots/enter-light.png)

### Singing while you play

Keep the microphone closer to your guitar than to your mouth. If your voice gets louder
than the guitar, the app tells you and holds the last reliable tempo. This keeps the drums
steady but makes them slower to follow tempo changes. Click **Stop** before you start talking.

## Bass guitar

Turn on **Bass guitar** below the drum volume control. Bass volume starts at 65%.
You can change the volume or switch the bass on and off while playing. Both settings are saved.

The bass follows the drum grid. It starts each bar with the bass note of the scheduled chord.
If the app clearly hears a different chord later in the bar, the bass follows it.
When the signal is unclear or your voice masks the guitar, the bass follows the written part.

**Auto-detect key** compares your playing with the four chords in the song at tunings
from two semitones down to five semitones up. After the count-in, play the first chord of
the selected round. Once the app identifies the key, it appears next to **Detected** and
stays in effect until you stop. Until then, and during playback without a microphone,
the app uses **Tuning and capo**. If the detected key is wrong, turn off automatic detection
and set the tuning manually.

## Record a take

Select **Record** below the song rounds, even if you've already started playing.
When you click **Stop**, the app saves your guitar, vocals and drums together in
`Music\Zombie Drummer\Zombie 1.wav`. The next take is `Zombie 2.wav`, and so on.

Click **Play the recording** to hear the latest take or **Open the recordings folder**
at the bottom of the settings to see all takes. Headphones help keep the drum sound
from bleeding back into the microphone.

## Check your playing

Click **Check without drums** to mute the drums and see what the app hears.

![Practice view showing strum timing, chord changes and the current chord match](docs/screenshots/trial-light.png)

- **Strumming.** Each vertical bar represents a strum. Taller bars mean louder strums.
  Red marks a strum that missed the grid. An indicator flashes on each strum, and the count
  below the bars shows the rhythm, for example `1, 2, 2&, 3&, 4, 4&`.
- **Chords.** The strip below the strums shows which chord you played and how long it lasted.
  The meters at the top right show how closely the current sound matches each chord.
- **Changes.** The strum where you changed chords takes the new chord's background color.
  The label above the bar shows the change and its timing, such as *Em → C on time*
  or *Em → D/F# 220 ms late*.

Gray segments usually mean you brushed open strings while moving your fingers.
The app recognizes Em, C, G and D/F# and assigns other chords to the closest match.
It picks up roughly half of quiet strums between eighth notes and cannot distinguish
upstrokes from downstrokes.

## Chords, strumming and lyrics

Click **Help** below the song rounds or press **F1**. Playback continues while you read.

![Chord diagrams with finger positions and instructions for changing chords](docs/screenshots/chords-light.png)

- **Chords** shows finger positions, which strings to play and how to move between shapes.
- **Strumming** shows the main pattern of steady eighth-note downstrokes, a simpler pattern
  for beginners and a variation with an upstroke.
- **Song** lists the sections and chords in order. Paste your own lyrics here to keep them
  on your computer. You can put chords inline, as in `[Em]word`, or on a line above the words.
  You can also paste a chord sheet directly. **Place chords** spaces the bars evenly.
  Adjust the chord positions by ear.

![Strumming patterns with beat counts and stroke directions](docs/screenshots/strumming-light.png)

Click **Print** to open a printable page in your browser. The first page covers chords,
strumming and song structure. Your lyrics follow on the remaining pages.

## Subtitles

Select **Subtitles** below the song rounds. The current words appear in bold with an
underline, with the next line below. During instrumental breaks, the display counts down
the bars until you sing again.

![Subtitles with sample text and the current phrase highlighted](docs/screenshots/subtitles-light.png)

Paste plain text into **Help** → **Song** once. Images won't work. To use the same lyrics
on another computer, save them as `words.txt` next to `ZombieDrummer.exe`.
You can also [embed them in a private build](#build-from-source).
Text entered in the app takes priority over the file, which takes priority over embedded text.

- Each chord covers one bar. All the words for that bar light up together.
  To fix the timing, move the chord to the right word or syllable.
- Use section headings such as `[Verse 1]` and `[Chorus]`. Without headings, the app
  assigns blocks of text to sections in order.
- If the number of chords differs from the number of bars, look for a message under
  **Lyrics with chords**.

## Keyboard shortcuts

| Key | Action |
|---|---|
| F1 | Open or close Help |
| Space | Start or stop |
| ← / → | Go to the previous or next section |
| Enter | Mark beat one |
| Tab, then arrow keys and Enter | Edit hits in the drum grid |

## Audio and settings

**Speakers.** The app measures latency automatically during the four-click count-in.

**If the microphone cuts out when the drums start**, echo cancellation or noise suppression
may be filtering out your guitar. **Microphone for this program only** gives the app
exclusive access to the microphone. Other apps cannot use it while this is on.
Clear the checkbox to share the microphone again.

If the warning persists, go to **Settings** → **System** → **Sound**, select your microphone
and turn off **Audio enhancements**. Check your laptop or sound card software for similar
processing options, or try headphones.

**Headphones.** Hold one earpiece against the microphone and click **Measure in headphones**
once. This also accounts for the extra delay of Bluetooth headphones. Using a Bluetooth
headset for both input and output can switch Windows to lower-quality call audio.
Use a separate microphone if possible.

**Capo or alternate tuning.** Set **Tuning and capo** so the app can recognize your chords.

**Custom drum parts.** Edit hits in the grid or load a MIDI file with drums on channel 10.

## Local files and privacy

The app works offline and stores its files in `%APPDATA%\ZombieDrummer`.

| File | Contents |
|---|---|
| `settings.json` | Preferences |
| `part.json` | Drum edits |
| `words.json` | Lyrics you entered |
| `print.html` | Most recent printable page |
| `log.txt` | Application log |

To reset the app, close it and delete that folder. Back up any lyrics or drum edits you
want to keep first. The app keeps the last minute of audio in memory until you save it.
It records a full take to disk only when **Record** is selected.

## Project structure

Zombie Drummer is written in Rust and ships as a single executable with no installer
or extra DLLs. The workspace contains five crates under `crates/`.

| Crate | Responsibilities |
|---|---|
| `core` | Strum and chord detection, tempo tracking, song structure and parts |
| `sampler` | Drum samples, room sound and volume |
| `audio` | Microphone input, playback, latency and recording |
| `app` | Desktop interface and `ZombieDrummer.exe` |
| `cli` | Command-line testing with `zd.exe` |

Cargo downloads the dependencies automatically.

| Libraries | Purpose |
|---|---|
| `eframe`, `egui` | Desktop interface |
| `wasapi`, `windows` | Windows audio and system calls |
| `realfft` | Frequency analysis |
| `rubato` | Sample rate conversion |
| `rtrb` | Lock-free audio transfer between threads |
| `claxon`, `midly` | FLAC and MIDI decoding |
| `serde`, `serde_json` | Settings and song data |
| `rfd` | File picker |

See the [library selection notes](docs/decisions/0001-libraries.md) for details.

## Build from source

### 1. Install the tools

You'll need Rust 1.95 or later and the linker from the Visual Studio C++ build tools.
Run these commands in PowerShell. Skip the second command if you already have the
**Desktop development with C++** workload installed.

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
```

Open a new terminal after installation.

### 2. Optionally embed lyrics for personal use

Save your text as UTF-8 in `assets\words.txt` before building. The file is optional
and ignored by Git. Keep builds containing copyrighted lyrics private.

### 3. Build and run

From the project root, run the following command. The first build needs internet access
to download dependencies.

```powershell
cargo build --release -p zd-app
```

Copy `target\release\ZombieDrummer.exe` wherever you like. The sounds are embedded.
To build and launch in one step, run `cargo run --release -p zd-app`.

### Open the project in an IDE

| IDE | Open | Features |
|---|---|---|
| Visual Studio 2026 or Rider | `ZombieDrummer.sln` | Project view, build and run through Cargo |
| IntelliJ IDEA Ultimate with the Rust plugin, RustRover or VS Code with rust-analyzer | Project folder | Rust code completion, navigation and debugging |

The `.csproj` files require .NET SDK 10. They display the Rust source files and call Cargo.
The app itself is written entirely in Rust. New `.rs` files appear automatically.
Add new crates to both `Cargo.toml` and the solution.

### Run checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

For command-line testing, run `cargo run --release -p zd-cli -- help`.

## Credits and licenses

The Black Pearl and Red Zeppelin kits come from AVL Drumkits by Glen MacArthur
and are licensed under CC BY-SA 3.0. See [asset credits and licenses](assets/LICENSES.md)
for the sources of the parts and other details. Check the rights to the song before
distributing the app publicly.
