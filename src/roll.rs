use super::*;
use crate::theme::*;
use crate::timeline::Gesture;
use egui::{Color32 as C, *};
use std::collections::VecDeque;
pub struct Roll {
    export: crate::export::Export,
    import: import::Import,
    undo_held: bool,
    undo: Vec<(Take, Vec<Note>)>,
    stretch: Option<(usize, usize, f32)>,
    cut: bool,
    s: Arc<Shared>,
    buf: VecDeque<(f64, f32)>,
    left: f64,
    top: i32,
    zoom: f32,
    drag: Option<(usize, f32, Pos2, Gesture)>,
    follow: bool,
    first: bool,
    last: f64,
}
fn detect(x: &[(f64, f32)]) -> Option<f32> {
    let rate = 319. / (x[319].0 - x[0].0);
    if !(6000.0..11000.).contains(&rate) {
        return None;
    }
    let mut d = [0f32; 150];
    let mut total = 0.;
    if x[..160].iter().map(|v| v.1 * v.1).sum::<f32>() < 0.00016 {
        return None;
    }
    // YIN cumulative mean normalized difference with parabolic refinement.
    for k in 1..(rate / 64.) as usize {
        if k >= d.len() {
            break;
        }
        let diff = (0..160).map(|i| (x[i].1 - x[i + k].1).powi(2)).sum::<f32>();
        total += diff;
        d[k] = diff * k as f32 / total.max(1e-12);
        let j = k - 1;
        if j >= (rate / 1050.) as usize && d[j] < 0.18 && d[k] >= d[j] && d[j - 1] > d[j] {
            let delta = 0.5 * (d[j - 1] - d[k]) / (d[k] + d[j - 1] - 2. * d[j]).max(1e-9);
            return Some(69. + 12. * ((rate as f32 / (j as f32 + delta)) / 440.).log2());
        }
    }
    None
}
impl Roll {
    pub fn new(s: Arc<Shared>) -> Self {
        Self {
            s,
            buf: Default::default(),
            undo: Vec::new(),
            export: Default::default(),
            import: Default::default(),
            undo_held: false,
            stretch: None,
            cut: false,
            left: 0.,
            top: 73,
            zoom: 115.,
            drag: None,
            follow: true,
            first: true,
            last: f64::NEG_INFINITY,
        }
    }
    fn analyze(&mut self, notes: &mut Vec<Note>) {
        while let Some(v) = self.s.samples.pop() {
            if v.0 < self.last {
                self.s.capture.store(false, Relaxed);
                while self.s.samples.pop().is_some() {}
                break;
            }
            if v.0 - self.last > 0.001 {
                self.buf.clear();
            }
            self.last = v.0;
            self.buf.push_back(v);
            if self.buf.len() < 320 {
                continue;
            }
            let t = self.buf[160].0;
            let hop = self.buf[240].0 - t;
            if let Some(p) = detect(self.buf.make_contiguous()) {
                if self.first {
                    self.top = p.round() as i32 + 11;
                    self.left = (t - 1.).max(0.);
                    self.first = false;
                }
                push_pitch(notes, t, hop, p);
            }
            self.buf.drain(..80);
        }
    }
}
fn setup_type(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    if let Some(root) = std::env::var_os("WINDIR")
        && let Ok(data) =
            std::fs::read(std::path::PathBuf::from(root).join("Fonts/bahnschrift.ttf"))
    {
        defs.font_data
            .insert("Bahnschrift".into(), Arc::new(FontData::from_owned(data)));
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "Bahnschrift".into());
    }
    ctx.set_fonts(defs);
    ctx.global_style_mut(|style| {
        for key in [TextStyle::Body, TextStyle::Button] {
            style.text_styles.insert(key, FontId::proportional(15.));
        }
        style.spacing.interact_size.y = 27.;
        style.visuals.override_text_color = Some(PAPER);
    });
}
impl NiceEguiApp for Roll {
    fn build(
        &mut self,
        ctx: egui::Context,
        _: nice_plug::context::gui::GuiContext,
        _: &mut nice_plug_egui::Frame,
    ) -> Result<(), baseview::HandlerError> {
        setup_type(&ctx);
        Ok(())
    }
    fn editor_closed(&mut self) {
        self.export.picker = Default::default();
        self.import = Default::default();
        self.undo_held = false;
        self.s.capture.store(false, Relaxed);
        self.s.preview.store(false, Relaxed);
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut nice_plug_egui::Frame) {
        let focused = frame.baseview_window().has_focus();
        let control = ui.input(|i| i.modifiers.ctrl);
        frame.set_key_capture(
            if self.import.browser.active()
                || self.s.capture.load(Relaxed)
                || self.s.state.take.lock().unwrap().audio.is_empty()
            {
                KeyCapture::IgnoreAll
            } else {
                let mut keys = vec![nice_plug_egui::Key::Character(" ".into())];
                if control {
                    for ch in ["z", "Z", "\u{044f}", "\u{042f}"] {
                        keys.push(nice_plug_egui::Key::Character(ch.into()));
                    }
                }
                KeyCapture::CaptureKeys(keys)
            },
        );
        // Baseview translates only lowercase Latin characters into egui keys.
        // Check the focused window's key state for Ctrl+Я and Caps Lock.
        #[cfg(windows)]
        if focused && control && !ui.ctx().text_edit_focused() {
            #[link(name = "user32")]
            unsafe extern "system" {
                fn GetKeyState(key: i32) -> i16;
            }
            let held = unsafe { GetKeyState(0x5A) < 0 && GetKeyState(0x11) < 0 };
            if held && !self.undo_held && !ui.input(|i| i.key_down(egui::Key::Z)) {
                ui.input_mut(|i| {
                    i.events.push(Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: i.modifiers,
                    })
                });
            }
            self.undo_held = held;
        } else {
            self.undo_held = false;
        }
        resizable_window::ResizableWindow::new("resize")
            .min_size(vec2(840., 420.))
            .show(ui, |ui| self.draw(ui));
    }
}
impl Roll {
    fn import_dialog(&mut self, ctx: &egui::Context) {
        if self.import.job.as_ref().is_some_and(|j| j.is_finished()) {
            let result = self
                .import
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Audio decoder failed".into()));
            if !self.import.cancel.load(Relaxed) {
                match result {
                    Err(e) => self.import.error = Some(e),
                    Ok((take, notes)) => {
                        self.left = take.start - 0.12;
                        self.top = notes.first().map_or(73, |n| n.2.round() as i32 + 9);
                        self.s.preview.store(false, Relaxed);
                        self.s.cursor.store(take.start.to_bits(), Relaxed);
                        self.s.overflow.store(false, Relaxed);
                        let mut old = self.s.state.take.lock().unwrap();
                        let mut prev = self.s.state.notes.lock().unwrap();
                        self.undo.clear();
                        if !old.audio.is_empty() || !prev.is_empty() {
                            self.undo.push((old.clone(), prev.clone()));
                        }
                        *prev = notes;
                        *old = take;
                        self.cut = false;
                        self.drag = None;
                        self.stretch = None;
                        self.buf.clear();
                        self.follow = true;
                    }
                }
            }
        }
        if let Some(msg) = self.import.error.clone() {
            let dialog = Modal::new(Id::unique("import error")).show(ctx, |ui| {
                ui.set_width(350.);
                ui.heading("Could not import audio");
                ui.label(msg);
                ui.button("Close").clicked()
            });
            if dialog.inner || dialog.should_close() {
                self.import.error = None;
            }
        } else if self.import.job.is_some() {
            let dialog = Modal::new(Id::unique("import progress")).show(ctx, |ui| {
                ui.set_width(350.);
                let value = self.import.progress.load(Relaxed);
                ui.heading(if value < 50 {
                    "Reading audio"
                } else {
                    "Detecting notes"
                });
                ui.add(ProgressBar::new(value as f32 / 100.).show_percentage());
                ui.button("Cancel").clicked()
            });
            if dialog.inner || dialog.should_close() {
                self.import.cancel.store(true, Relaxed);
            }
        } else if let Some(path) = self.import.file.clone() {
            let dialog=Modal::new(Id::unique("position")).show(ctx,|ui|{
                ui.set_width(380.);
                ui.heading("Import vocal");
                ui.label(path.file_name().unwrap_or_default().to_string_lossy().as_ref());
                ui.add_space(8.);
                ui.horizontal(|ui|{
                    ui.label("Start");
                    ui.add(DragValue::new(&mut self.import.start).speed(0.01).fixed_decimals(3).suffix(" s"));
                    if ui.button("Project start").clicked(){self.import.start=0.;}
                    if ui.button("DAW cursor").clicked(){self.import.start=f64::from_bits(self.s.host_position.load(Relaxed));}
                });
                ui.add_space(6.);
                ui.label("Replaces the current take. During playback this file replaces the track input for its duration.");
                ui.add_space(8.);
                ui.horizontal(|ui|(ui.add(button("Import",86.,Some(BLUE))).clicked(),ui.button("Cancel").clicked())).inner
            });
            if dialog.inner.0 {
                self.import.file = None;
                self.import.begin(path);
            } else if dialog.inner.1 || dialog.should_close() {
                self.import.file = None;
            }
        }
    }
    fn draw(&mut self, ui: &mut Ui) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
        if self.import.browser.active() {
            match self.import.browser.poll() {
                Ok(path) => self.import.file = path,
                Err(e) => self.import.error = Some(e),
            }
        }
        self.import_dialog(ui.ctx());
        self.export.poll(&self.s.state);
        if let Some(error) = &self.export.error {
            let r = Modal::new(Id::unique("export error")).show(ui.ctx(), |ui| {
                ui.heading("Export failed");
                ui.label(error.as_str());
                ui.button("Close").clicked()
            });
            if r.inner || r.should_close() {
                self.export.error = None;
            }
        }
        let shared = self.s.clone();
        let mut notes = shared.state.notes.lock().unwrap().clone();
        let mut dirty = !shared.samples.is_empty();
        self.analyze(&mut notes);
        if !shared.pcm.is_empty() {
            let mut a = shared.state.take.lock().unwrap();
            while let Some((t, r, frame)) = shared.pcm.pop() {
                if a.audio.is_empty() {
                    a.start = t;
                    a.rate = r as f64;
                    shared.cursor.store(t.to_bits(), Relaxed);
                }
                if (a.end() - t).abs() > 0.002 || a.rate != r as f64 {
                    shared.capture.store(false, Relaxed);
                    while shared.pcm.pop().is_some() {}
                    break;
                }
                Arc::make_mut(&mut a.audio).push(frame);
            }
            let len = a.audio.len();
            a.original = len;
            a.cuts = vec![0, len];
        }
        let mut take = shared.state.take.lock().unwrap().clone();
        let time = f64::from_bits(shared.time.load(Relaxed));
        let mut rec = shared.capture.load(Relaxed);
        let mut space = false;
        let mut undo_key = false;
        let editing = ui.ctx().text_edit_focused();
        if !rec
            && !take.audio.is_empty()
            && !self.import.browser.active()
            && self.import.job.is_none()
            && self.import.file.is_none()
            && self.import.error.is_none()
        {
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    if !editing
                        && let Event::Key {
                            key: egui::Key::Z,
                            pressed: true,
                            repeat,
                            modifiers,
                            ..
                        } = e
                        && modifiers.ctrl
                        && !modifiers.shift
                        && !modifiers.alt
                    {
                        undo_key |= !*repeat;
                        return false;
                    }
                    if let Event::Key {
                        key: egui::Key::Space,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } = e
                        && modifiers.is_none()
                    {
                        space |= !*repeat;
                        return false;
                    }
                    true
                })
            });
        }
        let accent = BLUE;
        let ink = INK;
        let muted = DIM;
        let bounds = ui.max_rect();
        let preview = shared.preview.load(Relaxed);
        let cursor = f64::from_bits(shared.cursor.load(Relaxed));
        ui.painter().rect_filled(bounds, 0., INK);
        ui.painter().rect_filled(
            Rect::from_min_size(bounds.min, vec2(bounds.width(), 49.)),
            0.,
            PANEL,
        );
        ui.painter().rect_filled(
            Rect::from_min_size(bounds.min + vec2(0., 50.), vec2(bounds.width(), 53.)),
            0.,
            C::from_rgb(32, 36, 40),
        );
        ui.spacing_mut().item_spacing.x = 4.;
        ui.spacing_mut().slider_width = 74.;
        ui.visuals_mut().selection.bg_fill = BLUE;
        ui.visuals_mut().slider_trailing_fill = true;
        ui.add_space(9.);
        ui.horizontal(|ui| {
            ui.add_space(8.);
            if bounds.width() >= 954. {
                brand(ui);
            }
            divider(ui);
            if ui
                .add_enabled(
                    !rec && !self.import.browser.active() && !self.export.busy(),
                    button("Import", 63., Some(BLUE)),
                )
                .on_hover_text("Open WAV, MP3, FLAC, OGG, M4A, AAC, AIFF or CAF")
                .clicked()
            {
                if let Err(e) = self.import.browser.open() {
                    self.import.error = Some(e);
                }
                self.import.start = f64::from_bits(shared.host_position.load(Relaxed));
            }
            if ui
                .add_enabled(
                    !rec && !take.audio.is_empty()
                        && !self.import.browser.active()
                        && !self.export.busy(),
                    button("Export", 64., Some(GOLD)),
                )
                .on_hover_text("Save edited take as stereo WAV, 32-bit float")
                .clicked()
            {
                self.export.message = None;
                if let Err(e) = self.export.picker.launch(true) {
                    self.export.error = Some(e);
                }
            }
            if ui
                .add_enabled(
                    !self.import.browser.active() && !self.export.busy(),
                    button(
                        if rec { "Stop" } else { "Capture" },
                        86.,
                        if rec { Some(GOLD) } else { None },
                    ),
                )
                .on_hover_text("Start a new take and replace existing notes")
                .clicked()
            {
                rec = !rec;
                if rec {
                    self.buf.clear();
                    self.last = f64::NEG_INFINITY;
                    self.first = true;
                    self.follow = true;
                    self.drag = None;
                    notes.clear();
                    dirty = true;
                    take = Take::default();
                    *shared.state.take.lock().unwrap() = Take::default();
                    self.undo.clear();
                    self.stretch = None;
                    self.cut = false;
                    shared.preview.store(false, Relaxed);
                    shared.overflow.store(false, Relaxed);
                }
                shared.capture.store(rec, Relaxed);
            }

            ui.add_enabled_ui(!rec && !take.audio.is_empty(), |ui| {
                if ui
                    .add(button("Home", 36., None))
                    .on_hover_text("Return to start")
                    .clicked()
                {
                    shared.cursor.store(take.start.to_bits(), Relaxed);
                    self.left = take.start - 0.15;
                }
                if ui
                    .add(button(
                        if preview { "Pause" } else { "Play" },
                        38.,
                        Some(BLUE),
                    ))
                    .on_hover_text("Space: play / pause with DAW stopped")
                    .clicked()
                    || space
                {
                    if cursor < take.start || cursor >= take.end() {
                        shared.cursor.store(take.start.to_bits(), Relaxed);
                    }
                    shared.preview.store(!preview, Relaxed);
                }
            });
            ui.add_space(5.);
            clock(ui, if time.is_finite() { time } else { cursor });
            ui.add_space((ui.available_width() - 389.).max(0.));
            let dry = shared.bypass.load(Relaxed);
            if ui.add(button("Bypass", 66., dry.then_some(GOLD))).clicked() {
                shared.bypass.store(!dry, Relaxed);
            }
            if ui
                .add(button("Follow", 62., self.follow.then_some(BLUE)))
                .clicked()
            {
                self.follow = !self.follow;
            }
            if ui.add(button("Locate", 63., None)).clicked()
                && let Some(n) = notes.first()
            {
                self.top = n.2.round() as i32 + 11;
                self.left = n.0 - 0.3;
                self.follow = false;
            }
            zoom_control(ui, &mut self.zoom);
            ui.painter().text(
                pos2(bounds.right() - 12., ui.min_rect().center().y),
                Align2::RIGHT_CENTER,
                concat!("v", env!("CARGO_PKG_VERSION")),
                FontId::proportional(13.),
                DIM,
            );
        });

        ui.add_space(14.);
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.add_enabled_ui(!rec && !take.audio.is_empty(), |ui| {
                if ui
                    .add(button("Slice", 65., self.cut.then_some(GOLD)))
                    .on_hover_text("Click a note or waveform once. Shortcut: right-click directly.")
                    .clicked()
                {
                    self.cut = !self.cut;
                }
                if (ui
                    .add_enabled(!self.undo.is_empty(), button("Undo", 56., None))
                    .on_hover_text("Undo slice, move or stretch (Ctrl+Z)")
                    .clicked()
                    || undo_key)
                    && !rec
                    && let Some((a, n)) = self.undo.pop()
                {
                    take = a;
                    notes = n;
                    dirty = true;
                    *shared.state.take.lock().unwrap() = take.clone();
                    self.stretch = None;
                    self.drag = None;
                    self.cut = false;
                }
            });

            divider(ui);
            ui.add_enabled_ui(!rec, |ui| {
                if ui.add(button("Snap all", 72., None)).clicked() {
                    dirty = true;
                    for n in notes.iter_mut() {
                        n.3 = n.2.round();
                    }
                }
                if ui.add(button("Reset pitch", 92., None)).clicked() {
                    dirty = true;
                    shared.state.center.store(0, Relaxed);
                    shared.state.flatten.store(0, Relaxed);
                    for n in notes.iter_mut() {
                        n.3 = n.2;
                    }
                }
            });

            divider(ui);
            let width = ((ui.available_width() - 26.) / 3.).min(270.);
            for (name, setting, hint) in [
                (
                    "Center",
                    &shared.state.center,
                    "Pull unedited notes toward the nearest semitone",
                ),
                (
                    "Flatten",
                    &shared.state.flatten,
                    "Reduce vibrato and drift inside each note",
                ),
                (
                    "Transition",
                    &shared.state.transition,
                    "Ease correction at the start and end of notes",
                ),
            ] {
                let ms = name == "Transition";
                let mut v = setting.load(Relaxed);

                strip(ui, name, hint, &mut v, ms, width);
                setting.store(v, Relaxed);
                ui.add_space(3.);
            }
        });
        let status = if self.export.job.is_some() {
            "Exporting WAV..."
        } else if shared.overflow.load(Relaxed) {
            "Capture stopped: buffer full"
        } else if rec {
            "Recording during DAW playback"
        } else if self.cut {
            "Click a note or waveform to cut once"
        } else {
            "Drag to move or tune     /     Pull edges to stretch     /     Right-click to slice     /     Ctrl+Z to undo     /     Space to play"
        };
        ui.painter().text(
            bounds.left_bottom() + vec2(12., -11.),
            Align2::LEFT_CENTER,
            status,
            FontId::proportional(12.),
            DIM,
        );
        ui.painter().text(
            bounds.right_bottom() - vec2(28., 11.),
            Align2::RIGHT_CENTER,
            self.export
                .message
                .clone()
                .unwrap_or_else(|| format!("{} notes", notes.len())),
            FontId::monospace(12.),
            DIM,
        );
        let controls = Controls::read(&shared.state);
        ui.add_space(9.);
        let (area, res) = ui.allocate_exact_size(
            (ui.available_size() - vec2(19., 41.)).max(vec2(100., 60.)),
            Sense::click_and_drag(),
        );
        let grid = Rect::from_min_max(area.min + vec2(54., 72.), area.max);
        let span = (grid.width() / self.zoom) as f64;
        let start = notes
            .first()
            .map_or(0., |n| (n.0 - 1.).min(0.))
            .min(take.start);
        let end = notes
            .last()
            .map_or(0., |n| n.1)
            .max(take.end())
            .max(if time.is_finite() { time } else { 0. })
            + span;
        let mut h = ((self.left - start) / (end - start - span).max(1.)) as f32;
        if scroll_bar(
            ui,
            Rect::from_min_size(
                area.left_bottom() + vec2(4., 3.),
                vec2(area.width() - 8., 13.),
            ),
            false,
            &mut h,
            (span / (end - start)) as f32,
        ) {
            self.left = start + h as f64 * (end - start - span).max(1.);
            self.follow = false;
        }
        let mut v = (145 - self.top) as f32 / 130.;
        if scroll_bar(
            ui,
            Rect::from_min_size(
                area.right_top() + vec2(3., 4.),
                vec2(13., area.height() - 8.),
            ),
            true,
            &mut v,
            grid.height() / 19. / 120.,
        ) {
            self.top = 145 - (130. * v).round() as i32;
        }
        if res.dragged()
            && self.drag.is_none()
            && self.stretch.is_none()
            && ui.input(|i| i.pointer.press_origin().is_some_and(|p| p.y >= grid.top()))
        {
            self.follow = false;
            self.left -= res.drag_delta().x as f64 / self.zoom as f64;
            let delta = res.total_drag_delta().unwrap_or_default().y;
            self.top = (self.top
                + ((delta / 19.).round() - ((delta - res.drag_delta().y) / 19.).round()) as i32)
                .clamp(15, 145);
        }
        if res.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if scroll.x != 0. {
                self.follow = false;
                self.left -= scroll.x as f64 / self.zoom as f64;
            }
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            self.top = (self.top + (dy / 12.).round() as i32).clamp(15, 145);
        }

        if self.drag.is_none()
            && self.follow
            && time.is_finite()
            && (time < self.left || time > self.left + span * 0.93)
        {
            self.left = time - span * 0.12;
        }
        let x = |t: f64| grid.left() + (t - self.left) as f32 * self.zoom;
        let top = self.top;
        let y = |p: f32| grid.top() + (top as f32 - p + 0.5) * 19.;
        let painter = ui.painter_at(area);
        for row in 0..=(grid.height() / 19.) as i32 {
            let key = self.top - row;
            let idx = key.rem_euclid(12) as usize;
            let black = matches!(idx, 1 | 3 | 6 | 8 | 10);
            let line = Rect::from_min_size(
                pos2(area.left(), grid.top() + 19. * row as f32),
                vec2(area.width(), 18.),
            );
            painter.rect_filled(
                line,
                0.,
                if black {
                    C::from_rgb(26, 29, 32)
                } else {
                    C::from_rgb(34, 38, 42)
                },
            );
            painter.rect_filled(
                Rect::from_min_size(line.min, vec2(52., 18.)),
                2.,
                if black {
                    C::from_rgb(13, 13, 18)
                } else if idx == 0 {
                    BLUE
                } else {
                    C::from_rgb(222, 222, 232)
                },
            );
            let key_span = line.left() + 2. ..=line.left() + 50.;
            painter.hline(
                key_span.clone(),
                line.top() + 1.,
                Stroke::new(1., C::from_white_alpha(if black { 38 } else { 110 })),
            );
            painter.hline(
                key_span,
                line.bottom() - 1.,
                Stroke::new(2., C::from_black_alpha(45)),
            );
            if idx == 0 {
                painter.hline(
                    grid.x_range(),
                    line.bottom(),
                    Stroke::new(1., C::from_rgb(59, 74, 83)),
                );
            }
            if !black {
                painter.text(
                    line.min + vec2(7., 9.),
                    Align2::LEFT_CENTER,
                    format!(
                        "{}{}",
                        ["C", "", "D", "", "E", "F", "", "G", "", "A", "", "B"][idx],
                        key / 12 - 1
                    ),
                    FontId::proportional(14.),
                    ink,
                );
            }
        }
        let subdivisions = if self.zoom >= 160. {
            10.
        } else if self.zoom >= 70. {
            4.
        } else {
            2.
        };
        for i in 0..=(span * subdivisions).ceil() as i32 {
            let t = ((self.left * subdivisions).ceil() + i as f64) / subdivisions;
            let tick = if t.fract() == 0. { 8. } else { 4. };
            painter.vline(
                x(t),
                area.top() + 22. - tick..=area.top() + 22.,
                Stroke::new(1., C::from_rgb(103, 113, 119)),
            );
        }
        for i in 0..=span.ceil() as i32 {
            let t = self.left.ceil() + i as f64;
            let xx = x(t);
            if xx + 6. + 8. * format!("{t}s").len() as f32 > grid.right() {
                continue;
            }
            painter.vline(xx, grid.y_range(), Stroke::new(1., C::from_rgb(58, 64, 69)));
            painter.text(
                pos2(xx + 3., area.top() + 10.),
                Align2::LEFT_CENTER,
                format!("{t}s"),
                FontId::proportional(14.),
                muted,
            );
        }
        let lane = Rect::from_min_max(
            pos2(grid.left(), area.top() + 23.),
            pos2(grid.right(), grid.top() - 3.),
        );
        let wave = ui.painter_at(lane);
        wave.rect_filled(lane, 4., C::from_rgb(27, 31, 34));
        let seek = |p: Pos2| self.left + ((p.x - grid.left()) / self.zoom) as f64;
        let hover = res.hover_pos();
        let mut action = None;
        for (k, pair) in take.cuts.windows(2).enumerate() {
            let l = x(take.at(pair[0]));
            let r = x(take.at(pair[1]));
            if r < lane.left() || l > lane.right() {
                continue;
            }
            let rect = Rect::from_min_max(pos2(l, lane.top()), pos2(r, lane.bottom()));
            wave.rect_filled(
                rect,
                3.,
                if k % 2 == 0 {
                    WAVE
                } else {
                    C::from_rgb(43, 55, 62)
                },
            );
            let stride = (take.rate / self.zoom as f64).ceil() as usize;
            for pixel in l.max(lane.left()) as i32..r.min(lane.right()).ceil() as i32 {
                let i = take
                    .index(seek(pos2(pixel as f32, 0.)))
                    .clamp(pair[0], pair[1]);
                let samples = &take.audio[i..(i + stride).min(pair[1])];
                let peak = samples
                    .iter()
                    .step_by((stride / 32).max(1))
                    .map(|v| v[0].abs().max(v[1].abs()))
                    .fold(0., f32::max);
                let height = (peak.sqrt() * 20.).clamp(0.5, 20.);
                wave.vline(
                    pixel as f32,
                    lane.center().y - height..=lane.center().y + height,
                    Stroke::new(1., accent),
                );
            }
            wave.vline(r - 2., lane.y_range(), Stroke::new(3., C::WHITE));
            if !rec && !self.cut && hover.is_some_and(|p| lane.contains(p) && (p.x - r).abs() < 6.)
            {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if !rec
                && !self.cut
                && res.drag_started()
                && ui.input(|i| {
                    i.pointer
                        .press_origin()
                        .is_some_and(|p| lane.contains(p) && (p.x - r).abs() < 6.)
                })
            {
                self.stretch = Some((
                    k,
                    pair[1] - pair[0],
                    ui.input(|i| i.pointer.press_origin().unwrap().x),
                ));
            }
        }
        let mut playhead = if time.is_finite() { time } else { cursor };
        let slicing =
            self.cut || res.secondary_clicked() || ui.input(|i| i.pointer.secondary_down());
        let mut guide = None;
        if !rec
            && !take.audio.is_empty()
            && slicing
            && let Some(p) = hover.or(res.interact_pointer_pos())
            && (lane.contains(p) || grid.contains(p))
        {
            let index = take.index(seek(p));
            let valid = take.can_split(index);
            guide = Some((p, valid));
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if valid && (res.secondary_clicked() || (self.cut && res.clicked())) {
                action = Some((usize::MAX, index));
                playhead = take.at(index);
                shared.cursor.store(playhead.to_bits(), Relaxed);
                self.cut = false;
                self.drag = None;
            }
        }
        if !rec && !take.audio.is_empty() && self.stretch.is_none() {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| res.clicked().then(|| res.interact_pointer_pos()).flatten());
            if let Some(p) = origin.filter(|p| {
                p.x >= lane.left() && p.x <= lane.right() && p.y >= area.top() && p.y < grid.top()
            }) && (res.is_pointer_button_down_on() || res.clicked() || res.drag_stopped())
            {
                let on_wave = lane.contains(p);
                let edge = on_wave
                    && !self.cut
                    && take
                        .cuts
                        .iter()
                        .skip(1)
                        .any(|&i| (x(take.at(i)) - p.x).abs() < 6.);
                if !edge && (!on_wave || !self.cut || res.clicked()) {
                    let current = ui.input(|i| i.pointer.latest_pos()).unwrap_or(p);
                    playhead = seek(current).clamp(take.start, take.end());
                    shared.cursor.store(playhead.to_bits(), Relaxed);
                }
            }
        }
        if let Some((k, old, origin)) = self.stretch
            && k + 1 < take.cuts.len()
        {
            let len = (old as f64
                + (ui.input(|i| i.pointer.latest_pos().map_or(origin, |p| p.x)) - origin) as f64
                    / self.zoom as f64
                    * take.rate)
                .clamp(old as f64 * 0.5, old as f64 * 2.) as usize;
            let xx = x(take.at(take.cuts[k] + len));
            painter.vline(xx, area.y_range(), Stroke::new(2., accent));
            painter.text(
                pos2(xx - 6., lane.top()),
                Align2::RIGHT_TOP,
                format!("{:.0}%", 100. * len as f64 / old as f64),
                FontId::proportional(14.),
                C::WHITE,
            );
            if res.drag_stopped() {
                self.stretch = None;
                if len != old {
                    action = Some((k, len));
                }
            }
        }
        if let Some((k, v)) = action {
            let before = (take.clone(), notes.clone());
            let changed = if k == usize::MAX {
                take.split(v, &mut notes)
            } else {
                take.resize(k, v, &mut notes);
                true
            };
            if changed {
                dirty = true;
                if self.undo.len() >= 4 {
                    self.undo.remove(0);
                }
                self.undo.push(before);
                *shared.state.take.lock().unwrap() = take.clone();
            }
        }
        if !take.audio.is_empty() {
            let xx = x(playhead);
            if xx >= lane.left() {
                painter.vline(
                    xx,
                    area.y_range(),
                    Stroke::new(1.5, C::from_rgb(255, 194, 116)),
                );
            }
        }
        let paint = ui.painter_at(grid);
        let mouse = res.interact_pointer_pos();
        let mut warp = None;
        let released = ui.input(|i| i.pointer.primary_released());
        let mut timing = false;
        if let Some((i, _, origin, mode)) = &mut self.drag
            && (res.is_pointer_button_down_on() || released)
            && let Some(pos) = ui.input(|input| input.pointer.latest_pos())
            && (pos - *origin).length() >= 2.
        {
            let delta = pos - *origin;
            if *mode == Gesture::Pending {
                *mode = if delta.x.abs() > delta.y.abs() {
                    Gesture::Move
                } else {
                    Gesture::Pitch
                };
            }
            if *mode != Gesture::Pitch && delta.x.abs() >= 2. {
                timing = true;
                ui.ctx().set_cursor_icon(if *mode == Gesture::Move {
                    CursorIcon::Grabbing
                } else {
                    CursorIcon::ResizeHorizontal
                });
                warp = take.plan(&notes, *i, *mode, delta.x as f64 / self.zoom as f64);
                if released && let Some(plan) = warp.take() {
                    if self.undo.len() >= 4 {
                        self.undo.remove(0);
                    }
                    self.undo.push((take.clone(), notes.clone()));
                    take.apply_warp(&mut notes, *i, &plan);
                    *shared.state.take.lock().unwrap() = take.clone();
                    dirty = true;
                }
            }
        }
        let mut reset = None;
        for (i, n) in notes.iter_mut().enumerate() {
            let center = controls.target(n);
            let mut rect =
                Rect::from_min_max(pos2(x(n.0), y(center) - 8.), pos2(x(n.1), y(center) + 8.));
            if self.drag.is_some_and(|d| d.0 == i)
                && let Some(plan) = warp.as_ref()
            {
                paint.rect_stroke(rect, 3., Stroke::new(1., DIM), StrokeKind::Inside);
                rect.min.x = x(plan.start);
                rect.max.x = x(plan.end);
                for xx in [rect.left(), rect.right()] {
                    painter.vline(xx, lane.top()..=grid.bottom(), Stroke::new(1., GOLD));
                }
                let tip = if self.drag.is_some_and(|d| d.3 == Gesture::Move) {
                    format!("{:+.0} ms", (plan.start - n.0) * 1000.)
                } else {
                    format!(
                        "{:.0} ms   {:.0}%",
                        (plan.end - plan.start) * 1000.,
                        100. * (plan.end - plan.start) / (n.1 - n.0)
                    )
                };
                let pt = pos2(
                    rect.center().x.clamp(grid.left() + 65., grid.right() - 65.),
                    (rect.top() - 13.).max(grid.top() + 12.),
                );
                paint.rect_filled(Rect::from_center_size(pt, vec2(125., 21.)), 3., INK);
                paint.text(pt, Align2::CENTER_CENTER, tip, FontId::monospace(12.), GOLD);
            }
            if !grid.intersects(rect) {
                continue;
            }
            let handle = (rect.width() * 0.22).min(6.);
            let gesture = |p: Pos2| {
                if take.audio.is_empty() {
                    Gesture::Pitch
                } else if p.x - rect.left() < handle {
                    Gesture::Left
                } else if rect.right() - p.x < handle {
                    Gesture::Right
                } else {
                    Gesture::Pending
                }
            };
            if !rec
                && !slicing
                && self.stretch.is_none()
                && mouse.is_some_and(|p| grid.contains(p))
                && res.is_pointer_button_down_on()
                && !res.dragged()
                && self.drag.is_none()
                && mouse.is_some_and(|m| rect.contains(m))
            {
                let origin = mouse.unwrap();
                self.drag = Some((i, center, origin, gesture(origin)));
            }
            if !rec
                && !slicing
                && !timing
                && res.double_clicked()
                && let Some(p) = mouse.filter(|m| rect.contains(*m))
                && reset.is_none()
            {
                match gesture(p) {
                    Gesture::Left => reset = Some((i, Gesture::ResetLeft)),
                    Gesture::Right => reset = Some((i, Gesture::ResetRight)),
                    _ => {
                        n.3 = n.2;
                        dirty = true;
                    }
                }
            }
            let active = self.drag.is_some_and(|a| a.0 == i);
            let body = rect.shrink2(vec2(if rect.width() > 4. { 1. } else { 0. }, 0.));
            paint.rect_filled(body.translate(vec2(0., 2.)), 5., C::from_black_alpha(110));
            paint.rect_filled(
                body,
                5.,
                if active {
                    C::WHITE
                } else if n.2 == n.3 {
                    accent
                } else {
                    GOLD
                },
            );
            if body.width() > 10. {
                paint.hline(
                    body.left() + 4. ..=body.right() - 4.,
                    body.top() + 1.,
                    Stroke::new(1., C::from_white_alpha(130)),
                );
                paint.hline(
                    body.left() + 3. ..=body.right() - 3.,
                    body.bottom() - 1.,
                    Stroke::new(2., C::from_black_alpha(36)),
                );
            }
            if !rec
                && !slicing
                && let Some(p) = hover.filter(|p| rect.contains(*p))
            {
                paint.rect_stroke(body, 5., Stroke::new(1.5, PAPER), StrokeKind::Inside);
                if self.drag.is_none() {
                    if matches!(gesture(p), Gesture::Left | Gesture::Right) {
                        let info = match take.originals.get(i).and_then(|v| v.as_ref()) {
                            Some(src) => format!(
                                "Double-click: reset to {:.0} ms",
                                1000. * src.len() as f64 / take.rate
                            ),
                            None => "Drag to stretch".to_owned(),
                        };
                        let pt = pos2(
                            rect.center()
                                .x
                                .clamp(grid.left() + 113., grid.right() - 113.),
                            (rect.top() - 14.).max(grid.top() + 13.),
                        );
                        paint.rect_filled(Rect::from_center_size(pt, vec2(220., 23.)), 4., INK);
                        paint.text(
                            pt,
                            Align2::CENTER_CENTER,
                            info,
                            FontId::proportional(14.),
                            PAPER,
                        );
                    }
                    ui.ctx().set_cursor_icon(match gesture(p) {
                        Gesture::Pitch => CursorIcon::ResizeVertical,
                        Gesture::Pending => CursorIcon::Grab,
                        _ => CursorIcon::ResizeHorizontal,
                    });
                }
                if !take.audio.is_empty() && rect.width() > 8. {
                    for xx in [rect.left() + handle * 0.65, rect.right() - handle * 0.65] {
                        paint.vline(
                            xx,
                            rect.top() + 3. ..=rect.bottom() - 3.,
                            Stroke::new(2., INK),
                        );
                    }
                }
            }
            let points: Vec<_> =
                n.4.iter()
                    .enumerate()
                    .map(|(k, p)| {
                        let f = k as f64 / n.4.len() as f64;
                        pos2(
                            rect.left() + rect.width() * f as f32,
                            y(*p + controls.correction(n, n.0 + (n.1 - n.0) * f).1),
                        )
                    })
                    .collect();
            if n.3 != n.2 || controls.flatten > 0. || controls.center > 0. {
                paint.add(Shape::line(points.clone(), Stroke::new(3., ink)));
                paint.add(Shape::line(points, Stroke::new(1., C::WHITE)));
            } else {
                paint.add(Shape::line(points, Stroke::new(1.5, ink)));
            }
        }
        if let Some((p, valid)) = guide {
            let color = if valid {
                C::from_rgb(255, 203, 97)
            } else {
                C::from_rgb(255, 108, 103)
            };
            painter.vline(p.x, lane.top()..=grid.bottom(), Stroke::new(2., color));
            painter.text(
                pos2(p.x, area.top() + 10.),
                Align2::CENTER_CENTER,
                if valid { "CUT" } else { "Min 25 ms" },
                FontId::proportional(14.),
                color,
            );
        }
        if let Some((i, base, _, Gesture::Pitch)) = self.drag
            && let Some(n) = notes.get_mut(i)
            && res.dragged()
        {
            let delta = res.total_drag_delta().unwrap_or_default().y / 19.;
            dirty = true;
            n.3 = if ui.input(|i| i.modifiers.shift) {
                base - delta * 0.1
            } else {
                (base - delta).round()
            };
            if n.3 > self.top as f32 {
                self.top = (n.3.ceil() as i32 + 1).min(145);
            }
            if n.3 < self.top as f32 - grid.height() / 19. + 1. {
                self.top = (n.3.floor() as i32 + (grid.height() / 19.) as i32 - 2).max(15);
            }
            paint.text(
                pos2(x(n.0), y(n.3) - 12.),
                Align2::LEFT_BOTTOM,
                format!("{:+.0} ct", (n.3 - n.2) * 100.),
                FontId::proportional(14.),
                C::WHITE,
            );
        }
        if let Some((i, mode)) = reset
            && let Some(plan) = take.plan(&notes, i, mode, 0.)
        {
            if self.undo.len() >= 4 {
                self.undo.remove(0);
            }
            self.undo.push((take.clone(), notes.clone()));
            take.apply_warp(&mut notes, i, &plan);
            *shared.state.take.lock().unwrap() = take.clone();
            dirty = true;
        }
        if dirty {
            *shared.state.notes.lock().unwrap() = notes.clone();
        }
        if !res.is_pointer_button_down_on() {
            self.drag = None;
        }
        if time.is_finite() && take.audio.is_empty() {
            paint.vline(x(time), grid.y_range(), Stroke::new(1.5, C::WHITE));
        }
        if notes.is_empty() && take.audio.is_empty() {
            paint.text(
                grid.center(),
                Align2::CENTER_CENTER,
                if rec {
                    "Play a solo vocal in your DAW"
                } else {
                    "Import a vocal file or capture playback from your DAW"
                },
                FontId::proportional(18.),
                C::WHITE,
            );
        }
    }
}

