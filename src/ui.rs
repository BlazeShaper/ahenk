//! Arayüz (egui): Kitaplık, Ses Haritası, Çalıyor.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Key, Margin, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2,
};
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::core::{now_secs, Core, Mode, Tekrar, EQ_PRESETS};
use crate::dil::{sarki, t};
use crate::platform;
use crate::tf;


/// Tema renkleri (Ayarlar'dan değişir)
#[derive(Clone, Copy)]
pub struct Tema {
    pub bg: Color32,
    pub card: Color32,
    pub card2: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub light: bool,
}

pub const VURGULAR: [(&str, Color32); 6] = [
    ("Mercan", Color32::from_rgb(0xff, 0x8a, 0x5c)),
    ("Mavi", Color32::from_rgb(0x4f, 0x9d, 0xff)),
    ("Yeşil", Color32::from_rgb(0x3c, 0xcf, 0x8e)),
    ("Mor", Color32::from_rgb(0xa8, 0x6a, 0xf0)),
    ("Pembe", Color32::from_rgb(0xf0, 0x60, 0x8a)),
    ("Kehribar", Color32::from_rgb(0xf0, 0xa8, 0x30)),
];

pub const TEMALAR: [&str; 3] = ["Koyu", "AMOLED siyah", "Açık"];

static TEMA: std::sync::RwLock<Tema> = std::sync::RwLock::new(Tema {
    bg: Color32::from_rgb(0x0f, 0x0c, 0x17),
    card: Color32::from_rgb(0x1b, 0x16, 0x27),
    card2: Color32::from_rgb(0x27, 0x20, 0x38),
    accent: Color32::from_rgb(0xff, 0x8a, 0x5c),
    accent_text: Color32::from_rgb(0xff, 0x8a, 0x5c),
    on_accent: Color32::from_rgb(0x0f, 0x0c, 0x17),
    text: Color32::from_rgb(0xef, 0xe9, 0xf7),
    dim: Color32::from_rgb(0x9a, 0x90, 0xad),
    light: false,
});

fn tm() -> Tema {
    *TEMA.read().unwrap()
}

fn vurgu_yazisi(renk: Color32, acik: bool) -> Color32 {
    if acik { lerp_color(renk, Color32::BLACK, 0.5) } else { renk }
}

fn make_tema(tema: u8, vurgu: u8) -> Tema {
    let accent = VURGULAR[(vurgu as usize).min(VURGULAR.len() - 1)].1;
    let koyu = Color32::from_rgb(0x1d, 0x17, 0x24);
    let accent_text = vurgu_yazisi(accent, tema == 2);
    match tema {
        1 => Tema {
            bg: Color32::BLACK,
            card: Color32::from_rgb(0x0e, 0x0b, 0x14),
            card2: Color32::from_rgb(0x1c, 0x17, 0x27),
            accent,
            accent_text,
            on_accent: Color32::BLACK,
            text: Color32::from_rgb(0xef, 0xe9, 0xf7),
            dim: Color32::from_rgb(0x94, 0x8a, 0xa6),
            light: false,
        },
        2 => Tema {
            bg: Color32::from_rgb(0xf6, 0xf3, 0xf8),
            card: Color32::WHITE,
            card2: Color32::from_rgb(0xea, 0xe4, 0xf0),
            accent,
            accent_text,
            on_accent: koyu,
            text: koyu,
            dim: Color32::from_rgb(0x6d, 0x64, 0x79),
            light: true,
        },
        _ => Tema {
            bg: Color32::from_rgb(0x0f, 0x0c, 0x17),
            card: Color32::from_rgb(0x1b, 0x16, 0x27),
            card2: Color32::from_rgb(0x27, 0x20, 0x38),
            accent,
            accent_text,
            on_accent: Color32::from_rgb(0x0f, 0x0c, 0x17),
            text: Color32::from_rgb(0xef, 0xe9, 0xf7),
            dim: Color32::from_rgb(0x9a, 0x90, 0xad),
            light: false,
        },
    }
}

const AMBER: Color32 = Color32::from_rgb(0xff, 0xc4, 0x5c);
const PINK: Color32 = Color32::from_rgb(0xf0, 0x60, 0x8a);
const PURPLE: Color32 = Color32::from_rgb(0xa8, 0x6a, 0xf0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Kitaplik,
    Harita,
    Caliyor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sort {
    Az,
    Sanatci,
    Yeni,
    Cok,
    Unutulan,
    Favori,
    Klasor,
}

impl Sort {
    const ALL: [Sort; 7] = [Sort::Az, Sort::Sanatci, Sort::Klasor, Sort::Yeni, Sort::Cok, Sort::Unutulan, Sort::Favori];
    fn name(self) -> &'static str {
        t(match self {
            Sort::Az => "A-Z",
            Sort::Sanatci => "Sanatçı",
            Sort::Yeni => "Yeni eklenen",
            Sort::Cok => "En çok çalınan",
            Sort::Unutulan => "Unutulanlar",
            Sort::Favori => "Favoriler",
            Sort::Klasor => "Klasör",
        })
    }
}

pub struct App {
    core: Arc<Core>,
    tab: Tab,
    sort: Sort,
    search: String,
    view: Vec<String>,
    view_key: (u64, Sort, String, u64),
    viz: Vec<f32>,
    bands: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    fft_buf: Vec<Complex<f32>>,
    perm_ok: bool,
    perm_check: Instant,
    perm_requested: bool,
    map_path: Vec<Pos2>,
    map_press: Option<Pos2>,
    seek_drag: Option<f32>,
    t0: Instant,
    stats_version: u64,
    insets: (f32, f32),
    insets_check: Instant,
    /// kapak dokusu (yol, doku)
    cover_tex: Option<(String, Option<egui::TextureHandle>)>,
    /// uzun basılan şarkı için eylem menüsü
    sheet: Option<String>,
    sheet_mode: SheetMode,
    input: String,
    input2: String,
    input3: String,
    lib_view: LibView,
    tema_key: (u8, u8),
    /// "Seç ve sil" modu: seçili şarkı yolları (None = mod kapalı)
    secim: Option<std::collections::HashSet<String>>,
    /// silme onayı bekleyen şarkılar
    silinecek: Vec<String>,
}

#[derive(Clone, PartialEq)]
enum SheetMode {
    Ana,
    ListeyeEkle,
    YeniListe,
    Etiket,
    KuyruguKaydet,
    Sil,
}

#[derive(Clone, PartialEq)]
enum LibView {
    Sarkilar,
    Listeler,
    Liste(String),
}

fn setup_style(ctx: &egui::Context) {
    // Android sistem yazı tipi (Roboto) + egui varsayılanları (emoji/ikon) yedek olarak
    let mut fonts = egui::FontDefinitions::default();
    for p in ["/system/fonts/Roboto-Regular.ttf", "/system/fonts/RobotoStatic-Regular.ttf", "/system/fonts/GoogleSans-Regular.ttf"] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts.font_data.insert("sistem".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "sistem".into());
            break;
        }
    }
    for p in ["/system/fonts/Roboto-Medium.ttf", "/system/fonts/RobotoStatic-Medium.ttf"] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts.font_data.insert("kalin".into(), Arc::new(egui::FontData::from_owned(bytes)));
            let mut fam = vec!["kalin".to_string()];
            fam.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
            fonts.families.insert(FontFamily::Name("kalin".into()), fam);
            break;
        }
    }
    if !fonts.families.contains_key(&FontFamily::Name("kalin".into())) {
        let fam = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name("kalin".into()), fam);
    }
    // yedek yazı tipleri: semboller, Arapça, İbranice, CJK (varsa)
    for (k, p) in [
        ("sembol", "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf"),
        ("sembol2", "/system/fonts/NotoSansSymbols-Regular-Subsetted2.ttf"),
        ("arapca", "/system/fonts/NotoNaskhArabic-Regular.ttf"),
        ("ibranice", "/system/fonts/NotoSansHebrew-Regular.ttf"),
        ("cjk", "/system/fonts/NotoSansCJK-Regular.ttc"),
        ("cjk2", "/system/fonts/DroidSansFallbackFull.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts.font_data.insert(k.into(), Arc::new(egui::FontData::from_owned(bytes)));
            for fam in [FontFamily::Proportional, FontFamily::Name("kalin".into())] {
                if let Some(v) = fonts.families.get_mut(&fam) {
                    v.push(k.into());
                }
            }
        }
    }
    ctx.set_fonts(fonts);
    apply_style(ctx);
}

