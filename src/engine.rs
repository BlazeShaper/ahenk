//! Ses motoru: symphonia ile çözme, kübik yeniden örnekleme, çapraz geçiş,
//! uyku modu (ses kısılırken alçak geçiren filtreyle "uzaklaşma"), cpal/AAudio çıkışı.

use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymErr;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

/// Çalınacak parçanın tanımı.
#[derive(Clone, Debug)]
pub struct Spec {
    pub path: String,
    /// Başlangıç saniyesi
    pub start: f64,
    /// Bu kadar saniye çaldıktan sonra sıradakine geç (Hızlı Tur)
    pub limit: Option<f64>,
    /// Ses normalizasyonu kazancı (dB)
    pub gain_db: f32,
}

pub enum Cmd {
    Load(Spec, bool),
    SetNext(Option<Spec>),
    Play,
    Pause,
    Toggle,
    Seek(f64),
    ClearLimit,
    Crossfade(f32),
    Sleep(Option<f64>),
    /// 5 bantlı ekolayzer kazançları (dB): 60, 230, 910, 3600, 14000 Hz
    Eq([f32; 5]),
    Stop,
}

#[derive(Debug, Clone)]
pub enum Event {
    Started(String),
    QueueEnded,
    Failed(String, String),
    SleepDone,
}

pub const VIZ_LEN: usize = 2048;

/// UI'nin okuduğu paylaşılan durum.
pub struct Status {
    pub playing: AtomicBool,
    pub pos_ms: AtomicU64,
    pub dur_ms: AtomicU64,
    pub path: Mutex<String>,
    pub sleep_left_ms: AtomicU64,
    pub sleep_total_ms: AtomicU64,
    pub limit_active: AtomicBool,
    pub volume: AtomicU32,
    pub out_rate: AtomicU32,
    pub device_lost: AtomicU64,
    /// motor içinde açık bir parça var mı
    pub loaded: AtomicBool,
    /// ses odağı geçici kısma
    pub duck: AtomicBool,
    viz: Mutex<(Vec<f32>, usize)>,
    paused: AtomicBool,
    flush_req: AtomicU32,
    flush_ack: AtomicU32,
}

impl Status {
    pub fn pos(&self) -> f64 {
        self.pos_ms.load(Relaxed) as f64 / 1000.0
    }
    pub fn dur(&self) -> f64 {
        self.dur_ms.load(Relaxed) as f64 / 1000.0
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Relaxed))
    }
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 1.0).to_bits(), Relaxed)
    }
    /// En son çalınan VIZ_LEN örneği (mono) döndürür.
    pub fn viz_snapshot(&self, out: &mut Vec<f32>) {
        out.clear();
        if let Ok(g) = self.viz.lock() {
            let (buf, w) = &*g;
            out.extend_from_slice(&buf[*w..]);
            out.extend_from_slice(&buf[..*w]);
        }
    }
}

pub struct Engine {
    pub tx: Sender<Cmd>,
    pub status: Arc<Status>,
}

