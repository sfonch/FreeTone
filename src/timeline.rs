use super::*;
use serde::{Deserialize, Serialize};
pub type Frame = [f32; 2];
#[derive(Clone, Copy, PartialEq)]
pub enum Gesture {
    Pending,
    Pitch,
    Move,
    Left,
    Right,
    ResetLeft,
    ResetRight,
}

// Source and destination sample positions. Only the intervals between the
// outer anchors change. A repeated source anchor inserts silence.
pub struct Warp {
    anchors: Vec<(usize, usize)>,
    pub start: f64,
    pub end: f64,
}
impl Warp {
    fn map(&self, x: usize) -> usize {
        for w in self.anchors.windows(2) {
            let [(a, b), (c, d)] = [w[0], w[1]];
            if x >= a && x <= c && c > a {
                return b + ((x - a) as f64 * (d - b) as f64 / (c - a) as f64).round() as usize;
            }
        }
        x
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Take {
    pub start: f64,
    pub rate: f64,
    pub original: usize,
    pub audio: Arc<Vec<Frame>>,
    pub cuts: Vec<usize>,
    pub edited: bool,
    // Captured samples for notes whose duration has changed. Old projects
    // start with no history and establish it on the first timing edit.
    #[serde(default)]
    pub originals: Vec<Option<Arc<Vec<Frame>>>>,
}
impl Take {
    fn remember(&mut self, notes: &[Note], i: usize) {
        self.originals.resize(notes.len(), None);
        if self.originals[i].is_none() {
            let a = self.index(notes[i].0);
            let b = self.index(notes[i].1);
            if b > a {
                self.originals[i] = Some(Arc::new(self.audio[a..b].to_vec()));
            }
        }
    }
    pub fn plan(&self, notes: &[Note], i: usize, mode: Gesture, delta: f64) -> Option<Warp> {
        let n = notes.get(i)?;
        let a = self.index(n.0);
        let b = self.index(n.1);
        if b <= a || self.rate <= 0. {
            return None;
        }
        let min = (self.rate * 0.025).ceil() as usize;
        let keep = min.min(b - a);
        let prev = i.checked_sub(1).map(|j| &notes[j]);
        let next = notes.get(i + 1);
        let l = prev.map_or(0, |n| self.index(n.0)).min(a);
        let r = next.map_or(self.audio.len(), |n| self.index(n.1)).max(b);
        let p = prev.map_or(0, |n| self.index(n.1)).clamp(l, a);
        let q = next.map_or(r, |n| self.index(n.0)).clamp(b, r);
        let lower = l + min.min(p - l);
        let upper = if next.is_some() {
            r - min.min(r - q)
        } else {
            r.saturating_add((self.rate * 30.) as usize)
        };
        let shift = (delta * self.rate).round() as isize;
        let (u, v) = match mode {
            Gesture::Move => {
                let u = a.saturating_add_signed(shift).clamp(lower, upper - (b - a));
                (u, u + (b - a))
            }
            Gesture::Left => (a.saturating_add_signed(shift).clamp(lower, b - keep), b),
            Gesture::Right => (a, b.saturating_add_signed(shift).clamp(a + keep, upper)),
            Gesture::ResetLeft | Gesture::ResetRight => {
                let len = self.originals.get(i)?.as_ref()?.len();
                if len == 0 || len > upper - lower {
                    return None;
                }
                let start = if mode == Gesture::ResetLeft {
                    b.saturating_sub(len)
                } else {
                    a
                };
                let u = start.clamp(lower, upper - len);
                (u, u + len)
            }
            _ => return None,
        };
        if (a, b) == (u, v) {
            return None;
        }
        let mut anchors = vec![(l, l)];
        if prev.is_some() && p < a {
            let gap = a - p;
            let end = if gap < min {
                u.saturating_sub(gap).max(lower)
            } else {
                p.min(u)
            };
            anchors.push((p, end));
        }
        anchors.extend([(a, u), (b, v)]);
        if next.is_some() && b < q {
            let gap = q - b;
            let start = if gap < min {
                (v + gap).min(upper)
            } else {
                q.max(v)
            };
            anchors.push((q, start));
        }
        anchors.push((
            r,
            if next.is_some() {
                r
            } else {
                r + v.saturating_sub(b)
                    - if matches!(mode, Gesture::ResetRight | Gesture::ResetLeft) {
                        b.saturating_sub(v).min(r.saturating_sub(self.original))
                    } else {
                        0
                    }
            },
        ));
        Some(Warp {
            anchors,
            start: self.at(u),
            end: self.at(v),
        })
    }
    pub fn apply_warp(&mut self, notes: &mut [Note], i: usize, warp: &Warp) {
        let l = warp.anchors[0].0;
        let (r, end) = *warp.anchors.last().unwrap();
        for j in i.saturating_sub(1)..=(i + 1).min(notes.len() - 1) {
            let a = self.index(notes[j].0);
            let b = self.index(notes[j].1);
            if warp
                .anchors
                .windows(2)
                .any(|w| w[0].0 == a && w[1].0 == b && w[1].1 - w[0].1 != b - a)
            {
                self.remember(notes, j);
            }
        }
        let mut out = Vec::with_capacity(self.audio.len() + end - r);
        out.extend_from_slice(&self.audio[..l]);
        for w in warp.anchors.windows(2) {
            let (a, u) = w[0];
            let (b, v) = w[1];
            let len = v - u;
            if len == 0 {
                continue;
            }
            if a == b {
                out.resize(out.len() + len, [0.; 2]);
            } else if len == b - a {
                out.extend_from_slice(&self.audio[a..b]);
            } else if let Some(src) = (i.saturating_sub(1)..=(i + 1).min(notes.len() - 1))
                .find(|&j| self.index(notes[j].0) == a && self.index(notes[j].1) == b)
                .and_then(|j| self.originals.get(j)?.as_ref())
            {
                if src.len() == len {
                    out.extend_from_slice(src);
                } else {
                    out.extend(stretch(src, len, self.rate));
                }
            } else {
                out.extend(stretch(&self.audio[a..b], len, self.rate));
            }
        }
        out.extend_from_slice(&self.audio[r..]);
        for j in i.saturating_sub(1)..=(i + 1).min(notes.len() - 1) {
            let n = &mut notes[j];
            if j == i {
                n.0 = warp.start;
                n.1 = warp.end;
            } else if j < i {
                n.1 = self.at(warp.map(self.index(n.1))).min(warp.start);
            } else {
                n.0 = self.at(warp.map(self.index(n.0))).max(warp.end);
            }
        }
        for cut in &mut self.cuts {
            *cut = warp.map(*cut);
        }
        if let Some(cut) = self.cuts.first_mut() {
            *cut = 0;
        }
        if let Some(cut) = self.cuts.last_mut() {
            *cut = out.len();
        }
        self.cuts.dedup();
        self.audio = Arc::new(out);
        self.edited = true;
    }
    pub fn at(&self, i: usize) -> f64 {
        self.start + i as f64 / self.rate.max(1.)
    }
    pub fn end(&self) -> f64 {
        self.at(self.audio.len())
    }
    pub fn index(&self, t: f64) -> usize {
        (((t - self.start) * self.rate).round() as usize).min(self.audio.len())
    }
    pub fn sample(&self, t: f64) -> Option<Frame> {
        let x = (t - self.start) * self.rate;
        if x < -0.00001 || x >= self.audio.len().max(self.original) as f64 {
            return None;
        }
        let i = (x + 1e-7) as usize;
        let a = self.audio.get(i).copied().unwrap_or_default();
        let b = self.audio.get(i + 1).copied().unwrap_or(a);
        Some(std::array::from_fn(|c| {
            a[c] + (b[c] - a[c]) * (x - i as f64) as f32
        }))
    }
    pub fn can_split(&self, i: usize) -> bool {
        let k = self.cuts.partition_point(|v| *v < i);
        let min = (self.rate * 0.025) as usize;
        k > 0 && k < self.cuts.len() && i - self.cuts[k - 1] >= min && self.cuts[k] - i >= min
    }
    pub fn split(&mut self, i: usize, notes: &mut Vec<Note>) -> bool {
        if !self.can_split(i) {
            return false;
        }
        let k = self.cuts.partition_point(|v| *v < i);
        self.cuts.insert(k, i);
        let t = self.at(i);
        if let Some(j) = notes.iter().position(|n| n.0 < t && n.1 > t) {
            self.originals.resize(notes.len(), None);
            let n = &mut notes[j];
            let mut right_original = None;
            if let Some(src) = self.originals[j].take()
                && src.len() > 1
            {
                let split = ((t - n.0) / (n.1 - n.0) * src.len() as f64).round() as usize;
                let split = split.clamp(1, src.len() - 1);
                self.originals[j] = Some(Arc::new(src[..split].to_vec()));
                right_original = Some(Arc::new(src[split..].to_vec()));
            }
            self.originals.insert(j + 1, right_original);
            let p = (((t - n.0) / (n.1 - n.0)) * n.4.len() as f64).round() as usize;
            let mut right = n.clone();
            right.0 = t;
            n.1 = t;
            if p > 0 && p < n.4.len() {
                right.4 = n.4.split_off(p);
            }
            notes.insert(j + 1, right);
        }
        true
    }
    pub fn resize(&mut self, k: usize, len: usize, notes: &mut [Note]) {
        let a = self.cuts[k];
        let b = self.cuts[k + 1];
        let old = b - a;
        if old == len || old == 0 || len == 0 {
            return;
        }
        let first = self.at(a);
        let last = self.at(b);
        for (j, n) in notes.iter().enumerate() {
            if n.0 < last && n.1 > first {
                self.remember(notes, j);
            }
        }
        let map = |t: f64| {
            if t <= first {
                t
            } else if t >= last {
                t + (len as f64 - old as f64) / self.rate
            } else {
                first + (t - first) * len as f64 / old as f64
            }
        };
        for n in notes {
            n.0 = map(n.0);
            n.1 = map(n.1);
        }
        let mut out = Vec::with_capacity(self.audio.len() - old + len);
        out.extend_from_slice(&self.audio[..a]);
        out.extend(stretch(&self.audio[a..b], len, self.rate));
        out.extend_from_slice(&self.audio[b..]);
        self.audio = Arc::new(out);
        self.edited = true;
        for v in &mut self.cuts[k + 1..] {
            *v = *v - old + len;
        }
    }
}
// WSOLA: choose a shared stereo grain offset by comparing the overlapping waveform.
fn stretch(x: &[Frame], len: usize, rate: f64) -> Vec<Frame> {
    let mut out = vec![[0.; 2]; len];
    let hop = ((rate * 0.016) as usize)
        .min(len / 3)
        .min(x.len() / 3)
        .max(1);
    if len < 4 || x.len() < 4 {
        return vec![x[0]; len];
    }
    out[..2 * hop].copy_from_slice(&x[..2 * hop]);
    let mut pos = hop;
    let radius = (rate * 0.009) as usize;
    let stride = (rate / 12000.) as usize;
    while pos + hop < len {
        let size = (len - pos).min(2 * hop);
        let expected =
            (pos as f64 * (x.len() - size) as f64 / (len - size) as f64).round() as usize;
        let mut best = expected;
        let mut score = f32::INFINITY;
        if pos + size < len {
            for j in (expected.saturating_sub(radius)..=(expected + radius).min(x.len() - size))
                .step_by(stride.max(1))
            {
                let mut cost = 0.;
                for i in (0..hop).step_by((hop / 48).max(1)) {
                    let u = out[pos + i];
                    let v = x[j + i];
                    cost += (u[0] - v[0]).powi(2) + (u[1] - v[1]).powi(2);
                    if cost >= score {
                        break;
                    }
                }
                if cost < score {
                    score = cost;
                    best = j;
                }
            }
        }
        for i in 0..size {
            let f = (i as f32 / hop as f32).min(1.);
            let w = f * f * (3. - 2. * f);
            for c in 0..2 {
                out[pos + i][c] += w * (x[best + i][c] - out[pos + i][c]);
            }
        }
        pos += hop;
    }
    out
}
#[test]
fn edit_and_pitch() {
    let audio: Vec<_> = (0..48000)
        .map(|i| [(i as f32 * std::f32::consts::TAU * 220. / 48000.).sin(); 2])
        .collect();
    let mut take = Take {
        start: 2.,
        rate: 48000.,
        original: 48000,
        audio: Arc::new(audio),
        cuts: vec![0, 48000],
        edited: false,
        originals: vec![],
    };
    let mut notes = vec![(2., 3., 57., 57., vec![57.; 100])];
    assert!(take.split(24000, &mut notes));
    assert_eq!(notes.len(), 2);
    take.resize(0, 36000, &mut notes);
    assert_eq!(notes[1].0, 2.75);
    assert_eq!(take.end(), 3.25);
    let count = take.audio[..36000]
        .windows(2)
        .filter(|w| w[0][0] <= 0. && w[1][0] > 0.)
        .count();
    assert!((count as i32 - 165).abs() < 3);
    take.resize(1, 12000, &mut notes);
    assert_eq!(take.end(), 3.);
    take.resize(1, 6000, &mut notes);
    assert_eq!(take.sample(2.99), Some([0.; 2]));
}

#[test]
fn warp_touching_notes() {
    let mut t = Take {
        rate: 8000.,
        start: 5.,
        original: 12000,
        cuts: vec![0, 4000, 8000, 12000],
        audio: Arc::new(
            (0..12000)
                .map(|i| [i as f32 / 12000., -(i as f32) / 12000.])
                .collect(),
        ),
        edited: false,
        originals: vec![],
    };
    let mut notes: Vec<Note> = (0..3)
        .map(|i| {
            (
                5. + i as f64 * 0.5,
                5.5 + i as f64 * 0.5,
                60.,
                61.,
                vec![60.; 50],
            )
        })
        .collect();
    let src = t.audio.clone();
    let plan = t.plan(&notes, 1, Gesture::Move, 0.125).unwrap();
    t.apply_warp(&mut notes, 1, &plan);
    assert_eq!(t.cuts, [0, 5000, 9000, 12000]);
    assert_eq!(&t.audio[5000..9000], &src[4000..8000]);
    assert_eq!(
        (notes[0].0, notes[0].1, notes[2].0, notes[2].1),
        (5., 5.625, 6.125, 6.5)
    );
    for (mode, d) in [
        (Gesture::Left, -0.25),
        (Gesture::Right, 0.125),
        (Gesture::Move, 10.),
        (Gesture::Move, -10.),
    ] {
        let plan = t.plan(&notes, 1, mode, d).unwrap();
        t.apply_warp(&mut notes, 1, &plan);
        assert_eq!(notes[0].1, notes[1].0);
        assert_eq!(notes[1].1, notes[2].0);
        assert!(notes.iter().all(|n| n.1 - n.0 > 0.02499 && n.3 == 61.));
        assert_eq!(t.audio.len(), 12000);
        assert_eq!(t.cuts[1], t.index(notes[1].0));
        assert_eq!(t.cuts[2], t.index(notes[1].1));
    }
}
#[test]
fn warp_keeps_gaps_and_tail() {
    let mut t = Take {
        rate: 8000.,
        start: 0.,
        original: 8000,
        cuts: vec![0, 8000],
        audio: Arc::new(vec![[0.3; 2]; 8000]),
        edited: false,
        originals: vec![],
    };
    let mut notes = vec![(0.1, 0.3, 60., 60., vec![]), (0.5, 0.9, 61., 61., vec![])];
    let plan = t.plan(&notes, 1, Gesture::Left, -0.1).unwrap();
    t.apply_warp(&mut notes, 1, &plan);
    assert_eq!((notes[0].1, notes[1].0, notes[1].1), (0.3, 0.4, 0.9));
    let plan = t.plan(&notes, 1, Gesture::Right, 0.2).unwrap();
    t.apply_warp(&mut notes, 1, &plan);
    assert_eq!(t.audio.len(), 9600);
    assert_eq!(t.cuts, [0, 9600]);
    assert_eq!(notes[1].1, 1.1);
}

#[test]
fn reset_recovers_original_samples_after_repeated_edits_and_split() {
    let mut t = Take {
        rate: 8000.,
        start: 0.,
        original: 8000,
        cuts: vec![0, 8000],
        audio: Arc::new((0..8000).map(|i| [i as f32 / 8000., 0.]).collect()),
        ..Default::default()
    };
    let mut ns = vec![(0.25, 0.75, 60., 62., vec![60.; 50])];
    let original = t.audio.clone();
    for d in [0.125, -0.25] {
        let w = t.plan(&ns, 0, Gesture::Right, d).unwrap();
        t.apply_warp(&mut ns, 0, &w);
    }
    let w = t.plan(&ns, 0, Gesture::ResetRight, 0.).unwrap();
    t.apply_warp(&mut ns, 0, &w);
    assert_eq!(&t.audio[2000..6000], &original[2000..6000]);
    assert_eq!((ns[0].0, ns[0].1, ns[0].3), (0.25, 0.75, 62.));
    let w = t.plan(&ns, 0, Gesture::Right, 0.25).unwrap();
    t.apply_warp(&mut ns, 0, &w);
    assert!(t.split(5000, &mut ns));
    let w = t.plan(&ns, 1, Gesture::ResetRight, 0.).unwrap();
    t.apply_warp(&mut ns, 1, &w);
    assert_eq!(&t.audio[5000..7000], &original[4000..6000]);
}