fn apply_style(ctx: &egui::Context) {

    ctx.global_style_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Heading, FontId::new(26.0, FontFamily::Name("kalin".into())));
        s.text_styles.insert(Body, FontId::new(17.0, FontFamily::Proportional));
        s.text_styles.insert(Button, FontId::new(16.0, FontFamily::Proportional));
        s.text_styles.insert(Small, FontId::new(13.0, FontFamily::Proportional));
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 9.0);
        s.spacing.interact_size.y = 48.0;
        s.spacing.slider_width = 220.0;
        let v = &mut s.visuals;
        *v = if tm().light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = tm().bg;
        v.window_fill = tm().card;
        v.extreme_bg_color = tm().card2;
        v.override_text_color = Some(tm().text);
        v.selection.bg_fill = tm().accent.linear_multiply(0.5);
        v.selection.stroke = Stroke::new(1.0, tm().accent_text);
        v.widgets.inactive.weak_bg_fill = tm().card2;
        v.widgets.inactive.bg_fill = tm().card2;
        v.widgets.inactive.corner_radius = CornerRadius::same(20);
        v.widgets.hovered.weak_bg_fill = tm().card2;
        v.widgets.hovered.corner_radius = CornerRadius::same(20);
        v.widgets.active.weak_bg_fill = tm().accent.linear_multiply(0.6);
        v.widgets.active.corner_radius = CornerRadius::same(20);
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, tm().accent.linear_multiply(0.5));
        v.widgets.noninteractive.bg_stroke = Stroke::NONE;
        v.slider_trailing_fill = true;
    });
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, core: Arc<Core>) -> App {
        let tema_key = {
            let c = core.ctrl.lock().unwrap();
            (c.tema, c.vurgu)
        };
        *TEMA.write().unwrap() = make_tema(tema_key.0, tema_key.1);
        setup_style(&cc.egui_ctx);
        let perm_ok = platform::has_audio_permission();
        if perm_ok {
            core.start_workers();
        }
        let fft = FftPlanner::new().plan_fft_forward(crate::engine::VIZ_LEN);
        App {
            core,
            tab: Tab::Kitaplik,
            sort: Sort::Az,
            search: String::new(),
            view: Vec::new(),
            view_key: (0, Sort::Az, String::new(), 0),
            viz: Vec::new(),
            bands: vec![0.0; 56],
            fft,
            fft_buf: vec![Complex::new(0.0, 0.0); crate::engine::VIZ_LEN],
            perm_ok,
            perm_check: Instant::now(),
            perm_requested: false,
            map_path: Vec::new(),
            map_press: None,
            seek_drag: None,
            t0: Instant::now(),
            stats_version: 0,
            insets: (32.0, 45.0),
            insets_check: Instant::now() - std::time::Duration::from_secs(10),
            cover_tex: None,
            sheet: None,
            sheet_mode: SheetMode::Ana,
            input: String::new(),
            input2: String::new(),
            input3: String::new(),
            lib_view: LibView::Sarkilar,
            tema_key,
            secim: None,
            silinecek: Vec::new(),
        }
    }

    fn refresh_view(&mut self) {
        let ver = self.core.lib_version.load(Relaxed);
        let key = (ver, self.sort, self.search.clone(), self.stats_version);
        if key == self.view_key {
            return;
        }
        self.view_key = key;
        let stats = self.core.ctrl.lock().unwrap().stats.clone();
        let lib = self.core.lib.read().unwrap();
        let q = self.search.to_lowercase();
        let mut v: Vec<&crate::library::Track> = lib
            .tracks
            .iter()
            .filter(|t| {
                q.is_empty()
                    || t.title.to_lowercase().contains(&q)
                    || t.artist.to_lowercase().contains(&q)
                    || t.album.to_lowercase().contains(&q)
                    || t.folder().to_lowercase().contains(&q)
            })
            .collect();
        let st = |p: &str| stats.get(p).cloned().unwrap_or_default();
        match self.sort {
            Sort::Az => v.sort_by_key(|t| t.title.to_lowercase()),
            Sort::Sanatci => v.sort_by_key(|t| (t.artist.to_lowercase(), t.album.to_lowercase(), t.title.to_lowercase())),
            Sort::Yeni => v.sort_by_key(|t| std::cmp::Reverse(t.mtime)),
            Sort::Cok => {
                v.retain(|t| st(&t.path).plays > 0);
                v.sort_by_key(|t| std::cmp::Reverse(st(&t.path).plays))
            }
            Sort::Unutulan => {
                // hiç çalınmamışlar ve uzun süredir çalınmayanlar; çok atlananlar sona
                let now = now_secs();
                v.sort_by_key(|t| {
                    let s = st(&t.path);
                    let age = if s.last == 0 { u64::MAX / 2 } else { now.saturating_sub(s.last) };
                    (s.skips.min(5), std::cmp::Reverse(age))
                })
            }
            Sort::Favori => v.retain(|t| st(&t.path).fav),
            Sort::Klasor => v.sort_by_key(|t| (t.folder().to_lowercase(), t.title.to_lowercase())),
        }
        self.view = v.iter().map(|t| t.path.clone()).collect();
    }

    /// Çalan parçanın kapağını egui dokusu olarak getir
    fn cover(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let path = self.core.status().path.lock().unwrap().clone();
        if let Some((p, t)) = &self.cover_tex {
            if *p == path {
                return t.clone();
            }
        }
        let (_, bytes) = self.core.current_cover();
        let tex = bytes.and_then(|b| {
            let img = image::load_from_memory(&b).ok()?;
            let img = img.resize_to_fill(512, 512, image::imageops::FilterType::Triangle).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ctx.load_texture("kapak", ci, egui::TextureOptions::LINEAR))
        });
        self.cover_tex = Some((path, tex.clone()));
        tex
    }

    fn update_spectrum(&mut self) {
        let st = self.core.status();
        st.viz_snapshot(&mut self.viz);
        if self.viz.len() != crate::engine::VIZ_LEN {
            return;
        }
        let n = self.viz.len();
        for (i, s) in self.viz.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos();
            self.fft_buf[i] = Complex::new(s * w, 0.0);
        }
        self.fft.process(&mut self.fft_buf);
        let rate = st.out_rate.load(Relaxed) as f32;
        let nb = self.bands.len();
        let playing = st.playing.load(Relaxed);
        for b in 0..nb {
            let f0 = 40.0 * (16000.0f32 / 40.0).powf(b as f32 / nb as f32);
            let f1 = 40.0 * (16000.0f32 / 40.0).powf((b + 1) as f32 / nb as f32);
            let i0 = ((f0 / rate * n as f32) as usize).max(1);
            let i1 = ((f1 / rate * n as f32) as usize).max(i0 + 1).min(n / 2);
            let mut m = 0.0f32;
            for i in i0..i1 {
                m = m.max(self.fft_buf[i].norm());
            }
            let db = 20.0 * (m / (n as f32 / 4.0) + 1e-9).log10();
            // yüksek frekansları hafifçe öne çıkar
            let tilt = 3.0 * (b as f32 / nb as f32);
            let v = if playing { ((db + tilt + 62.0) / 58.0).clamp(0.0, 1.0) } else { 0.0 };
            let cur = &mut self.bands[b];
            *cur = if v > *cur { *cur * 0.4 + v * 0.6 } else { *cur * 0.86 + v * 0.14 };
        }
    }
}

// ------------------------------------------------------------------ yardımcılar

fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// tempo (0..1) → mor → mercan → kehribar
fn tempo_color(t: f32) -> Color32 {
    if t < 0.5 {
        lerp_color(PURPLE, PINK, t * 2.0)
    } else {
        lerp_color(tm().accent, AMBER, (t - 0.5) * 2.0)
    }
}

fn text_one_line(ui: &Ui, s: &str, size: f32, color: Color32, width: f32, bold: bool) -> Arc<egui::Galley> {
    let fam = if bold { FontFamily::Name("kalin".into()) } else { FontFamily::Proportional };
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), FontId::new(size, fam), color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// Dokuyu daire şeklinde çiz (üçgen yelpazesi)
fn paint_circle_image(p: &egui::Painter, tex: egui::TextureId, c: Pos2, r: f32, tint: Color32) {
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.colored_vertex(c, tint);
    mesh.vertices[0].uv = pos2(0.5, 0.5);
    let n = 72;
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let (sn, cs) = a.sin_cos();
        mesh.vertices.push(egui::epaint::Vertex { pos: c + vec2(cs, sn) * r, uv: pos2(0.5 + cs * 0.5, 0.5 + sn * 0.5), color: tint });
        if i > 0 {
            mesh.add_triangle(0, i as u32, i as u32 + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

fn paint_play(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![pos2(c.x - r * 0.45, c.y - r * 0.6), pos2(c.x + r * 0.6, c.y), pos2(c.x - r * 0.45, c.y + r * 0.6)];
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}
fn paint_pause(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let w = r * 0.28;
    p.rect_filled(Rect::from_center_size(pos2(c.x - r * 0.3, c.y), vec2(w, r * 1.15)), CornerRadius::same(2), col);
    p.rect_filled(Rect::from_center_size(pos2(c.x + r * 0.3, c.y), vec2(w, r * 1.15)), CornerRadius::same(2), col);
}
fn paint_skip(p: &egui::Painter, c: Pos2, r: f32, col: Color32, forward: bool) {
    let s = if forward { 1.0 } else { -1.0 };
    let pts = vec![pos2(c.x - s * r * 0.5, c.y - r * 0.5), pos2(c.x + s * r * 0.35, c.y), pos2(c.x - s * r * 0.5, c.y + r * 0.5)];
    p.add(Shape::convex_polygon(if forward { pts } else { pts.into_iter().rev().collect() }, col, Stroke::NONE));
    p.rect_filled(Rect::from_center_size(pos2(c.x + s * r * 0.45, c.y), vec2(r * 0.16, r * 1.0)), CornerRadius::same(1), col);
}

fn icon_button(ui: &mut Ui, size: f32, draw: impl FnOnce(&egui::Painter, Pos2, f32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), size * 0.5, tm().card2);
    }
    draw(ui.painter(), rect.center(), size * 0.4);
    resp
}

fn chip(ui: &mut Ui, text: &str, on: bool) -> egui::Response {
    let fill = if on { tm().accent } else { tm().card2 };
    let col = if on { tm().on_accent } else { tm().text };
    ui.add(egui::Button::new(RichText::new(text).color(col).size(15.0)).fill(fill).corner_radius(18).min_size(vec2(0.0, 48.0)))
}

/// Ana eylem düğmesi (vurgu renginde)
fn ana_dugme(ui: &mut Ui, text: &str) -> egui::Response {
    let t = RichText::new(text).color(tm().on_accent).size(15.0).family(FontFamily::Name("kalin".into()));
    ui.add(egui::Button::new(t).fill(tm().accent).corner_radius(18).min_size(vec2(0.0, 48.0)))
}

// Kuyruk ve liste ayrıntısında çalma ile kaldırma alanları arasında 8 birim bırak.
fn sarki_satiri(ui: &mut Ui, i: usize) -> (Rect, egui::Response, egui::Response) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let play = Rect::from_min_max(r.min, pos2(r.right() - 56.0, r.bottom()));
    let resp = ui.interact(play, ui.scope_id().with(("cal", i)), Sense::click());
    let xr = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(48.0, 48.0));
    let xresp = ui.interact(xr, ui.scope_id().with(("cikar", i)), Sense::click());
    if xresp.is_pointer_button_down_on() {
        ui.painter().circle_filled(xr.center(), 24.0, PINK.linear_multiply(0.2));
    }
    ui.painter().text(xr.center(), Align2::CENTER_CENTER, "✕", FontId::proportional(16.0), tm().dim);
    (play, resp, xresp)
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().fill(tm().card).corner_radius(18).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    })
    .inner
}

