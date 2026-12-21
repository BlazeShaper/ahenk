//! Uygulamanın beyni: kitaplık, kuyruk, çalma modları (Sıralı / Karışık / Akış),
//! Hızlı Tur, istatistikler ve kalıcı durum. UI'dan bağımsız bir "orkestra şefi"
//! iş parçacığı sayesinde ekran kapalıyken de sıradaki parça seçilir.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::engine::{Cmd, Engine, Event, Spec};
use crate::dil::{sarki, t};
use crate::library::{self, Track};
use crate::tf;

pub const SKIM_SECS: f64 = 15.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Sirali,
    Karisik,
    Akis,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Sirali => t("Sıralı"),
            Mode::Karisik => t("Karışık"),
            Mode::Akis => t("Akış"),
        }
    }
    fn code(self) -> &'static str {
        match self {
            Mode::Sirali => "s",
            Mode::Karisik => "k",
            Mode::Akis => "a",
        }
    }
    fn from_code(s: &str) -> Mode {
        match s {
            "k" => Mode::Karisik,
            "a" => Mode::Akis,
            _ => Mode::Sirali,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tekrar {
    Kapali,
    Tumu,
    Tek,
}

impl Tekrar {
    pub fn name(self) -> &'static str {
        match self {
            Tekrar::Kapali => t("Tekrar kapalı"),
            Tekrar::Tumu => t("Tümünü tekrarla"),
            Tekrar::Tek => t("Bu şarkıyı tekrarla"),
        }
    }
    fn code(self) -> &'static str {
        match self {
            Tekrar::Kapali => "0",
            Tekrar::Tumu => "1",
            Tekrar::Tek => "2",
        }
    }
    fn wraps(self) -> bool {
        self != Tekrar::Kapali
    }
}

pub const EQ_PRESETS: [(&str, [f32; 5]); 7] = [
    ("Düz", [0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bas", [6.0, 3.5, 0.0, 0.0, 0.5]),
    ("Vokal", [-2.0, -1.0, 2.5, 3.0, 1.0]),
    ("Tiz", [0.0, 0.0, 0.0, 3.0, 5.5]),
    ("Akustik", [3.0, 1.0, 1.5, 2.0, 2.5]),
    ("Gece", [-3.0, -1.0, 1.0, 0.0, -4.0]),
    ("Kulaklık", [3.5, 0.5, -1.0, 1.0, 3.0]),
];

#[derive(Clone, Default, Debug)]
pub struct Stat {
    pub plays: u32,
    pub last: u64,
    pub fav: bool,
    pub skips: u32,
}

#[derive(Default)]
pub struct Lib {
    pub tracks: Vec<Track>,
    pub by_path: HashMap<String, usize>,
    /// Ses Haritası koordinatları (kitaplık içi sıralamaya göre 0..1)
    pub map: HashMap<String, [f32; 3]>,
}

impl Lib {
    pub fn get(&self, p: &str) -> Option<&Track> {
        self.by_path.get(p).map(|&i| &self.tracks[i])
    }
    fn rebuild(&mut self) {
        self.by_path = self.tracks.iter().enumerate().map(|(i, t)| (t.path.clone(), i)).collect();
        // yüzdelik sıra koordinatları: harita her kitaplıkta dengeli yayılsın
        let with: Vec<&Track> = self.tracks.iter().filter(|t| t.feat.is_some()).collect();
        let n = with.len();
        self.map.clear();
        if n == 0 {
            return;
        }
        let rank = |key: &dyn Fn(&Track) -> f32| -> HashMap<String, f32> {
            let mut v: Vec<(&str, f32)> = with.iter().map(|t| (t.path.as_str(), key(t))).collect();
            v.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            v.iter().enumerate().map(|(i, (p, _))| (p.to_string(), if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 })).collect()
        };
        let e = rank(&|t: &Track| t.feat.as_ref().unwrap().energy);
        let b = rank(&|t: &Track| t.feat.as_ref().unwrap().bright);
        for t in &with {
            let f = t.feat.as_ref().unwrap();
            let tempo = ((f.bpm - 70.0) / 110.0).clamp(0.0, 1.0);
            // ham değerle sırayı karıştır: kümelenmeler biraz görünür kalsın
            let x = 0.75 * e[&t.path] + 0.25 * f.energy;
            let y = 0.75 * b[&t.path] + 0.25 * f.bright;
            self.map.insert(t.path.clone(), [x, y, tempo]);
        }
    }
}

pub struct Ctrl {
    pub queue: Vec<String>,
    pub pos: usize,
    pub mode: Mode,
    pub skim: bool,
    pub repeat: Tekrar,
    pub eq: [f32; 5],
    pub eq_preset: String,
    pub playlists: BTreeMap<String, Vec<String>>,
    /// 0 koyu, 1 AMOLED, 2 açık
    pub tema: u8,
    pub vurgu: u8,
    /// 0 = telefonun dili, 1 = Türkçe, 2 = English
    pub dil: u8,
    pub xfade: f32,
    pub normalize: bool,
    pub stats: HashMap<String, Stat>,
    flow_seen: HashSet<String>,
    flow_drift: [f32; 2],
    rng: u64,
    dirty: bool,
    pub toast: Option<(String, Instant)>,
}

pub struct Core {
    pub engine: Engine,
    pub lib: RwLock<Lib>,
    pub ctrl: Mutex<Ctrl>,
    pub data_dir: PathBuf,
    pub scan: Mutex<(usize, usize, bool)>,
    pub analysis: Mutex<(usize, usize)>,
    pub lib_version: AtomicU64,
    /// çalan parçanın kapak resmi (yol, baytlar)
    pub cover: Mutex<(String, Option<Arc<Vec<u8>>>)>,
    workers_started: Mutex<bool>,
}

static CORE: OnceLock<Arc<Core>> = OnceLock::new();
/// art arda açılamayan parça sayısı (Failed → next döngüsünü sınırlar)
static FAILS: AtomicU32 = AtomicU32::new(0);

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Ctrl {
    fn rand(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }
    fn randf(&mut self) -> f32 {
        (self.rand() % 1_000_000) as f32 / 1_000_000.0
    }
    pub fn current(&self) -> Option<&String> {
        self.queue.get(self.pos)
    }
    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }
}

