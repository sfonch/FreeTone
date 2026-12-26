use crossbeam_queue::ArrayQueue;
use nice_plug::prelude::*;
use nice_plug_egui::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
};
mod export;
mod import;
mod roll;
mod timeline;
use timeline::Take;

// Project seconds, end, measured MIDI pitch, target, sampled contour.
type Note = (f64, f64, f32, f32, Vec<f32>);
#[derive(Params, Default)]
struct State {
    #[persist = "take"]
    take: Mutex<Take>,
    #[persist = "notes"]
    notes: Mutex<Vec<Note>>,
    #[persist = "center"]
    center: AtomicU32,
    #[persist = "flatten"]
    flatten: AtomicU32,
    #[persist = "transition"]
    transition: AtomicU32,
}
struct Shared {
    host_position: AtomicU64,
    state: Arc<State>,
    capture: AtomicBool,
    bypass: AtomicBool,
    time: AtomicU64,
    samples: ArrayQueue<(f64, f32)>,
    pcm: ArrayQueue<(f64, f32, [f32; 2])>,
    preview: AtomicBool,
    cursor: AtomicU64,
    overflow: AtomicBool,
}
impl Default for Shared {
    fn default() -> Self {
        Self {
            state: Default::default(),
            host_position: 0.into(),
            capture: false.into(),
            bypass: false.into(),
            time: f64::NAN.to_bits().into(),
            samples: ArrayQueue::new(131072),
            pcm: ArrayQueue::new(262144),
            preview: false.into(),
            cursor: 0.into(),
            overflow: false.into(),
        }
    }
}
#[derive(Default)]
struct FreeTone {
    shared: Arc<Shared>,
    rate: f32,
    delay: usize,
    ring: Vec<[f32; 2]>,
    write: usize,
    phase: f32,
    source_phase: f32,
    offsets: [f32; 2],
    fundamental: [[f32; 2]; 2],
    next_fundamental: [[f32; 2]; 2],
    wet: f32,
    period: f32,
    sum: f32,
    count: usize,
    shift: f32,
}
impl Plugin for FreeTone {
    const NAME: &'static str = "FreeTone";
    const VENDOR: &'static str = "FreeTone";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];
    type Editor = EguiEditor<roll::Roll>;
    type SysExMessage = ();
    type BackgroundTask = ();
    fn params(&self) -> Arc<dyn Params> {
        self.shared.state.clone()
    }
    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Self::Editor> {
        create_egui_editor(
            EguiEditorState::from_size(nice_plug::editor::dpi::LogicalSize::new(960., 550.), 1.),
            RepaintNotifier::new(),
            EguiNiceSettings {
                resize_hint: ResizeHint::resizable()
                    .with_min_logical_size(nice_plug::editor::dpi::LogicalSize::new(840., 420.)),
                ..Default::default()
            },
            roll::Roll::new(self.shared.clone()),
        )
    }
    fn activate(
        &mut self,
        _: &AudioIOLayout,
        b: &BufferConfig,
        c: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.rate = b.sample_rate;
        self.delay = (self.rate * 0.018).ceil() as usize;
        self.ring = vec![[0.; 2]; 4 * self.delay];
        c.set_latency_samples(self.delay as u32);
        self.reset();
        true
    }
    fn reset(&mut self) {
        self.ring.fill([0.; 2]);
        self.write = 0;
        self.phase = 0.;
        self.source_phase = 0.;
        self.offsets = [0.; 2];
        self.fundamental = [[0.; 2]; 2];
        self.next_fundamental = [[0.; 2]; 2];
        self.wet = 0.;
        self.period = self.rate / 220.;
        self.count = 0;
        self.sum = 0.;
        self.shift = 0.;
    }
    fn process(
        &mut self,
        b: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        c: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let transport = c.transport();
        let start = transport.pos_seconds();
        if let Some(t) = start.filter(|t| t.is_finite()) {
            self.shared.host_position.store(t.to_bits(), Relaxed);
        }
        let running = transport.playing && start.is_some();
        let shared = self.shared.clone();
        let take = shared.state.take.try_lock().ok();
        if running {
            shared.preview.store(false, Relaxed);
        }
        let preview = !running
            && shared.preview.load(Relaxed)
            && take.as_ref().is_some_and(|a| !a.audio.is_empty());
        let cursor = shared.cursor.load(Relaxed);
        let t = if preview {
            f64::from_bits(cursor)
        } else {
            start.unwrap_or_default()
        };
        self.shared.time.store(
            if running || preview {
                t.to_bits()
            } else {
                f64::NAN.to_bits()
            },
            Relaxed,
        );
        let rec = running && self.shared.capture.load(Relaxed);
        let bypass = shared.bypass.load(Relaxed);
        let enabled = (running || preview) && !rec && !bypass;
        let frames = b.samples();
        let notes = shared.state.notes.try_lock().ok();
        let controls = Controls::read(&shared.state);
        let step = (self.rate / 8000.).round().max(1.) as usize;

        for (i, mut frame) in b.iter_samples().enumerate() {
            let now = t + i as f64 / self.rate as f64;
            let left = *frame.get_mut(0).unwrap();
            let input = [left, frame.get_mut(1).map_or(left, |v| *v)];
            if rec {
                if shared.pcm.push((now, self.rate, input)).is_err() {
                    shared.overflow.store(true, Relaxed);
                    shared.capture.store(false, Relaxed);
                }
                self.sum += input[0];
                self.count += 1;
                if self.count >= step {
                    let _ = self
                        .shared
                        .samples
                        .push((now, self.sum / self.count as f32));
                    self.count = 0;
                    self.sum = 0.;
                }
            } else {
                self.sum = 0.;
                self.count = 0;
            }
            self.ring[self.write] = if preview {
                take.as_ref()
                    .and_then(|v| v.sample(now))
                    .unwrap_or_default()
            } else if enabled {
                take.as_ref()
                    .filter(|v| v.edited)
                    .and_then(|v| v.sample(now))
                    .unwrap_or(input)
            } else {
                input
            };
            let at = now - self.delay as f64 / self.rate as f64;
            if let Some(list) = notes.as_ref() {
                self.update_pitch(list, at, &controls, enabled);
            }
            let out = self.render(enabled);
            for (dst, src) in frame.iter_mut().zip(out) {
                *dst = src;
            }
            self.write = (self.write + 1) % self.ring.len();
        }
        if preview {
            let next = t + frames as f64 / self.rate as f64;
            if let Some(a) = take.as_ref() {
                let stop = next >= a.end();
                if shared
                    .cursor
                    .compare_exchange(
                        cursor,
                        if stop { a.start } else { next }.to_bits(),
                        Relaxed,
                        Relaxed,
                    )
                    .is_ok()
                    && stop
                {
                    shared.preview.store(false, Relaxed);
                }
            }
        }
        ProcessStatus::Normal
    }
}
impl Vst3Plugin for FreeTone {
    const VST3_CLASS_ID: [u8; 16] = *b"FreeToneVocal001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::PitchShift];
}
nice_export_vst3!(FreeTone);
impl FreeTone {
    fn update_pitch(&mut self, list: &[Note], at: f64, controls: &Controls, enabled: bool) {
        let n = list.partition_point(|n| n.1 <= at);
        self.shift = 0.;
        if enabled && let Some(note) = list.get(n).filter(|n| n.0 <= at) {
            let (pitch, shift) = controls.correction(note, at);
            self.shift = shift;
            let period = self.rate / (440. * 2f32.powf((pitch - 69.) / 12.));
            self.period += (period.clamp(2., self.delay as f32 - 2.) - self.period) * 0.02;
        }
    }
    fn render(&mut self, enabled: bool) -> [f32; 2] {
        let len = self.ring.len();
        let target = if enabled && self.shift != 0. { 1. } else { 0. };
        self.wet += (target - self.wet).clamp(-300. / self.rate, 300. / self.rate);
        let base = self.write + len - self.delay;
        let mut out = self.ring[base % len];
        if self.wet > 0. {
            // Pitch-synchronous overlap-add. Each grain reads the original waveform
            // at unity speed. Re-align the silent grain at each synthesis pulse.
            use std::f32::consts::TAU;
            self.source_phase += 1. / self.period;
            if self.source_phase >= 1. {
                self.source_phase -= 1.;
                self.fundamental = self.next_fundamental;
                self.next_fundamental = [[0.; 2]; 2];
                // Project the delayed voice onto its first harmonic over one cycle.
                // Use the same time reference for both channels and both grains.
                let count = self.period.ceil() as usize;
                for i in 0..count {
                    let f = i as f32 / count as f32 - 0.5;
                    let pos = f * self.period;
                    let j = (base as isize + pos.floor() as isize) as usize;
                    let (s, c) = (TAU * (self.source_phase + f)).sin_cos();
                    for ch in 0..2 {
                        let a = self.ring[j % len][ch];
                        let v = (a + (self.ring[(j + 1) % len][ch] - a) * (pos - pos.floor())) * 2.
                            / count as f32;
                        self.next_fundamental[ch][0] += v * c;
                        self.next_fundamental[ch][1] += v * s;
                    }
                }
            }
            let ratio = 2f32.powf(self.shift / 12.);
            self.phase += ratio / self.period;
            if self.phase >= 1. {
                self.phase = self.phase.fract();
                self.offsets[0] = self.offsets[1];
                let error = self.phase - self.source_phase;
                self.offsets[1] = (error - error.round()) * self.period;
            }
            let blend = 0.5 - 0.5 * (std::f32::consts::PI * self.phase).cos();
            // Correct only the fundamental for large intervals. The spectral
            // envelope stays in the original, unity-speed grains.
            let strength = ((self.shift.abs() - 5.) / 5.).clamp(0., 1.);
            let mut correction = [0.; 2];
            if strength > 0. {
                let (s, c) = (TAU * self.phase).sin_cos();
                let [(s0, c0), (s1, c1)] = self
                    .offsets
                    .map(|offset| (TAU * (self.source_phase + offset / self.period)).sin_cos());
                correction = [
                    strength * (c - c0 - blend * (c1 - c0)),
                    strength * (s - s0 - blend * (s1 - s0)),
                ];
            }
            for (ch, v) in out.iter_mut().enumerate() {
                let read = |offset: f32| {
                    let j = offset.floor() as isize;
                    let index = (base as isize + j) as usize;
                    let a = self.ring[index % len][ch];
                    a + (self.ring[(index + 1) % len][ch] - a) * (offset - j as f32)
                };
                let a = read(self.offsets[0]);
                let natural = a + blend * (read(self.offsets[1]) - a);
                let mut shifted = natural;
                for (k, weight) in correction.iter().enumerate() {
                    let a = self.fundamental[ch][k];
                    shifted +=
                        weight * (a + self.source_phase * (self.next_fundamental[ch][k] - a));
                }
                *v += self.wet * (shifted - *v);
            }
        } else {
            self.phase = 0.;
            self.source_phase = 0.;
            self.offsets = [0.; 2];
            self.fundamental = [[0.; 2]; 2];
            self.next_fundamental = [[0.; 2]; 2];
        }
        out
    }
}

