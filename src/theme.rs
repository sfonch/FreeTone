use egui::{Color32 as C, *};
pub const BLUE: C = C::from_rgb(145, 193, 220);
pub const GOLD: C = C::from_rgb(242, 188, 115);
pub const INK: C = C::from_rgb(22, 25, 28);
pub const PAPER: C = C::from_rgb(232, 235, 236);
pub const WAVE: C = C::from_rgb(36, 47, 55);
pub const DIM: C = C::from_rgb(166, 175, 182);
pub const PANEL: C = C::from_rgb(40, 44, 48);

pub fn button(label: &str, width: f32, accent: Option<C>) -> impl Widget + '_ {
    move |ui: &mut Ui| {
        let (r, res) = ui.allocate_exact_size(vec2(width, 29.), Sense::click());
        let res = res.on_hover_cursor(CursorIcon::PointingHand);
        res.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        let p = ui.painter();
        let pressed = res.is_pointer_button_down_on();
        let hot = res.hovered() || res.has_focus();
        let bg = if pressed {
            INK
        } else if hot {
            C::from_rgb(76, 83, 89)
        } else if accent.is_some() {
            C::from_rgb(30, 34, 38)
        } else {
            C::from_rgb(55, 60, 65)
        };
        let fg = accent.unwrap_or(PAPER);
        p.rect_filled(r, 4., C::from_rgb(14, 16, 18));
        let face = r
            .shrink(1.)
            .translate(vec2(0., if pressed { 1. } else { 0. }));
        p.rect_filled(face, 3., bg);
        p.hline(
            face.left() + 2. ..=face.right() - 2.,
            face.top() + 0.5,
            Stroke::new(1., C::from_white_alpha(if pressed { 0 } else { 28 })),
        );
        if res.has_focus() {
            p.rect_stroke(r, 4., Stroke::new(1., BLUE), StrokeKind::Inside);
        }
        let center = face.center();
        let mut title = label;
        let mut x = 0.;
        match label {
            "Play" | "Home" => {
                title = "";
                let sign = if label == "Play" { 1. } else { -1. };
                let a = center + vec2(1., 0.);
                p.add(Shape::convex_polygon(
                    vec![
                        a + vec2(-4. * sign, -6.),
                        a + vec2(6. * sign, 0.),
                        a + vec2(-4. * sign, 6.),
                    ],
                    fg,
                    Stroke::NONE,
                ));
                if label == "Home" {
                    p.vline(a.x - 7., a.y - 6. ..=a.y + 6., Stroke::new(2., fg));
                }
            }
            "Pause" => {
                title = "";
                for dx in [-3., 3.] {
                    p.vline(
                        center.x + dx,
                        center.y - 6. ..=center.y + 6.,
                        Stroke::new(3., fg),
                    );
                }
            }
            "Capture" | "Stop" => {
                x = 7.;
                let pt = pos2(face.left() + 13., center.y);
                let red = C::from_rgb(249, 112, 94);
                if label == "Stop" {
                    p.rect_filled(Rect::from_center_size(pt, Vec2::splat(9.)), 1., red);
                } else {
                    p.circle_filled(pt, 4.5, red);
                }
            }
            "Follow" | "Bypass" | "Slice" => {
                x = 6.;
                let pt = pos2(face.left() + 9., center.y);
                p.circle_filled(pt, 3., accent.unwrap_or(INK));
            }
            _ => {}
        }
        if !title.is_empty() {
            p.text(
                center + vec2(x, 0.),
                Align2::CENTER_CENTER,
                title,
                FontId::proportional(14.),
                fg,
            );
        }
        res
    }
}

pub fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(110., 30.), Sense::hover());
    let p = ui.painter();
    for (i, h) in [5., 10., 7., 4., 8.].iter().enumerate() {
        p.vline(
            r.left() + 3. + i as f32 * 4.,
            r.center().y - h..=r.center().y + h,
            Stroke::new(2.5, BLUE),
        );
    }
    p.text(
        r.left_center() + vec2(27., 0.),
        Align2::LEFT_CENTER,
        "FreeTone",
        FontId::proportional(19.),
        PAPER,
    );
}

