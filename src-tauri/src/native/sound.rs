//! Tiny synthesized UI sounds (src/desktop/sounds.ts): worked out when they are played, no files and
//! no audio stream kept open.

use std::f64::consts::TAU;
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Open,
    Close,
    Drop,
    Merge,
    Delete,
    Page,
    EditOn,
    EditOff,
    Error,
}

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
    Square,
}

/// A note gliding from one pitch to another (times in seconds).
struct Tone {
    wave: Wave,
    from: f64,
    to: f64,
    at: f64,
    dur: f64,
    gain: f64,
    attack: f64,
}

/// Filtered noise; `high` = high-pass instead of band-pass.
struct Hiss {
    dur: f64,
    gain: f64,
    from: f64,
    to: f64,
    q: f64,
    high: bool,
}

const RATE: f64 = 44100.0;
/// Where the gain starts and ends: an exponential never reaches 0.
const SILENT: f64 = 0.0001;

/// WebAudio's gain envelope: an exponential rise, then an exponential fall.
fn envelope(t: f64, attack: f64, dur: f64, gain: f64) -> f64 {
    if t < attack {
        SILENT * (gain / SILENT).powf(t / attack)
    } else if t < dur {
        gain * (SILENT / gain).powf((t - attack) / (dur - attack))
    } else {
        0.0
    }
}

fn glide(from: f64, to: f64, part: f64) -> f64 {
    from * (to / from).powf(part.clamp(0.0, 1.0))
}

fn tone(out: &mut Vec<f64>, o: Tone) {
    let mut phase = 0.0;
    for (i, s) in span(out, o.at, o.dur) {
        let t = i as f64 / RATE;
        phase += glide(o.from, o.to, t / (o.dur * 0.7)) / RATE;
        let p = phase.fract();
        let v = match o.wave {
            Wave::Sine => (p * TAU).sin(),
            Wave::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
            Wave::Square => (if p < 0.5 { 1.0 } else { -1.0 }) * 0.8,
        };
        *s += v * envelope(t, o.attack, o.dur, o.gain);
    }
}

fn hiss(out: &mut Vec<f64>, o: Hiss) {
    let mut seed = 0x2545_f491u32;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for (i, s) in span(out, 0.0, o.dur) {
        let t = i as f64 / RATE;
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let x = seed as f64 / u32::MAX as f64 * 2.0 - 1.0;
        // WebAudio's biquad; a high-pass takes its Q in decibels
        let w = TAU * glide(o.from, o.to, t / o.dur) / RATE;
        let q = if o.high { 10f64.powf(o.q / 20.0) } else { o.q };
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        let (b0, b1, b2) = if o.high { ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0) } else { (alpha, 0.0, -alpha) };
        let y = (b0 * x + b1 * x1 + b2 * x2 + 2.0 * cos * y1 - (1.0 - alpha) * y2) / (1.0 + alpha);
        (x2, x1, y2, y1) = (x1, x, y1, y);
        *s += y * envelope(t, 0.012, o.dur, o.gain);
    }
}

/// The samples from `at` on for `dur` seconds, numbered from 0.
fn span(out: &mut Vec<f64>, at: f64, dur: f64) -> impl Iterator<Item = (usize, &mut f64)> {
    let (a, n) = ((at * RATE) as usize, (dur * RATE) as usize);
    if out.len() < a + n {
        out.resize(a + n, 0.0);
    }
    out[a..a + n].iter_mut().enumerate()
}

