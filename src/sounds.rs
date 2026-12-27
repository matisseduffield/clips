//! A few short, soft sounds, worked out when they're first needed. There are no sound files.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    Open,
    /// A copy was picked.
    Pick,
    Pin,
    Delete,
    /// Something was copied.
    New,
    Switch,
}

impl Sound {
    pub const ALL: [Self; 6] = [Self::Open, Self::Pick, Self::Pin, Self::Delete, Self::New, Self::Switch];
}

const RATE: usize = 44_100;

/// One struck note: when it starts, how high it is at first and in the end, how loud, and how fast it's gone.
struct Note {
    at: f32,
    from: f32,
    to: f32,
    loud: f32,
    fades: f32,
}

const fn note(at: f32, from: f32, to: f32, loud: f32, fades: f32) -> Note {
    Note { at, from, to, loud, fades }
}

fn notes(which: Sound) -> &'static [Note] {
    const OPEN: &[Note] = &[note(0.0, 440.0, 587.0, 0.11, 0.032)];
    const PICK: &[Note] = &[note(0.0, 620.0, 930.0, 0.20, 0.030)];
    const PIN: &[Note] = &[note(0.0, 880.0, 880.0, 0.10, 0.018), note(0.055, 1175.0, 1175.0, 0.10, 0.030)];
    const DELETE: &[Note] = &[note(0.0, 520.0, 330.0, 0.16, 0.034)];
    const NEW: &[Note] = &[note(0.0, 1047.0, 1175.0, 0.08, 0.026)];
    const SWITCH: &[Note] = &[note(0.0, 1250.0, 1050.0, 0.09, 0.010)];
    match which {
        Sound::Open => OPEN,
        Sound::Pick => PICK,
        Sound::Pin => PIN,
        Sound::Delete => DELETE,
        Sound::New => NEW,
        Sound::Switch => SWITCH,
    }
}

fn samples(which: Sound, volume: u8) -> Vec<i16> {
    // Twice as far along should sound about twice as loud.
    let loudest = 2.0 * (f32::from(volume.min(100)) / 100.0).powi(2);
    let notes = notes(which);
    let long = notes.iter().map(|n| n.at + n.fades * 7.0).fold(0.0, f32::max);
    let mut out = vec![0.0f32; (long * RATE as f32) as usize];
    for n in notes {
        let mut turn = 0.0f32;
        for (i, out) in out.iter_mut().enumerate().skip((n.at * RATE as f32) as usize) {
            let t = i as f32 / RATE as f32 - n.at;
            let high = n.to + (n.from - n.to) * (-t / (n.fades * 0.6)).exp();
            turn = (turn + high / RATE as f32).fract();
            // Not all at once, or it would click. The brighter part is gone first, as with anything that's struck.
            let loud = n.loud * (t / 0.004).min(1.0) * (-t / n.fades).exp();
            *out += loud * ((TAU * turn).sin() + 0.22 * (-t / (n.fades * 0.35)).exp() * (TAU * 4.0 * turn).sin());
        }
    }
    let end = out.len();
    let tail = RATE / 200;
    out.iter().enumerate().map(|(i, v)| (v * loudest * ((end - i) as f32 / tail as f32).min(1.0) * f32::from(i16::MAX)) as i16).collect()
}

/// The sound as a whole WAV file, this loud, up to 100.
pub fn wav(which: Sound, volume: u8) -> Vec<u8> {
    file(&samples(which, volume))
}

/// All of them, one after the other.
pub fn all(volume: u8) -> Vec<u8> {
    let mut every = Vec::new();
    for (at, which) in Sound::ALL.into_iter().enumerate() {
        every.resize(at * RATE * 38 / 100, 0);
        every.extend(samples(which, volume));
    }
    file(&every)
}

/// Nothing to hear, for this many milliseconds.
pub fn silence(milliseconds: usize) -> Vec<u8> {
    file(&vec![0; RATE * milliseconds / 1000])
}

fn file(samples: &[i16]) -> Vec<u8> {
    let long = (samples.len() * 2) as u32;
    let rate = RATE as u32;
    let mut file = Vec::with_capacity(44 + samples.len() * 2);
    file.extend(b"RIFF");
    file.extend((36 + long).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        file.extend(v.to_le_bytes());
    }
    file.extend(rate.to_le_bytes());
    file.extend((rate * 2).to_le_bytes());
    for v in [2u16, 16] {
        file.extend(v.to_le_bytes());
    }
    file.extend(b"data");
    file.extend(long.to_le_bytes());
    file.extend(samples.iter().flat_map(|v| v.to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(file: &[u8]) -> Vec<i32> {
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize + 8, file.len());
        file[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).into()).collect()
    }

    fn loudest(heard: &[i32]) -> i32 {
        heard.iter().map(|v| v.abs()).max().unwrap()
    }

    #[test]
    fn they_are_short_and_soft() {
        for which in Sound::ALL {
            let usual = heard(&wav(which, 60));
            assert!((1000..9000).contains(&loudest(&usual)), "{which:?}: {}", loudest(&usual));
            assert!(usual.len() < RATE * 38 / 100, "{which:?} would run into the next one");
            // It starts and ends at nothing, so it never clicks.
            assert!(usual[0].abs() < 50 && usual.last().unwrap().abs() < 50, "{which:?}");
            // Never so loud that it's cut off, and louder all the way up.
            let steps: Vec<i32> = [0, 20, 40, 60, 80, 100].map(|volume| loudest(&heard(&wav(which, volume)))).to_vec();
            assert!(steps[0] == 0 && steps[5] < 20_000 && steps.is_sorted_by(|a, b| a < b), "{which:?}: {steps:?}");
        }
    }

    #[test]
    fn all_of_them_are_heard_one_by_one() {
        let every = heard(&all(60));
        for (at, which) in Sound::ALL.into_iter().enumerate() {
            let one = heard(&wav(which, 60));
            let from = at * RATE * 38 / 100;
            assert_eq!(every[from..from + one.len()], one, "{which:?}");
        }
        assert_eq!(loudest(&heard(&silence(50))), 0);
    }
}