#[test]
fn pitch_and_silence() {
    for hz in [0., 82., 220., 440., 780.] {
        let x: Vec<_> = (0..320)
            .map(|i| {
                (
                    i as f64 / 8000.,
                    (i as f32 * std::f32::consts::TAU * hz / 8000.).sin(),
                )
            })
            .collect();
        if hz == 0. {
            assert!(detect(&x).is_none());
        } else {
            assert!((detect(&x).unwrap() - 69. - 12. * (hz / 440.).log2()).abs() < 0.15);
        }
    }
}
#[test]
fn shift_frequency() {
    for shift in [-24., -17., -5., 0., 4., 17., 24.] {
        let mut f = FreeTone {
            rate: 48000.,
            delay: 864,
            ring: vec![[0.; 2]; 3456],
            period: 48000. / 220.,
            shift,
            ..Default::default()
        };
        let mut last = 0.;
        let mut crossings = 0;
        for i in 0..52800 {
            f.ring[f.write] = [(i as f32 * std::f32::consts::TAU * 220. / 48000.).sin(); 2];
            let v = f.render(true)[0];
            if i >= 4800 && v > 0. && last <= 0. {
                crossings += 1;
            }
            last = v;
            f.write = (f.write + 1) % 3456;
        }
        assert!((crossings as f32 - 220. * 2f32.powf(shift / 12.)).abs() < 1.1);
    }
}