fn samples(sound: Sound) -> Vec<f64> {
    use Wave::*;
    let mut v = Vec::new();
    let o = &mut v;
    let sine = |from: f64, to: f64, at: f64, dur: f64, gain: f64| Tone { wave: Sine, from, to, at, dur, gain, attack: 0.008 };
    match sound {
        Sound::Open => {
            tone(o, sine(520.0, 880.0, 0.0, 0.16, 0.32));
            tone(o, Tone { wave: Triangle, ..sine(1040.0, 1560.0, 0.0, 0.1, 0.06) });
        }
        Sound::Close => tone(o, sine(760.0, 420.0, 0.0, 0.14, 0.26)),
        Sound::Drop => {
            tone(o, Tone { wave: Triangle, attack: 0.004, ..sine(310.0, 170.0, 0.0, 0.12, 0.32) });
            hiss(o, Hiss { dur: 0.04, gain: 0.05, from: 2400.0, to: 2400.0, q: 0.8, high: false });
        }
        Sound::Merge => {
            tone(o, sine(660.0, 660.0, 0.0, 0.14, 0.24));
            tone(o, sine(990.0, 990.0, 0.07, 0.2, 0.22));
        }
        Sound::Delete => {
            hiss(o, Hiss { dur: 0.24, gain: 0.22, from: 2600.0, to: 380.0, q: 0.9, high: false });
            tone(o, sine(240.0, 120.0, 0.0, 0.18, 0.12));
        }
        Sound::Page => {
            hiss(o, Hiss { dur: 0.05, gain: 0.08, from: 3200.0, to: 3200.0, q: 0.7, high: true });
            tone(o, Tone { attack: 0.003, ..sine(1250.0, 1100.0, 0.0, 0.05, 0.07) });
        }
        Sound::EditOn => {
            tone(o, sine(600.0, 600.0, 0.0, 0.09, 0.2));
            tone(o, sine(900.0, 900.0, 0.08, 0.12, 0.2));
        }
        Sound::EditOff => {
            tone(o, sine(900.0, 900.0, 0.0, 0.09, 0.2));
            tone(o, sine(600.0, 600.0, 0.08, 0.12, 0.2));
        }
        Sound::Error => {
            tone(o, Tone { wave: Square, attack: 0.004, ..sine(190.0, 190.0, 0.0, 0.07, 0.07) });
            tone(o, Tone { wave: Square, attack: 0.004, ..sine(160.0, 160.0, 0.1, 0.09, 0.07) });
        }
    }
    v
}

/// A mono 16-bit WAV file.
fn wav(samples: &[f64], volume: f64) -> Vec<u8> {
    let volume = volume.clamp(0.0, 1.0) * 0.9;
    let data = samples.len() as u32 * 2;
    let rate = RATE as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 1, 0]); // PCM, one channel
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&[2, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&(((s * volume).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// What Windows is playing right now reads from here.
static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Plays it at `volume` (0..1), ending the one before. Blocks for a moment: not for the UI thread.
pub fn play(sound: Sound, volume: f64) {
    if volume <= 0.0 {
        return;
    }
    let next = wav(&samples(sound), volume);
    let mut playing = PLAYING.lock().unwrap();
    unsafe {
        // SAFETY: the old sound is stopped before its bytes go; the new one's stay in the static, where
        // moving the Vec doesn't move them
        let _ = PlaySoundW(PCWSTR::null(), None, SND_NODEFAULT);
        *playing = next;
        let _ = PlaySoundW(PCWSTR(playing.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Sound; 9] =
        [Sound::Open, Sound::Close, Sound::Drop, Sound::Merge, Sound::Delete, Sound::Page, Sound::EditOn, Sound::EditOff, Sound::Error];

    #[test]
    fn every_sound_is_short_audible_and_not_cut_off() {
        for s in ALL {
            let v = samples(s);
            let peak = v.iter().fold(0f64, |m, x| m.max(x.abs()));
            assert!(v.len() as f64 / RATE < 0.35, "{s:?} is too long");
            assert!(peak > 0.03 && peak < 0.6, "{s:?} peaks at {peak}");
            assert!(v[v.len() - 1].abs() < 0.01, "{s:?} ends with a click");
            assert!(v.iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn the_wav_header_matches_its_data() {
        let w = wav(&samples(Sound::Open), 0.5);
        let n = u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize;
        assert_eq!((w.len(), &w[0..4], &w[8..16]), (44 + n, &b"RIFF"[..], &b"WAVEfmt "[..]));
        assert!(wav(&samples(Sound::Open), 0.0)[44..].iter().all(|b| *b == 0));
    }
}
