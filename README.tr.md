# Ahenk 🎵

[English](README.md) · **Türkçe**

**Rust ile yazılmış Android müzik çalar.** Arayüz, ses motoru, analiz ve hatta bildirim servisi Rust'ta; tek satır Java/Kotlin yazılmadı.

<p align="center"><img src="android/icon_512.png" width="140"></p>

<p align="center">
  <img src="docs/kitaplik.jpg" width="270" alt="Kitaplık">
  &nbsp;
  <img src="docs/caliyor.jpg" width="270" alt="Çalıyor">
</p>

## Özellikler

### Farklı olanlar
- **Ses Haritası** — Her şarkı analiz edilip enerji (sakin → enerjik) ve parlaklık (koyu → parlak) eksenlerinde bir nokta olarak yerleşir; renk tempoyu gösterir. Bir noktaya dokun → oradan **Akış** başlar. Parmağınla **rota çiz** → rotadaki şarkılar sırayla çalar.
- **Akış modu** — Rastgele karıştırma yerine, sıradaki şarkı bir öncekine sesçe en yakın olan olur; haritada yavaşça sürüklenerek ilerler. Sık atladığın şarkılar daha az seçilir.
- **Hızlı Tur** — Kitaplığı her şarkının otomatik tespit edilen **en canlı 15 saniyesiyle** gezersin; beğendiğinde "Tamamını dinle".
- **En canlı bölüme atla** — İlerleme çubuğunda nakarat bölgesi işaretli.
- **Uyku yolculuğu** — Süre dolarken müzik yalnızca kısılmaz; alçak geçiren filtreyle tizler silinir, ses "başka bir odaya" uzaklaşır.
- **Unutulanlar** — Hiç ya da uzun süredir çalınmamış şarkıları öne çıkaran sıralama.