pub fn clock(ui: &mut Ui, t: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(114., 30.), Sense::hover());
    let ms = (t.abs() * 1000.) as u64;
    let p = ui.painter();
    p.rect_filled(r, 3., INK);
    p.rect_stroke(
        r,
        3.,
        Stroke::new(1., C::from_black_alpha(90)),
        StrokeKind::Inside,
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        format!(
            "{}{:02}:{:02}.{:03}",
            if t < 0. { "-" } else { "" },
            ms / 60000,
            ms / 1000 % 60,
            ms % 1000
        ),
        FontId::monospace(15.),
        BLUE,
    );
}

pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(11., 28.), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        Stroke::new(1., C::from_white_alpha(26)),
    );
}

pub fn strip(ui: &mut Ui, label: &str, hint: &str, value: &mut u32, ms: bool, width: f32) {
    let max = if ms { 150 } else { 100 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 35.), Sense::hover());
    let response = ui.interact(
        Rect::from_min_max(rect.min + vec2(0., 19.), rect.max),
        ui.scope_id().with(label),
        Sense::click_and_drag(),
    );
    let response = response
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text(hint);
    let rail = rect.shrink2(vec2(5., 0.));
    if let Some(pos) = response.interact_pointer_pos() {
        *value = (((pos.x - rail.left()) / rail.width()).clamp(0., 1.) * max as f32).round() as u32;
    }
    if response.double_clicked() {
        *value = 0;
    }
    let value_rect = Rect::from_min_size(rail.right_top() - vec2(54., 0.), vec2(54., 17.));
    let old = ui.spacing().interact_size;
    ui.spacing_mut().interact_size = vec2(40., 17.);
    ui.place(
        value_rect,
        DragValue::new(value)
            .range(0..=max)
            .suffix(if ms { " ms" } else { "%" })
            .speed(0.5),
    );
    ui.spacing_mut().interact_size = old;
    let p = ui.painter();
    let y = rect.bottom() - 7.;
    let x = rail.left() + rail.width() * (*value as f32 / max as f32);
    p.text(
        rail.left_top(),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(14.),
        PAPER,
    );
    p.hline(rail.x_range(), y, Stroke::new(4., INK));
    p.hline(rail.left()..=x, y, Stroke::new(2., BLUE));
    let thumb = Rect::from_center_size(pos2(x, y), vec2(8., 12.));
    p.rect_filled(thumb.expand(1.), 2., INK);
    p.rect_filled(
        thumb,
        1.,
        if response.hovered() {
            C::WHITE
        } else {
            C::from_rgb(178, 185, 190)
        },
    );
    p.vline(x, y - 4. ..=y + 4., Stroke::new(1., PANEL));
}

pub fn zoom_control(ui: &mut Ui, z: &mut f32) {
    let (r, response) = ui.allocate_exact_size(vec2((ui.available_width() - 56.).clamp(68., 118.), 29.), Sense::click_and_drag());
    let response = response
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Horizontal zoom. Double-click to reset");
    let l = r.left() + 44.;
    let range = r.right() - l - 5.;
    if let Some(at) = response.interact_pointer_pos() {
        *z = 35. * 12f32.powf(((at.x - l) / range).clamp(0., 1.));
    }
    if response.double_clicked() {
        *z = 115.;
    }
    let p = ui.painter();
    let y = r.center().y;
    p.text(
        r.left_center() + vec2(4., 0.),
        Align2::LEFT_CENTER,
        "Zoom",
        FontId::proportional(14.),
        PAPER,
    );
    let x = l + range * (*z / 35.).log(12.);
    p.hline(l..=l + range, y, Stroke::new(4., INK));
    p.hline(l..=x, y, Stroke::new(2., BLUE));
    p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(7., 12.)), 1., PAPER);
    p.vline(x, y - 4. ..=y + 4., Stroke::new(1., PANEL));
}