// ------------------------------------------------------------------ eframe::App

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [tm().bg.r() as f32 / 255.0, tm().bg.g() as f32 / 255.0, tm().bg.b() as f32 / 255.0, 1.0]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let playing = self.core.status().playing.load(Relaxed);
        ctx.request_repaint_after(std::time::Duration::from_millis(if playing { 33 } else { 400 }));

        // sistem çubukları / klavye
        if self.insets_check.elapsed().as_millis() > 700 {
            self.insets_check = Instant::now();
            let app = crate::ANDROID_APP.lock().unwrap().clone();
            if let Some(app) = app {
                let r = app.content_rect();
                let ppp = ctx.pixels_per_point();
                let h = app.native_window().map(|w| w.height()).unwrap_or(0);
                let (t, b) = (r.top, if h > 0 && r.bottom > 0 { (h - r.bottom).max(0) } else { 0 });
                let new = if r.bottom > r.top { (t as f32 / ppp, b as f32 / ppp) } else { self.insets };
                if new != self.insets {
                    self.insets = new;
                    ctx.request_repaint();
                }
            }
        }
        // tema değişti mi?
        let key = {
            let c = self.core.ctrl.lock().unwrap();
            (c.tema, c.vurgu)
        };
        if key != self.tema_key {
            self.tema_key = key;
            *TEMA.write().unwrap() = make_tema(key.0, key.1);
            apply_style(&ctx);
        }
        let (inset_top, inset_bottom) = self.insets;
        // açık temada durum çubuğu simgeleri beyaz kalır: üst şeridi koyu vurgu rengiyle boya
        let strip = if tm().light { tm().accent_text } else { tm().bg };
        egui::Panel::top("ust_bosluk").exact_size(inset_top).frame(Frame::new().fill(strip)).show_separator_line(false).show(ui, |_| {});

        // izin
        if !self.perm_ok && self.perm_check.elapsed().as_millis() > 1000 {
            self.perm_check = Instant::now();
            self.perm_ok = platform::has_audio_permission();
            if self.perm_ok {
                self.core.start_workers();
            } else if !self.perm_requested {
                self.perm_requested = true;
                platform::request_permissions();
            }
        }

        // geri tuşu
        if ctx.input(|i| i.key_pressed(Key::BrowserBack) || i.key_pressed(Key::Escape)) {
            if self.sheet.take().is_some() {
                self.sheet_mode = SheetMode::Ana;
            } else if self.secim.is_some() {
                self.secim = None;
            } else if self.tab == Tab::Kitaplik && matches!(self.lib_view, LibView::Liste(_)) {
                self.lib_view = LibView::Listeler;
            } else if !self.search.is_empty() {
                self.search.clear();
            } else if self.tab != Tab::Kitaplik {
                self.tab = Tab::Kitaplik;
            } else {
                self.core.save_state();
                platform::move_to_back();
            }
        }

        if playing || self.tab == Tab::Caliyor {
            self.update_spectrum();
        }

        egui::Panel::bottom("gezinti")
            .exact_size(68.0 + inset_bottom)
            .frame(Frame::new().fill(tm().card).inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 6 + inset_bottom as i8 }))
            .show_separator_line(false)
            .show(ui, |ui| self.nav(ui));

        if self.tab != Tab::Caliyor {
            egui::Panel::bottom("mini")
                .exact_size(76.0)
                .frame(Frame::new().fill(tm().bg).inner_margin(Margin { left: 10, right: 10, top: 4, bottom: 6 }))
                .show_separator_line(false)
                .show(ui, |ui| self.mini_player(ui));
        }

        egui::CentralPanel::default().frame(Frame::new().fill(tm().bg).inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 0 })).show(ui, |ui| {
            if !self.perm_ok {
                self.permission_screen(ui);
                return;
            }
            match self.tab {
                Tab::Kitaplik => self.library(ui),
                Tab::Harita => self.sound_map(ui),
                Tab::Caliyor => self.now_playing(ui),
            }
        });

        self.toast(&ctx);
        self.action_sheet(&ctx);
    }
}

impl App {
    fn nav(&mut self, ui: &mut Ui) {
        let w = ui.available_width() / 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (tab, name) in [(Tab::Kitaplik, "Kitaplık"), (Tab::Harita, "Ses Haritası"), (Tab::Caliyor, "Çalıyor")] {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
                let on = self.tab == tab;
                let col = if on { tm().accent_text } else { tm().dim };
                let p = ui.painter();
                if on {
                    p.rect_filled(Rect::from_center_size(rect.center() - vec2(0.0, 9.0), vec2(58.0, 30.0)), CornerRadius::same(15), tm().accent.linear_multiply(0.18));
                }
                let c = rect.center() - vec2(0.0, 9.0);
                match tab {
                    Tab::Kitaplik => {
                        for k in 0..3 {
                            let y = c.y - 6.0 + k as f32 * 6.0;
                            p.line_segment([pos2(c.x - 9.0, y), pos2(c.x + 9.0, y)], Stroke::new(2.2, col));
                        }
                    }
                    Tab::Harita => {
                        for (dx, dy, r) in [(-7.0, 4.0, 2.6), (-1.0, -5.0, 2.2), (6.0, 1.0, 3.0), (2.0, 7.0, 1.8), (8.0, -7.0, 1.8)] {
                            p.circle_filled(pos2(c.x + dx, c.y + dy), r, col);
                        }
                    }
                    Tab::Caliyor => {
                        for (k, h) in [6.0, 12.0, 16.0, 9.0].iter().enumerate() {
                            let x = c.x - 7.5 + k as f32 * 5.0;
                            p.line_segment([pos2(x, c.y + 7.0), pos2(x, c.y + 7.0 - h)], Stroke::new(2.6, col));
                        }
                    }
                }
                p.text(rect.center() + vec2(0.0, 15.0), Align2::CENTER_CENTER, t(name), FontId::proportional(13.0), col);
                if resp.clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    fn mini_player(&mut self, ui: &mut Ui) {
        let st = self.core.status();
        let path = st.path.lock().unwrap().clone();
        let (title, artist) = {
            let lib = self.core.lib.read().unwrap();
            lib.get(&path).map(|t| (t.title.clone(), t.artist.clone())).unwrap_or_else(|| {
                if path.is_empty() {
                    ("Ahenk".into(), t("Bir şarkı seç").into())
                } else {
                    (std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), String::new())
                }
            })
        };
        let playing = st.playing.load(Relaxed);
        let frac = if st.dur() > 0.0 { (st.pos() / st.dur()).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let full = ui.available_rect_before_wrap();
        let p = ui.painter().clone();
        p.rect_filled(full, CornerRadius::same(18), tm().card2);
        // ilerleme
        let bar = Rect::from_min_size(pos2(full.left() + 16.0, full.bottom() - 4.0), vec2((full.width() - 32.0) * frac, 2.5));
        p.rect_filled(bar, CornerRadius::same(1), tm().accent);
        // küçük canlı spektrum
        let sq = Rect::from_min_size(full.left_top() + vec2(10.0, 10.0), vec2(48.0, 48.0));
        p.rect_filled(sq, CornerRadius::same(12), tm().bg);
        let ctx = ui.ctx().clone();
        if let Some(tex) = self.cover(&ctx) {
            egui::Image::new(&tex).corner_radius(12).paint_at(ui, sq);
        } else {
        for k in 0..6 {
            let v = self.bands.get(4 + k * 7).copied().unwrap_or(0.0).max(if playing { 0.08 } else { 0.05 });
            let x = sq.left() + 9.0 + k as f32 * 6.0;
            let h = 4.0 + v * 30.0;
            p.line_segment([pos2(x, sq.center().y + h / 2.0), pos2(x, sq.center().y - h / 2.0)], Stroke::new(3.0, tempo_color(k as f32 / 5.0)));
        }
        }
        let tw = full.width() - 196.0;
        let g1 = text_one_line(ui, &title, 16.0, tm().text, tw, true);
        let g2 = text_one_line(ui, if artist.is_empty() { t("Bilinmeyen sanatçı") } else { &artist }, 13.5, tm().dim, tw, false);
        p.galley(pos2(sq.right() + 12.0, full.top() + 14.0), g1, tm().text);
        p.galley(pos2(sq.right() + 12.0, full.top() + 38.0), g2, tm().dim);
        // butonlar
        let pc = pos2(full.right() - 92.0, full.center().y - 1.0);
        let nc = pos2(full.right() - 36.0, full.center().y - 1.0);
        let play_rect = Rect::from_center_size(pc, vec2(52.0, 52.0));
        let open_rect = Rect::from_min_max(full.min, pos2(play_rect.left(), full.bottom()));
        let resp = ui.interact(open_rect, ui.scope_id().with("mini"), Sense::click());
        let pr = ui.interact(play_rect, ui.scope_id().with("mini_play"), Sense::click());
        let nr = ui.interact(Rect::from_center_size(nc, vec2(52.0, 52.0)), ui.scope_id().with("mini_next"), Sense::click());
        p.circle_filled(pc, 22.0, tm().accent);
        for (c, pressed) in [(pc, pr.is_pointer_button_down_on()), (nc, nr.is_pointer_button_down_on())] {
            if pressed {
                p.circle_filled(c, 26.0, Color32::WHITE.linear_multiply(0.18));
            }
        }
        if playing {
            paint_pause(&p, pc, 15.0, tm().on_accent);
        } else {
            paint_play(&p, pc + vec2(1.5, 0.0), 15.0, tm().on_accent);
        }
        paint_skip(&p, nc, 15.0, tm().text, true);
        if pr.clicked() {
            self.core.toggle();
        } else if nr.clicked() {
            self.core.next();
        } else if resp.clicked() {
            self.tab = Tab::Caliyor;
        }
    }

    fn permission_screen(&mut self, ui: &mut Ui) {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            ui.heading(t("Müziğine erişmem gerek"));
            ui.add_space(10.0);
            ui.label(RichText::new(t("Ahenk telefonundaki ses dosyalarını bulup analiz etmek için \"Müzik ve ses\" iznine ihtiyaç duyuyor. Dosyaların cihazdan hiçbir yere gönderilmez.")).color(tm().dim));
            ui.add_space(20.0);
            if ana_dugme(ui, t("  İzin ver  ")).clicked() {
                platform::request_permissions();
            }
        });
    }

    // -------------------------------------------------------------- Kitaplık

