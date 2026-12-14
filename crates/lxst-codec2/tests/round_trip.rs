// Every mode carries a voiced, gliding, rising and falling signal through
// encode and decode: the decoded loudness follows the input's. Bit
// compatibility with the C codec2 (c2enc/c2dec) was checked by hand for 1200,
// 1300, 1400 and 2400 when they were exposed; see the crate README.
use lxst_codec2::{Codec, Mode};

fn codec(mode: Mode) -> Box<Codec> {
    let mut storage = Box::<Codec>::new_uninit();
    Codec::initialise(&mut storage, mode);
    // SAFETY: initialise completed in final storage above.
    unsafe { storage.assume_init() }
}

/// Two seconds of a 120-180 Hz buzz with harmonics, loud and quiet in turn.
fn speechlike() -> Vec<i16> {
    let mut phase = 0.0f32;
    (0..16_000)
        .map(|n| {
            let t = n as f32 / 8_000.0;
            let f0 = 150.0 + 30.0 * (t * 3.0).sin();
            phase += core::f32::consts::TAU * f0 / 8_000.0;
            let envelope = 0.5 + 0.5 * (t * core::f32::consts::TAU * 1.5).sin();
            let voice = (1..=12)
                .map(|h| (phase * h as f32).sin() / h as f32)
                .sum::<f32>();
            (voice * envelope * 6_000.0) as i16
        })
        .collect()
}

fn loudness(pcm: &[i16]) -> Vec<f32> {
    pcm.chunks_exact(160)
        .map(|c| (c.iter().map(|v| f32::from(*v).powi(2)).sum::<f32>() / 160.0).sqrt())
        .collect()
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len()) as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let cov: f32 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
    let va: f32 = a.iter().map(|x| (x - ma).powi(2)).sum();
    let vb: f32 = b.iter().map(|y| (y - mb).powi(2)).sum();
    cov / (va * vb).sqrt()
}

#[test]
fn every_mode_round_trips_speech_loudness() {
    let input = speechlike();
    for mode in Mode::ALL {
        let mut encoder = codec(mode);
        let mut decoder = codec(mode);
        let mut bits = [0u8; 8];
        let mut pcm = [0i16; 320];
        let mut output = Vec::with_capacity(input.len());
        let mut encoded = 0;
        for chunk in input.chunks_exact(mode.samples()) {
            encoder.encode(chunk, &mut bits[..mode.bytes()]).unwrap();
            encoded += mode.bytes();
            decoder
                .decode(&bits[..mode.bytes()], &mut pcm[..mode.samples()])
                .unwrap();
            output.extend_from_slice(&pcm[..mode.samples()]);
        }
        assert_eq!(output.len(), input.len(), "{mode:?}");
        // Two seconds at the mode's bit rate.
        let rate = match mode {
            Mode::Rate700C => 700,
            Mode::Rate1200 => 1200,
            Mode::Rate1300 => 1300,
            Mode::Rate1400 => 1400,
            Mode::Rate1600 => 1600,
            Mode::Rate2400 => 2400,
            Mode::Rate3200 => 3200,
        };
        // 700C and 1300 pad their native frames to whole bytes.
        assert!(encoded * 8 >= 2 * rate && encoded * 8 <= 2 * rate * 115 / 100);
        let r = correlation(&loudness(&input), &loudness(&output));
        // 0.87-0.90 for every mode but 1200 (0.59): its vector-quantised
        // LSPs fit real speech better than this buzz.
        assert!(r > 0.5, "{mode:?}: loudness correlation {r}");
    }
}