impl Engine {
    pub fn start(events: Sender<Event>) -> Engine {
        let status = Arc::new(Status {
            playing: AtomicBool::new(false),
            pos_ms: AtomicU64::new(0),
            dur_ms: AtomicU64::new(0),
            path: Mutex::new(String::new()),
            sleep_left_ms: AtomicU64::new(0),
            sleep_total_ms: AtomicU64::new(0),
            limit_active: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            out_rate: AtomicU32::new(48000),
            device_lost: AtomicU64::new(0),
            loaded: AtomicBool::new(false),
            duck: AtomicBool::new(false),
            viz: Mutex::new((vec![0.0; VIZ_LEN], 0)),
            paused: AtomicBool::new(true),
            flush_req: AtomicU32::new(0),
            flush_ack: AtomicU32::new(0),
        });
        // ~0.25 sn stereo tampon (48 kHz)
        let (prod, cons) = RingBuffer::<f32>::new(48000 / 2);
        let cons = Arc::new(Mutex::new(cons));
        {
            let st = status.clone();
            let ev = events.clone();
            std::thread::Builder::new()
                .name("ahenk-cikis".into())
                .spawn(move || output_thread(st, cons, ev))
                .unwrap();
        }
        let (tx, rx) = channel();
        {
            let st = status.clone();
            std::thread::Builder::new()
                .name("ahenk-cozucu".into())
                .spawn(move || Mixer::new(st, prod, rx, events).run())
                .unwrap();
        }
        Engine { tx, status }
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

// ------------------------------------------------------------------ çıkış

fn output_thread(st: Arc<Status>, cons: Arc<Mutex<Consumer<f32>>>, _ev: Sender<Event>) {
    // akış kurulurken kulaklık/Bluetooth gibi harici çıkış var mıydı
    let mut harici = crate::platform::has_external_output();
    loop {
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match build_stream(&st, &cons, failed.clone()) {
            Ok(s) => s,
            Err(e) => {
                log::error!("ses çıkışı açılamadı: {e}");
                std::thread::sleep(Duration::from_millis(1000));
                continue;
            }
        };
        if let Err(e) = stream.play() {
            log::error!("play: {e}");
        }
        // Duraklatılınca akışı gerçekten durdur: sessizlik çalan açık akış Android'e "hâlâ çalıyor"
        // der; Bluetooth kulaklık (AVRCP) bu yüzden Oynat yerine tekrar Duraklat gönderiyordu.
        let mut stream_paused = false;
        let mut paused_at: Option<Instant> = None;
        while !failed.load(Relaxed) {
            let paused = st.paused.load(Relaxed);
            if paused {
                let since = *paused_at.get_or_insert_with(Instant::now);
                // kısa bekleme: yumuşak kısılma (20 ms) bitsin, hızlı aç/kapa akışı yormasın
                if !stream_paused && since.elapsed() > Duration::from_millis(1500) {
                    match stream.pause() {
                        Ok(()) => stream_paused = true,
                        Err(e) => log::warn!("akış duraklatılamadı: {e}"),
                    }
                }
            } else {
                paused_at = None;
                if stream_paused {
                    stream_paused = false;
                    if let Err(e) = stream.play() {
                        // duraklatılmış akış (ekran kapalıyken ses yolu değişince) geri açılamadı: yeniden kur
                        log::warn!("akış sürdürülemedi, yeniden kuruluyor: {e}");
                        break;
                    }
                }
            }
            if stream_paused {
                // geri çağrı çalışmıyor: tampon boşaltma isteklerini burada karşıla
                serve_flush(&st, &cons);
                std::thread::sleep(Duration::from_millis(10));
            } else {
                std::thread::sleep(Duration::from_millis(if paused { 30 } else { 150 }));
            }
        }
        drop(stream);
        log::warn!("ses cihazı değişti, çıkış yeniden kuruluyor");
        std::thread::sleep(Duration::from_millis(300));
        // Akış kesilmesi her zaman "kulaklık çıkarıldı" demek değil: Bluetooth kulaklık duraklatınca ses
        // bağlantısını uykuya alır, Oynat'ta yeniden kurar ve Android eski akışı keser. Yalnızca harici
        // çıkış gerçekten kaybolduysa (hoparlörden patlamasın diye) duraklat; yoksa kaldığı yerden sürsün.
        let simdi = crate::platform::has_external_output();
        let cikarildi = harici == Some(true) && simdi == Some(false);
        if cikarildi && st.playing.load(Relaxed) {
            st.paused.store(true, Relaxed);
            st.playing.store(false, Relaxed);
            log::info!("harici ses çıkışı ayrıldı: duraklatıldı");
        }
        if cikarildi {
            st.device_lost.fetch_add(1, Relaxed);
        }
        harici = simdi.or(harici);
    }
}

/// Akış durdurulmuşken çözücünün tampon boşaltma isteğini çıkış geri çağrısı yerine karşıla
fn serve_flush(st: &Status, cons: &Mutex<Consumer<f32>>) {
    let req = st.flush_req.load(Acquire);
    if req == st.flush_ack.load(Relaxed) {
        return;
    }
    if let Ok(mut c) = cons.try_lock() {
        let n = c.slots();
        if let Ok(chunk) = c.read_chunk(n) {
            chunk.commit_all();
        }
        st.flush_ack.store(req, Release);
    }
}

fn build_stream(
    st: &Arc<Status>,
    cons: &Arc<Mutex<Consumer<f32>>>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("çıkış cihazı yok")?;
    let def = dev.default_output_config().map_err(|e| e.to_string())?;
    let mut cfg: cpal::StreamConfig = def.clone().into();
    let rate = cfg.sample_rate;
    cfg.channels = cfg.channels.max(1);
    let ch = cfg.channels as usize;
    st.out_rate.store(rate as u32, Relaxed);
    log::info!("ses çıkışı: {:?} {} Hz {} kanal", def.sample_format(), rate, ch);

    let mut gain = 0.0f32;
    let step = 1.0 / (0.02 * rate as f32);
    let st2 = st.clone();
    let cons2 = cons.clone();
    let mut tmp: Vec<f32> = Vec::new();
    let mut fill = move |data_len: usize, tmp: &mut Vec<f32>| {
        tmp.clear();
        tmp.resize(data_len, 0.0);
        let Ok(mut c) = cons2.try_lock() else { return };
        let req = st2.flush_req.load(Acquire);
        if req != st2.flush_ack.load(Relaxed) {
            let n = c.slots();
            if let Ok(chunk) = c.read_chunk(n) {
                chunk.commit_all();
            }
            st2.flush_ack.store(req, Release);
            gain = 0.0;
        }
        let paused = st2.paused.load(Relaxed);
        let vol = st2.volume() * if st2.duck.load(Relaxed) { 0.25 } else { 1.0 };
        let target = if paused { 0.0 } else { vol };
        let mut viz = st2.viz.try_lock().ok();
        for f in tmp.chunks_mut(ch) {
            if gain < target {
                gain = (gain + step).min(target);
            } else if gain > target {
                gain = (gain - step).max(target);
            }
            if paused && gain <= 0.0 {
                break;
            }
            if c.slots() < 2 {
                break; // tampon boş
            }
            let l = c.pop().unwrap_or(0.0);
            let r = c.pop().unwrap_or(0.0);
            if ch >= 2 {
                f[0] = l * gain;
                f[1] = r * gain;
            } else {
                f[0] = (l + r) * 0.5 * gain;
            }
            if let Some(v) = viz.as_mut() {
                let (buf, w) = &mut **v;
                buf[*w] = (l + r) * 0.5;
                *w = (*w + 1) % VIZ_LEN;
            }
        }
    };
    let err_fn = move |e| {
        log::warn!("akış hatası: {e:?}");
        failed.store(true, Relaxed);
    };
    match def.sample_format() {
        cpal::SampleFormat::I16 => dev
            .build_output_stream::<i16, _, _>(
                cfg,
                move |data: &mut [i16], _| {
                    fill(data.len(), &mut tmp);
                    for (d, s) in data.iter_mut().zip(tmp.iter()) {
                        *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| e.to_string()),
        _ => dev
            .build_output_stream::<f32, _, _>(
                cfg,
                move |data: &mut [f32], _| {
                    fill(data.len(), &mut tmp);
                    for (d, s) in data.iter_mut().zip(tmp.iter()) {
                        *d = s.clamp(-1.0, 1.0);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| e.to_string()),
    }
}

// ------------------------------------------------------------------ kaynak (tek dosya)

pub struct Source {
    pub path: String,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    tb: Option<TimeBase>,
    pub rate: u32,
    dur: f64,
    /// stereo, src örnekleme hızında, araya serpiştirilmiş
    buf: Vec<f32>,
    /// buf[0]'ın dosyadaki mutlak kare indeksi
    buf_base: f64,
    /// buf içindeki kesirli okuma konumu (kare)
    idx: f64,
    skip_frames: usize,
    eof: bool,
    end_secs: Option<f64>,
    gain: f32,
    fade_in: f32,
    tmp: Vec<f32>,
}

impl Source {
    pub fn open(spec: &Spec) -> Result<Source, String> {
        let file = File::open(&spec.path).map_err(|e| e.to_string())?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = std::path::Path::new(&spec.path).extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| e.to_string())?;
        let track = format.default_track(TrackType::Audio).ok_or("ses izi yok")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or("ses parametresi yok")?
            .clone();
        let rate = params.sample_rate.unwrap_or(44100);
        let tb = track.time_base;
        let dur = match (track.duration, tb) {
            (Some(d), Some(tb)) => tb
                .calc_time(Timestamp::new(d.get() as i64))
                .map(|t| t.as_secs_f64())
                .unwrap_or(0.0),
            _ => track.num_frames.map(|n| n as f64 / rate as f64).unwrap_or(0.0),
        };
        let track_id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| e.to_string())?;
        let mut s = Source {
            path: spec.path.clone(),
            format,
            decoder,
            track_id,
            tb,
            rate,
            dur,
            buf: Vec::with_capacity(16384),
            buf_base: 0.0,
            idx: 0.0,
            skip_frames: 0,
            eof: false,
            end_secs: None,
            gain: 10f32.powf(spec.gain_db / 20.0),
            fade_in: 1.0,
            tmp: Vec::new(),
        };
        if spec.start > 0.5 {
            s.seek(spec.start);
            s.fade_in = 0.0;
        }
        if let Some(l) = spec.limit {
            s.end_secs = Some(spec.start + l);
        }
        Ok(s)
    }

    pub fn dur(&self) -> f64 {
        self.dur
    }
    pub fn pos(&self) -> f64 {
        (self.buf_base + self.idx) / self.rate as f64
    }
    /// Sınır (Hızlı Tur) veya dosya sonuna kalan süre
    pub fn remaining(&self) -> f64 {
        let end = match self.end_secs {
            Some(e) if self.dur > 0.0 => e.min(self.dur),
            Some(e) => e,
            None => self.dur,
        };
        if end <= 0.0 {
            return f64::INFINITY;
        }
        end - self.pos()
    }

    pub fn seek(&mut self, secs: f64) {
        let secs = secs.max(0.0);
        let Some(time) = Time::try_from_secs_f64(secs) else { return };
        match self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track_id) }) {
            Ok(st) => {
                self.decoder.reset();
                let to_secs = |ts: Timestamp| -> f64 {
                    match self.tb {
                        Some(tb) => tb.calc_time(ts).map(|t| t.as_secs_f64()).unwrap_or(0.0),
                        None => ts.get() as f64 / self.rate as f64,
                    }
                };
                let actual = to_secs(st.actual_ts);
                let req = to_secs(st.required_ts);
                self.buf.clear();
                self.idx = 0.0;
                self.buf_base = (req * self.rate as f64).round();
                self.skip_frames = ((req - actual).max(0.0) * self.rate as f64) as usize;
                self.eof = false;
            }
            Err(e) => log::warn!("arama hatası {}: {e}", self.path),
        }
    }

    /// Bir paket çöz ve buf'a ekle. false = dosya bitti.
    fn decode_more(&mut self) -> bool {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return false,
                Err(SymErr::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(_) => return false,
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(ab) => {
                    let ch = ab.spec().channels().count().max(1);
                    let n = ab.samples_interleaved();
                    self.tmp.resize(n, 0.0);
                    ab.copy_to_slice_interleaved(&mut self.tmp[..]);
                    let frames = n / ch;
                    let mut start = 0;
                    if self.skip_frames > 0 {
                        start = self.skip_frames.min(frames);
                        self.skip_frames -= start;
                    }
                    for f in start..frames {
                        let i = f * ch;
                        let (l, r) = if ch == 1 {
                            (self.tmp[i], self.tmp[i])
                        } else {
                            (self.tmp[i], self.tmp[i + 1])
                        };
                        self.buf.push(l);
                        self.buf.push(r);
                    }
                    return true;
                }
                Err(SymErr::DecodeError(_)) => continue,
                Err(SymErr::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(_) => return false,
            }
        }
    }

    /// out'a (stereo, out_rate) en fazla n kare ekler; eklenen kare sayısı döner.
    pub fn read(&mut self, out: &mut Vec<f32>, n: usize, out_rate: u32) -> usize {
        let step = self.rate as f64 / out_rate as f64;
        let fade_step = 1.0 / (0.15 * out_rate as f32);
        let mut produced = 0;
        while produced < n {
            if let Some(end) = self.end_secs {
                if self.pos() >= end {
                    break;
                }
            }
            let frames = self.buf.len() / 2;
            let i = self.idx.floor() as usize;
            if i + 3 > frames {
                if self.eof {
                    // kalan son kareleri doğrusal ver
                    if i + 1 >= frames {
                        break;
                    }
                } else {
                    // tüketilenleri at (bir kare geçmiş tut)
                    if i > 1 {
                        let drop = i - 1;
                        self.buf.drain(..drop * 2);
                        self.idx -= drop as f64;
                        self.buf_base += drop as f64;
                    }
                    if !self.decode_more() {
                        self.eof = true;
                    }
                    continue;
                }
            }
            let t = (self.idx - i as f64) as f32;
            let get = |k: isize, c: usize| -> f32 {
                let k = (i as isize + k).clamp(0, frames as isize - 1) as usize;
                self.buf[k * 2 + c]
            };
            let mut lr = [0f32; 2];
            for (c, v) in lr.iter_mut().enumerate() {
                // 4 noktalı kübik Hermite (Catmull-Rom) ara değerleme
                let (y0, y1, y2, y3) = (get(-1, c), get(0, c), get(1, c), get(2, c));
                let a = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3;
                let b = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                let cc = -0.5 * y0 + 0.5 * y2;
                *v = ((a * t + b) * t + cc) * t + y1;
            }
            if self.fade_in < 1.0 {
                self.fade_in = (self.fade_in + fade_step).min(1.0);
            }
            let g = self.gain * self.fade_in;
            out.push(lr[0] * g);
            out.push(lr[1] * g);
            self.idx += step;
            produced += 1;
        }
        produced
    }
}

// ------------------------------------------------------------------ alçak geçiren (uyku modu)

#[derive(Default, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z: [[f32; 2]; 2],
}

