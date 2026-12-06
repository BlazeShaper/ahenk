//! Parça analizi: yüksek sesllik, enerji, parlaklık (spektral ağırlık merkezi),
//! tempo (başlangıç zarfının özilintisi) ve en yoğun bölüm ("nakarat") tespiti.

use std::fs::File;
use std::path::Path;

use rustfft::{num_complex::Complex, FftPlanner};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymErr;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::library::Features;

const SR: f32 = 11025.0;
const WIN: usize = 1024;
const HOP: usize = 512;
const MAX_SECS: f32 = 420.0;

/// Dosyayı çöz, ~11 kHz mono'ya indir
fn decode_mono(path: &str) -> Option<Vec<f32>> {
    let file = File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?.clone();
    let tid = track.id;
    let rate = params.sample_rate.unwrap_or(44100) as f32;
    let mut dec = symphonia::default::get_codecs().make_audio_decoder(&params, &AudioDecoderOptions::default()).ok()?;
    let ratio = rate / SR;
    let mut out = Vec::with_capacity((SR * 240.0) as usize);
    let mut acc = 0.0f32;
    let mut acc_n = 0.0f32;
    let mut phase = 0.0f32;
    let mut tmp: Vec<f32> = Vec::new();
    loop {
        let pkt = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymErr::ResetRequired) => {
                dec.reset();
                continue;
            }
            Err(_) => break,
        };
        if pkt.track_id != tid {
            continue;
        }
        match dec.decode(&pkt) {
            Ok(ab) => {
                let ch = ab.spec().channels().count().max(1);
                let n = ab.samples_interleaved();
                tmp.resize(n, 0.0);
                ab.copy_to_slice_interleaved(&mut tmp[..]);
                for f in tmp.chunks(ch) {
                    let m = f.iter().sum::<f32>() / ch as f32;
                    acc += m;
                    acc_n += 1.0;
                    phase += 1.0;
                    if phase >= ratio {
                        phase -= ratio;
                        out.push(acc / acc_n);
                        acc = 0.0;
                        acc_n = 0.0;
                    }
                }
            }
            Err(SymErr::DecodeError(_)) => continue,
            Err(_) => break,
        }
        if out.len() as f32 > SR * MAX_SECS {
            break;
        }
    }
    if out.len() < (SR * 5.0) as usize {
        return None;
    }
    Some(out)
}

pub fn analyze(path: &str) -> Option<Features> {
    let x = decode_mono(path)?;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(WIN);
    let hann: Vec<f32> = (0..WIN).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WIN as f32).cos()).collect();
    let nfr = (x.len() - WIN) / HOP;
    let mut rms = Vec::with_capacity(nfr);
    let mut cent = Vec::with_capacity(nfr);
    let mut flux = Vec::with_capacity(nfr);
    let mut prev = vec![0f32; WIN / 2];
    let mut buf = vec![Complex::new(0f32, 0f32); WIN];
    for k in 0..nfr {
        let seg = &x[k * HOP..k * HOP + WIN];
        let mut e = 0.0;
        for (i, s) in seg.iter().enumerate() {
            e += s * s;
            buf[i] = Complex::new(s * hann[i], 0.0);
        }
        rms.push((e / WIN as f32).sqrt());
        fft.process(&mut buf);
        let mut num = 0.0;
        let mut den = 1e-9;
        let mut fl = 0.0;
        for b in 1..WIN / 2 {
            let m = buf[b].norm();
            let mlog = (1.0 + 100.0 * m).ln();
            let f = b as f32 * SR / WIN as f32;
            num += f * m;
            den += m;
            let d = mlog - prev[b];
            if d > 0.0 {
                fl += d;
            }
            prev[b] = mlog;
        }
        cent.push(num / den);
        flux.push(fl);
    }
    // sessiz kareleri dışla
    let maxr = rms.iter().cloned().fold(0.0, f32::max).max(1e-6);
    let active: Vec<usize> = (0..nfr).filter(|&i| rms[i] > maxr * 0.05).collect();
    if active.is_empty() {
        return None;
    }
    let mean_sq = active.iter().map(|&i| rms[i] * rms[i]).sum::<f32>() / active.len() as f32;
    let loud_db = 10.0 * mean_sq.max(1e-10).log10();
    let mean_cent = active.iter().map(|&i| cent[i]).sum::<f32>() / active.len() as f32;
    let mean_flux = active.iter().map(|&i| flux[i]).sum::<f32>() / active.len() as f32;

    // tempo: başlangıç zarfı özilintisi (60–190 BPM)
    let fps = SR / HOP as f32;
    let fm = flux.iter().sum::<f32>() / flux.len() as f32;
    let env: Vec<f32> = flux.iter().map(|f| (f - fm).max(0.0)).collect();
    let mut best = (0.0f32, 0.0f32);
    let lo = (fps * 60.0 / 190.0) as usize;
    let hi = (fps * 60.0 / 60.0) as usize;
    let n = env.len().min((fps * 120.0) as usize);
    for lag in lo..=hi.min(n / 2) {
        let mut s = 0.0;
        for i in 0..n - lag {
            s += env[i] * env[i + lag];
        }
        let bpm = 60.0 * fps / lag as f32;
        // ~120 BPM civarını hafifçe tercih et (log-gauss)
        let w = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        let score = s / (n - lag) as f32 * w;
        if score > best.0 {
            best = (score, bpm);
        }
    }
    let bpm = best.1;

    // en yoğun 15 sn: rms + flux kayan ortalaması
    let w = (15.0 * fps) as usize;
    let mut peak = 0.0;
    if nfr > w + 1 {
        let score: Vec<f32> = (0..nfr).map(|i| rms[i] / maxr + 0.5 * flux[i] / (mean_flux + 1e-6) / 4.0).collect();
        let mut s: f32 = score[..w].iter().sum();
        let mut bs = s;
        let mut bi = 0;
        // ilk 10 saniyeyi ve son 10 saniyeyi tercih etme
        for i in 1..nfr - w {
            s += score[i + w - 1] - score[i - 1];
            let t = i as f32 / fps;
            if t < 10.0 || (i + w) as f32 / fps > nfr as f32 / fps - 5.0 {
                continue;
            }
            if s > bs {
                bs = s;
                bi = i;
            }
        }
        peak = bi as f32 / fps;
    }

    // normalizasyon: enerji = yükseklik + başlangıç yoğunluğu + tempo
    let e_loud = ((loud_db + 30.0) / 22.0).clamp(0.0, 1.0);
    let e_flux = (mean_flux / 60.0).clamp(0.0, 1.0);
    let e_tempo = ((bpm - 70.0) / 100.0).clamp(0.0, 1.0);
    let energy = (0.45 * e_loud + 0.35 * e_flux + 0.2 * e_tempo).clamp(0.0, 1.0);
    let bright = ((mean_cent - 700.0) / 1900.0).clamp(0.0, 1.0);
    Some(Features { loud_db, energy, bright, bpm, peak })
}
