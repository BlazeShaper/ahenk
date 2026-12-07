//! Müzik kitaplığı: depolamayı tarar, etiketleri okur, önbelleğe yazar.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag};
use symphonia::core::units::Timestamp;

pub const EXTS: &[&str] = &["mp3", "flac", "ogg", "oga", "m4a", "mp4", "aac", "wav", "aif", "aiff", "caf", "mka", "alac"];

#[derive(Clone, Debug, Default)]
pub struct Features {
    pub loud_db: f32,
    /// 0..1 sakin → enerjik
    pub energy: f32,
    /// 0..1 koyu → parlak
    pub bright: f32,
    pub bpm: f32,
    /// en yoğun 15 sn'lik bölümün başlangıcı
    pub peak: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub dur: f32,
    pub mtime: u64,
    pub size: u64,
    pub feat: Option<Features>,
}

impl Track {
    pub fn folder(&self) -> &str {
        Path::new(&self.path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
    }
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ").trim().to_string()
}

pub fn read_tags(path: &str, mtime: u64, size: u64) -> Track {
    let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
    let mut t = Track { path: path.to_string(), title: stem.clone(), mtime, size, ..Default::default() };
    // "Sanatçı - Başlık" dosya adı kalıbı
    if let Some((a, b)) = stem.split_once(" - ") {
        t.artist = a.trim().to_string();
        t.title = b.trim().to_string();
    }
    let Ok(file) = fs::File::open(path) else { return t };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Ok(mut format) = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()) else {
        return t;
    };
    if let Some(track) = format.default_track(TrackType::Audio) {
        let rate = track.codec_params.as_ref().and_then(|p| p.audio()).and_then(|a| a.sample_rate).unwrap_or(44100);
        t.dur = match (track.duration, track.time_base) {
            (Some(d), Some(tb)) => tb.calc_time(Timestamp::new(d.get() as i64)).map(|x| x.as_secs_f64() as f32).unwrap_or(0.0),
            _ => track.num_frames.map(|n| n as f32 / rate as f32).unwrap_or(0.0),
        };
    }
    let mut md = format.metadata();
    let mut revs = Vec::new();
    if let Some(r) = md.current() {
        revs.push(r.clone());
    }
    while let Some(r) = md.pop() {
        revs.push(r);
    }
    if let Some(r) = md.current() {
        revs.push(r.clone());
    }
    for rev in revs {
        let mut tags: Vec<_> = rev.media.tags.iter().collect();
        for pt in &rev.per_track {
            tags.extend(pt.metadata.tags.iter());
        }
        for tag in tags {
            match &tag.std {
                Some(StandardTag::TrackTitle(s)) if !s.trim().is_empty() => t.title = clean(s),
                Some(StandardTag::Artist(s)) if !s.trim().is_empty() => t.artist = clean(s),
                Some(StandardTag::AlbumArtist(s)) if t.artist.is_empty() && !s.trim().is_empty() => t.artist = clean(s),
                Some(StandardTag::Album(s)) if !s.trim().is_empty() => t.album = clean(s),
                _ => {}
            }
        }
    }
    if t.dur <= 0.0 && size > 0 {
        // süre bilinmiyorsa 192 kbps varsay (yaklaşık)
        t.dur = size as f32 / 24000.0;
    }
    t
}

/// Depolamadaki tüm ses dosyalarını bul (path, mtime, size)
pub fn find_files() -> Vec<(String, u64, u64)> {
    let mut roots = vec!["/storage/emulated/0".to_string()];
    if let Ok(rd) = fs::read_dir("/storage") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n != "emulated" && n != "self" {
                roots.push(format!("/storage/{n}"));
            }
        }
    }
    let mut out = Vec::new();
    for r in roots {
        walk(Path::new(&r), 0, &mut out);
    }
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<(String, u64, u64)>) {
    if depth > 9 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let skip_media = dir.join(".nomedia").exists();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth == 0 && (name == "Android") {
                continue;
            }
            walk(&p, depth + 1, out);
        } else if !skip_media {
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if EXTS.contains(&ext.as_str()) {
                if let Ok(m) = e.metadata() {
                    if m.len() < 200_000 {
                        continue; // bildirim sesi vb.
                    }
                    let mt = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                    out.push((p.to_string_lossy().to_string(), mt, m.len()));
                }
            }
        }
    }
}

// ------------------------------------------------------------------ önbellek