/// Uygulamanın tekil çekirdeği (etkinlik yeniden yaratılsa da süreç boyunca yaşar)
pub fn core(data_dir: PathBuf) -> Arc<Core> {
    CORE.get_or_init(|| {
        let (etx, erx) = channel();
        let engine = Engine::start(etx);
        let _ = fs::create_dir_all(&data_dir);
        let mut lib = Lib { tracks: library::load_cache(&data_dir), ..Default::default() };
        lib.rebuild();
        let mut ctrl = Ctrl {
            queue: vec![],
            pos: 0,
            mode: Mode::Sirali,
            skim: false,
            repeat: Tekrar::Tumu,
            eq: [0.0; 5],
            eq_preset: "Düz".into(),
            playlists: load_playlists(&data_dir),
            tema: 0,
            vurgu: 0,
            dil: 0,
            xfade: 4.0,
            normalize: true,
            stats: load_stats(&data_dir),
            flow_seen: HashSet::new(),
            flow_drift: [0.0, 0.0],
            rng: now_secs() ^ 0x9E37_79B9_7F4A_7C15,
            dirty: false,
            toast: None,
        };
        let saved_pos = load_state(&data_dir, &mut ctrl);
        crate::dil::uygula(ctrl.dil);
        let c = Arc::new(Core {
            engine,
            lib: RwLock::new(lib),
            ctrl: Mutex::new(ctrl),
            data_dir,
            scan: Mutex::new((0, 0, false)),
            analysis: Mutex::new((0, 0)),
            lib_version: AtomicU64::new(1),
            cover: Mutex::new((String::new(), None)),
            workers_started: Mutex::new(false),
        });
        {
            let ctrl = c.ctrl.lock().unwrap();
            c.engine.send(Cmd::Crossfade(ctrl.xfade));
            c.engine.send(Cmd::Eq(ctrl.eq));
        }
        // son kalınan parçayı duraklatılmış yükle
        {
            let ctrl = c.ctrl.lock().unwrap();
            if let Some(p) = ctrl.current().cloned() {
                if std::path::Path::new(&p).exists() {
                    let spec = c.spec_for(&ctrl, &p, false, saved_pos);
                    c.engine.send(Cmd::Load(spec, false));
                }
            }
        }
        let c2 = c.clone();
        std::thread::Builder::new().name("ahenk-sef".into()).spawn(move || conductor(c2, erx)).unwrap();
        c
    })
    .clone()
}

impl Core {
    /// Çalan parçanın kapağı (gerekirse okunur, önbelleğe alınır)
    pub fn current_cover(&self) -> (String, Option<Arc<Vec<u8>>>) {
        let path = self.status().path.lock().unwrap().clone();
        {
            let c = self.cover.lock().unwrap();
            if c.0 == path {
                return c.clone();
            }
        }
        let data = if path.is_empty() { None } else { library::read_cover(&path).map(Arc::new) };
        let v = (path, data);
        *self.cover.lock().unwrap() = v.clone();
        v
    }
}

pub fn try_core() -> Option<Arc<Core>> {
    CORE.get().cloned()
}

fn conductor(c: Arc<Core>, rx: Receiver<Event>) {
    let mut last_save = Instant::now();
    let mut shown: (String, bool) = (String::new(), false);
    let mut paused_since = Instant::now();
    let mut shown_pos = 0.0f64;
    let mut shown_at = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(700)) {
            Ok(ev) => c.on_event(ev),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
        if last_save.elapsed() > Duration::from_secs(10) {
            c.save_state();
            last_save = Instant::now();
        }
        // ön plan servisi + bildirim
        let playing = c.status().playing.load(Relaxed);
        let path = c.status().path.lock().unwrap().clone();
        if playing {
            paused_since = Instant::now();
            if !crate::service::is_running() {
                crate::service::start();
                shown = (String::new(), false);
            }
        }
        if crate::service::is_running() {
            let pos = c.status().pos();
            // beklenen konumdan sapma (arama) → kilit ekranı çubuğunu güncelle
            let expected = shown_pos + if shown.1 { shown_at.elapsed().as_secs_f64() } else { 0.0 };
            if (path.clone(), playing) != shown {
                if playing && !shown.1 {
                    crate::service::request_focus();
                }
                let (t, x, p) = c.notification_info();
                let (_, cover) = c.current_cover();
                crate::service::post(&t, &x, p, (c.status().dur() * 1000.0) as i64, (pos * 1000.0) as i64, cover.as_deref().map(|v| v.as_slice()));
                shown = (path, playing);
                shown_pos = pos;
                shown_at = Instant::now();
            } else if (pos - expected).abs() > 2.0 {
                crate::service::update_state(playing, (pos * 1000.0) as i64);
                shown_pos = pos;
                shown_at = Instant::now();
            }
            if !playing && paused_since.elapsed() > Duration::from_secs(600) {
                crate::service::stop();
            }
        }
    }
}

impl Core {
    pub fn status(&self) -> &crate::engine::Status {
        &self.engine.status
    }

    pub fn spec_for(&self, ctrl: &Ctrl, path: &str, skim: bool, start: f64) -> Spec {
        let lib = self.lib.read().unwrap();
        let f = lib.get(path).and_then(|t| t.feat.clone());
        let gain_db = if ctrl.normalize { f.as_ref().map(|f| (-12.0 - f.loud_db).clamp(-8.0, 4.0)).unwrap_or(0.0) } else { 0.0 };
        if skim {
            let peak = f.as_ref().map(|f| f.peak as f64).unwrap_or(30.0);
            Spec { path: path.to_string(), start: peak, limit: Some(SKIM_SECS), gain_db }
        } else {
            Spec { path: path.to_string(), start, limit: None, gain_db }
        }
    }

    // ------------------------------------------------ çalma kontrolleri (UI çağırır)

