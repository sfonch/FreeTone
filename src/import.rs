use super::*;
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

type ResultTake = Result<(Take, Vec<Note>), String>;
#[derive(Default)]
pub struct Import {
    pub browser: crate::browser::Browser,
    pub file: Option<PathBuf>,
    pub start: f64,
    pub error: Option<String>,
    pub progress: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
    pub job: Option<JoinHandle<ResultTake>>,
}
impl Drop for Import {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }
}
impl Import {
    pub fn begin(&mut self, path: PathBuf) {
        let start = self.start;
        let progress = self.progress.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Relaxed);
        progress.store(0, Relaxed);
        match std::thread::Builder::new()
            .name("FreeTone import".into())
            .spawn(move || load(&path, start, &progress, &cancel))
        {
            Ok(job) => self.job = Some(job),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}
fn load(path: &Path, start: f64, progress: &AtomicU32, cancel: &AtomicBool) -> ResultTake {
    let raw_aac = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("aac"));
    let source: Box<dyn symphonia::core::io::MediaSource> = if raw_aac {
        let mut bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        // The ADTS reader only recognizes MPEG-4 sync. Normalize the MPEG-2
        // variant of AAC-LC on frame boundaries in memory, leaving payloads intact.
        let total = bytes.len();
        let mut pos = 0;
        while pos + 7 <= bytes.len() && bytes[pos] == 0xff && matches!(bytes[pos + 1], 0xf1 | 0xf9)
        {
            let h = &mut bytes[pos..pos + 7];
            let len = ((h[3] as usize & 3) << 11) | ((h[4] as usize) << 3) | (h[5] >> 5) as usize;
            if len < 7 || pos + len > total {
                return Err("Incomplete AAC frame".into());
            }
            if h[1] == 0xf9 && h[2] >> 6 == 1 {
                h[1] = 0xf1;
            }
            pos += len;
        }
        Box::new(std::io::Cursor::new(bytes))
    } else {
        Box::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
    };
    let stream = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|v| v.to_str()) {
        hint.with_extension(ext);
    }
    use symphonia::core::formats::FormatReader;
    let mut format: Box<dyn FormatReader> = if raw_aac {
        Box::new(
            symphonia::default::formats::AdtsReader::try_new(stream, &FormatOptions::default())
                .map_err(|e| e.to_string())?,
        )
    } else {
        symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?
            .format
    };
    let (id, frames, mut decoder) = format
        .tracks()
        .iter()
        .find_map(|t| {
            symphonia::default::get_codecs()
                .make(&t.codec_params, &DecoderOptions::default())
                .ok()
                .map(|d| (t.id, t.codec_params.n_frames, d))
        })
        .ok_or("Unsupported audio codec")?;
    let mut audio = Vec::new();
    let mut rate = 0u32;
    loop {
        if cancel.load(Relaxed) {
            return Err("Cancelled".into());
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id() != id {
            continue;
        }
        let data = decoder.decode(&packet).map_err(|e| e.to_string())?;
        let spec = *data.spec();
        let channels = spec.channels.count();
        if !(1..=2).contains(&channels) {
            return Err("Choose a mono or stereo recording".into());
        }
        if rate != 0 && rate != spec.rate {
            return Err("Sample rate changed inside file".into());
        }
        rate = spec.rate;
        if rate < 6000 {
            return Err("Sample rate below 6 kHz".into());
        }
        let mut buf = SampleBuffer::<f32>::new(data.capacity() as u64, spec);
        buf.copy_interleaved_ref(data);
        let samples = buf.samples();
        audio
            .try_reserve(samples.len() / channels)
            .map_err(|e| e.to_string())?;
        for v in samples.chunks_exact(channels) {
            if !v.iter().all(|x| x.is_finite()) {
                return Err("Invalid audio data".into());
            }
            audio.push([v[0], v[channels - 1]]);
        }
        if let Some(total) = frames {
            progress.store(
                (audio.len() as u64 * 50 / total.max(1)).min(50) as u32,
                Relaxed,
            );
        }
    }
    if audio.is_empty() {
        return Err("Empty recording".into());
    }
    let take = Take {
        start,
        rate: rate as f64,
        original: audio.len(),
        cuts: vec![0, audio.len()],
        audio: Arc::new(audio),
        edited: true,
        ..Default::default()
    };
    let notes = roll::analyze_file(&take, progress, cancel)?;
    Ok((take, notes))
}

#[test]
#[ignore = "requires target/check.* fixtures generated by test-import.ps1"]
fn import_formats() {
    let progress = AtomicU32::new(0);
    let cancel = AtomicBool::new(false);
    for ext in ["wav", "mp3", "flac", "ogg", "m4a", "aac", "aiff", "caf"] {
        let path = PathBuf::from(format!("target/check.{ext}"));
        assert!(path.exists(), "Missing fixture {ext}");
        let (take, notes) =
            load(&path, 3.5, &progress, &cancel).unwrap_or_else(|e| panic!("{ext}: {e}"));
        eprintln!("{ext}: {} frames", take.audio.len());
        assert!(notes.is_empty());
        assert!((take.end() - 4.5).abs() < 0.1);
        assert_eq!(take.rate, 48000.);
        assert_eq!(take.start, 3.5);
        assert!(take.edited);
        assert_eq!(take.cuts, [0, take.audio.len()]);
        assert!(take.audio.iter().all(|a| a[0] == a[1]));
    }
}
#[test]
fn import_analysis() {
    let take = Take {
        audio: Arc::new(
            (0..60 * 48000)
                .map(|i| [(std::f64::consts::TAU * 220. * i as f64 / 48000.).sin() as f32; 2])
                .collect(),
        ),
        rate: 48000.,
        start: 1.5,
        ..Default::default()
    };
    let progress = AtomicU32::new(0);
    let cancel = AtomicBool::new(false);
    let start = std::time::Instant::now();
    let notes = roll::analyze_file(&take, &progress, &cancel).unwrap();
    eprintln!("60 seconds analysis: {:?}", start.elapsed());
    assert_eq!(notes.len(), 1);
    assert!((notes[0].2 - 57.).abs() < 0.1);
    assert!((notes[0].0 - 1.5).abs() < 0.03);
    assert!((notes[0].1 - 61.5).abs() < 0.05);
    cancel.store(true, Relaxed);
    assert!(roll::analyze_file(&take, &progress, &cancel).is_err());
}
