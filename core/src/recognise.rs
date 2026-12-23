// names a song playing nearby: a fingerprint is made here out of ten seconds of sound, and only that goes to shazam (the phone's ShazamSignatureGenerator.kt and Shazam.kt)

use base64::Engine;
use serde_json::{json, Value};
use std::f64::consts::PI;
use std::time::Duration;

pub const RATE: u32 = 16_000;
const FFT: usize = 2048;
const BINS: usize = FFT / 2 + 1;
const RING: usize = 256;
const HOP: usize = 128;

struct Peak {
    pass: i32,
    loud: i32,
    bin: i32,
}

struct Ring(Vec<[f64; BINS]>, usize);

impl Ring {
    // back is how many before the next one written, and may run past the whole ring
    fn at(&mut self, offset: i64) -> &mut [f64; BINS] {
        let i = (self.1 as i64 + offset).rem_euclid(RING as i64) as usize;
        &mut self.0[i]
    }

    fn push(&mut self, row: [f64; BINS]) {
        self.0[self.1] = row;
        self.1 = (self.1 + 1) % RING;
    }
}

// the power in each band of frequencies, a plain radix two transform
fn power(samples: &mut [f64; FFT], turns: &[(f64, f64)]) -> [f64; BINS] {
    let mut im = [0.0; FFT];
    let mut j = 0;
    for i in 1..FFT {
        let mut bit = FFT >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            samples.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= FFT {
        let (half, skip) = (len / 2, FFT / len);
        for start in (0..FFT).step_by(len) {
            for k in 0..half {
                let (c, s) = turns[k * skip];
                let (u, v) = (start + k, start + k + half);
                let (r, i) = (samples[v] * c - im[v] * s, samples[v] * s + im[v] * c);
                (samples[v], im[v]) = (samples[u] - r, im[u] - i);
                (samples[u], im[u]) = (samples[u] + r, im[u] + i);
            }
        }
        len *= 2;
    }
    std::array::from_fn(|i| ((samples[i] * samples[i] + im[i] * im[i]) / f64::from(1 << 17)).max(1e-10))
}

// the peaks of sound, one channel at 16 thousand samples a second, sorted into shazam's four bands
fn peaks(pcm: &[i16]) -> ([Vec<Peak>; 4], usize) {
    let window: Vec<f64> = (0..FFT).map(|i| 0.5 * (1.0 - (2.0 * PI * (i + 1) as f64 / 2049.0).cos())).collect();
    let turns: Vec<(f64, f64)> = (0..FFT / 2).map(|k| -2.0 * PI * k as f64 / FFT as f64).map(|a| (a.cos(), a.sin())).collect();
    let mut found: [Vec<Peak>; 4] = Default::default();
    let mut heard = vec![0i16; FFT];
    let (mut outputs, mut spreads) = (Ring(vec![[0.0; BINS]; RING], 0), Ring(vec![[0.0; BINS]; RING], 0));
    let mut used = 0;
    for (pass, block) in pcm.chunks_exact(HOP).enumerate() {
        used += HOP;
        heard.drain(..HOP);
        heard.extend_from_slice(block);
        let mut windowed: [f64; FFT] = std::array::from_fn(|i| f64::from(heard[i]) * window[i]);
        let now = power(&mut windowed, &turns);
        outputs.push(now);
        // each peak is spread over its neighbours and back over a few passes, so only the tallest around stands out
        let mut spread = now;
        for i in 0..BINS - 2 {
            spread[i] = spread[i].max(spread[i + 1]).max(spread[i + 2]);
        }
        for i in 0..BINS {
            let mut most = spread[i];
            for back in [-1, -3, -6] {
                let old = &mut spreads.at(back)[i];
                most = most.max(*old);
                *old = most;
            }
        }
        spreads.push(spread);
        let written = pass as i32 + 1;
        if written < 47 {
            continue;
        }
        let then = *outputs.at(-46);
        let around = *spreads.at(-49);
        for bin in 10..BINS - 8 {
            let loud = then[bin];
            if loud < 1.0 / 64.0 || loud < around[bin] {
                continue;
            }
            let mut most = [-10i64, -7, -4, -3, 1, 2, 5, 8].iter().map(|o| around[(bin as i64 + o) as usize]).fold(0.0, f64::max);
            if loud <= most {
                continue;
            }
            for back in [-53, -45, 165, 172, 179, 186, 193, 200, 214, 221, 228, 235, 242, 249] {
                most = most.max(spreads.at(back)[bin - 1]);
            }
            if loud <= most {
                continue;
            }
            let log = |v: f64| v.max(1.0 / 64.0).ln() * 1477.3 + 6144.0;
            let (peak, before, after) = (log(loud), log(then[bin - 1]), log(then[bin + 1]));
            let exact = bin as f64 * 64.0 + (after - before) * 32.0 / (peak * 2.0 - before - after);
            let band = match exact * (f64::from(RATE) / 2.0 / 1024.0 / 64.0) {
                hz if hz < 250.0 => continue,
                hz if hz < 520.0 => 0,
                hz if hz < 1450.0 => 1,
                hz if hz < 3500.0 => 2,
                hz if hz <= 5500.0 => 3,
                _ => continue,
            };
            found[band].push(Peak { pass: written - 46, loud: peak as i32, bin: exact as i32 });
        }
    }
    (found, used)
}

fn signature(pcm: &[i16]) -> Vec<u8> {
    let (found, used) = peaks(pcm);
    let mut contents = Vec::new();
    for (band, peaks) in found.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
        let mut bytes = Vec::new();
        let mut last = 0;
        for peak in peaks {
            if peak.pass - last >= 255 {
                bytes.push(0xff);
                bytes.extend(peak.pass.to_le_bytes());
                last = peak.pass;
            }
            bytes.push((peak.pass - last) as u8);
            bytes.extend((peak.loud as u16).to_le_bytes());
            bytes.extend((peak.bin as u16).to_le_bytes());
            last = peak.pass;
        }
        contents.extend((0x6003_0040 + band as u32).to_le_bytes());
        contents.extend((bytes.len() as u32).to_le_bytes());
        contents.extend(&bytes);
        contents.resize(contents.len().next_multiple_of(4), 0);
    }
    let long = contents.len() as u32 + 8;
    let samples = (used as f64 + f64::from(RATE) * 0.24) as u32;
    let head = [0xcafe_2580, 0, long, 0x9411_9c00, 0, 0, 0, 3 << 27, 0, 0, samples, (15 << 19) + 0x40000, 0x4000_0000, long];
    let mut out: Vec<u8> = head.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    out.extend(contents);
    let mut sum = flate2::Crc::new();
    sum.update(&out[8..]);
    out[4..8].copy_from_slice(&sum.sum().to_le_bytes());
    out
}

