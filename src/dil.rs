//! Dil desteği: Türkçe (kaynak metinler) ve İngilizce.
//!
//! Arayüz metinleri kodda Türkçe yazılır; `t("…")` İngilizce seçiliyse karşılığını döndürür.
//! Değişken içeren metinler için `tf!("{n} şarkı", "{n} songs")` kullanılır.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static EN: AtomicBool = AtomicBool::new(false);

/// Ayar değerleri: 0 = telefonun dili, 1 = Türkçe, 2 = English
pub const DILLER: [&str; 3] = ["Sistem", "Türkçe", "English"];

pub fn en() -> bool {
    EN.load(Relaxed)
}

/// Dil ayarını uygula (0 ise telefonun diline bakar: Türkçe değilse İngilizce)
pub fn uygula(ayar: u8) {
    let en = match ayar {
        1 => false,
        2 => true,
        _ => crate::platform::system_language().map(|l| l != "tr").unwrap_or(false),
    };
    EN.store(en, Relaxed);
}

/// "N şarkı" / "1 song" / "N songs"
pub fn sarki(n: usize) -> String {
    if en() {
        if n == 1 { "1 song".into() } else { format!("{n} songs") }
    } else {
        format!("{n} şarkı")
    }
}

/// Değişkenli metin: `tf!("Türkçe {x}", "English {x}")`
#[macro_export]
macro_rules! tf {
    ($tr:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::dil::en() { format!($en $(, $a)*) } else { format!($tr $(, $a)*) }
    };
}