pub fn load_cache(dir: &Path) -> Vec<Track> {
    let mut v = Vec::new();
    let Ok(s) = fs::read_to_string(dir.join("kitaplik.tsv")) else { return v };
    for line in s.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        let mut t = Track {
            path: f[0].into(),
            mtime: f[1].parse().unwrap_or(0),
            size: f[2].parse().unwrap_or(0),
            title: f[3].into(),
            artist: f[4].into(),
            album: f[5].into(),
            dur: f[6].parse().unwrap_or(0.0),
            feat: None,
        };
        if f.len() >= 12 {
            t.feat = Some(Features {
                loud_db: f[7].parse().unwrap_or(-14.0),
                energy: f[8].parse().unwrap_or(0.5),
                bright: f[9].parse().unwrap_or(0.5),
                bpm: f[10].parse().unwrap_or(0.0),
                peak: f[11].parse().unwrap_or(0.0),
            });
        }
        v.push(t);
    }
    v
}

pub fn save_cache(dir: &Path, tracks: &[Track]) {
    let mut s = String::new();
    for t in tracks {
        s += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{:.2}", t.path, t.mtime, t.size, t.title, t.artist, t.album, t.dur);
        if let Some(f) = &t.feat {
            s += &format!("\t{:.2}\t{:.4}\t{:.4}\t{:.1}\t{:.1}", f.loud_db, f.energy, f.bright, f.bpm, f.peak);
        }
        s.push('\n');
    }
    let tmp = dir.join("kitaplik.tsv.tmp");
    if fs::write(&tmp, s).is_ok() {
        let _ = fs::rename(tmp, dir.join("kitaplik.tsv"));
    }
}

/// Önbellekle diskteki dosyaları birleştir; değişenler için etiket oku.
pub fn rescan(old: &[Track], mut progress: impl FnMut(usize, usize)) -> Vec<Track> {
    let files = find_files();
    let map: HashMap<&str, &Track> = old.iter().map(|t| (t.path.as_str(), t)).collect();
    let total = files.len();
    let mut out = Vec::with_capacity(total);
    for (i, (p, mt, sz)) in files.into_iter().enumerate() {
        match map.get(p.as_str()) {
            Some(t) if t.mtime == mt && t.size == sz => out.push((*t).clone()),
            _ => out.push(read_tags(&p, mt, sz)),
        }
        if i % 10 == 0 {
            progress(i, total);
        }
    }
    out
}

/// Gömülü kapak resmini (JPEG/PNG baytları) oku
pub fn read_cover(path: &str) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let mut md = format.metadata();
    let mut best: Option<Vec<u8>> = None;
    let mut consider = |rev: &symphonia::core::meta::MetadataRevision| {
        let mut all: Vec<&symphonia::core::meta::Visual> = rev.media.visuals.iter().collect();
        for pt in &rev.per_track {
            all.extend(pt.metadata.visuals.iter());
        }
        for v in all {
            let front = matches!(v.usage, Some(symphonia::core::meta::StandardVisualKey::FrontCover));
            if best.is_none() || front {
                best = Some(v.data.to_vec());
            }
        }
    };
    if let Some(r) = md.current() {
        consider(r);
    }
    while let Some(r) = md.pop() {
        consider(&r);
    }
    if let Some(r) = md.current() {
        consider(r);
    }
    if best.is_none() {
        // klasördeki cover.jpg / folder.jpg
        let dir = Path::new(path).parent()?;
        for n in ["cover.jpg", "folder.jpg", "Cover.jpg", "Folder.jpg", "cover.png", "front.jpg", "AlbumArt.jpg"] {
            if let Ok(b) = fs::read(dir.join(n)) {
                return Some(b);
            }
        }
    }
    best
}

/// Etiketleri dosyaya yaz (lofty). Boş alanlar silinir.
pub fn write_tags(path: &str, title: &str, artist: &str, album: &str) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::prelude::*;
    use lofty::tag::Tag;
    let mut tf = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tt = tf.primary_tag_type();
    if tf.primary_tag_mut().is_none() {
        tf.insert_tag(Tag::new(tt));
    }
    let tag = tf.primary_tag_mut().ok_or("etiket oluşturulamadı")?;
    for (v, set, rem) in [
        (title, Tag::set_title as fn(&mut Tag, String), Tag::remove_title as fn(&mut Tag)),
        (artist, Tag::set_artist, Tag::remove_artist),
        (album, Tag::set_album, Tag::remove_album),
    ] {
        if v.trim().is_empty() {
            rem(tag);
        } else {
            set(tag, v.trim().to_string());
        }
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}