impl Biquad {
    fn lowpass(&mut self, fc: f32, fs: f32) {
        let w = 2.0 * std::f32::consts::PI * (fc / fs).min(0.45);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * 0.7071);
        let a0 = 1.0 + alpha;
        self.b0 = (1.0 - c) / 2.0 / a0;
        self.b1 = (1.0 - c) / a0;
        self.b2 = self.b0;
        self.a1 = -2.0 * c / a0;
        self.a2 = (1.0 - alpha) / a0;
    }
    fn peaking(&mut self, fc: f32, gain_db: f32, q: f32, fs: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * std::f32::consts::PI * (fc / fs).min(0.45);
        let (sn, cs) = w.sin_cos();
        let alpha = sn / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = -2.0 * cs / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = -2.0 * cs / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }
    fn process(&mut self, buf: &mut [f32]) {
        for f in buf.chunks_mut(2) {
            for c in 0..2 {
                let x = f[c];
                let z = &mut self.z[c];
                let y = self.b0 * x + z[0];
                z[0] = self.b1 * x - self.a1 * y + z[1];
                z[1] = self.b2 * x - self.a2 * y;
                f[c] = y;
            }
        }
    }
}

// ------------------------------------------------------------------ karıştırıcı

struct Mixer {
    st: Arc<Status>,
    prod: Producer<f32>,
    rx: Receiver<Cmd>,
    ev: Sender<Event>,
    cur: Option<Source>,
    next_spec: Option<Spec>,
    next_src: Option<Source>,
    /// sıradaki açılamadı (Failed gönderildi, çekirdek zaten ilerletecek)
    next_failed: bool,
    xfade: f32,
    xfade_len: f64,
    xfade_pos: f64,
    sleep_end: Option<(Instant, f64)>,
    lp: Biquad,
    eq: [Biquad; 5],
    eq_gain: [f32; 5],
    eq_rate: u32,
    a: Vec<f32>,
    b: Vec<f32>,
}

