//! Поток звуковой карты не выделяет и не освобождает память.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use zd_core::song::Song;
use zd_core::time::SampleRate;
use zd_sampler::{KitName, Kits, Sampler};

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

#[test]
fn playing_does_not_allocate() {
    let rate = SampleRate::new(48_000).unwrap();
    let kits = Kits::load(rate).unwrap();
    let mut sampler = Sampler::new(kits, KitName::Zeppelin, 1.0, 1);
    let score = Song::built_in().unwrap().score();
    let beat = 60.0 / 150.0 * rate.hz();
    let mut out = vec![[0.0_f32; 2]; 480];
    let mut at = 0;
    for cycle in &score.cycles()[8..12] {
        sampler.set_bass_volume(0.6);
        for block in 0..(16.0 * beat / 480.0) as u64 {
            let first = at + block * 480;
            assert_no_alloc(|| {
                for event in &cycle.events {
                    let hit = (event.at.0 * beat) as u64 + 2000;
                    if (block * 480..(block + 1) * 480).contains(&hit) {
                        sampler.hit(event.instrument, event.velocity, at + hit);
                    }
                }
                match block {
                    10 => sampler.set_kit(KitName::Pearl),
                    20 => sampler.set_volume(0.3),
                    30 => sampler.set_mono(true),
                    40 => sampler.play_sweep(first),
                    50 => sampler.silence(),
                    _ => {}
                }
                if block % 40 == 0 {
                    sampler.bass_note(
                        first + 100,
                        zd_core::bass::Note {
                            at: zd_core::time::Instant(0.0),
                            midi: 40,
                            velocity: 1.0,
                            length: zd_core::time::Seconds(0.35),
                        },
                    );
                }
                sampler.click(first + 100, block % 4 == 0);
                sampler.render(first, &mut out);
            });
        }
        at += (16.0 * beat / 480.0) as u64 * 480;
    }
}