    fn library(&mut self, ui: &mut Ui) {
        self.refresh_view();
        let (sd, stot, scanning) = *self.core.scan.lock().unwrap();
        let (ad, atot) = *self.core.analysis.lock().unwrap();
        let s = if scanning {
            if stot > 0 { tf!("Taranıyor {sd}/{stot}", "Scanning {sd}/{stot}") } else { t("Taranıyor…").into() }
        } else if atot > 0 && ad < atot {
            tf!("Analiz {ad}/{atot}", "Analyzing {ad}/{atot}")
        } else {
            sarki(self.view.len())
        };
        ui.horizontal(|ui| {
            ui.heading(t("Kitaplık"));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(s).color(tm().dim).size(13.0));
            });
        });
        ui.horizontal(|ui| {
            if chip(ui, t("Şarkılar"), self.lib_view == LibView::Sarkilar).clicked() {
                self.lib_view = LibView::Sarkilar;
            }
            if chip(ui, t("Listeler"), self.lib_view != LibView::Sarkilar).clicked() {
                self.lib_view = LibView::Listeler;
                self.secim = None;
            }
            if self.lib_view == LibView::Sarkilar && self.secim.is_none() {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if chip(ui, t("Seç ve sil"), false).clicked() {
                        self.secim = Some(Default::default());
                    }
                });
            }
        });
        if scanning {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            let (x, w) = if stot > 0 {
                (bar.left(), bar.width() * (sd as f32 / stot as f32).clamp(0.0, 1.0))
            } else {
                // Toplam henüz bilinmiyorsa hareketli bir bölüm göster.
                ui.ctx().request_repaint();
                let t = (self.t0.elapsed().as_secs_f32() * 3.0).sin() * 0.5 + 0.5;
                (bar.left() + bar.width() * 0.75 * t, bar.width() * 0.25)
            };
            ui.painter().rect_filled(bar, CornerRadius::same(2), tm().card2);
            ui.painter().rect_filled(Rect::from_min_size(pos2(x, bar.top()), vec2(w, 4.0)), CornerRadius::same(2), tm().accent);
        }
        ui.add_space(2.0);
        if self.lib_view != LibView::Sarkilar {
            self.playlists_view(ui);
            return;
        }
        if ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(t("Ara: şarkı, sanatçı, albüm, klasör"))
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(14, 10))
                .background_color(tm().card2),
        ).changed() {
            self.refresh_view();
        }
        ui.add_space(2.0);
        egui::ScrollArea::horizontal().id_salt("siralama").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                for s in Sort::ALL {
                    if chip(ui, s.name(), self.sort == s).clicked() {
                        self.sort = s;
                        self.stats_version += 1;
                    }
                }
            });
        });
        ui.add_space(2.0);
        if let Some(sec) = &self.secim {
            // seçim çubuğu (hızlı eylemlerin yerine)
            let n = sec.len();
            let hepsi = n > 0 && self.view.iter().all(|p| sec.contains(p));
            let (mut tumu, mut vazgec, mut sil) = (false, false, false);
            card(ui, |ui| {
                let baslik = if n == 0 { t("Silmek istediğin şarkılara dokun").to_string() } else { tf!("{n} şarkı seçildi", "{n} selected") };
                ui.label(RichText::new(baslik).size(15.5).family(FontFamily::Name("kalin".into())));
                ui.horizontal_wrapped(|ui| {
                    tumu = chip(ui, t(if hepsi { "Seçimi temizle" } else { "Tümünü seç" }), false).clicked();
                    vazgec = chip(ui, t("Vazgeç"), false).clicked();
                    if n > 0 {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            sil = chip(ui, &tf!("Sil ({n})", "Delete ({n})"), true).clicked();
                        });
                    }
                });
            });
            if tumu {
                let view = self.view.clone();
                if let Some(sec) = self.secim.as_mut() {
                    if hepsi {
                        sec.clear();
                    } else {
                        sec.extend(view);
                    }
                }
            } else if vazgec {
                self.secim = None;
            } else if sil {
                self.silinecek = self.secim.as_ref().map(|s| s.iter().cloned().collect()).unwrap_or_default();
                self.silinecek.sort();
                self.sheet = Some(String::new());
                self.sheet_mode = SheetMode::Sil;
            }
        } else {
        // hızlı eylemler
        ui.columns(3, |cols| {
            let actions = [("Akış", "benzer sesle sonsuz"), ("Hızlı Tur", "15 sn'lik tadımlar"), ("Karıştır", "rastgele")];
            for (i, (a, sub)) in actions.iter().enumerate() {
                let ui = &mut cols[i];
                if self.view.is_empty() {
                    ui.disable();
                }
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
                let col = [tm().accent, AMBER, PURPLE][i];
                let fill = if resp.is_pointer_button_down_on() { tm().card2 } else { tm().card };
                ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
                ui.painter().circle_filled(rect.left_top() + vec2(16.0, 20.0), 5.0, col);
                ui.painter().text(rect.left_top() + vec2(27.0, 20.0), Align2::LEFT_CENTER, t(a), FontId::new(15.5, FontFamily::Name("kalin".into())), tm().text);
                ui.painter().text(rect.left_top() + vec2(12.0, 41.0), Align2::LEFT_CENTER, t(sub), FontId::proportional(11.5), tm().dim);
                if resp.clicked() && !self.view.is_empty() {
                    match i {
                        0 => {
                            let k = (now_secs() as usize) % self.view.len();
                            self.core.play_flow_from(&self.view[k].clone());
                            self.tab = Tab::Caliyor;
                        }
                        1 => {
                            self.core.start_skim(self.view.clone());
                            self.tab = Tab::Caliyor;
                        }
                        _ => {
                            self.core.set_mode(Mode::Karisik);
                            let k = (now_secs() as usize) % self.view.len();
                            self.core.play_list(self.view.clone(), k);
                        }
                    }
                }
            }
        });
        }
        ui.add_space(4.0);

        if self.view.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                if !self.search.is_empty() {
                    ui.label(RichText::new(t("Aramanla eşleşen şarkı bulunamadı")).color(tm().dim));
                    if ana_dugme(ui, t("Aramayı temizle")).clicked() {
                        self.search.clear();
                    }
                    return;
                }
                let msg = if scanning {
                    "Müziklerin aranıyor…"
                } else if self.sort == Sort::Favori {
                    "Henüz favori yok. Bir şarkıya uzun basarak favorilere ekleyebilirsin."
                } else if self.sort == Sort::Cok {
                    "Henüz çalınan şarkı yok."
                } else {
                    "Ses dosyası bulunamadı. Müzik dosyalarını telefonun Music veya Download klasörüne koy."
                };
                ui.label(RichText::new(t(msg)).color(tm().dim));
            });
            return;
        }

        let cur = self.core.status().path.lock().unwrap().clone();
        let stats = self.core.ctrl.lock().unwrap().stats.clone();
        let lib = self.core.lib.read().unwrap();
        let row_h = 62.0;
        let mut clicked: Option<usize> = None;
        let mut fav: Option<String> = None;
        let mut toggle_sec: Option<String> = None;
        let sheet_open = self.sheet.is_some();
        let secim = self.secim.as_ref();
        egui::ScrollArea::vertical().id_salt("liste").auto_shrink([false, false]).show_rows(ui, row_h, self.view.len(), |ui, range| {
            for i in range {
                let p = &self.view[i];
                let Some(t) = lib.get(p) else { continue };
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let painter = ui.painter();
                let is_cur = *p == cur;
                let secili = secim.map(|s| s.contains(p));
                if is_cur || secili == Some(true) {
                    painter.rect_filled(rect.shrink2(vec2(0.0, 3.0)), CornerRadius::same(14), tm().card2);
                } else if resp.is_pointer_button_down_on() {
                    painter.rect_filled(rect.shrink2(vec2(0.0, 3.0)), CornerRadius::same(14), tm().card);
                }
                let dot = pos2(rect.left() + 14.0, rect.center().y);
                match (secili, lib.map.get(p)) {
                    // seçim kutusu
                    (Some(true), _) => {
                        painter.circle_filled(dot, 10.0, tm().text);
                        let st = Stroke::new(2.2, tm().bg);
                        painter.line_segment([dot + vec2(-4.5, 0.0), dot + vec2(-1.2, 3.6)], st);
                        painter.line_segment([dot + vec2(-1.2, 3.6), dot + vec2(5.0, -3.8)], st);
                    }
                    (Some(false), _) => {
                        painter.circle_stroke(dot, 9.5, Stroke::new(1.8, tm().dim));
                    }
                    // enerji/tempo noktası
                    (None, Some(m)) => {
                        painter.circle_filled(dot, 4.0 + m[0] * 5.0, tempo_color(m[2]));
                    }
                    (None, None) => {
                        painter.circle_stroke(dot, 5.0, Stroke::new(1.5, tm().dim.linear_multiply(0.5)));
                    }
                }
                let s = stats.get(p);
                let right_w = 64.0;
                let tw = rect.width() - 34.0 - right_w;
                let g1 = text_one_line(ui, &t.title, 16.0, if is_cur { tm().accent_text } else { tm().text }, tw, is_cur);
                let sub = if t.artist.is_empty() { t.folder().to_string() } else { t.artist.clone() };
                let g2 = text_one_line(ui, &sub, 13.5, tm().dim, tw, false);
                painter.galley(pos2(rect.left() + 32.0, rect.top() + 11.0), g1, tm().text);
                painter.galley(pos2(rect.left() + 32.0, rect.top() + 34.0), g2, tm().dim);
                painter.text(pos2(rect.right() - 8.0, rect.top() + 20.0), Align2::RIGHT_CENTER, fmt_time(t.dur as f64), FontId::proportional(13.0), tm().dim);
                if let Some(s) = s {
                    if s.fav {
                        painter.text(pos2(rect.right() - 8.0, rect.top() + 42.0), Align2::RIGHT_CENTER, "♥", FontId::proportional(15.0), vurgu_yazisi(PINK, tm().light));
                    } else if s.plays > 0 {
                        painter.text(pos2(rect.right() - 8.0, rect.top() + 42.0), Align2::RIGHT_CENTER, format!("{}×", s.plays), FontId::proportional(12.0), tm().dim.linear_multiply(0.7));
                    }
                }
                if secili.is_some() {
                    if resp.clicked() && !sheet_open {
                        toggle_sec = Some(p.clone());
                    }
                } else if resp.long_touched() || resp.secondary_clicked() {
                    self.sheet = Some(p.clone());
                    self.sheet_mode = SheetMode::Ana;
                } else if resp.clicked() && !sheet_open {
                    clicked = Some(i);
                }
            }
        });
        drop(lib);
        let _ = &mut fav;
        if let (Some(p), Some(sec)) = (toggle_sec, self.secim.as_mut()) {
            if !sec.remove(&p) {
                sec.insert(p);
            }
        }
        if let Some(i) = clicked {
            if self.core.ctrl.lock().unwrap().mode == Mode::Akis {
                self.core.set_mode(Mode::Sirali);
            }
            self.core.play_list(self.view.clone(), i);
        }
    }

    // -------------------------------------------------------------- Ses Haritası

    fn sound_map(&mut self, ui: &mut Ui) {
        ui.heading(t("Ses Haritası"));
        ui.label(RichText::new(t("Her nokta bir şarkı: sağa gittikçe enerjik, yukarı gittikçe parlak. Renk tempoyu gösterir. Bir noktaya dokun, oradan Akış başlasın. Parmağınla bir rota çiz, rotadaki şarkılar sırayla çalsın.")).color(tm().dim).size(13.5));
        ui.add_space(6.0);
        let size = vec2(ui.available_width(), (ui.available_height() - 6.0).max(200.0));
        let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, CornerRadius::same(20), tm().card);
        let inner = rect.shrink(22.0);
        // ızgara
        for k in 1..4 {
            let x = inner.left() + inner.width() * k as f32 / 4.0;
            let y = inner.top() + inner.height() * k as f32 / 4.0;
            painter.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom())], Stroke::new(1.0, tm().card2));
            painter.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, tm().card2));
        }
        let lab = |p: Pos2, a: Align2, s: &str| painter.text(p, a, s, FontId::proportional(12.0), tm().dim.linear_multiply(0.8));
        lab(rect.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, t("sakin · parlak"));
        lab(rect.right_top() + vec2(-12.0, 10.0), Align2::RIGHT_TOP, t("enerjik · parlak"));
        lab(rect.left_bottom() + vec2(12.0, -10.0), Align2::LEFT_BOTTOM, t("sakin · koyu"));
        lab(rect.right_bottom() + vec2(-12.0, -10.0), Align2::RIGHT_BOTTOM, t("enerjik · koyu"));

        let to_screen = |m: &[f32; 3]| pos2(inner.left() + m[0] * inner.width(), inner.bottom() - m[1] * inner.height());
        let lib = self.core.lib.read().unwrap();
        let (ad, atot) = *self.core.analysis.lock().unwrap();
        if lib.map.is_empty() {
            painter.text(rect.center(), Align2::CENTER_CENTER, if atot > 0 { tf!("Şarkılar dinleniyor… {ad}/{atot}", "Listening to songs… {ad}/{atot}") } else { t("Analiz bekleniyor…").into() }, FontId::proportional(16.0), tm().dim);
            return;
        }
        let cur = self.core.status().path.lock().unwrap().clone();
        let (queue, pos) = {
            let c = self.core.ctrl.lock().unwrap();
            (c.queue.clone(), c.pos)
        };
        // geçmiş + sıradaki çizgisi
        let lo = pos.saturating_sub(6);
        let pts: Vec<Pos2> = queue[lo..(pos + 2).min(queue.len())].iter().filter_map(|q| lib.map.get(q).map(to_screen)).collect();
        for w in pts.windows(2) {
            painter.line_segment([w[0], w[1]], Stroke::new(2.0, tm().accent.linear_multiply(0.35)));
        }
        for (p, m) in lib.map.iter() {
            let c = tempo_color(m[2]);
            painter.circle_filled(to_screen(m), 4.5, c.linear_multiply(if *p == cur { 1.0 } else { 0.85 }));
        }
        if let Some(m) = lib.map.get(&cur) {
            let t = self.t0.elapsed().as_secs_f32();
            let c = to_screen(m);
            painter.circle_stroke(c, 10.0 + 4.0 * (t * 3.0).sin().abs(), Stroke::new(2.0, AMBER));
            if let Some(tr) = lib.get(&cur) {
                let g = text_one_line(ui, &tr.title, 13.0, tm().text, 180.0, true);
                let pos = c + vec2(14.0, -18.0);
                let pos = pos2(pos.x.min(inner.right() - g.size().x), pos.y.max(inner.top()));
                painter.galley(pos, g, tm().text);
            }
        }
        // kullanıcı rotası
        if resp.drag_started() {
            self.map_path.clear();
        }
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                if self.map_path.last().map(|l| l.distance(p) > 6.0).unwrap_or(true) {
                    self.map_path.push(p);
                }
            }
        }
        if self.map_path.len() > 1 {
            painter.add(Shape::line(self.map_path.clone(), Stroke::new(3.0, AMBER.linear_multiply(0.8))));
        }
        let to_norm = |p: Pos2| [((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0), ((inner.bottom() - p.y) / inner.height()).clamp(0.0, 1.0)];
        if resp.drag_stopped() && self.map_path.len() > 3 {
            // rotayı eşit aralıklarla örnekle, her noktaya en yakın şarkıyı seç
            let path: Vec<[f32; 2]> = self.map_path.iter().map(|p| to_norm(*p)).collect();
            let mut total = 0.0;
            for w in path.windows(2) {
                total += ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
            }
            let n = ((total / 0.06) as usize).clamp(3, 30);
            let mut picks: Vec<String> = Vec::new();
            for k in 0..n {
                let target = total * k as f32 / (n - 1) as f32;
                let mut acc = 0.0;
                let mut pt = path[0];
                for w in path.windows(2) {
                    let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
                    if acc + d >= target {
                        let f = if d > 0.0 { (target - acc) / d } else { 0.0 };
                        pt = [w[0][0] + (w[1][0] - w[0][0]) * f, w[0][1] + (w[1][1] - w[0][1]) * f];
                        break;
                    }
                    acc += d;
                    pt = w[1];
                }
                let best = lib
                    .map
                    .iter()
                    .filter(|(p, _)| !picks.contains(p))
                    .map(|(p, m)| (((m[0] - pt[0]).powi(2) + (m[1] - pt[1]).powi(2)), p))
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                if let Some((d, p)) = best {
                    if d < 0.15 * 0.15 {
                        picks.push(p.clone());
                    }
                }
            }
            drop(lib);
            self.map_path.clear();
            if picks.len() >= 2 {
                self.core.play_journey(picks);
            } else {
                self.core.ctrl.lock().unwrap().toast(t("Rotanın yakınında şarkı yok"));
            }
            return;
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let n = to_norm(p);
                let best = lib
                    .map
                    .iter()
                    .map(|(path, m)| (((m[0] - n[0]).powi(2) + (m[1] - n[1]).powi(2)), path))
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                if let Some((d, path)) = best {
                    if d < 0.08 * 0.08 {
                        let path = path.clone();
                        drop(lib);
                        self.core.play_flow_from(&path);
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------- Çalıyor

    fn now_playing(&mut self, ui: &mut Ui) {
        let core = self.core.clone();
        let st = core.status();
        let ctx2 = ui.ctx().clone();
        let path = st.path.lock().unwrap().clone();
        let (title, artist, album, feat) = {
            let lib = self.core.lib.read().unwrap();
            lib.get(&path)
                .map(|t| (t.title.clone(), t.artist.clone(), t.album.clone(), t.feat.clone()))
                .unwrap_or_else(|| (t("Henüz bir şey çalmıyor").into(), t("Kitaplıktan bir şarkı seç").into(), String::new(), None))
        };
        let (mode, skim, queue, qpos, xfade, normalize, is_fav, repeat, eq, eq_preset) = {
            let c = self.core.ctrl.lock().unwrap();
            (c.mode, c.skim, c.queue.clone(), c.pos, c.xfade, c.normalize, c.stats.get(&path).map(|s| s.fav).unwrap_or(false), c.repeat, c.eq, c.eq_preset.clone())
        };
        let playing = st.playing.load(Relaxed);
        egui::ScrollArea::vertical().id_salt("caliyor").auto_shrink([false, false]).show(ui, |ui| {
            // ---- dairesel görselleştirici
            let w = ui.available_width();
            let (rect, vresp) = ui.allocate_exact_size(vec2(w, w * 0.86), Sense::click());
            let p = ui.painter();
            let c = rect.center();
            let r0 = rect.height() * 0.27;
            let zaman = self.t0.elapsed().as_secs_f32();
            let bass = self.bands[..6].iter().sum::<f32>() / 6.0;
            // parıltı
            for k in 0..6 {
                let rr = r0 * (1.0 + 0.12 * k as f32) + bass * 10.0;
                p.circle_filled(c, rr, tm().accent.linear_multiply(0.035 * (6 - k) as f32 * (0.4 + bass)));
            }
            let nb = self.bands.len();
            let rot = zaman * 0.08;
            for i in 0..nb * 2 {
                // ayna simetri
                let b = if i < nb { i } else { 2 * nb - 1 - i };
                let v = self.bands[b];
                let ang = rot + i as f32 / (nb * 2) as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let dir = vec2(ang.cos(), ang.sin());
                let len = 3.0 + v * r0 * 0.95;
                let a = c + dir * (r0 + 6.0);
                let e = c + dir * (r0 + 6.0 + len);
                p.line_segment([a, e], Stroke::new(3.2, tempo_color(b as f32 / nb as f32)));
            }
            let cover = self.cover(&ctx2);
            let p = ui.painter();
            match &cover {
                Some(tex) => {
                    // yavaşça nefes alan kapak
                    let rr = r0 * (1.0 + 0.025 * bass);
                    paint_circle_image(p, tex.id(), c, rr, Color32::WHITE);
                    if !playing {
                        p.circle_filled(c, rr, Color32::from_black_alpha(110));
                        paint_play(p, c + vec2(r0 * 0.06, 0.0), r0 * 0.34, tm().text);
                    }
                    p.circle_stroke(c, rr, Stroke::new(2.0, tm().accent.linear_multiply(0.5)));
                }
                None => {
                    p.circle_filled(c, r0, tm().card);
                    p.circle_stroke(c, r0, Stroke::new(1.5, tm().card2));
                    if playing {
                        paint_pause(p, c, r0 * 0.42, tm().text);
                    } else {
                        paint_play(p, c + vec2(r0 * 0.06, 0.0), r0 * 0.42, tm().text);
                    }
                }
            }
            if let Some(f) = &feat {
                if f.bpm > 0.0 && cover.is_none() {
                    p.text(c + vec2(0.0, r0 * 0.62), Align2::CENTER_CENTER, format!("{:.0} BPM", f.bpm), FontId::proportional(12.5), tm().dim);
                }
            }
            // favori kalbi (sağ üst)
            let hc = rect.right_top() + vec2(-26.0, 26.0);
            let hr = ui.interact(Rect::from_center_size(hc, vec2(52.0, 52.0)), ui.scope_id().with("kalp"), Sense::click());
            ui.painter().text(hc, Align2::CENTER_CENTER, if is_fav { "♥" } else { "♡" }, FontId::proportional(28.0), if is_fav { vurgu_yazisi(PINK, tm().light) } else { tm().dim });
            if hr.clicked() && !path.is_empty() {
                let on = self.core.toggle_fav(&path);
                self.core.ctrl.lock().unwrap().toast(t(if on { "Favorilere eklendi" } else { "Favorilerden çıkarıldı" }));
                self.stats_version += 1;
            } else if vresp.clicked() {
                if let Some(pp) = vresp.interact_pointer_pos() {
                    if pp.distance(c) < r0 {
                        self.core.toggle();
                    }
                }
            }

            // ---- başlık
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(&title).size(22.0).family(FontFamily::Name("kalin".into())).color(tm().text));
                let sub = match (artist.is_empty(), album.is_empty()) {
                    (false, false) => format!("{artist} · {album}"),
                    (false, true) => artist.clone(),
                    (true, false) => album.clone(),
                    _ => String::new(),
                };
                if !sub.is_empty() {
                    ui.label(RichText::new(sub).color(tm().dim).size(15.0));
                }
            });
            ui.add_space(8.0);

            // ---- arama çubuğu (nakarat işaretli)
            let dur = st.dur().max(0.001);
            let pos = self.seek_drag.map(|f| f as f64 * dur).unwrap_or(st.pos());
            let (srect, sresp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click_and_drag());
            let p = ui.painter();
            let line = Rect::from_center_size(srect.center(), vec2(srect.width() - 16.0, 5.0));
            p.rect_filled(line, CornerRadius::same(3), tm().card2);
            let frac = (pos / dur).clamp(0.0, 1.0) as f32;
            p.rect_filled(Rect::from_min_size(line.min, vec2(line.width() * frac, line.height())), CornerRadius::same(3), tm().accent);
            if let Some(f) = &feat {
                if f.peak > 0.0 && (f.peak as f64) < dur {
                    let x0 = line.left() + line.width() * (f.peak as f64 / dur) as f32;
                    let x1 = line.left() + line.width() * ((f.peak as f64 + crate::core::SKIM_SECS) / dur).min(1.0) as f32;
                    p.rect_filled(Rect::from_min_max(pos2(x0, line.top() - 5.0), pos2(x1, line.top() - 2.5)), CornerRadius::same(1), AMBER);
                }
            }
            p.circle_filled(pos2(line.left() + line.width() * frac, line.center().y), if self.seek_drag.is_some() { 11.0 } else { 8.0 }, tm().text);
            if sresp.dragged() || sresp.is_pointer_button_down_on() {
                if let Some(pp) = sresp.interact_pointer_pos() {
                    self.seek_drag = Some(((pp.x - line.left()) / line.width()).clamp(0.0, 1.0));
                }
            }
            if sresp.drag_stopped() || sresp.clicked() {
                if let Some(f) = self.seek_drag.take() {
                    self.core.seek(f as f64 * dur);
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt_time(pos)).color(tm().dim).size(13.0));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_time(st.dur())).color(tm().dim).size(13.0));
                });
            });

            // ---- kontroller
            ui.add_space(2.0);
            let cw = ui.available_width();
            let (crect, _) = ui.allocate_exact_size(vec2(cw, 80.0), Sense::hover());
            let cy = crect.center().y;
            let xs = [0.1, 0.3, 0.5, 0.7, 0.9].map(|f| crect.left() + cw * f);
            let hit = |ui: &mut Ui, x: f32, id: &str, s: f32| ui.interact(Rect::from_center_size(pos2(x, cy), vec2(s, s)), ui.scope_id().with(id), Sense::click());
            let r_mode = hit(ui, xs[0], "mod", 60.0);
            let r_prev = hit(ui, xs[1], "geri", 60.0);
            let r_play = hit(ui, xs[2], "oynat", 76.0);
            let r_next = hit(ui, xs[3], "ileri", 60.0);
            let r_rep = hit(ui, xs[4], "tekrar", 60.0);
            let p = ui.painter();
            // mod simgesi + adı
            let mcol = match mode {
                Mode::Sirali => tm().dim,
                Mode::Karisik => vurgu_yazisi(PURPLE, tm().light),
                Mode::Akis => tm().accent_text,
            };
            match mode {
                Mode::Sirali => {
                    for k in 0..3 {
                        let y = cy - 12.0 + k as f32 * 6.0;
                        p.line_segment([pos2(xs[0] - 10.0, y), pos2(xs[0] + 10.0, y)], Stroke::new(2.2, mcol));
                    }
                }
                Mode::Karisik => {
                    p.line_segment([pos2(xs[0] - 11.0, cy - 12.0), pos2(xs[0] + 11.0, cy)], Stroke::new(2.4, mcol));
                    p.line_segment([pos2(xs[0] - 11.0, cy), pos2(xs[0] + 11.0, cy - 12.0)], Stroke::new(2.4, mcol));
                }
                Mode::Akis => {
                    let pts: Vec<Pos2> = (0..20).map(|k| pos2(xs[0] - 12.0 + k as f32 * 1.25, cy - 6.0 + 5.0 * (k as f32 * 0.45 + zaman * 3.0).sin())).collect();
                    p.add(Shape::line(pts, Stroke::new(2.4, mcol)));
                }
            }
            p.text(pos2(xs[0], cy + 14.0), Align2::CENTER_CENTER, mode.name(), FontId::proportional(12.0), mcol);
            paint_skip(p, pos2(xs[1], cy), 20.0, tm().text, false);
            p.circle_filled(pos2(xs[2], cy), 34.0, tm().accent);
            if playing {
                paint_pause(p, pos2(xs[2], cy), 22.0, tm().on_accent);
            } else {
                paint_play(p, pos2(xs[2] + 2.0, cy), 22.0, tm().on_accent);
            }
            paint_skip(p, pos2(xs[3], cy), 20.0, tm().text, true);
            // tekrar simgesi: yuvarlak dikdörtgen döngü + ok, "1" rozeti
            let rcol = if repeat == Tekrar::Kapali { tm().dim } else { tm().accent_text };
            let rc = pos2(xs[4], cy - 4.0);
            let rr = Rect::from_center_size(rc, vec2(24.0, 15.0));
            p.rect_stroke(rr, CornerRadius::same(6), Stroke::new(2.2, rcol), egui::StrokeKind::Middle);
            let tip = pos2(rr.right() - 6.0, rr.top());
            p.add(Shape::convex_polygon(vec![tip + vec2(-5.0, -5.0), tip + vec2(2.0, 0.0), tip + vec2(-5.0, 5.0)], rcol, Stroke::NONE));
            if repeat == Tekrar::Tek {
                p.circle_filled(rc, 7.0, tm().bg);
                p.text(rc, Align2::CENTER_CENTER, "1", FontId::new(11.0, FontFamily::Name("kalin".into())), rcol);
            }
            let rlabel = t(match repeat {
                Tekrar::Kapali => "Tekrar yok",
                Tekrar::Tumu => "Tümü",
                Tekrar::Tek => "Tek şarkı",
            });
            p.text(pos2(xs[4], cy + 14.0), Align2::CENTER_CENTER, rlabel, FontId::proportional(12.0), rcol);
            if r_mode.clicked() {
                let m = match mode {
                    Mode::Sirali => Mode::Karisik,
                    Mode::Karisik => Mode::Akis,
                    Mode::Akis => Mode::Sirali,
                };
                self.core.set_mode(m);
                let msg = t(match m {
                    Mode::Sirali => "Sıralı çalma",
                    Mode::Karisik => "Karışık çalma",
                    Mode::Akis => "Akış: sıradaki şarkı bu şarkıya en çok benzeyen olacak",
                });
                self.core.ctrl.lock().unwrap().toast(msg);
            }
            if r_prev.clicked() {
                self.core.prev();
            }
            if r_play.clicked() {
                self.core.toggle();
            }
            if r_next.clicked() {
                self.core.next();
            }
            if r_rep.clicked() {
                let r = self.core.cycle_repeat();
                self.core.ctrl.lock().unwrap().toast(r.name());
            }

            // ---- Hızlı Tur şeridi
            if skim {
                card(ui, |ui| {
                    ui.label(RichText::new(t("Hızlı Tur")).color(vurgu_yazisi(AMBER, tm().light)).size(16.0).family(FontFamily::Name("kalin".into())));
                    ui.label(RichText::new(t("Her şarkının en canlı 15 saniyesini dinliyorsun.")).color(tm().dim).size(13.5));
                    ui.horizontal_wrapped(|ui| {
                        if ana_dugme(ui, t("Tamamını dinle")).clicked() {
                            self.core.stop_skim_keep_playing();
                        }
                        if chip(ui, t("Turu bitir"), false).clicked() {
                            self.core.exit_skim();
                        }
                    });
                });
                ui.add_space(6.0);
            }

            // ---- parça bilgisi & nakarata atla
            if let Some(f) = &feat {
                ui.horizontal_wrapped(|ui| {
                    if chip(ui, t("En canlı bölüme atla"), false).clicked() {
                        self.core.jump_to_peak();
                    }
                    let e = (f.energy * 100.0) as u32;
                    ui.label(RichText::new(tf!("enerji %{e}  ·  {:.1} dB", "energy {e}%  ·  {:.1} dB", f.loud_db)).color(tm().dim).size(13.0));
                });
                ui.add_space(6.0);
            }

            // ---- uyku yolculuğu
            card(ui, |ui| {
                let left = st.sleep_left_ms.load(Relaxed);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Uyku yolculuğu")).size(16.0).family(FontFamily::Name("kalin".into())));
                    if left > 0 {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(fmt_time(left as f64 / 1000.0)).color(vurgu_yazisi(AMBER, tm().light)));
                        });
                    }
                });
                ui.label(RichText::new(t("Süre dolarken müzik yalnızca kısılmaz; tizler yavaşça silinir, sanki başka bir odadan geliyormuş gibi uzaklaşır.")).color(tm().dim).size(13.0));
                ui.horizontal_wrapped(|ui| {
                    let total = st.sleep_total_ms.load(Relaxed) / 60000;
                    if chip(ui, t("Kapalı"), left == 0).clicked() {
                        self.core.set_sleep(None);
                    }
                    for m in [15u32, 30, 45, 60, 90] {
                        if chip(ui, &tf!("{m} dk", "{m} min"), left > 0 && total == m as u64).clicked() {
                            self.core.set_sleep(Some(m));
                        }
                    }
                });
            });
            ui.add_space(6.0);

            // ---- geçiş ayarları
            card(ui, |ui| {
                ui.label(RichText::new(t("Geçişler")).size(16.0).family(FontFamily::Name("kalin".into())));
                let mut x = xfade;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Çapraz geçiş")).color(tm().dim).size(14.0));
                    // değer kutusu (~64) sığsın: kart ekrandan taşmasın
                    ui.spacing_mut().slider_width = (ui.available_width() - 72.0).max(80.0);
                    if ui.add(egui::Slider::new(&mut x, 0.0..=12.0).step_by(0.5).suffix(t(" sn"))).changed() {
                        self.core.set_xfade(x);
                    }
                });
                let mut n = normalize;
                if ui.checkbox(&mut n, RichText::new(t("Ses seviyelerini eşitle (analize göre)")).size(14.0)).changed() {
                    self.core.ctrl.lock().unwrap().normalize = n;
                    self.core.mark_dirty();
                }
                let mut v = st.volume();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Uygulama sesi")).color(tm().dim).size(14.0));
                    ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(80.0);
                    if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() {
                        st.set_volume(v);
                    }
                });
            });
            ui.add_space(6.0);

            // ---- ekolayzer
            card(ui, |ui| {
                ui.label(RichText::new(t("Ekolayzer")).size(16.0).family(FontFamily::Name("kalin".into())));
                ui.horizontal_wrapped(|ui| {
                    for (name, g) in EQ_PRESETS {
                        if chip(ui, t(name), eq_preset == name).clicked() {
                            self.core.set_eq(g, name);
                        }
                    }
                });
                ui.add_space(4.0);
                let mut g = eq;
                let mut changed = false;
                ui.columns(5, |cols| {
                    for (i, lbl) in ["60", "230", "910", "3.6k", "14k"].iter().enumerate() {
                        cols[i].vertical_centered(|ui| {
                            ui.spacing_mut().slider_width = 110.0;
                            if ui.add(egui::Slider::new(&mut g[i], -10.0..=10.0).vertical().step_by(0.5).show_value(false)).changed() {
                                changed = true;
                            }
                            ui.label(RichText::new(format!("{:+.0}", g[i])).size(12.0).color(if g[i].abs() > 0.1 { tm().accent_text } else { tm().dim }));
                            ui.label(RichText::new(*lbl).size(11.5).color(tm().dim));
                        });
                    }
                });
                if changed {
                    self.core.set_eq(g, "Özel");
                }
            });
            ui.add_space(6.0);

            // ---- sıradakiler (dokun: atla, ✕: çıkar)
            let lib = self.core.lib.read().unwrap();
            let mut jump: Option<usize> = None;
            let mut remove: Option<usize> = None;
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Sıradakiler")).size(16.0).family(FontFamily::Name("kalin".into())));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let left = queue.len().saturating_sub(qpos + 1);
                        if left > 0 {
                            ui.label(RichText::new(sarki(left)).size(12.5).color(tm().dim));
                        }
                    });
                });
                let upcoming: Vec<(usize, &String)> = queue.iter().enumerate().skip(qpos + 1).take(12).collect();
                if upcoming.is_empty() {
                    let s = t(match (mode, repeat) {
                        (_, Tekrar::Tek) => "Bu şarkı tekrar edecek.",
                        (Mode::Akis, _) => "Akış bir sonraki şarkıyı parça bitmeden seçecek.",
                        _ => "Kuyruk boş.",
                    });
                    ui.label(RichText::new(s).color(tm().dim).size(13.5));
                }
                for (i, q) in upcoming {
                    let Some(t) = lib.get(q) else { continue };
                    let (r, resp, xresp) = sarki_satiri(ui, i);
                    if resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(r, CornerRadius::same(10), tm().card2);
                    }
                    let g1 = text_one_line(ui, &t.title, 14.5, tm().text, r.width() - 6.0, false);
                    let g2 = text_one_line(ui, if t.artist.is_empty() { t.folder() } else { &t.artist }, 12.0, tm().dim, r.width() - 6.0, false);
                    ui.painter().galley(r.left_top() + vec2(6.0, 10.0), g1, tm().text);
                    ui.painter().galley(r.left_top() + vec2(6.0, 30.0), g2, tm().dim);
                    if xresp.clicked() {
                        remove = Some(i);
                    } else if resp.clicked() {
                        jump = Some(i);
                    }
                }
            });
            drop(lib);
            if let Some(i) = remove {
                self.core.remove_from_queue(i);
            } else if let Some(i) = jump {
                self.core.jump_to(i);
            }
            if !queue.is_empty() && chip(ui, t("Kuyruğu liste olarak kaydet"), false).clicked() {
                self.input.clear();
                self.sheet = Some(String::new());
                self.sheet_mode = SheetMode::KuyruguKaydet;
            }
            ui.add_space(6.0);

            // ---- görünüm
            let (tema, vurgu) = self.tema_key;
            card(ui, |ui| {
                ui.label(RichText::new(t("Görünüm")).size(16.0).family(FontFamily::Name("kalin".into())));
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in TEMALAR.iter().enumerate() {
                        if chip(ui, t(name), tema as usize == i).clicked() {
                            self.core.set_theme(i as u8, vurgu);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (i, (name, col)) in VURGULAR.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 16.0, *col);
                        if vurgu as usize == i {
                            ui.painter().circle_stroke(r.center(), 20.0, Stroke::new(2.5, tm().text));
                        }
                        if resp.clicked() {
                            self.core.set_theme(tema, i as u8);
                            self.core.ctrl.lock().unwrap().toast(tf!("Vurgu rengi: {}", "Accent color: {}", t(name)));
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(t("Dil")).color(tm().dim).size(14.0));
                let dil = self.core.ctrl.lock().unwrap().dil;
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in crate::dil::DILLER.iter().enumerate() {
                        if chip(ui, t(name), dil as usize == i).clicked() {
                            self.core.set_language(i as u8);
                        }
                    }
                });
            });
            ui.add_space(20.0);
        });
    }

    /// Çalma listeleri ve liste ayrıntısı
    fn playlists_view(&mut self, ui: &mut Ui) {
        let lists = self.core.ctrl.lock().unwrap().playlists.clone();
        match self.lib_view.clone() {
            LibView::Liste(name) => {
                let Some(items) = lists.get(&name).cloned() else {
                    self.lib_view = LibView::Listeler;
                    return;
                };
                ui.horizontal(|ui| {
                    if chip(ui, t("‹ Listeler"), false).clicked() {
                        self.lib_view = LibView::Listeler;
                    }
                    ui.label(RichText::new(&name).size(19.0).family(FontFamily::Name("kalin".into())));
                });
                ui.label(RichText::new(sarki(items.len())).color(tm().dim).size(13.0));
                ui.horizontal_wrapped(|ui| {
                    if ana_dugme(ui, t("Çal")).clicked() && !items.is_empty() {
                        if self.core.ctrl.lock().unwrap().mode != Mode::Sirali {
                            self.core.set_mode(Mode::Sirali);
                        }
                        self.core.play_list(items.clone(), 0);
                    }
                    if chip(ui, t("Karıştır"), false).clicked() && !items.is_empty() {
                        self.core.set_mode(Mode::Karisik);
                        let k = (now_secs() as usize) % items.len();
                        self.core.play_list(items.clone(), k);
                    }
                    if chip(ui, t("Hızlı Tur"), false).clicked() && !items.is_empty() {
                        self.core.start_skim(items.clone());
                        self.tab = Tab::Caliyor;
                    }
                    if chip(ui, t("Listeyi sil"), false).clicked() {
                        self.core.delete_playlist(&name);
                        self.lib_view = LibView::Listeler;
                    }
                });
                ui.add_space(4.0);
                if items.is_empty() {
                    ui.label(RichText::new(t("Liste boş. Kitaplıkta bir şarkıya uzun basıp \"Listeye ekle\"yi seç.")).color(tm().dim));
                    return;
                }
                let lib = self.core.lib.read().unwrap();
                let mut play: Option<usize> = None;
                let mut remove: Option<usize> = None;
                egui::ScrollArea::vertical().id_salt("liste_ic").auto_shrink([false, false]).show_rows(ui, 56.0, items.len(), |ui, range| {
                    for i in range {
                        let p = &items[i];
                        let (title, sub) = lib.get(p).map(|t| (t.title.clone(), t.artist.clone())).unwrap_or_else(|| (p.rsplit('/').next().unwrap_or("?").to_string(), t("dosya bulunamadı").into()));
                        let (r, resp, xresp) = sarki_satiri(ui, i);
                        if resp.is_pointer_button_down_on() {
                            ui.painter().rect_filled(r.shrink2(vec2(0.0, 2.0)), CornerRadius::same(12), tm().card);
                        }
                        let g1 = text_one_line(ui, &title, 15.5, tm().text, r.width() - 8.0, false);
                        let g2 = text_one_line(ui, &sub, 12.5, tm().dim, r.width() - 8.0, false);
                        ui.painter().galley(r.left_top() + vec2(8.0, 8.0), g1, tm().text);
                        ui.painter().galley(r.left_top() + vec2(8.0, 31.0), g2, tm().dim);
                        if xresp.clicked() {
                            remove = Some(i);
                        } else if resp.clicked() {
                            play = Some(i);
                        }
                    }
                });
                drop(lib);
                if let Some(i) = remove {
                    self.core.remove_from_playlist(&name, i);
                } else if let Some(i) = play {
                    if self.core.ctrl.lock().unwrap().mode == Mode::Akis {
                        self.core.set_mode(Mode::Sirali);
                    }
                    self.core.play_list(items, i);
                }
            }
            _ => {
                ui.horizontal_wrapped(|ui| {
                    if ana_dugme(ui, t("+ Yeni liste")).clicked() {
                        self.input.clear();
                        self.sheet = Some(String::new());
                        self.sheet_mode = SheetMode::YeniListe;
                    }
                    if chip(ui, t("Kuyruğu kaydet"), false).clicked() {
                        self.input.clear();
                        self.sheet = Some(String::new());
                        self.sheet_mode = SheetMode::KuyruguKaydet;
                    }
                });
                ui.add_space(4.0);
                if lists.is_empty() {
                    ui.add_space(20.0);
                    ui.label(RichText::new(t("Henüz çalma listen yok. \"+ Yeni liste\" ile oluştur, ya da bir şarkıya uzun basıp \"Listeye ekle\"yi seç.")).color(tm().dim));
                    return;
                }
                egui::ScrollArea::vertical().id_salt("listeler").auto_shrink([false, false]).show(ui, |ui| {
                    for (name, items) in &lists {
                        let w = ui.available_width();
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 64.0), Sense::click());
                        ui.painter().rect_filled(r.shrink2(vec2(0.0, 3.0)), CornerRadius::same(16), if resp.is_pointer_button_down_on() { tm().card2 } else { tm().card });
                        let ic = Rect::from_min_size(r.left_top() + vec2(10.0, 12.0), vec2(40.0, 40.0));
                        ui.painter().rect_filled(ic, CornerRadius::same(10), tm().accent.linear_multiply(0.25));
                        for k in 0..3 {
                            let y = ic.top() + 13.0 + k as f32 * 7.0;
                            ui.painter().line_segment([pos2(ic.left() + 10.0, y), pos2(ic.right() - 10.0, y)], Stroke::new(2.2, tm().accent));
                        }
                        let g = text_one_line(ui, name, 16.0, tm().text, w - 80.0, true);
                        ui.painter().galley(pos2(ic.right() + 12.0, r.top() + 13.0), g, tm().text);
                        ui.painter().text(pos2(ic.right() + 12.0, r.top() + 44.0), Align2::LEFT_CENTER, sarki(items.len()), FontId::proportional(12.5), tm().dim);
                        if resp.clicked() {
                            self.lib_view = LibView::Liste(name.clone());
                        }
                    }
                });
            }
        }
    }

    /// Uzun basınca açılan eylem menüsü (ve liste/etiket formları)
    fn action_sheet(&mut self, ctx: &egui::Context) {
        let Some(path) = self.sheet.clone() else { return };
        let (title, artist, album) = {
            let lib = self.core.lib.read().unwrap();
            lib.get(&path).map(|t| (t.title.clone(), t.artist.clone(), t.album.clone())).unwrap_or_default()
        };
        let (is_fav, lists) = {
            let c = self.core.ctrl.lock().unwrap();
            (c.stats.get(&path).map(|s| s.fav).unwrap_or(false), c.playlists.keys().cloned().collect::<Vec<_>>())
        };
        // silme onayında gösterilecek ilk birkaç şarkı adı
        let sil_adlar: Vec<String> = if self.sheet_mode == SheetMode::Sil {
            let lib = self.core.lib.read().unwrap();
            self.silinecek.iter().take(4).map(|p| lib.get(p).map(|t| t.title.clone()).unwrap_or_else(|| p.rsplit('/').next().unwrap_or(p).to_string())).collect()
        } else {
            Vec::new()
        };
        let screen = ctx.content_rect();
        let mut close = false;
        egui::Area::new(egui::Id::new("menu_arka")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(150));
            if resp.clicked() {
                close = true;
            }
        });
        let mode = self.sheet_mode.clone();
        let mut action: Option<u8> = None;
        let mut next_mode: Option<SheetMode> = None;
        let mut chosen_list: Option<String> = None;
        egui::Area::new(egui::Id::new("menu"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -(self.insets.1 + 8.0)))
            .show(ctx, |ui| {
                Frame::new().fill(tm().card).corner_radius(22).inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_width(screen.width() - 48.0);
                    let row = |ui: &mut Ui, label: &str| -> bool {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                        if resp.is_pointer_button_down_on() {
                            ui.painter().rect_filled(r, CornerRadius::same(12), tm().card2);
                        }
                        ui.painter().text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(16.0), tm().text);
                        resp.clicked()
                    };
                    let field = |ui: &mut Ui, label: &str, v: &mut String, focus: bool| {
                        ui.label(RichText::new(label).size(13.0).color(tm().dim));
                        let r = ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY).margin(Margin::symmetric(12, 10)).background_color(tm().card2));
                        if focus && !r.has_focus() && ui.input(|i| i.pointer.any_pressed()) == false && v.is_empty() {
                            r.request_focus();
                        }
                    };
                    let header = |ui: &mut Ui, h: &str| {
                        ui.label(RichText::new(h).size(17.0).family(FontFamily::Name("kalin".into())));
                    };
                    match mode {
                        SheetMode::Ana => {
                            header(ui, &title);
                            if !artist.is_empty() {
                                ui.label(RichText::new(&artist).size(13.5).color(tm().dim));
                            }
                            ui.add_space(6.0);
                            let items: [(u8, &str); 8] = [
                                (1, "Sıradaki olarak çal"),
                                (2, "Kuyruğa ekle"),
                                (6, "Listeye ekle…"),
                                (3, if is_fav { "Favorilerden çıkar" } else { "Favorilere ekle" }),
                                (4, "Bu şarkıdan Akış başlat"),
                                (5, "En canlı 15 saniyesini dinle"),
                                (7, "Etiketleri düzenle"),
                                (8, "Telefondan sil…"),
                            ];
                            for (id, label) in items {
                                if row(ui, t(label)) {
                                    action = Some(id);
                                }
                            }
                        }
                        SheetMode::ListeyeEkle => {
                            header(ui, t("Listeye ekle"));
                            ui.label(RichText::new(&title).size(13.5).color(tm().dim));
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                for l in &lists {
                                    if row(ui, l) {
                                        chosen_list = Some(l.clone());
                                    }
                                }
                            });
                            if row(ui, t("+ Yeni liste oluştur")) {
                                next_mode = Some(SheetMode::YeniListe);
                            }
                        }
                        SheetMode::YeniListe | SheetMode::KuyruguKaydet => {
                            header(ui, t(if mode == SheetMode::YeniListe { "Yeni çalma listesi" } else { "Kuyruğu liste olarak kaydet" }));
                            field(ui, t("Liste adı"), &mut self.input, true);
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ana_dugme(ui, t("  Kaydet  ")).clicked() {
                                    action = Some(20);
                                }
                                if chip(ui, t("Vazgeç"), false).clicked() {
                                    close = true;
                                }
                            });
                        }
                        SheetMode::Etiket => {
                            header(ui, t("Etiketleri düzenle"));
                            ui.label(RichText::new(path.rsplit('/').next().unwrap_or("")).size(12.0).color(tm().dim));
                            field(ui, t("Başlık"), &mut self.input, false);
                            field(ui, t("Sanatçı"), &mut self.input2, false);
                            field(ui, t("Albüm"), &mut self.input3, false);
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ana_dugme(ui, t("  Kaydet  ")).clicked() {
                                    action = Some(21);
                                }
                                if chip(ui, t("Vazgeç"), false).clicked() {
                                    close = true;
                                }
                            });
                        }
                        SheetMode::Sil => {
                            let n = self.silinecek.len();
                            header(ui, &if n == 1 { t("Şarkıyı telefondan sil").to_string() } else { tf!("{n} şarkıyı telefondan sil", "Delete {n} songs from phone") });
                            for a in &sil_adlar {
                                ui.label(RichText::new(format!("• {a}")).size(13.5));
                            }
                            if n > sil_adlar.len() {
                                ui.label(RichText::new(tf!("ve {} şarkı daha", "and {} more", n - sil_adlar.len())).size(13.5).color(tm().dim));
                            }
                            ui.add_space(4.0);
                            ui.label(RichText::new(t("Dosyalar telefondan kalıcı olarak silinir; kuyruktan ve çalma listelerinden de çıkarılır. Bu işlem geri alınamaz.")).size(13.0).color(tm().dim));
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if chip(ui, t("  Sil  "), true).clicked() {
                                    action = Some(22);
                                }
                                if chip(ui, t("Vazgeç"), false).clicked() {
                                    close = true;
                                }
                            });
                        }
                    }
                });
            });
        if let Some(m) = next_mode {
            self.input.clear();
            self.sheet_mode = m;
        }
        if let Some(l) = chosen_list {
            self.core.add_to_playlist(&l, &path);
            close = true;
        }
        if let Some(a) = action {
            close = true;
            match a {
                1 => self.core.play_next(&path),
                2 => self.core.enqueue(&path),
                3 => {
                    let on = self.core.toggle_fav(&path);
                    self.core.ctrl.lock().unwrap().toast(t(if on { "Favorilere eklendi" } else { "Favorilerden çıkarıldı" }));
                    self.stats_version += 1;
                }
                4 => {
                    self.core.play_flow_from(&path);
                    self.tab = Tab::Caliyor;
                }
                5 => self.core.start_skim(vec![path.clone()]),
                6 => {
                    self.sheet_mode = SheetMode::ListeyeEkle;
                    close = false;
                }
                7 => {
                    self.input = title.clone();
                    self.input2 = artist.clone();
                    self.input3 = album.clone();
                    self.sheet_mode = SheetMode::Etiket;
                    close = false;
                }
                8 => {
                    self.silinecek = vec![path.clone()];
                    self.sheet_mode = SheetMode::Sil;
                    close = false;
                }
                22 => {
                    let ok = self.core.delete_tracks(&self.silinecek);
                    close = ok;
                    if ok {
                        self.silinecek.clear();
                        self.secim = None;
                    }
                }
                20 => {
                    let name = self.input.trim().to_string();
                    if mode == SheetMode::KuyruguKaydet {
                        self.core.save_queue_as(&name);
                    } else if self.core.create_playlist(&name) {
                        if path.is_empty() {
                            self.core.ctrl.lock().unwrap().toast(tf!("\"{name}\" oluşturuldu", "\"{name}\" created"));
                        } else {
                            self.core.add_to_playlist(&name, &path);
                        }
                    } else {
                        close = name.is_empty();
                    }
                }
                21 => {
                    let ok = self.core.edit_tags(&path, &self.input, &self.input2, &self.input3);
                    close = ok;
                    if ok {
                        self.view_key.0 = 0;
                    }
                }
                _ => {}
            }
        }
        if close {
            self.sheet = None;
            self.sheet_mode = SheetMode::Ana;
        }
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let msg = {
            let mut c = self.core.ctrl.lock().unwrap();
            match &c.toast {
                Some((m, t)) if t.elapsed().as_secs_f32() < 3.5 => Some((m.clone(), t.elapsed().as_secs_f32())),
                Some(_) => {
                    c.toast = None;
                    None
                }
                None => None,
            }
        };
        if let Some((m, age)) = msg {
            ctx.request_repaint();
            let alpha = if age > 3.0 { (3.5 - age) * 2.0 } else { 1.0 };
            egui::Area::new(egui::Id::new("toast")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -160.0)).interactable(false).show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgb(0x33, 0x2a, 0x48).linear_multiply(alpha))
                    .corner_radius(16)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(ctx.content_rect().width() - 60.0);
                        ui.label(RichText::new(m).color(Color32::WHITE.linear_multiply(alpha)).size(14.5));
                    });
            });
        }
    }
}

#[allow(dead_code)]
fn _unused(_: Vec2) {}
