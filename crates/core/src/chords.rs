//! Четыре аккорда песни и их шаблоны для сравнения с хромой.

/// Аккорды в том порядке, в котором идут оценки в [`crate::analyzer::Frame::scores`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chord {
    Em,
    C,
    G,
    /// D с басом F#. Обычный D тоже подходит: многие берут его без баса.
    DFsharp,
}

impl Chord {
    pub const COUNT: usize = 4;
    pub const ALL: [Self; Self::COUNT] = [Self::Em, Self::C, Self::G, Self::DFsharp];
    /// Круг, который играют почти всю песню.
    pub const MAIN: [Self; 4] = Self::ALL;

    pub fn name(self) -> &'static str {
        match self {
            Self::Em => "Em",
            Self::C => "C",
            Self::G => "G",
            Self::DFsharp => "D/F#",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Какой аккорд звучит, если судить по сходству с каждым. `None`: ни на один не похоже.
    pub fn likely(scores: [f64; Self::COUNT]) -> Option<Self> {
        let likeness = |chord: &Self| scores[chord.index()] * chord.handicap();
        Self::ALL
            .into_iter()
            .max_by(|a, b| likeness(a).total_cmp(&likeness(b)))
            .filter(|chord| likeness(chord) > 0.0)
    }

    /// Две ноты C из трёх есть и в Em, а третью, B, в этой песне часто оставляют открытой. Поэтому
    /// на C сходство с Em обычно выше. По записям сходство с C на самом C не меньше 0,66 от
    /// лучшего, а на других аккордах не больше 0,44: граница посередине.
    pub fn handicap(self) -> f64 {
        match self {
            Self::C => 1.0 / 0.55,
            Self::Em | Self::G | Self::DFsharp => 1.0,
        }
    }

    /// Класс высоты баса и состав: C = 0, D = 2, E = 4, F# = 6, G = 7, A = 9, B = 11.
    fn voicing(self) -> (i32, [i32; 3]) {
        match self {
            Self::Em => (4, [4, 7, 11]),
            Self::C => (0, [0, 4, 7]),
            Self::G => (7, [7, 11, 2]),
            Self::DFsharp => (6, [2, 6, 9]),
        }
    }
}

/// Строй гитары: на сколько полутонов звучание выше обычного (каподастр) или ниже.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Tuning(i8);

impl Tuning {
    pub fn semitones(self) -> i8 {
        self.0
    }
    /// `None`, если сдвиг вне `-2..=5` полутонов.
    pub fn new(semitones: i8) -> Option<Self> {
        (-2..=5).contains(&semitones).then_some(Self(semitones))
    }
}

/// 12 басовых классов высоты и 12 верхних.
pub(crate) type Chroma = [f32; 24];

/// Обертоны струны: сама нота, октава с квинтой, две октавы с терцией.
const HARMONICS: [(i32, f64); 3] = [(0, 1.0), (7, 0.35), (4, 0.12)];

pub(crate) fn template(chord: Chord, tuning: Tuning) -> Chroma {
    let (bass, notes) = chord.voicing();
    let mut v = [0.0_f32; 24];
    let mut add = |half: usize, pitch: i32, weight: f64| {
        let i = half + (pitch + i32::from(tuning.0)).rem_euclid(12) as usize;
        v[i] = (f64::from(v[i]) + weight) as f32;
    };
    add(0, bass, 1.2);
    if chord == Chord::DFsharp {
        add(0, 2, 0.7);
    } else {
        add(0, bass + 7, 0.35);
    }
    for (i, note) in notes.into_iter().enumerate() {
        let level = if i == 1 { 0.8 } else { 1.0 };
        for (interval, weight) in HARMONICS {
            add(12, note + interval, weight * level);
        }
    }
    normalize(&mut v);
    v
}

/// Убирает среднее и делит энергию между басом и верхом как 0,4 к 0,6.
pub(crate) fn normalize(v: &mut Chroma) {
    let (bass, upper) = v.split_at_mut(12);
    for (half, share) in [(bass, 0.4), (upper, 0.6)] {
        let mean = half.iter().map(|&x| f64::from(x)).sum::<f64>() / 12.0;
        half.iter_mut()
            .for_each(|x| *x = (f64::from(*x) - mean) as f32);
        let energy: f64 = half.iter().map(|&x| f64::from(x).powi(2)).sum();
        let gain = if energy > 1e-12 {
            (share / energy).sqrt()
        } else {
            0.0
        };
        half.iter_mut()
            .for_each(|x| *x = (f64::from(*x) * gain) as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: &Chroma, b: &Chroma) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    #[test]
    fn every_template_is_closest_to_itself() {
        let all = Chord::ALL.map(|c| template(c, Tuning::default()));
        for (i, a) in all.iter().enumerate() {
            assert!((dot(a, a) - 1.0).abs() < 1e-5);
            assert!(
                all.iter()
                    .enumerate()
                    .all(|(j, b)| i == j || dot(a, b) < 0.9)
            );
        }
    }

    #[test]
    fn names_round_trip() {
        for c in Chord::ALL {
            assert_eq!(Chord::from_name(c.name()), Some(c));
        }
        assert_eq!(Chord::from_name("Am"), None);
    }

    #[test]
    fn tuning_is_limited() {
        assert!(Tuning::new(-3).is_none() && Tuning::new(6).is_none());
        assert!(Tuning::new(-2).is_some() && Tuning::new(5).is_some());
    }
}