/// Sabit metni seçili dile çevir (karşılığı yoksa olduğu gibi döner)
pub fn t(s: &str) -> &str {
    if !en() {
        return s;
    }
    match s {
        // dil ayarı
        "Sistem" => "System",
        "Dil" => "Language",
        // sekmeler ve başlıklar
        "Kitaplık" => "Library",
        "Ses Haritası" => "Sound Map",
        "Çalıyor" => "Now Playing",
        "Şarkılar" => "Songs",
        "Listeler" => "Playlists",
        "‹ Listeler" => "‹ Playlists",
        "Hızlı Tur" => "Quick Tour",
        "Uyku yolculuğu" => "Sleep journey",
        "Geçişler" => "Transitions",
        "Ekolayzer" => "Equalizer",
        "Sıradakiler" => "Up next",
        "Görünüm" => "Appearance",
        // sıralama
        "Sanatçı" => "Artist",
        "Yeni eklenen" => "Recently added",
        "En çok çalınan" => "Most played",
        "Unutulanlar" => "Forgotten",
        "Favoriler" => "Favorites",
        "Klasör" => "Folder",
        // temalar ve vurgu renkleri
        "Koyu" => "Dark",
        "AMOLED siyah" => "AMOLED black",
        "Açık" => "Light",
        "Mercan" => "Coral",
        "Mavi" => "Blue",
        "Yeşil" => "Green",
        "Mor" => "Purple",
        "Pembe" => "Pink",
        "Kehribar" => "Amber",
        // çalma modları ve tekrar
        "Sıralı" => "In order",
        "Karışık" => "Shuffle",
        "Akış" => "Flow",
        "Tekrar kapalı" => "Repeat off",
        "Tümünü tekrarla" => "Repeat all",
        "Bu şarkıyı tekrarla" => "Repeat this song",
        "Tekrar yok" => "No repeat",
        "Tümü" => "All",
        "Tek şarkı" => "One song",
        "Sıralı çalma" => "Playing in order",
        "Karışık çalma" => "Shuffle play",
        "Akış: sıradaki şarkı bu şarkıya en çok benzeyen olacak" => "Flow: the next song will be the one that sounds most like this one",
        // ekolayzer hazır ayarları
        "Düz" => "Flat",
        "Bas" => "Bass",
        "Vokal" => "Vocal",
        "Tiz" => "Treble",
        "Akustik" => "Acoustic",
        "Gece" => "Night",
        "Kulaklık" => "Headphones",
        "Özel" => "Custom",
        // mini oynatıcı ve izin
        "Bir şarkı seç" => "Pick a song",
        "Bilinmeyen sanatçı" => "Unknown artist",
        "Müziğine erişmem gerek" => "Ahenk needs access to your music",
        "Ahenk telefonundaki ses dosyalarını bulup analiz etmek için \"Müzik ve ses\" iznine ihtiyaç duyuyor. Dosyaların cihazdan hiçbir yere gönderilmez." => {
            "Ahenk needs the \"Music and audio\" permission to find and analyze the audio files on your phone. Your files never leave the device."
        }
        "  İzin ver  " => "  Allow access  ",
        // kitaplık
        "Taranıyor…" => "Scanning…",
        "Seç ve sil" => "Select & delete",
        "Ara: şarkı, sanatçı, albüm, klasör" => "Search songs, artists, albums, folders",
        "Silmek istediğin şarkılara dokun" => "Tap the songs you want to delete",
        "Seçimi temizle" => "Clear selection",
        "Tümünü seç" => "Select all",
        "Vazgeç" => "Cancel",
        "benzer sesle sonsuz" => "similar, endless",
        "15 sn'lik tadımlar" => "15-second tastes",
        "Karıştır" => "Shuffle",
        "rastgele" => "random",
        "Aramanla eşleşen şarkı bulunamadı" => "No songs match your search",
        "Aramayı temizle" => "Clear search",
        "Müziklerin aranıyor…" => "Looking for your music…",
        "Henüz favori yok. Bir şarkıya uzun basarak favorilere ekleyebilirsin." => "No favorites yet. Long-press a song to add it to your favorites.",
        "Henüz çalınan şarkı yok." => "Nothing played yet.",
        "Ses dosyası bulunamadı. Müzik dosyalarını telefonun Music veya Download klasörüne koy." => {
            "No audio files found. Put your music in the phone's Music or Download folder."
        }
        // ses haritası
        "Her nokta bir şarkı: sağa gittikçe enerjik, yukarı gittikçe parlak. Renk tempoyu gösterir. Bir noktaya dokun, oradan Akış başlasın. Parmağınla bir rota çiz, rotadaki şarkılar sırayla çalsın." => {
            "Each dot is a song: further right is more energetic, higher up is brighter. Shade shows tempo. Tap a dot to start a Flow from there. Draw a route with your finger and the songs along it play in order."
        }
        "sakin · parlak" => "calm · bright",
        "enerjik · parlak" => "energetic · bright",
        "sakin · koyu" => "calm · dark",
        "enerjik · koyu" => "energetic · dark",
        "Analiz bekleniyor…" => "Waiting for analysis…",
        "Rotanın yakınında şarkı yok" => "No songs near your route",
        // çalıyor
        "Henüz bir şey çalmıyor" => "Nothing playing yet",
        "Kitaplıktan bir şarkı seç" => "Pick a song from your library",
        "Favorilere eklendi" => "Added to favorites",
        "Favorilerden çıkarıldı" => "Removed from favorites",
        "Her şarkının en canlı 15 saniyesini dinliyorsun." => "You're hearing the liveliest 15 seconds of each song.",
        "Tamamını dinle" => "Play full song",
        "Turu bitir" => "End tour",
        "En canlı bölüme atla" => "Jump to the liveliest part",
        "Süre dolarken müzik yalnızca kısılmaz; tizler yavaşça silinir, sanki başka bir odadan geliyormuş gibi uzaklaşır." => {
            "As time runs out the music doesn't just fade: the highs slowly melt away, as if it were drifting off into another room."
        }
        "Kapalı" => "Off",
        "Çapraz geçiş" => "Crossfade",
        " sn" => " s",
        "Ses seviyelerini eşitle (analize göre)" => "Even out loudness (from analysis)",
        "Uygulama sesi" => "App volume",
        "Bu şarkı tekrar edecek." => "This song will repeat.",
        "Akış bir sonraki şarkıyı parça bitmeden seçecek." => "Flow will pick the next song before this one ends.",
        "Kuyruk boş." => "The queue is empty.",
        "Kuyruğu liste olarak kaydet" => "Save queue as playlist",
        // çalma listeleri
        "Çal" => "Play",
        "Listeyi sil" => "Delete playlist",
        "Liste boş. Kitaplıkta bir şarkıya uzun basıp \"Listeye ekle\"yi seç." => "This playlist is empty. Long-press a song in your library and choose \"Add to playlist\".",
        "dosya bulunamadı" => "file not found",
        "+ Yeni liste" => "+ New playlist",
        "Kuyruğu kaydet" => "Save queue",
        "Henüz çalma listen yok. \"+ Yeni liste\" ile oluştur, ya da bir şarkıya uzun basıp \"Listeye ekle\"yi seç." => {
            "No playlists yet. Create one with \"+ New playlist\", or long-press a song and choose \"Add to playlist\"."
        }
        // eylem menüsü
        "Sıradaki olarak çal" => "Play next",
        "Kuyruğa ekle" => "Add to queue",
        "Listeye ekle…" => "Add to playlist…",
        "Listeye ekle" => "Add to playlist",
        "Favorilerden çıkar" => "Remove from favorites",
        "Favorilere ekle" => "Add to favorites",
        "Bu şarkıdan Akış başlat" => "Start a Flow from this song",
        "En canlı 15 saniyesini dinle" => "Hear its liveliest 15 seconds",
        "Etiketleri düzenle" => "Edit tags",
        "Telefondan sil…" => "Delete from phone…",
        "+ Yeni liste oluştur" => "+ Create new playlist",
        "Yeni çalma listesi" => "New playlist",
        "Liste adı" => "Playlist name",
        "  Kaydet  " => "  Save  ",
        "Başlık" => "Title",
        "Albüm" => "Album",
        "Şarkıyı telefondan sil" => "Delete song from phone",
        "Dosyalar telefondan kalıcı olarak silinir; kuyruktan ve çalma listelerinden de çıkarılır. Bu işlem geri alınamaz." => {
            "The files are permanently deleted from your phone and removed from the queue and playlists. This can't be undone."
        }
        "  Sil  " => "  Delete  ",
        // bildirimler (toast) — çekirdek
        "Akış modu: her parça bir öncekine en yakın sesle devam eder" => "Flow mode: each song continues with the closest sound to the last",
        "Hızlı Tur: her şarkının en canlı 15 saniyesi. Beğendiğinde \"Tamamını dinle\"ye bas." => {
            "Quick Tour: the liveliest 15 seconds of each song. Tap \"Play full song\" when you like one."
        }
        "Bu adda bir liste zaten var" => "A playlist with this name already exists",
        "Çalan şarkının etiketi düzenlenemez; önce başka şarkıya geç." => "You can't edit the song that's playing; switch to another song first.",
        "Dosyaya yazmak için \"Tüm dosyalara erişim\" iznini aç, sonra tekrar Kaydet'e bas." => {
            "To write to the file, turn on \"All files access\", then tap Save again."
        }
        "Etiketler kaydedildi" => "Tags saved",
        "Silmek için \"Tüm dosyalara erişim\" iznini aç, sonra tekrar Sil'e bas." => "To delete, turn on \"All files access\", then tap Delete again.",
        "Şarkı silindi" => "Song deleted",
        "Çalan şarkı silinmedi; önce başka şarkıya geç" => "The song that's playing wasn't deleted; switch to another song first",
        "Rastgele bir şarkıdan benzer sesle sonsuz" => "Endless similar sound from a random song",
        "Son eklenenler" => "Recently added",
        "En çok çalınanlar" => "Most played",
        "Tüm şarkılar" => "All songs",
        "Sıradaki olarak eklendi" => "Will play next",
        "Kuyruğa eklendi" => "Added to queue",
        "Uyku zamanlayıcısı kapatıldı" => "Sleep timer off",
        "Şarkılar çalınamıyor; çalma durduruldu" => "Songs can't be played; playback stopped",
        "Hızlı Tur bitti" => "Quick Tour finished",
        "İyi uykular 🌙" => "Sleep well 🌙",
        // medya bildirimi
        "Önceki" => "Previous",
        "Duraklat" => "Pause",
        "Sonraki" => "Next",
        "Kapat" => "Close",
        "Çalan şarkı" => "Now playing",
        _ => s,
    }
}
