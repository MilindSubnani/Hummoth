// a few seconds of the microphone, for naming a song that's playing nearby

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// waits while it listens, so it's for a thread of its own; gives back the sound, its channels and its rate
pub fn listen(length: Duration) -> Result<(Vec<f32>, usize, u32), String> {
    let none = "There's no microphone, or this app isn't allowed to use it. Check your privacy settings.";
    let device = cpal::default_host().default_input_device().ok_or(none)?;
    let config = device.default_input_config().map_err(|_| none)?;
    let (rate, channels) = (config.sample_rate(), config.channels() as usize);
    let heard = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * channels * length.as_secs() as usize)));
    macro_rules! open {
        ($kind:ty, $fit:expr) => {{
            let heard = heard.clone();
            let take = move |data: &[$kind], _: &cpal::InputCallbackInfo| {
                if let Ok(mut heard) = heard.lock() {
                    heard.extend(data.iter().map($fit));
                }
            };
            device.build_input_stream::<$kind, _, _>(config.config(), take, |_| {}, None)
        }};
    }
    // windows and phones hand sound over as floats, and a few other systems only as whole numbers
    let stream = match config.sample_format() {
        cpal::SampleFormat::I16 => open!(i16, |s| f32::from(*s) / 32768.0),
        cpal::SampleFormat::I32 => open!(i32, |s| *s as f32 / 2_147_483_648.0),
        _ => open!(f32, |s| *s),
    };
    let stream = stream.map_err(|_| none)?;
    stream.play().map_err(|_| none)?;
    std::thread::sleep(length);
    drop(stream);
    let heard = std::mem::take(&mut *heard.lock().map_err(|_| none)?);
    // a system that says no to an app often still opens the microphone and sends nothing but silence
    if heard.iter().all(|s| s.abs() < 1e-5) {
        return Err(none.into());
    }
    Ok((heard, channels, rate))
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "needs a microphone with something playing"]
    fn it_hears() {
        let (heard, channels, rate) = super::listen(std::time::Duration::from_secs(2)).unwrap();
        println!("{} samples, {channels} channels at {rate}, loudest {:.2}", heard.len(), heard.iter().fold(0.0f32, |m, s| m.max(s.abs())));
        assert!(heard.len() > rate as usize * channels);
    }
}