#[test]
fn editor_fonts_cover_labels() {
    let ctx = egui::Context::default();
    setup_type(&ctx);
    ctx.begin_pass(Default::default());
    ctx.fonts_mut(|fonts| {
        assert!(fonts.has_glyphs(
            &FontId::proportional(14.),
            "FreeTone Capture Stop Snap all Reset pitch Bypass Follow Locate Zoom"
        ));
        assert!(fonts.has_glyphs(&FontId::proportional(14.), "ABCDEFG0123456789+-ct"));
    });
    let _ = ctx.end_pass();
}

#[test]
fn editor_layout() {
    let ctx = egui::Context::default();
    setup_type(&ctx);
    let mut roll = Roll::new(Arc::new(Shared::default()));
    for (rec, width, height) in [
        (false, 840., 420.),
        (true, 960., 550.),
        (false, 1400., 800.),
    ] {
        roll.s.capture.store(rec, Relaxed);
        let output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            },
            |ui| {
                resizable_window::ResizableWindow::new("resize")
                    .min_size(vec2(840., 420.))
                    .show(ui, |ui| roll.draw(ui));
            },
        );
        let mut keys = 0;
        let mut version_visible = false;
        for shape in output.shapes {
            match shape.shape {
                Shape::Text(t) => {
                    if t.galley.text() == concat!("v", env!("CARGO_PKG_VERSION")) {
                        version_visible = t.pos.x > width - 65. && t.pos.y < 40.;
                    }
                    assert!(t.galley.text().is_ascii(), "{}", t.galley.text());
                    assert!(t.pos.x + t.galley.size().x <= width, "{}", t.galley.text());
                }
                Shape::Rect(r) if r.rect.size() == vec2(52., 18.) => keys += 1,
                _ => (),
            }
        }
        assert!(version_visible);
        assert!(keys >= 9);
    }
}