// any microphone's sound as shazam wants it: one channel, 16 thousand samples a second
pub fn fit(samples: &[f32], channels: usize, rate: u32) -> Vec<i16> {
    let mono: Vec<f32> = samples.chunks_exact(channels.max(1)).map(|f| f.iter().sum::<f32>() / f.len() as f32).collect();
    let step = f64::from(rate) / f64::from(RATE);
    // averaging what falls between two samples keeps high notes from folding down into low ones
    (0..(mono.len() as f64 / step) as usize)
        .map(|i| {
            let (from, to) = ((i as f64 * step) as usize, (((i + 1) as f64 * step).ceil() as usize).min(mono.len()));
            let some = &mono[from..to.max(from + 1).min(mono.len())];
            (some.iter().sum::<f32>() / some.len().max(1) as f32 * 32767.0).clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
}

// none when shazam doesn't know it either
pub async fn name(http: &reqwest::Client, pcm: Vec<i16>) -> Result<Option<Heard>, String> {
    let long = pcm.len() as i64 * 1000 / i64::from(RATE);
    let made = tokio::task::spawn_blocking(move || signature(&pcm)).await.map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().timestamp();
    // it asks for a place too, which stays at zero: where someone is isn't needed to name a song
    let body = json!({
        "geolocation": { "altitude": 0, "latitude": 0, "longitude": 0 },
        "signature": { "samplems": long, "timestamp": now, "uri": format!("data:audio/vnd.shazam.sig;base64,{}", base64::engine::general_purpose::STANDARD.encode(made)) },
        "timestamp": now,
        "timezone": "Europe/London",
    });
    let url = format!("https://amp.shazam.com/discovery/v5/en/US/android/-/tag/{}/{}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3", uuid::Uuid::new_v4().to_string().to_uppercase(), uuid::Uuid::new_v4());
    let answer = http
        .post(url)
        .header("User-Agent", "Dalvik/2.1.0 (Linux; U; Android 6.0.1; SM-G920F Build/MMB29K)")
        .header("Content-Language", "en_US")
        .json(&body)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| "Couldn't reach Shazam. Check your connection and try again.")?;
    match answer.status().as_u16() {
        200..=299 => {}
        404 => return Ok(None),
        429 => return Err("Shazam is busy. Wait a minute and try again.".into()),
        _ => return Err("Shazam didn't answer. Try again in a bit.".into()),
    }
    Ok(read(&answer.json().await.map_err(|_| "Shazam sent something that couldn't be read.")?))
}

fn read(answer: &Value) -> Option<Heard> {
    let track = answer.get("track")?;
    let words = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    Some(Heard { title: words(track.get("title"))?, artist: words(track.get("subtitle")).unwrap_or_default(), cover: words(track.pointer("/images/coverarthq")).or_else(|| words(track.pointer("/images/coverart"))) })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ten seconds of moving chords, the same every time
    fn tune() -> Vec<i16> {
        (0..RATE as usize * 10)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                let step = (t * 4.0) as u32;
                let note = |n: u32| 261.63 * 2f64.powf(f64::from([0, 4, 7, 12, 9, 5, 2, 11][((step * 3 + n * 5) % 8) as usize] + n * 7) / 12.0);
                let fall = (-(t * 4.0).fract() * 3.0).exp();
                ((0..4).map(|n| (2.0 * PI * note(n) * t).sin()).sum::<f64>() * fall * 6000.0) as i16
            })
            .collect()
    }

    #[test]
    fn the_fingerprint_is_whole() {
        let made = signature(&tune());
        let word = |at: usize| u32::from_le_bytes(made[at..at + 4].try_into().unwrap());
        assert_eq!((word(0), word(8) as usize, word(52) as usize), (0xcafe_2580, made.len() - 48, made.len() - 48));
        let mut sum = flate2::Crc::new();
        sum.update(&made[8..]);
        assert_eq!(word(4), sum.sum());
        assert!(peaks(&tune()).0.iter().map(Vec::len).sum::<usize>() > 40);
        if let Ok(place) = std::env::var("HUMMOTH_FINGERPRINT") {
            std::fs::write(format!("{place}.pcm"), tune().iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            std::fs::write(format!("{place}.sig"), made).unwrap();
        }
    }

    #[test]
    fn any_microphone_fits_and_answers_read() {
        let stereo: Vec<f32> = (0..48_000).flat_map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5; 2]).collect();
        let fitted = fit(&stereo, 2, 48_000);
        assert_eq!(fitted.len(), 16_000);
        assert!((14_000..17_000).contains(&fitted.iter().copied().max().unwrap()));
        let answer = json!({ "track": { "title": "One", "subtitle": "A", "images": { "coverart": "https://c" } } });
        assert_eq!(read(&answer), Some(Heard { title: "One".into(), artist: "A".into(), cover: Some("https://c".into()) }));
        assert_eq!(read(&json!({ "matches": [] })), None);
    }
}