    pub fn play_list(&self, paths: Vec<String>, start: usize) {
        if paths.is_empty() {
            return;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.skim = false;
        let mut q = paths;
        let mut pos = start.min(q.len() - 1);
        if ctrl.mode == Mode::Karisik {
            let first = q.remove(pos);
            shuffle(&mut ctrl, &mut q);
            q.insert(0, first);
            pos = 0;
        }
        if ctrl.mode == Mode::Akis {
            ctrl.flow_seen.clear();
            let first = q[pos].clone();
            q = vec![first];
            pos = 0;
        }
        ctrl.queue = q;
        ctrl.pos = pos;
        self.load_current(&mut ctrl, true);
    }

    /// Ses Haritası'nda dokunulan parçadan Akış başlat
    pub fn play_flow_from(&self, path: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.mode = Mode::Akis;
        ctrl.skim = false;
        ctrl.flow_seen.clear();
        ctrl.flow_drift = [0.0, 0.0];
        ctrl.queue = vec![path.to_string()];
        ctrl.pos = 0;
        self.load_current(&mut ctrl, true);
        ctrl.toast(t("Akış modu: her parça bir öncekine en yakın sesle devam eder"));
    }

    /// Haritada çizilen yol boyunca yolculuk
    pub fn play_journey(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.mode = Mode::Sirali;
        ctrl.skim = false;
        let n = paths.len();
        ctrl.queue = paths;
        ctrl.pos = 0;
        self.load_current(&mut ctrl, true);
        ctrl.toast(tf!("Yolculuk: {n} parça çizdiğin rotayı izleyecek", "Journey: {n} songs will follow the route you drew"));
    }

    /// Hızlı Tur: her parçanın en yoğun 15 saniyesi
    pub fn start_skim(&self, mut paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.mode == Mode::Karisik {
            shuffle(&mut ctrl, &mut paths);
        }
        ctrl.skim = true;
        ctrl.queue = paths;
        ctrl.pos = 0;
        self.engine.send(Cmd::Crossfade(2.5));
        self.load_current(&mut ctrl, true);
        ctrl.toast(t("Hızlı Tur: her şarkının en canlı 15 saniyesi. Beğendiğinde \"Tamamını dinle\"ye bas."));
    }

    pub fn stop_skim_keep_playing(&self) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.skim = false;
        self.engine.send(Cmd::ClearLimit);
        self.engine.send(Cmd::Crossfade(ctrl.xfade));
        self.update_next(&mut ctrl);
    }

