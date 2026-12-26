use super::*;
#[test]
#[ignore]
fn preview() {
    let ctx = egui::Context::default();
    setup_type(&ctx);
    let s = Arc::new(Shared::default());
    let mut roll = Roll::new(s.clone());
    s.cursor.store(2.35f64.to_bits(), Relaxed);
    roll.top = 70;
    s.state.center.store(68, Relaxed);
    s.state.flatten.store(23, Relaxed);
    s.state.transition.store(35, Relaxed);
    let mut data = vec![[0.; 2]; 64000];
    let mut t = 0.3;
    for (i, n) in [
        60., 62., 61., 63., 65., 62., 60., 58., 60., 59., 62., 63., 65., 64.,
    ]
    .into_iter()
    .enumerate()
    {
        let end = t + [0.5, 0.35, 0.8, 0.4][i % 4];
        let from = (t * 8000.) as usize;
        let to = (end * 8000.) as usize;
        for j in from..to.min(64000) {
            let u = (j - from) as f32 / (to - from) as f32;
            let v = (j as f32 * 1.742).sin();
            data[j] = [v
                * (0.5 + 0.34 * (j as f32 * 0.006).sin())
                * (1. - u).sqrt()
                * (u * 18.).min(1.)
                * (0.4 + 0.6 * (j as f32 * 0.0123).sin().abs()); 2];
        }
        s.state.notes.lock().unwrap().push((
            t,
            end,
            n,
            if i % 4 == 1 { n + 1. } else { n },
            (0..45)
                .map(|j| {
                    n + (j as f32 * 0.43 + i as f32).sin() * 0.11 + 0.42 * (-(j as f32) / 6.).exp()
                })
                .collect(),
        ));
        t = end + 0.025;
    }
    *s.state.take.lock().unwrap() = Take {
        start: 0.,
        rate: 8000.,
        original: 64000,
        audio: Arc::new(data),
        cuts: vec![0, 64000],
        edited: false,
        originals: vec![],
    };
    let (w, h) = (960usize, 550usize);
    let out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32))),
            ..Default::default()
        },
        |ui| {
            resizable_window::ResizableWindow::new("resize")
                .min_size(vec2(840., 420.))
                .show(ui, |ui| roll.draw(ui));
        },
    );
    let mut bytes = vec![0u8; 54 + 3 * w * h];
    bytes[..2].copy_from_slice(b"BM");
    for (i, v) in [
        (2, 54 + 3 * w * h),
        (10, 54),
        (14, 40),
        (18, w),
        (22, h),
        (26, 1),
        (28, 24),
    ] {
        bytes[i..i + 4].copy_from_slice(&(v as u32).to_le_bytes());
    }
    let egui::ImageData::Color(tex) = &out.textures_delta.set[&TextureId::Managed(0)][0].image;
    for item in ctx.tessellate(out.shapes, 1.) {
        let egui::epaint::Primitive::Mesh(mesh) = item.primitive else {
            continue;
        };
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[tri[i] as usize]);
            let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(item.clip_rect);
            let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
            let det = cross(b.pos - a.pos, c.pos - a.pos);
            if det.abs() < 1e-6 {
                continue;
            }
            for y in bounds.top() as usize..(bounds.bottom().ceil() as usize).min(h) {
                for x in bounds.left() as usize..(bounds.right().ceil() as usize).min(w) {
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5) - a.pos;
                    let v = cross(p, c.pos - a.pos) / det;
                    let u = cross(b.pos - a.pos, p) / det;
                    let z = 1. - v - u;
                    if z < 0. || v < 0. || u < 0. {
                        continue;
                    }
                    let uv = a.uv.to_vec2() * z + b.uv.to_vec2() * v + c.uv.to_vec2() * u;
                    let alpha = tex.pixels[(uv.y * tex.size[1] as f32) as usize * tex.size[0]
                        + (uv.x * tex.size[0] as f32) as usize]
                        .a() as f32
                        / 255.;
                    let col = |i: usize| {
                        alpha
                            * (a.color[i] as f32 * z
                                + b.color[i] as f32 * v
                                + c.color[i] as f32 * u)
                    };
                    for j in 0..3 {
                        let k = 54 + ((h - 1 - y) * w + x) * 3 + j;
                        bytes[k] = (col(2 - j) + bytes[k] as f32 * (1. - col(3) / 255.)) as u8;
                    }
                }
            }
        }
    }
    std::fs::write("target/preview.bmp", bytes).unwrap();
}