fn scroll_bar(ui: &mut Ui, rect: Rect, vertical: bool, value: &mut f32, fraction: f32) -> bool {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("scroll", vertical)),
        Sense::click_and_drag(),
    );
    let axis = |p: Vec2| if vertical { p.y } else { p.x };
    let length = axis(rect.size());
    let thumb = (fraction * length)
        .clamp(24., length.max(24.))
        .min(length * 0.9);
    let travel = length - thumb;
    let mut changed = false;
    if let Some(p) = response.interact_pointer_pos() {
        let at = axis(p - rect.min);
        if response.clicked()
            || (response.drag_started()
                && (at - value.clamp(0., 1.) * travel - thumb / 2.).abs() > thumb / 2.)
        {
            *value = (at - thumb / 2.) / travel;
            changed = true;
        } else if response.dragged() {
            *value += axis(response.drag_delta()) / travel;
            changed = true;
        }
    }
    *value = value.clamp(0., 1.);
    let delta = if vertical { Vec2::Y } else { Vec2::X };
    ui.painter().rect_filled(rect, 6., C::from_rgb(39, 44, 48));
    ui.painter().rect_filled(
        Rect::from_min_size(
            rect.min + delta * (*value * travel),
            rect.size() - delta * travel,
        )
        .shrink(2.),
        5.,
        if response.hovered() || response.dragged() {
            BLUE
        } else {
            C::from_rgb(100, 110, 117)
        },
    );
    changed
}
#[test]
fn contour_controls() {
    let n = (0., 1., 60.2, 60.2, vec![60., 60.4, 60., 60.4]);
    let c = Controls {
        center: 1.,
        flatten: 1.,
        transition: 0.05,
    };
    for t in [0.1, 0.25, 0.6, 0.9] {
        let (p, s) = c.correction(&n, t);
        assert!((p + s - 60.).abs() < 0.001);
    }
    assert_eq!(c.correction(&n, 0.).1, 0.);
}