    pub fn exit_skim(&self) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.skim = false;
        self.engine.send(Cmd::ClearLimit);
        self.engine.send(Cmd::Crossfade(ctrl.xfade));
        self.update_next(&mut ctrl);
    }

    fn load_current(&self, ctrl: &mut Ctrl, autoplay: bool) {
        let Some(p) = ctrl.current().cloned() else { return };
        if ctrl.mode == Mode::Akis {
            ctrl.flow_seen.insert(p.clone());
        }
        let spec = self.spec_for(ctrl, &p, ctrl.skim, 0.0);
        if !ctrl.skim {
            self.engine.send(Cmd::Crossfade(ctrl.xfade));
        }
        self.engine.send(Cmd::Load(spec, autoplay));
        ctrl.dirty = true;
        // sıradaki, Started olayında ayarlanır
    }

    // ------------------------------------------------ çalma listeleri

    pub fn create_playlist(&self, name: &str) -> bool {
        let name = name.trim().replace('\t', " ");
        if name.is_empty() {
            return false;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.playlists.contains_key(&name) {
            ctrl.toast(t("Bu adda bir liste zaten var"));
            return false;
        }
        ctrl.playlists.insert(name, vec![]);
        ctrl.dirty = true;
        true
    }

    pub fn add_to_playlist(&self, name: &str, path: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        let added = {
            let l = ctrl.playlists.entry(name.to_string()).or_default();
            if l.iter().any(|p| p == path) {
                false
            } else {
                l.push(path.to_string());
                true
            }
        };
        ctrl.dirty = true;
        ctrl.toast(if added { tf!("\"{name}\" listesine eklendi", "Added to \"{name}\"") } else { tf!("Zaten \"{name}\" listesinde", "Already in \"{name}\"") });
    }

    pub fn remove_from_playlist(&self, name: &str, idx: usize) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if let Some(l) = ctrl.playlists.get_mut(name) {
            if idx < l.len() {
                l.remove(idx);
            }
        }
        ctrl.dirty = true;
    }

    pub fn delete_playlist(&self, name: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.playlists.remove(name);
        ctrl.dirty = true;
        ctrl.toast(tf!("\"{name}\" silindi", "\"{name}\" deleted"));
    }

    pub fn save_queue_as(&self, name: &str) {
        let name = name.trim().replace('\t', " ");
        if name.is_empty() {
            return;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        let q = ctrl.queue.clone();
        let n = q.len();
        ctrl.playlists.insert(name.clone(), q);
        ctrl.dirty = true;
        ctrl.toast(tf!("Kuyruk \"{name}\" olarak kaydedildi ({})", "Queue saved as \"{name}\" ({})", sarki(n)));
    }

    // ------------------------------------------------ etiket düzenleme

    /// Etiketleri dosyaya yaz; izin yoksa izin sayfasını açar ve false döner
    pub fn edit_tags(&self, path: &str, title: &str, artist: &str, album: &str) -> bool {
        if *self.status().path.lock().unwrap() == path && self.status().loaded.load(Relaxed) {
            self.ctrl.lock().unwrap().toast(t("Çalan şarkının etiketi düzenlenemez; önce başka şarkıya geç."));
            return false;
        }
        if !crate::platform::has_all_files_access() {
            crate::platform::request_all_files_access();
            self.ctrl.lock().unwrap().toast(t("Dosyaya yazmak için \"Tüm dosyalara erişim\" iznini aç, sonra tekrar Kaydet'e bas."));
            return false;
        }
        match library::write_tags(path, title, artist, album) {
            Ok(()) => {
                {
                    let mut lib = self.lib.write().unwrap();
                    if let Some(&i) = lib.by_path.get(path) {
                        let mt = fs::metadata(path)
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        let sz = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                        let t = &mut lib.tracks[i];
                        if !title.trim().is_empty() {
                            t.title = title.trim().to_string();
                        }
                        t.artist = artist.trim().to_string();
                        t.album = album.trim().to_string();
                        t.mtime = mt;
                        t.size = sz;
                    }
                    library::save_cache(&self.data_dir, &lib.tracks);
                }
                self.lib_version.fetch_add(1, Relaxed);
                self.ctrl.lock().unwrap().toast(t("Etiketler kaydedildi"));
                true
            }
            Err(e) => {
                self.ctrl.lock().unwrap().toast(tf!("Kaydedilemedi: {e}", "Couldn't save: {e}"));
                false
            }
        }
    }

    // ------------------------------------------------ şarkı silme

    /// Dosyaları telefondan sil; kitaplık, kuyruk, listeler ve istatistiklerden çıkar.
    /// İzin yoksa izin sayfasını açar ve false döner (onay penceresi açık kalır).
    pub fn delete_tracks(&self, paths: &[String]) -> bool {
        if paths.is_empty() {
            return true;
        }
        if !crate::platform::has_all_files_access() {
            crate::platform::request_all_files_access();
            self.ctrl.lock().unwrap().toast(t("Silmek için \"Tüm dosyalara erişim\" iznini aç, sonra tekrar Sil'e bas."));
            return false;
        }
        // çalan şarkı silinmez (motor dosyayı okuyor)
        let cur = self.status().path.lock().unwrap().clone();
        let loaded = self.status().loaded.load(Relaxed);
        let mut silinen: HashSet<String> = HashSet::new();
        let mut atlanan = 0usize;
        let mut hata: Option<String> = None;
        for p in paths {
            if loaded && *p == cur {
                atlanan += 1;
                continue;
            }
            match fs::remove_file(p) {
                Ok(()) => {
                    silinen.insert(p.clone());
                }
                // dosya zaten yoksa kitaplıktan yine de çıkar
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    silinen.insert(p.clone());
                }
                Err(e) => {
                    log::warn!("silinemedi {p}: {e}");
                    hata.get_or_insert(e.to_string());
                }
            }
        }
        if !silinen.is_empty() {
            {
                let mut lib = self.lib.write().unwrap();
                lib.tracks.retain(|t| !silinen.contains(&t.path));
                lib.rebuild();
                library::save_cache(&self.data_dir, &lib.tracks);
            }
            self.lib_version.fetch_add(1, Relaxed);
            let mut ctrl = self.ctrl.lock().unwrap();
            let mut i = 0;
            while i < ctrl.queue.len() {
                if silinen.contains(&ctrl.queue[i]) && i != ctrl.pos {
                    ctrl.queue.remove(i);
                    if i < ctrl.pos {
                        ctrl.pos -= 1;
                    }
                } else {
                    i += 1;
                }
            }
            for l in ctrl.playlists.values_mut() {
                l.retain(|p| !silinen.contains(p));
            }
            ctrl.stats.retain(|p, _| !silinen.contains(p));
            ctrl.dirty = true;
            self.update_next(&mut ctrl);
            drop(ctrl);
            // medya kitaplığı (diğer uygulamalar) silinen dosyaları unutsun
            crate::platform::scan_files(&silinen.iter().cloned().collect::<Vec<_>>());
        }
        let n = silinen.len();
        let mut msg = match n {
            0 => String::new(),
            1 => t("Şarkı silindi").to_string(),
            _ => tf!("{n} şarkı silindi", "{n} songs deleted"),
        };
        if atlanan > 0 {
            if !msg.is_empty() {
                msg.push_str(". ");
            }
            msg.push_str(t("Çalan şarkı silinmedi; önce başka şarkıya geç"));
        }
        if let Some(e) = hata {
            if !msg.is_empty() {
                msg.push_str(". ");
            }
            msg.push_str(&tf!("{} dosya silinemedi: {e}", "{} files couldn't be deleted: {e}", paths.len() - n - atlanan));
        }
        self.ctrl.lock().unwrap().toast(msg);
        true
    }

    pub fn set_language(&self, dil: u8) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.dil = dil;
        ctrl.dirty = true;
        crate::dil::uygula(dil);
    }

    pub fn set_theme(&self, tema: u8, vurgu: u8) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.tema = tema;
        ctrl.vurgu = vurgu;
        ctrl.dirty = true;
    }

    // ------------------------------------------------ Android Auto / sesli arama

    /// Auto gezinme kategorileri: (kimlik, başlık, alt başlık)
    pub fn auto_categories(&self) -> Vec<(String, String, String)> {
        let ctrl = self.ctrl.lock().unwrap();
        let mut v = vec![
            ("akis".to_string(), t("Akış").to_string(), t("Rastgele bir şarkıdan benzer sesle sonsuz").to_string()),
            ("kat:son".into(), t("Son eklenenler").into(), String::new()),
            ("kat:fav".into(), t("Favoriler").into(), String::new()),
            ("kat:cok".into(), t("En çok çalınanlar").into(), String::new()),
            ("kat:tum".into(), t("Tüm şarkılar").into(), String::new()),
        ];
        for (name, items) in &ctrl.playlists {
            v.push((format!("liste:{name}"), name.clone(), sarki(items.len())));
        }
        v
    }

    /// Bir kategorinin şarkı yolları
    pub fn auto_tracks(&self, cat: &str) -> Vec<String> {
        let stats = self.ctrl.lock().unwrap().stats.clone();
        let lib = self.lib.read().unwrap();
        let mut v: Vec<&Track> = lib.tracks.iter().collect();
        match cat {
            "kat:son" => {
                v.sort_by_key(|t| std::cmp::Reverse(t.mtime));
                v.truncate(100);
            }
            "kat:fav" => v.retain(|t| stats.get(&t.path).map(|s| s.fav).unwrap_or(false)),
            "kat:cok" => {
                v.retain(|t| stats.get(&t.path).map(|s| s.plays > 0).unwrap_or(false));
                v.sort_by_key(|t| std::cmp::Reverse(stats.get(&t.path).map(|s| s.plays).unwrap_or(0)));
                v.truncate(100);
            }
            "kat:tum" => v.sort_by_key(|t| t.title.to_lowercase()),
            c if c.starts_with("liste:") => {
                drop(lib);
                return self.ctrl.lock().unwrap().playlists.get(&c[6..]).cloned().unwrap_or_default();
            }
            _ => v.clear(),
        }
        v.iter().map(|t| t.path.clone()).collect()
    }

    /// Auto'dan veya sesli asistandan çal
    pub fn media_request(&self, code: i32, s: &str) {
        log::info!("medya isteği {code}: {s}");
        if code == 7 {
            // parca:<kategori>\x1f<indeks>  ya da  akis
            if s == "akis" {
                let paths: Vec<String> = self.lib.read().unwrap().tracks.iter().map(|t| t.path.clone()).collect();
                if !paths.is_empty() {
                    let i = (now_secs() as usize) % paths.len();
                    self.play_flow_from(&paths[i]);
                }
            } else if let Some(rest) = s.strip_prefix("parca:") {
                if let Some((cat, idx)) = rest.rsplit_once('\u{1f}') {
                    let paths = self.auto_tracks(cat);
                    let i: usize = idx.parse().unwrap_or(0);
                    if self.ctrl.lock().unwrap().mode == Mode::Akis {
                        self.set_mode(Mode::Sirali);
                    }
                    self.play_list(paths, i);
                }
            }
        } else if code == 6 {
            // sesli arama: "X çal"
            let q = s.to_lowercase();
            let lib = self.lib.read().unwrap();
            let hits: Vec<String> = if q.trim().is_empty() {
                lib.tracks.iter().map(|t| t.path.clone()).collect()
            } else {
                lib.tracks
                    .iter()
                    .filter(|t| t.title.to_lowercase().contains(&q) || t.artist.to_lowercase().contains(&q) || t.album.to_lowercase().contains(&q))
                    .map(|t| t.path.clone())
                    .collect()
            };
            drop(lib);
            if !hits.is_empty() {
                self.play_list(hits, 0);
            }
        }
    }

    pub fn cycle_repeat(&self) -> Tekrar {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.repeat = match ctrl.repeat {
            Tekrar::Kapali => Tekrar::Tumu,
            Tekrar::Tumu => Tekrar::Tek,
            Tekrar::Tek => Tekrar::Kapali,
        };
        ctrl.dirty = true;
        let r = ctrl.repeat;
        self.update_next(&mut ctrl);
        r
    }

    pub fn set_eq(&self, gains: [f32; 5], preset: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.eq = gains;
        ctrl.eq_preset = preset.to_string();
        ctrl.dirty = true;
        self.engine.send(Cmd::Eq(gains));
    }

    /// Şarkıyı şu ankinin hemen arkasına ekle
    pub fn play_next(&self, path: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.queue.is_empty() {
            drop(ctrl);
            self.play_list(vec![path.to_string()], 0);
            return;
        }
        let at = ctrl.pos + 1;
        ctrl.queue.insert(at, path.to_string());
        ctrl.dirty = true;
        self.update_next(&mut ctrl);
        ctrl.toast(t("Sıradaki olarak eklendi"));
    }

    /// Kuyruğun sonuna ekle
    pub fn enqueue(&self, path: &str) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.queue.is_empty() {
            drop(ctrl);
            self.play_list(vec![path.to_string()], 0);
            return;
        }
        ctrl.queue.push(path.to_string());
        ctrl.dirty = true;
        self.update_next(&mut ctrl);
        ctrl.toast(t("Kuyruğa eklendi"));
    }

    /// Kuyruktaki bir parçaya atla
    pub fn jump_to(&self, idx: usize) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if idx < ctrl.queue.len() {
            ctrl.pos = idx;
            self.load_current(&mut ctrl, true);
        }
    }

    /// Kuyruktan çıkar (çalan parça çıkarılamaz)
    pub fn remove_from_queue(&self, idx: usize) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if idx < ctrl.queue.len() && idx != ctrl.pos {
            ctrl.queue.remove(idx);
            if idx < ctrl.pos {
                ctrl.pos -= 1;
            }
            ctrl.dirty = true;
            self.update_next(&mut ctrl);
        }
    }

    /// Ses odağı (telefon çağrısı, başka uygulama): Android'den gelen olay
    pub fn on_audio_focus(&self, change: i32) {
        use std::sync::atomic::AtomicBool;
        static TRANSIENT: AtomicBool = AtomicBool::new(false);
        let st = self.status();
        match change {
            // KAYIP: başka uygulama müziği aldı
            -1 => {
                TRANSIENT.store(false, Relaxed);
                self.engine.send(Cmd::Pause);
            }
            // geçici kayıp (çağrı vb.)
            -2 => {
                if st.playing.load(Relaxed) {
                    TRANSIENT.store(true, Relaxed);
                    self.engine.send(Cmd::Pause);
                }
            }
            // kısarak devam (navigasyon anonsu)
            -3 => st.duck.store(true, Relaxed),
            // odak geri geldi
            1 => {
                st.duck.store(false, Relaxed);
                if TRANSIENT.swap(false, Relaxed) {
                    self.engine.send(Cmd::Play);
                }
            }
            _ => {}
        }
        log::info!("ses odağı: {change}");
    }

    /// Medya oturumu (kilit ekranı, kulaklık, Bluetooth) komutları
    pub fn media_control(&self, code: i32, arg: i64) {
        match code {
            1 => {
                if self.status().loaded.load(Relaxed) {
                    self.engine.send(Cmd::Play)
                } else {
                    self.toggle()
                }
            }
            2 => self.engine.send(Cmd::Pause),
            3 => self.next(),
            4 => self.prev(),
            5 => self.close_playback(),
            6 => self.seek(arg as f64 / 1000.0),
            _ => {}
        }
    }

    /// Bildirimdeki "Kapat": duraklat, sıradaki tetiklenmesin
    pub fn close_playback(&self) {
        self.engine.send(Cmd::Pause);
        self.engine.send(Cmd::Sleep(None));
        self.ctrl.lock().unwrap().dirty = true;
        self.save_state();
    }

    pub fn toggle(&self) {
        if !self.status().loaded.load(Relaxed) {
            // motorda parça yok (kuyruk bitmiş ya da hiç yüklenmemiş): kuyruktan yeniden yükle
            let mut ctrl = self.ctrl.lock().unwrap();
            if !ctrl.queue.is_empty() {
                let cur = self.status().path.lock().unwrap().clone();
                if let Some(i) = ctrl.queue.iter().position(|q| *q == cur) {
                    ctrl.pos = i;
                }
                self.load_current(&mut ctrl, true);
                return;
            }
        }
        let has = !self.status().path.lock().unwrap().is_empty();
        if !has {
            // hiç parça yüklenmemiş: kitaplığın başından başla
            let paths: Vec<String> = self.lib.read().unwrap().tracks.iter().map(|t| t.path.clone()).collect();
            self.play_list(paths, 0);
            return;
        }
        self.engine.send(Cmd::Toggle);
    }

    pub fn next(&self) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if let Some(p) = ctrl.current().cloned() {
            let pos = self.status().pos();
            if pos < 30.0 && !ctrl.skim {
                ctrl.stats.entry(p).or_default().skips += 1;
            }
        }
        if let Some(n) = self.compute_next(&mut ctrl) {
            if ctrl.pos + 1 < ctrl.queue.len() && ctrl.queue[ctrl.pos + 1] == n {
                ctrl.pos += 1;
            } else {
                let at = ctrl.pos + 1;
                let ql = ctrl.queue.len();
                ctrl.queue.truncate(at.min(ql));
                if ctrl.repeat.wraps() && ctrl.mode != Mode::Akis && at >= ctrl.queue.len() {
                    // başa sar
                    if let Some(i) = ctrl.queue.iter().position(|x| *x == n) {
                        ctrl.pos = i;
                        self.load_current(&mut ctrl, true);
                        return;
                    }
                }
                ctrl.queue.push(n);
                ctrl.pos = ctrl.queue.len() - 1;
            }
            self.load_current(&mut ctrl, true);
        }
    }

    pub fn prev(&self) {
        if self.status().pos() > 4.0 {
            self.engine.send(Cmd::Seek(0.0));
            return;
        }
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.pos > 0 {
            ctrl.pos -= 1;
            self.load_current(&mut ctrl, true);
        } else {
            self.engine.send(Cmd::Seek(0.0));
        }
    }

    pub fn seek(&self, t: f64) {
        self.engine.send(Cmd::Seek(t));
    }

    /// Şu anki parçanın en canlı bölümüne atla
    pub fn jump_to_peak(&self) {
        let p = self.status().path.lock().unwrap().clone();
        let peak = self.lib.read().unwrap().get(&p).and_then(|t| t.feat.as_ref().map(|f| f.peak));
        if let Some(pk) = peak {
            self.engine.send(Cmd::Seek(pk as f64));
        }
    }

    pub fn set_mode(&self, m: Mode) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if ctrl.mode == m {
            return;
        }
        ctrl.mode = m;
        let pos = ctrl.pos;
        match m {
            Mode::Karisik => {
                let mut q = std::mem::take(&mut ctrl.queue);
                if !q.is_empty() {
                    let cur = q.remove(pos.min(q.len() - 1));
                    shuffle(&mut ctrl, &mut q);
                    q.insert(0, cur);
                }
                ctrl.queue = q;
                ctrl.pos = 0;
            }
            Mode::Akis => {
                ctrl.flow_seen.clear();
                let cur = ctrl.queue.get(pos).cloned();
                ctrl.queue.truncate(pos + 1);
                if let Some(c) = cur {
                    ctrl.flow_seen.insert(c);
                }
            }
            Mode::Sirali => {}
        }
        ctrl.dirty = true;
        self.update_next(&mut ctrl);
    }

    pub fn set_xfade(&self, x: f32) {
        let mut ctrl = self.ctrl.lock().unwrap();
        ctrl.xfade = x;
        ctrl.dirty = true;
        if !ctrl.skim {
            self.engine.send(Cmd::Crossfade(x));
        }
    }

    pub fn toggle_fav(&self, path: &str) -> bool {
        let mut ctrl = self.ctrl.lock().unwrap();
        let s = ctrl.stats.entry(path.to_string()).or_default();
        s.fav = !s.fav;
        let f = s.fav;
        ctrl.dirty = true;
        f
    }

    pub fn set_sleep(&self, mins: Option<u32>) {
        self.engine.send(Cmd::Sleep(mins.map(|m| m as f64 * 60.0)));
        let mut ctrl = self.ctrl.lock().unwrap();
        match mins {
            Some(m) => ctrl.toast(tf!("Uyku yolculuğu: {m} dk. Müzik yavaşça kısılıp uzaklaşacak.", "Sleep journey: {m} min. The music will slowly fade and drift away.")),
            None => ctrl.toast(t("Uyku zamanlayıcısı kapatıldı")),
        }
    }

    // ------------------------------------------------ sıradaki parça mantığı

    fn compute_next(&self, ctrl: &mut Ctrl) -> Option<String> {
        if ctrl.queue.is_empty() {
            return None;
        }
        match ctrl.mode {
            Mode::Akis if !ctrl.skim => {
                if ctrl.pos + 1 < ctrl.queue.len() {
                    return Some(ctrl.queue[ctrl.pos + 1].clone());
                }
                self.flow_pick(ctrl)
            }
            _ => {
                if ctrl.pos + 1 < ctrl.queue.len() {
                    Some(ctrl.queue[ctrl.pos + 1].clone())
                } else if ctrl.repeat.wraps() && !ctrl.skim {
                    if ctrl.mode == Mode::Karisik {
                        let cur = ctrl.queue[ctrl.pos].clone();
                        let mut q = std::mem::take(&mut ctrl.queue);
                        shuffle(ctrl, &mut q);
                        if q.first() == Some(&cur) && q.len() > 1 {
                            q.swap(0, 1);
                        }
                        // yeni karışık turu kuyruğun sonuna ekle
                        let n = q.first().cloned();
                        let mut old = vec![cur];
                        old.extend(q);
                        ctrl.queue = old;
                        ctrl.pos = 0;
                        return n;
                    }
                    Some(ctrl.queue[0].clone())
                } else {
                    None
                }
            }
        }
    }

    /// Akış modu: sesçe en yakın, daha önce çalınmamış parçayı seç; yavaşça sürüklen.
    fn flow_pick(&self, ctrl: &mut Ctrl) -> Option<String> {
        let lib = self.lib.read().unwrap();
        let cur = ctrl.current()?.clone();
        let here = lib.map.get(&cur).copied();
        // rastgele yürüyüş: akış haritada gezinsin
        let (dx, dy) = (ctrl.randf() - 0.5, ctrl.randf() - 0.5);
        ctrl.flow_drift[0] = (ctrl.flow_drift[0] * 0.8 + dx * 0.08).clamp(-0.12, 0.12);
        ctrl.flow_drift[1] = (ctrl.flow_drift[1] * 0.8 + dy * 0.08).clamp(-0.12, 0.12);
        let drift = ctrl.flow_drift;
        let mut cands: Vec<(f32, &String)> = Vec::new();
        for t in &lib.tracks {
            if t.path == cur || ctrl.flow_seen.contains(&t.path) {
                continue;
            }
            let skips = ctrl.stats.get(&t.path).map(|s| s.skips).unwrap_or(0) as f32;
            let d = match (here, lib.map.get(&t.path)) {
                (Some(h), Some(p)) => {
                    let tx = (h[0] + drift[0]).clamp(0.0, 1.0);
                    let ty = (h[1] + drift[1]).clamp(0.0, 1.0);
                    ((p[0] - tx).powi(2) + (p[1] - ty).powi(2) + 0.5 * (p[2] - h[2]).powi(2)).sqrt()
                }
                _ => 0.6,
            };
            cands.push((d + skips * 0.03, &t.path));
        }
        if cands.is_empty() {
            ctrl.flow_seen.clear();
            drop(lib);
            return self.random_track(ctrl, &cur);
        }
        cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let k = cands.len().min(3);
        let pick = cands[(ctrl.rand() as usize) % k].1.clone();
        Some(pick)
    }

    fn random_track(&self, ctrl: &mut Ctrl, except: &str) -> Option<String> {
        let lib = self.lib.read().unwrap();
        if lib.tracks.len() < 2 {
            return lib.tracks.first().map(|t| t.path.clone());
        }
        loop {
            let i = (ctrl.rand() as usize) % lib.tracks.len();
            if lib.tracks[i].path != except {
                return Some(lib.tracks[i].path.clone());
            }
        }
    }

    fn update_next(&self, ctrl: &mut Ctrl) {
        if ctrl.repeat == Tekrar::Tek && !ctrl.skim {
            // aynı şarkı başa sarıp tekrar çalsın
            let spec = ctrl.current().cloned().map(|c| self.spec_for(ctrl, &c, false, 0.0));
            self.engine.send(Cmd::SetNext(spec));
            return;
        }
        let next = self.compute_next(ctrl);
        if let (Mode::Akis, Some(n)) = (ctrl.mode, &next) {
            if ctrl.pos + 1 >= ctrl.queue.len() {
                ctrl.queue.push(n.clone());
            }
        }
        let skim = ctrl.skim;
        let spec = next.map(|n| self.spec_for(ctrl, &n, skim, 0.0));
        self.engine.send(Cmd::SetNext(spec));
    }

    fn on_event(&self, ev: Event) {
        {
            let c = self.ctrl.lock().unwrap();
            log::info!("olay: {:?} (kuyruk {}/{}, mod {:?})", ev, c.pos, c.queue.len(), c.mode);
        }
        match ev {
            Event::Started(path) => {
                FAILS.store(0, Relaxed);
                let mut ctrl = self.ctrl.lock().unwrap();
                if ctrl.current() != Some(&path) {
                    if ctrl.queue.get(ctrl.pos + 1) == Some(&path) {
                        ctrl.pos += 1;
                    } else if let Some(i) = ctrl.queue.iter().position(|q| *q == path) {
                        ctrl.pos = i;
                    } else {
                        ctrl.queue.push(path.clone());
                        ctrl.pos = ctrl.queue.len() - 1;
                    }
                }
                if ctrl.mode == Mode::Akis {
                    ctrl.flow_seen.insert(path.clone());
                }
                if !ctrl.skim {
                    let s = ctrl.stats.entry(path).or_default();
                    s.plays += 1;
                    s.last = now_secs();
                }
                ctrl.dirty = true;
                self.update_next(&mut ctrl);
            }
            Event::Failed(path, e) => {
                log::warn!("çalınamadı: {path}: {e}");
                let name = std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                self.ctrl.lock().unwrap().toast(tf!("Çalınamadı: {name}", "Couldn't play: {name}"));
                // bir sonrakine geç (hepsi açılamıyorsa sonsuza dek deneme)
                let n = FAILS.fetch_add(1, Relaxed) + 1;
                let limit = self.ctrl.lock().unwrap().queue.len().clamp(1, 20) as u32;
                if n > limit {
                    self.ctrl.lock().unwrap().toast(t("Şarkılar çalınamıyor; çalma durduruldu"));
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
                self.next();
            }
            Event::QueueEnded => {
                let mut ctrl = self.ctrl.lock().unwrap();
                if ctrl.skim {
                    ctrl.skim = false;
                    ctrl.toast(t("Hızlı Tur bitti"));
                    self.engine.send(Cmd::Crossfade(ctrl.xfade));
                    return;
                }
                // Güvenlik ağı: motor sıradakini kaçırdıysa ama devam edilmesi gerekiyorsa
                // (tek şarkı tekrarı, Akış, tümünü tekrarla ya da kuyrukta parça varsa) sür.
                // bu arada kullanıcı yeni bir parça açtıysa (eski olay) dokunma
                if self.status().loaded.load(Relaxed) {
                    return;
                }
                let devam = ctrl.repeat == Tekrar::Tek || ctrl.mode == Mode::Akis || ctrl.repeat.wraps() || ctrl.pos + 1 < ctrl.queue.len();
                if !devam || ctrl.queue.is_empty() {
                    return;
                }
                log::warn!("kuyruk erken bitti; çalmaya devam ediliyor");
                if ctrl.repeat != Tekrar::Tek {
                    match self.compute_next(&mut ctrl) {
                        Some(n) => {
                            if ctrl.queue.get(ctrl.pos + 1) == Some(&n) {
                                ctrl.pos += 1;
                            } else if let Some(i) = ctrl.queue.iter().position(|x| *x == n).filter(|_| ctrl.mode != Mode::Akis) {
                                ctrl.pos = i;
                            } else {
                                let at = (ctrl.pos + 1).min(ctrl.queue.len());
                                ctrl.queue.truncate(at);
                                ctrl.queue.push(n);
                                ctrl.pos = ctrl.queue.len() - 1;
                            }
                        }
                        None => return,
                    }
                }
                self.load_current(&mut ctrl, true);
            }
            Event::SleepDone => {
                self.ctrl.lock().unwrap().toast(t("İyi uykular 🌙"));
            }
        }
    }

    // ------------------------------------------------ arka plan işleri

    pub fn start_workers(self: &Arc<Self>) {
        let mut started = self.workers_started.lock().unwrap();
        if *started {
            return;
        }
        *started = true;
        let c = self.clone();
        std::thread::Builder::new()
            .name("ahenk-tarama".into())
            .spawn(move || {
                *c.scan.lock().unwrap() = (0, 0, true);
                let old = c.lib.read().unwrap().tracks.clone();
                let c2 = c.clone();
                let mut fresh = library::rescan(&old, move |d, t| *c2.scan.lock().unwrap() = (d, t, true));
                fresh.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
                {
                    let mut lib = c.lib.write().unwrap();
                    lib.tracks = fresh;
                    lib.rebuild();
                    library::save_cache(&c.data_dir, &lib.tracks);
                }
                c.lib_version.fetch_add(1, Relaxed);
                let n = c.lib.read().unwrap().tracks.len();
                *c.scan.lock().unwrap() = (n, n, false);
                c.analyze_all();
            })
            .unwrap();
    }

    fn analyze_all(&self) {
        let todo: Vec<String> = self.lib.read().unwrap().tracks.iter().filter(|t| t.feat.is_none()).map(|t| t.path.clone()).collect();
        let total = self.lib.read().unwrap().tracks.len();
        let mut done = total - todo.len();
        *self.analysis.lock().unwrap() = (done, total);
        let mut since_save = 0;
        for p in todo {
            let t0 = Instant::now();
            let f = crate::analysis::analyze(&p).unwrap_or(library::Features { loud_db: -14.0, energy: 0.5, bright: 0.5, bpm: 0.0, peak: 30.0 });
            log::info!("analiz {:.0} ms: {} → e{:.2} p{:.2} {:.0}bpm nakarat {:.0}s", t0.elapsed().as_millis(), p, f.energy, f.bright, f.bpm, f.peak);
            {
                let mut lib = self.lib.write().unwrap();
                if let Some(&i) = lib.by_path.get(&p) {
                    lib.tracks[i].feat = Some(f);
                }
                since_save += 1;
                if since_save >= 8 {
                    lib.rebuild();
                    library::save_cache(&self.data_dir, &lib.tracks);
                    since_save = 0;
                    self.lib_version.fetch_add(1, Relaxed);
                }
            }
            done += 1;
            *self.analysis.lock().unwrap() = (done, total);
        }
        let mut lib = self.lib.write().unwrap();
        lib.rebuild();
        library::save_cache(&self.data_dir, &lib.tracks);
        self.lib_version.fetch_add(1, Relaxed);
    }

    // ------------------------------------------------ kalıcılık

    pub fn save_state(&self) {
        let mut ctrl = self.ctrl.lock().unwrap();
        if !ctrl.dirty {
            return;
        }
        ctrl.dirty = false;
        let pos = self.status().pos();
        let mut s = format!(
            "mod={}\nxfade={}\nnorm={}\ntekrar={}\neq={}\neqad={}\ntema={}\nvurgu={}\ndil={}\npos={}\nsaniye={:.1}\n",
            ctrl.mode.code(),
            ctrl.xfade,
            ctrl.normalize as u8,
            ctrl.repeat.code(),
            ctrl.eq.iter().map(|g| format!("{g:.1}")).collect::<Vec<_>>().join(","),
            ctrl.eq_preset,
            ctrl.tema,
            ctrl.vurgu,
            ctrl.dil,
            ctrl.pos,
            pos
        );
        for q in ctrl.queue.iter().take(2000) {
            s += &format!("q={q}\n");
        }
        let _ = fs::write(self.data_dir.join("durum.txt"), s);
        let mut st = String::new();
        for (p, x) in &ctrl.stats {
            st += &format!("{}\t{}\t{}\t{}\t{}\n", p, x.plays, x.last, x.fav as u8, x.skips);
        }
        let _ = fs::write(self.data_dir.join("istatistik.tsv"), st);
        let mut pl = String::new();
        for (name, items) in &ctrl.playlists {
            if items.is_empty() {
                pl += &format!("{name}\t\n");
            }
            for it in items {
                pl += &format!("{name}\t{it}\n");
            }
        }
        let _ = fs::write(self.data_dir.join("listeler.tsv"), pl);
    }

    pub fn notification_info(&self) -> (String, String, bool) {
        let path = self.status().path.lock().unwrap().clone();
        let playing = self.status().playing.load(Relaxed);
        let lib = self.lib.read().unwrap();
        match lib.get(&path) {
            Some(t) => (t.title.clone(), if t.artist.is_empty() { "Ahenk".into() } else { t.artist.clone() }, playing),
            None => ("Ahenk".into(), String::new(), playing),
        }
    }

    pub fn mark_dirty(&self) {
        self.ctrl.lock().unwrap().dirty = true;
    }
}