### Temel
- MP3, FLAC, OGG/Vorbis, M4A/AAC, ALAC, WAV, AIFF (symphonia)
- Boşluksuz çalma, ayarlanabilir çapraz geçiş (0–12 sn), analize dayalı ses seviyesi eşitleme
- **Tekrar modları:** kapalı / tümü / tek şarkı
- **5 bantlı ekolayzer** (60 Hz – 14 kHz) ve hazır ayarlar: Düz, Bas, Vokal, Tiz, Akustik, Gece, Kulaklık
- **Kapak resmi:** gömülü kapak (ID3/FLAC/MP4) ya da klasördeki `cover.jpg`/`folder.jpg`; Çalıyor ekranında spektrumun ortasında, mini oynatıcıda ve bildirimde
- **Düzenlenebilir kuyruk:** sıradakine dokununca atla, ✕ ile çıkar; uzun basma menüsünden "Sıradaki olarak çal" / "Kuyruğa ekle"
- **Kilit ekranı ve Bluetooth/kulaklık düğmeleri:** MediaSession (meta veri, kapak, ilerleme çubuğu, oynat/duraklat/ileri/geri/ara)
- **Ses odağı:** telefon çağrısında duraklar, bitince devam eder; başka uygulama müzik çalınca durur; navigasyon anonsunda sesi kısar
- **Çalma listeleri:** oluştur, şarkı ekle/çıkar, sil; kuyruğu tek dokunuşla liste olarak kaydet
- **Etiket düzenleme:** başlık / sanatçı / albüm dosyaya yazılır (lofty; MP3, FLAC, M4A, OGG…). İlk kullanımda "Tüm dosyalara erişim" izni istenir.
- **Android Auto:** kategoriler (Akış, Son eklenenler, Favoriler, En çok çalınanlar, Tüm şarkılar, çalma listeleri) ve sesli arama ("Ahenk'te … çal")
- **Temalar:** Koyu, AMOLED siyah, Açık + 6 vurgu rengi
- **Şarkı silme:** Kitaplıkta "Seç ve sil" ile toplu ya da uzun basma menüsünden tek tek; dosya telefondan silinir, kuyruk ve listelerden çıkarılır
- **Dil:** Türkçe ve İngilizce (varsayılan olarak telefonun dili; Görünüm'den değiştirilebilir)
- Dairesel canlı spektrum görselleştirici
- Arka planda çalma: ön plan servisi + medya bildirimi (önceki / oynat-duraklat / sonraki / kapat)
- Kulaklık çıkınca otomatik duraklatma, favoriler, çalma istatistikleri, klasöre göre sıralama, kaldığın yerden devam

## Mimari

| Modül | Görev |
|---|---|
| `src/engine.rs` | symphonia çözücü → Catmull-Rom yeniden örnekleme → çapraz geçiş / biquad filtre → kilitsiz halka tampon → cpal (AAudio) |
| `src/analysis.rs` | ~11 kHz mono'ya indirgeme, FFT ile spektral ağırlık merkezi, spektral akı, özilintiyle tempo, en yoğun 15 sn penceresi |
| `src/core.rs` | Kuyruk, Sıralı/Karışık/Akış mantığı; UI'dan bağımsız "şef" iş parçacığı (ekran kapalıyken de sıradakini seçer) |
| `src/ui.rs` | egui/eframe arayüzü (Kitaplık, Ses Haritası, Çalıyor) |
| `src/service.rs` | JNI ile ön plan servisi ve medya bildirimi |
| `src/library.rs` | Depolama taraması, etiket okuma, önbellek |

## Kurulum

[Releases](../../releases) yoksa APK'yı kendin derle (aşağıda). Telefonda "bilinmeyen kaynaklardan yükleme" iznini vermen gerekebilir.

İlk açılışta "Müzik ve ses" izni istenir; dosyalar cihazdan hiçbir yere gönderilmez. Uygulama `Music`, `Download` dahil tüm dahili depolamayı ve SD kartı tarar (`Android/` ve `.nomedia` içeren klasörler hariç).

## Kullanım ipuçları

- **Android Auto:** Play Store dışından kurulan uygulamalar Auto'da varsayılan olarak gizlidir. Telefonda Android Auto ayarları → "Sürüm"e 10 kez dokun → geliştirici ayarlarında **"Bilinmeyen kaynaklar"**ı aç.

- Şarkıya **uzun bas** → menü: sıradaki olarak çal, kuyruğa ekle, favori, bu şarkıdan Akış, Hızlı Tur.
- Çalıyor ekranında sağ üstteki **♡** favoriye ekler; sağ alttaki döngü düğmesi tekrar modunu değiştirir.
- **Geri tuşu** uygulamayı kapatmaz, arka plana alır; müzik sürer. Bildirimdeki **Kapat** ile tamamen durdurursun.
- Çalıyor ekranında mod düğmesi **Sıralı → Karışık → Akış** arasında döner.

## Derleme (Android SDK/NDK olmadan!)

Bu proje, Google'ın SDK/NDK indirmelerine erişim olmayan bir ortamda geliştirildi; bu yüzden derleme zinciri sıfırdan kuruldu:

- **Rust std**, `-Zbuild-std` ile kaynaktan `aarch64-linux-android` için derlenir.
- **NDK yerine** `ndk/linker.sh` + `ndk/gen_stubs.py`: bionic'in sembol haritalarından (`ndk/maps`) taslak `libc/libm/libdl/liblog/libandroid/libaaudio` üretilir ve `clang` + `lld` ile bağlanır (API düzeyi kontrolüyle).
- **aapt2/d8/apksigner yerine** `android/build_apk.py`: ikili `AndroidManifest.xml`, `resources.arsc` (ikonlar + koyu tema), hizalı ZIP ve **APK Signature Scheme v2** imzası.
- **Java/Kotlin yerine** `classes.dex` doğrudan Dalvik bayt koduyla üretilir: `CalmaServisi` (ön plan servisi + ses odağı dinleyicisi), `MedyaGeriCagri` (MediaSession geri çağrıları) ve `AutoServisi` (Android Auto için MediaBrowserService). Her yöntem tek iş yapar: Rust tarafındaki `extern "system"` fonksiyonunu çağırır.

Gerekenler: Rust (stable + `rust-src`), `clang-18`/`lld`, Python 3 + `cryptography`.

```bash
./build.sh Ahenk.apk
adb install -r -g Ahenk.apk
```

İlk derlemede `android/ahenk_key.pem` imza anahtarı oluşturulur (depoya eklenmez).

Gereksinim: Android 9 (API 28)+, arm64. Samsung Galaxy A57 / Android 17 üzerinde test edildi.

## Yamalı bağımlılıklar (`vendor/`)

- **winit 0.30.13** — Android'de etkinlik yok edilince ana döngüden çıkılır ve aynı süreçte yeni `EventLoop` kurulmasına izin verilir (müzik arka planda çalarken uygulama kapatılıp yeniden açılabilsin diye).
- **eframe 0.38.0** — Askıya alınmış (penceresiz) durumda kapanırken oluşan `winit window doesn't exist` paniği giderildi.

## Lisans

[MIT](LICENSE)