impl Mixer {
    fn new(st: Arc<Status>, prod: Producer<f32>, rx: Receiver<Cmd>, ev: Sender<Event>) -> Mixer {
        Mixer {
            st,
            prod,
            rx,
            ev,
            cur: None,
            next_spec: None,
            next_src: None,
            next_failed: false,
            xfade: 4.0,
            xfade_len: 0.0,
            xfade_pos: 0.0,
            sleep_end: None,
            lp: Biquad::default(),
            eq: [Biquad::default(); 5],
            eq_gain: [0.0; 5],
            eq_rate: 0,
            a: Vec::new(),
            b: Vec::new(),
        }
    }

    fn flush(&mut self) {
        let req = self.st.flush_req.fetch_add(1, AcqRel) + 1;
        let t0 = Instant::now();
        while self.st.flush_ack.load(Acquire) != req && t0.elapsed() < Duration::from_millis(150) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn set_paused(&mut self, p: bool) {
        self.st.paused.store(p, Relaxed);
        self.st.playing.store(!p && self.cur.is_some(), Relaxed);
    }

    fn start_source(&mut self, s: Source) {
        *self.st.path.lock().unwrap() = s.path.clone();
        self.st.dur_ms.store((s.dur() * 1000.0) as u64, Relaxed);
        self.st.limit_active.store(s.end_secs.is_some(), Relaxed);
        let _ = self.ev.send(Event::Started(s.path.clone()));
        self.cur = Some(s);
        self.st.loaded.store(true, Relaxed);
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Load(spec, autoplay) => {
                self.next_src = None;
                // eski sıradaki yeni parçaya karışmasın; yenisi Started → SetNext ile gelir
                self.next_spec = None;
                self.next_failed = false;
                self.xfade_len = 0.0;
                self.flush();
                match Source::open(&spec) {
                    Ok(s) => {
                        self.start_source(s);
                        self.set_paused(!autoplay);
                    }
                    Err(e) => {
                        log::warn!("açılamadı {}: {e}", spec.path);
                        let _ = self.ev.send(Event::Failed(spec.path, e));
                    }
                }
            }
            Cmd::SetNext(s) => {
                let same = match (&s, &self.next_spec) {
                    (Some(a), Some(b)) => a.path == b.path && a.start == b.start && a.limit == b.limit,
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    self.next_spec = s;
                    if self.xfade_len == 0.0 {
                        self.next_src = None;
                    }
                }
            }
            Cmd::Play => self.set_paused(false),
            Cmd::Pause => self.set_paused(true),
            Cmd::Toggle => {
                let p = !self.st.paused.load(Relaxed);
                self.set_paused(p)
            }
            Cmd::Seek(t) => {
                if self.next_src.is_some() && self.xfade_len > 0.0 {
                    // çapraz geçişin ortasında arama: yeni parçaya bağlan
                    self.finish_crossfade();
                }
                self.flush();
                if let Some(c) = self.cur.as_mut() {
                    c.seek(t);
                }
            }
            Cmd::ClearLimit => {
                if let Some(c) = self.cur.as_mut() {
                    c.end_secs = None;
                }
                self.st.limit_active.store(false, Relaxed);
            }
            Cmd::Crossfade(x) => self.xfade = x.clamp(0.0, 12.0),
            Cmd::Sleep(s) => {
                self.sleep_end = s.map(|secs| (Instant::now() + Duration::from_secs_f64(secs), secs));
                self.st.sleep_total_ms.store(s.map(|x| (x * 1000.0) as u64).unwrap_or(0), Relaxed);
                if s.is_none() {
                    self.st.sleep_left_ms.store(0, Relaxed);
                }
            }
            Cmd::Eq(g) => {
                self.eq_gain = g;
                self.eq_rate = 0; // katsayıları yeniden hesapla
            }
            Cmd::Stop => {
                self.flush();
                self.cur = None;
                self.next_src = None;
                self.st.loaded.store(false, Relaxed);
                self.set_paused(true);
            }
        }
    }