#[test]
fn drag_waveform_edge() {
    let ctx = egui::Context::default();
    setup_type(&ctx);
    let s = Arc::new(Shared::default());
    *s.state.take.lock().unwrap() = Take {
        start: 0.,
        rate: 8000.,
        original: 8000,
        audio: Arc::new(vec![[0.; 2]; 8000]),
        cuts: vec![0, 8000],
        edited: false,
        originals: vec![],
    };
    let mut roll = Roll::new(s.clone());
    let mut run = |events| {
        ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 550.))),
                ..Default::default()
            },
            |ui| roll.draw(ui),
        )
    };
    let o = run(vec![]);
    let lane = o
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == WAVE => Some(r.rect),
            _ => None,
        })
        .unwrap();
    let p = lane.right_center() - vec2(2., 0.);
    let q = p + vec2(35., 0.);
    let click = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run(vec![Event::PointerMoved(p), click(p, true)]);
    run(vec![Event::PointerMoved(q)]);
    run(vec![click(q, false)]);
    assert!(s.state.take.lock().unwrap().end() > 1.2);
    let space = |pressed, repeat| Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat,
        modifiers: egui::Modifiers::NONE,
    };
    run(vec![space(true, false)]);
    assert!(s.preview.load(Relaxed));
    run(vec![space(true, true)]);
    assert!(s.preview.load(Relaxed));
    run(vec![space(false, false)]);
    run(vec![space(true, false)]);
    assert!(!s.preview.load(Relaxed));
    for y in [lane.top() - 10., lane.center().y] {
        let start = pos2(lane.left() + 12., y);
        run(vec![Event::PointerMoved(start), click(start, true)]);
        assert!(f64::from_bits(s.cursor.load(Relaxed)) < 0.2);
        let end = start + vec2(70., 0.);
        run(vec![Event::PointerMoved(end)]);
        assert!(f64::from_bits(s.cursor.load(Relaxed)) > 0.6);
        run(vec![click(end, false)]);
    }
    *s.state.notes.lock().unwrap() = vec![(0., 1., 69., 69., vec![69.; 100])];
    for point in [
        lane.center(),
        pos2(lane.left() + 28., lane.bottom() + 3. + 4.5 * 19.),
    ] {
        let right = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(vec![Event::PointerMoved(point), right(true)]);
        run(vec![right(false)]);
    }
    assert_eq!(s.state.notes.lock().unwrap().len(), 3);
    assert_eq!(s.state.take.lock().unwrap().cuts.len(), 4);
    let undo_key = |pressed, repeat| Event::Key {
        key: egui::Key::Z,
        physical_key: Some(egui::Key::Z),
        pressed,
        repeat,
        modifiers: egui::Modifiers::CTRL,
    };
    let audio = s.state.take.lock().unwrap().audio.clone();
    run(vec![undo_key(true, false)]);
    assert_eq!(s.state.notes.lock().unwrap().len(), 2);
    assert_eq!(s.state.take.lock().unwrap().cuts.len(), 3);
    assert_eq!(s.state.take.lock().unwrap().audio, audio);
    run(vec![undo_key(true, true)]);
    run(vec![undo_key(false, false)]);
    assert_eq!(s.state.notes.lock().unwrap().len(), 2);
    let split_at = pos2(lane.left() + 28., lane.bottom() + 3. + 4.5 * 19.);
    for pressed in [true, false] {
        run(vec![
            Event::PointerMoved(split_at),
            Event::PointerButton {
                pos: split_at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(s.state.notes.lock().unwrap().len(), 3);
    let p = pos2(lane.left() + 14., lane.bottom() + 3. + 4.5 * 19.);
    run(vec![Event::PointerMoved(p), click(p, true)]);
    let q = p + vec2(0., 15. * 19.);
    run(vec![Event::PointerMoved(q)]);
    run(vec![click(q, false)]);
    assert_eq!(s.state.notes.lock().unwrap()[0].3, 54.);
    // Move the middle slice, resize its two edges, then undo the last resize.
    let yg = run(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r)
                if r.fill == BLUE
                    && r.rect.height() == 16.
                    && r.rect.contains(pos2(lane.left() + 42., r.rect.center().y)) =>
            {
                Some(r.rect.center().y)
            }
            _ => None,
        })
        .unwrap();
    for (dx, start, end) in [(6., 28., 57.5), (-5., 34., 63.5), (8., 29., 63.5)] {
        let px = if dx == 6. {
            42.
        } else if dx < 0. {
            start + 2.
        } else {
            end - 2.
        };
        let from = pos2(lane.left() + px, yg);
        let to = from + vec2(dx, 1.);
        run(vec![Event::PointerMoved(from), click(from, true)]);
        run(vec![Event::PointerMoved(to)]);
        run(vec![click(to, false)]);
        let notes = s.state.notes.lock().unwrap();
        let note = &notes[1];
        let left = if dx == 8. { start } else { start + dx };
        let right = if dx < 0. { end } else { end + dx };
        assert!((note.0 * 115. - left as f64).abs() < 0.1, "{:?}", note);
        assert!((note.1 * 115. - right as f64).abs() < 0.1);
        assert_eq!(note.3, 69.);
    }
    let undo = run(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Undo" => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .unwrap();
    run(vec![Event::PointerMoved(undo), click(undo, true)]);
    run(vec![click(undo, false)]);
    assert!((s.state.notes.lock().unwrap()[1].1 * 115. - 63.5).abs() < 0.1);
    s.state.notes.lock().unwrap()[1].3 = 68.;
    // Separate this double-click from the earlier Undo button click.
    for _ in 0..40 {
        run(vec![]);
    }
    let left_edge = pos2(lane.left() + 31., yg + 19.);
    for _ in 0..2 {
        run(vec![Event::PointerMoved(left_edge), click(left_edge, true)]);
        run(vec![click(left_edge, false)]);
    }
    {
        let ns = s.state.notes.lock().unwrap();
        assert!(((ns[1].1 - ns[1].0) * 115. - 29.5).abs() < 0.1);
        assert_eq!(ns[1].3, 68.);
    }
    run(vec![undo_key(true, false)]);
    let ns = s.state.notes.lock().unwrap();
    assert!(((ns[1].1 - ns[1].0) * 115. - 34.5).abs() < 0.1);
    assert_eq!(ns[1].3, 68.);
}

#[cfg(test)]
#[path = "preview.rs"]
mod preview;

fn push_pitch(notes: &mut Vec<Note>, t: f64, hop: f64, p: f32) {
    if let Some(n) = notes
        .last_mut()
        .filter(|n| t - n.1 < 0.025 && (n.2 - p).abs() < 0.85)
    {
        n.1 = t + hop;
        n.4.push(p);
        n.2 += (p - n.2) / n.4.len() as f32;
        n.3 = n.2;
    } else {
        if notes.last().is_some_and(|n| n.4.len() < 4) {
            notes.pop();
        }
        notes.push((t, t + hop, p, p, vec![p]));
    }
}

pub(super) fn analyze_file(
    take: &Take,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<Vec<Note>, String> {
    let mut notes = Vec::new();
    let mut window = VecDeque::with_capacity(320);
    let step = (take.rate / 8000.).round().max(1.) as usize;
    let hop = 80. * step as f64 / take.rate;
    for (i, chunk) in take.audio.chunks_exact(step).enumerate() {
        if i % 800 == 0 {
            if cancel.load(Relaxed) {
                return Err("Cancelled".into());
            }
            progress.store(50 + (i * step * 50 / take.audio.len()) as u32, Relaxed);
        }
        let sample = chunk.iter().map(|v| v[0]).sum::<f32>() / step as f32;
        window.push_back((take.at((i + 1) * step - 1), sample));
        if window.len() == 320 {
            let t = window[160].0;
            if let Some(p) = detect(window.make_contiguous()) {
                push_pitch(&mut notes, t, hop, p);
            }
            window.drain(..80);
        }
    }
    progress.store(100, Relaxed);
    Ok(notes)
}

#[test]
#[ignore = "requires target/check.wav"]
fn import_click_through() {
    let ctx = egui::Context::default();
    setup_type(&ctx);
    let shared = Arc::new(Shared::default());
    let mut roll = Roll::new(shared.clone());
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/import-fixture");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy("target/check.wav", dir.join("test.wav")).unwrap();
    roll.import.browser.test_path = Some(dir.join("test.wav"));
    let dest = dir.join(format!("export-{}.wav", std::process::id()));
    roll.export.picker.test_path = Some(dest.clone());
    let mut run = |events| {
        ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840., 420.))),
                ..Default::default()
            },
            |ui| {
                resizable_window::ResizableWindow::new("resize")
                    .min_size(vec2(840., 420.))
                    .show(ui, |u| roll.draw(u));
            },
        )
    };
    for label in ["Import", "Cancel", "Import", "Import"] {
        for _ in 0..5 {
            run(vec![]);
        }
        let output = run(vec![]);
        let p = output
            .shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().trim() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        for pressed in [true, false] {
            run(vec![
                Event::PointerMoved(p),
                Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        run(vec![]);
        if !shared.state.take.lock().unwrap().audio.is_empty() {
            break;
        }
    }
    assert_eq!(shared.state.take.lock().unwrap().audio.len(), 48000);
    for _ in 0..4 {
        run(vec![]);
    }
    let point = run(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Export" => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        })
        .unwrap();
    for pressed in [true, false] {
        run(vec![
            Event::PointerMoved(point),
            Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    for _ in 0..200 {
        run(vec![]);
        if dest.is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    assert_eq!(hound::WavReader::open(&dest).unwrap().duration(), 48000);
    std::fs::remove_file(dest).unwrap();
}