struct Controls {
    center: f32,
    flatten: f32,
    transition: f32,
}
impl Controls {
    fn read(s: &State) -> Self {
        Self {
            center: s.center.load(Relaxed).min(100) as f32 / 100.,
            flatten: s.flatten.load(Relaxed).min(100) as f32 / 100.,
            transition: s.transition.load(Relaxed).min(150) as f32 / 1000.,
        }
    }
    fn target(&self, n: &Note) -> f32 {
        if n.3 == n.2 {
            n.2 + (n.2.round() - n.2) * self.center
        } else {
            n.3
        }
    }
    fn correction(&self, n: &Note, t: f64) -> (f32, f32) {
        let pos = ((t - n.0) / (n.1 - n.0) * n.4.len() as f64) as f32;
        let i = pos as usize;
        let a = n.4.get(i).copied().unwrap_or(n.2);
        let pitch = a + (n.4.get(i + 1).copied().unwrap_or(a) - a) * pos.fract();
        let edge = (t - n.0).min(n.1 - t) as f32;
        let ramp = if self.transition > 0. {
            (edge / self.transition.min((n.1 - n.0) as f32 * 0.45)).clamp(0., 1.)
        } else {
            1.
        };
        let amount = self.target(n) - n.2 + (n.2 - pitch) * self.flatten;
        (pitch, amount * ramp * ramp * (3. - 2. * ramp))
    }
}

#[test]
fn wide_shift_keeps_upper_partial_in_place() {
    let mut f = FreeTone {
        rate: 48000.,
        delay: 864,
        ring: vec![[0.; 2]; 3456],
        period: 240.,
        shift: -12.,
        ..Default::default()
    };
    let mut bins = [[0f32; 2]; 3];
    for i in 0..52800 {
        let t = i as f32 * std::f32::consts::TAU / 48000.;
        f.ring[f.write] = [(200. * t).sin() * 0.4 + (1000. * t).sin() * 0.2; 2];
        let sample = f.render(true)[0];
        f.write = (f.write + 1) % 3456;
        if i >= 4800 {
            for (bin, hz) in bins.iter_mut().zip([100., 500., 1000.]) {
                let (s, c) = (hz * t).sin_cos();
                bin[0] += s * sample;
                bin[1] += c * sample;
            }
        }
    }
    let levels = bins.map(|[a, b]| a.hypot(b) / 24000.);
    assert!(
        levels[0] > 0.35 && levels[1] < 0.02 && levels[2] > 0.17,
        "{levels:?}"
    );
}
mod browser;
mod theme;
