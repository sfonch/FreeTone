use super::*;
use std::{
    fs,
    io::{self, BufWriter},
    path::Path,
    thread::JoinHandle,
};

#[derive(Default)]
pub struct Export {
    pub picker: crate::browser::Browser,
    pub job: Option<JoinHandle<Result<(), String>>>,
    pub message: Option<String>,
    pub error: Option<String>,
}
impl Drop for Export {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }
}
impl Export {
    pub fn busy(&self) -> bool {
        self.picker.active() || self.job.is_some()
    }
    pub fn poll(&mut self, state: &State) {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            match self.job.take().unwrap().join() {
                Ok(Ok(())) => self.message = Some("WAV exported".into()),
                Ok(Err(e)) => self.error = Some(e),
                Err(_) => self.error = Some("Export interrupted".into()),
            }
        }
        if !self.picker.active() {
            return;
        }
        match self.picker.poll() {
            Ok(Some(path)) => {
                let take = state.take.lock().unwrap().clone();
                let notes = state.notes.lock().unwrap().clone();
                let controls = Controls::read(state);
                match std::thread::Builder::new()
                    .name("FreeTone WAV".into())
                    .spawn(move || {
                        write_wav(&path, &take, &notes, &controls).map_err(|e| e.to_string())
                    }) {
                    Ok(job) => self.job = Some(job),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            Ok(None) => (),
            Err(e) => self.error = Some(e),
        }
    }
}

fn write_wav(
    path: &Path,
    take: &Take,
    notes: &[Note],
    controls: &Controls,
) -> Result<(), Box<dyn std::error::Error>> {
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("wav"))
    {
        return Err("Select a .wav file".into());
    }
    let frames = take.audio.len();
    if frames == 0
        || frames > (u32::MAX as usize - 128) / 8
        || !(6000.0..=768000.0).contains(&take.rate)
    {
        return Err("Empty take, invalid sample rate or WAV larger than 4 GB".into());
    }
    let temp = path.with_file_name(format!(
        ".freetone-{}-{:?}.tmp",
        std::process::id(),
        std::thread::current().id()
    ));
    let file = fs::File::create_new(&temp)?;
    let result = (move || -> Result<(), Box<dyn std::error::Error>> {
        let rate = take.rate as f32;
        let delay = (rate * 0.018).ceil() as usize;
        let mut engine = FreeTone {
            rate,
            delay,
            ring: vec![[0.; 2]; 4 * delay],
            ..Default::default()
        };
        engine.reset();
        let mut writer = hound::WavWriter::new(
            BufWriter::new(&file),
            hound::WavSpec {
                channels: 2,
                sample_rate: rate as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )?;
        for i in 0..frames + delay {
            engine.ring[engine.write] = take.audio.get(i).copied().unwrap_or_default();
            if i >= delay {
                engine.update_pitch(notes, take.at(i - delay), controls, true);
                for sample in engine.render(true) {
                    if !sample.is_finite() {
                        return Err(io::Error::other("Non-finite sample").into());
                    }
                    writer.write_sample(sample)?;
                }
            }
            engine.write = (engine.write + 1) % engine.ring.len();
        }
        writer.finalize()?;
        file.sync_all()?;
        Ok(())
    })();
    let result = result.and_then(|_| Ok(fs::rename(&temp, path)?));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[test]
fn wav_round_trip() {
    let path = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("render-{}.wav", std::process::id()));
    let mut take = Take {
        start: 7.,
        rate: 48000.,
        audio: Arc::new(
            (0..48000)
                .map(|i| {
                    [
                        (std::f32::consts::TAU * 220. * i as f32 / 48000.).sin(),
                        i as f32 / 48000.,
                    ]
                })
                .collect(),
        ),
        original: 48000,
        cuts: vec![0, 48000],
        ..Default::default()
    };
    let controls = Controls {
        center: 0.,
        flatten: 0.,
        transition: 0.,
    };
    write_wav(&path, &take, &[], &controls).unwrap();
    let mut reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().sample_rate, 48000);
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.duration(), 48000);
    assert!(
        reader
            .samples::<f32>()
            .map(Result::unwrap)
            .eq(take.audio.iter().flatten().copied())
    );
    drop(reader);
    let mut notes = vec![(7., 8., 57., 69., vec![57.; 100])];
    take.resize(0, 60000, &mut notes);
    write_wav(&path, &take, &notes, &controls).unwrap();
    let mut reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.duration(), 60000);
    let samples: Vec<_> = reader
        .samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    let crossings = samples[4800..52800]
        .windows(2)
        .filter(|w| w[0] < 0. && w[1] >= 0.)
        .count();
    assert!((crossings as isize - 440).abs() <= 2, "{crossings}");
    drop(reader);
    fs::remove_file(path).unwrap();
}