    fn finish_crossfade(&mut self) {
        // next_spec burada silinmez: open_next onu zaten aldı; şu an dolu ise çekirdeğin
        // geçiş sırasında (Started olayına yanıt olarak) gönderdiği YENİ sıradakidir.
        if let Some(n) = self.next_src.take() {
            self.cur = Some(n);
        }
        self.xfade_len = 0.0;
    }

    fn update_status(&self) {
        let rate = self.st.out_rate.load(Relaxed).max(8000) as f64;
        let buffered = (self.prod.buffer().capacity() - self.prod.slots()) as f64 / 2.0 / rate;
        if let Some(c) = &self.cur {
            let p = (c.pos() - buffered).max(0.0);
            self.st.pos_ms.store((p * 1000.0) as u64, Relaxed);
        }
    }

    fn run(mut self) {
        let block = 1024usize;
        loop {
            let paused = self.st.paused.load(Relaxed);
            let room = self.prod.slots() / 2;
            let idle = paused || self.cur.is_none() || room < block;
            let wait = if idle { Duration::from_millis(8) } else { Duration::ZERO };
            match self.rx.recv_timeout(wait) {
                Ok(c) => {
                    self.handle(c);
                    while let Ok(c) = self.rx.try_recv() {
                        self.handle(c);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tick_sleep();
            self.update_status();
            if self.st.paused.load(Relaxed) || self.cur.is_none() {
                continue;
            }
            let room = self.prod.slots() / 2;
            if room < block {
                continue;
            }
            self.render(block);
        }
    }

    fn tick_sleep(&mut self) {
        let Some((end, total)) = self.sleep_end else {
            return;
        };
        let now = Instant::now();
        let left = end.saturating_duration_since(now).as_secs_f64();
        self.st.sleep_left_ms.store((left * 1000.0) as u64, Relaxed);
        if left <= 0.0 {
            self.sleep_end = None;
            self.st.sleep_left_ms.store(0, Relaxed);
            self.st.sleep_total_ms.store(0, Relaxed);
            self.set_paused(true);
            let _ = self.ev.send(Event::SleepDone);
        }
        let _ = total;
    }

    /// Uyku modunda kazanç ve filtre kesim frekansı
    fn sleep_shape(&self) -> (f32, Option<f32>) {
        let Some((end, total)) = self.sleep_end else {
            return (1.0, None);
        };
        let fade_len = (total * 0.6).min(600.0).max(5.0);
        let left = end.saturating_duration_since(Instant::now()).as_secs_f64();
        if left >= fade_len {
            return (1.0, None);
        }
        let p = (1.0 - left / fade_len).clamp(0.0, 1.0) as f32;
        let gain = (1.0 - p).powf(1.6);
        let fc = 16000.0 * (250.0f32 / 16000.0).powf(p);
        (gain, Some(fc))
    }

    fn open_next(&mut self) -> Option<Source> {
        let spec = self.next_spec.take()?;
        match Source::open(&spec) {
            Ok(s) => Some(s),
            Err(e) => {
                self.next_failed = true;
                let _ = self.ev.send(Event::Failed(spec.path, e));
                None
            }
        }
    }

    fn render(&mut self, n: usize) {
        let rate = self.st.out_rate.load(Relaxed).max(8000);
        self.a.clear();
        let mut got = self.cur.as_mut().unwrap().read(&mut self.a, n, rate);

        // çapraz geçiş başlat?
        let remaining = self.cur.as_ref().unwrap().remaining();
        if self.xfade > 0.0
            && self.xfade_len == 0.0
            && self.next_src.is_none()
            && self.next_spec.is_some()
            && remaining <= self.xfade as f64
            && remaining > 0.05
        {
            if let Some(s) = self.open_next() {
                self.xfade_len = remaining.max(0.3);
                self.xfade_pos = 0.0;
                *self.st.path.lock().unwrap() = s.path.clone();
                self.st.dur_ms.store((s.dur() * 1000.0) as u64, Relaxed);
                let _ = self.ev.send(Event::Started(s.path.clone()));
                self.next_src = Some(s);
            }
        }

        if self.xfade_len > 0.0 {
            if let Some(nx) = self.next_src.as_mut() {
                self.b.clear();
                let gb = nx.read(&mut self.b, n, rate);
                self.a.resize(n * 2, 0.0);
                self.b.resize(n * 2, 0.0);
                let dt = 1.0 / rate as f64;
                for i in 0..n {
                    let p = (self.xfade_pos / self.xfade_len).clamp(0.0, 1.0);
                    let (go, gi) = ((p * std::f64::consts::FRAC_PI_2).cos() as f32, (p * std::f64::consts::FRAC_PI_2).sin() as f32);
                    self.a[i * 2] = self.a[i * 2] * go + self.b[i * 2] * gi;
                    self.a[i * 2 + 1] = self.a[i * 2 + 1] * go + self.b[i * 2 + 1] * gi;
                    self.xfade_pos += dt;
                }
                got = n.min(got.max(gb));
                let cur_done = got < n || self.xfade_pos >= self.xfade_len;
                if self.xfade_pos >= self.xfade_len || cur_done {
                    let lim = self.next_src.as_ref().map(|s| s.end_secs.is_some()).unwrap_or(false);
                    self.finish_crossfade();
                    self.st.limit_active.store(lim, Relaxed);
                }
                got = n;
            }
        } else if got < n {
            // gapless: parça bitti, sıradakine bağlan
            let had_next = self.next_spec.is_some() || std::mem::take(&mut self.next_failed);
            match self.open_next() {
                Some(s) => {
                    self.start_source(s);
                    let need = n - got;
                    let g2 = self.cur.as_mut().unwrap().read(&mut self.a, need, rate);
                    got += g2;
                }
                None => {
                    // kuyruk bitti
                    self.cur = None;
                    self.st.loaded.store(false, Relaxed);
                    self.set_paused(true);
                    self.st.pos_ms.store(0, Relaxed);
                    // sıradaki açılamadıysa Failed olayı zaten bir sonrakine geçirir
                    if !had_next {
                        let _ = self.ev.send(Event::QueueEnded);
                    }
                }
            }
        }

        self.a.truncate(got * 2);
        if self.eq_gain.iter().any(|g| g.abs() > 0.05) {
            if self.eq_rate != rate {
                self.eq_rate = rate;
                const F: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];
                for i in 0..5 {
                    let z = self.eq[i].z;
                    self.eq[i].peaking(F[i], self.eq_gain[i], 0.9, rate as f32);
                    self.eq[i].z = z;
                }
            }
            // pozitif kazançta kırpılmayı önlemek için ön kısma
            let maxg = self.eq_gain.iter().cloned().fold(0.0f32, f32::max);
            let pre = 10f32.powf(-maxg * 0.6 / 20.0);
            for s in self.a.iter_mut() {
                *s *= pre;
            }
            for b in self.eq.iter_mut() {
                b.process(&mut self.a);
            }
        }
        let (g, fc) = self.sleep_shape();
        if let Some(fc) = fc {
            self.lp.lowpass(fc, rate as f32);
            self.lp.process(&mut self.a);
        }
        if g < 1.0 {
            for s in self.a.iter_mut() {
                *s *= g;
            }
        }
        if let Ok(mut chunk) = self.prod.write_chunk_uninit(self.a.len()) {
            let (s1, s2) = chunk.as_mut_slices();
            let k = s1.len();
            for (d, s) in s1.iter_mut().zip(self.a.iter()) {
                d.write(*s);
            }
            for (d, s) in s2.iter_mut().zip(self.a[k..].iter()) {
                d.write(*s);
            }
            unsafe { chunk.commit_all() };
        }
    }
}