fn shuffle(ctrl: &mut Ctrl, v: &mut [String]) {
    for i in (1..v.len()).rev() {
        let j = (ctrl.rand() as usize) % (i + 1);
        v.swap(i, j);
    }
}

fn load_state(dir: &std::path::Path, ctrl: &mut Ctrl) -> f64 {
    let Ok(s) = fs::read_to_string(dir.join("durum.txt")) else { return 0.0 };
    let mut secs = 0.0;
    for line in s.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "mod" => ctrl.mode = Mode::from_code(v),
            "xfade" => ctrl.xfade = v.parse().unwrap_or(4.0),
            "norm" => ctrl.normalize = v == "1",
            "tekrar" => {
                ctrl.repeat = match v {
                    "0" => Tekrar::Kapali,
                    "2" => Tekrar::Tek,
                    _ => Tekrar::Tumu,
                }
            }
            "eq" => {
                for (i, x) in v.split(',').enumerate().take(5) {
                    ctrl.eq[i] = x.parse().unwrap_or(0.0);
                }
            }
            "eqad" => ctrl.eq_preset = v.to_string(),
            "tema" => ctrl.tema = v.parse().unwrap_or(0),
            "vurgu" => ctrl.vurgu = v.parse().unwrap_or(0),
            "dil" => ctrl.dil = v.parse().unwrap_or(0),
            "pos" => ctrl.pos = v.parse().unwrap_or(0),
            "saniye" => secs = v.parse().unwrap_or(0.0),
            "q" => ctrl.queue.push(v.to_string()),
            _ => {}
        }
    }
    if ctrl.pos >= ctrl.queue.len() {
        ctrl.pos = 0;
    }
    secs
}

fn load_playlists(dir: &std::path::Path) -> BTreeMap<String, Vec<String>> {
    let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok(s) = fs::read_to_string(dir.join("listeler.tsv")) {
        for line in s.lines() {
            if let Some((name, path)) = line.split_once('\t') {
                let e = m.entry(name.to_string()).or_default();
                if !path.is_empty() {
                    e.push(path.to_string());
                }
            }
        }
    }
    m
}

fn load_stats(dir: &std::path::Path) -> HashMap<String, Stat> {
    let mut m = HashMap::new();
    if let Ok(s) = fs::read_to_string(dir.join("istatistik.tsv")) {
        for line in s.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() >= 4 {
                m.insert(
                    f[0].to_string(),
                    Stat {
                        plays: f[1].parse().unwrap_or(0),
                        last: f[2].parse().unwrap_or(0),
                        fav: f[3] == "1",
                        skips: f.get(4).and_then(|x| x.parse().ok()).unwrap_or(0),
                    },
                );
            }
        }
    }
    m
}
