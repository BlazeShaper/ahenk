# Ahenk 🎵

**English** · [Türkçe](README.tr.md)

**An Android music player written entirely in Rust, with no Java or Kotlin and no Android SDK or NDK.** The UI, audio engine, music analysis and even the foreground service and media notification are Rust. The APK is assembled, DEX bytecode included, by a 500-line Python script.

<p align="center"><img src="android/icon_512.png" width="140"></p>

<p align="center">
  <img src="docs/kitaplik.jpg" width="270" alt="Library">
  &nbsp;
  <img src="docs/caliyor.jpg" width="270" alt="Now Playing">
</p>

## What makes it different

- **Sound Map:** every song is analyzed and placed on a 2D map by energy (calm → energetic) and brightness (dark → bright), with color showing tempo. Tap a dot to start a **Flow** from there, or **draw a route** with your finger and the songs along it play in order.
- **Flow mode:** instead of random shuffle, the next song is the one that sounds closest to the current one, so playback drifts slowly across the map. Songs you often skip get picked less.
- **Quick Tour:** browse your library through each song's automatically detected **liveliest 15 seconds**, then tap "Play full song" when one catches your ear.
- **Jump to the liveliest part:** the chorus region is marked on the seek bar.
- **Sleep journey:** when the timer runs out the music doesn't just fade. A low-pass filter melts away the highs, as if the music were drifting off into another room.
- **Forgotten:** a sort order that surfaces songs you've never played or haven't played in a long time.

## Features

- MP3, FLAC, OGG/Vorbis, M4A/AAC, ALAC, WAV, AIFF (symphonia)
- Gapless playback, adjustable crossfade (0–12 s), loudness normalization based on analysis
- **Repeat modes:** off / all / one
- **5-band equalizer** (60 Hz – 14 kHz) with presets: Flat, Bass, Vocal, Treble, Acoustic, Night, Headphones
- **Cover art:** embedded (ID3/FLAC/MP4) or `cover.jpg`/`folder.jpg` from the folder, shown in Now Playing, the mini player and the notification
- **Editable queue:** tap to jump, ✕ to remove; long-press a song for "Play next" / "Add to queue"
- **Lock screen and Bluetooth/headset buttons** through MediaSession (metadata, cover, seek bar, play/pause/next/previous/seek). Resuming from a Bluetooth headset works with the screen off too.
- **Audio focus:** pauses for phone calls and resumes afterwards, stops when another app starts playing, ducks for navigation prompts
- **Playlists:** create, add/remove songs, delete; save the queue as a playlist in one tap
- **Tag editing:** title / artist / album written to the file (lofty; MP3, FLAC, M4A, OGG…)
- **Delete songs:** select several with "Select & delete" in the library, or delete one from the long-press menu; the file is removed from the phone and from the queue and playlists
- **Android Auto:** categories (Flow, Recently added, Favorites, Most played, All songs, playlists) and voice search ("play … on Ahenk")
- **Themes:** Dark, AMOLED black, Light + 6 accent colors
- **Languages:** English and Turkish (follows the phone language by default; change it under Appearance)
- Circular live spectrum visualizer
- Background playback: foreground service + media notification (previous / play-pause / next / close)
- Auto-pause when headphones are unplugged, favorites, play statistics, sort by folder, resume where you left off

## Architecture

| Module | Role |
|---|---|
| `src/engine.rs` | symphonia decoder → Catmull-Rom resampling → crossfade / biquad filters → lock-free ring buffer → cpal (AAudio) |
| `src/analysis.rs` | downmix to ~11 kHz mono, FFT spectral centroid, spectral flux, tempo by autocorrelation, densest 15 s window |
| `src/core.rs` | queue and In order / Shuffle / Flow logic; a "conductor" thread independent of the UI (keeps choosing the next song with the screen off) |
| `src/ui.rs` | egui/eframe UI (Library, Sound Map, Now Playing) |
| `src/service.rs` | foreground service and media notification through JNI |
| `src/library.rs` | storage scan, tag reading, cache |
| `src/dil.rs` | English / Turkish UI strings |

## Install

Download the APK from [Releases](../../releases) or build it yourself (below). You may need to allow installing from unknown sources.

On first launch Ahenk asks for the "Music and audio" permission. Your files never leave the device. It scans all internal storage including `Music` and `Download`, and the SD card (skipping `Android/` and folders with `.nomedia`).

Requires Android 9 (API 28)+, arm64. Tested on a Samsung Galaxy A57 running Android 17.

## Tips

- **Android Auto:** apps installed outside the Play Store are hidden in Auto by default. In the Android Auto settings on your phone, tap "Version" 10 times, then turn on **"Unknown sources"** in the developer settings.
- **Long-press** a song for the menu: play next, add to queue, favorite, start a Flow from it, Quick Tour, edit tags, delete.
- On Now Playing, the **♡** at the top right adds a favorite; the loop button at the bottom right changes the repeat mode.
- The **Back** button doesn't close the app, it moves it to the background and the music keeps playing. **Close** in the notification stops it completely.
- On Now Playing, the mode button cycles **In order → Shuffle → Flow**.

## Building (no Android SDK or NDK!)

This project was developed in an environment without access to Google's SDK/NDK downloads, so the build chain was built from scratch:

- **Rust std** is compiled from source for `aarch64-linux-android` with `-Zbuild-std`.
- **Instead of the NDK**, `ndk/linker.sh` + `ndk/gen_stubs.py` generate stub `libc/libm/libdl/liblog/libandroid/libaaudio` libraries from bionic's symbol maps (`ndk/maps`) and link with `clang` + `lld` (with API level checks).
- **Instead of aapt2/d8/apksigner**, `android/build_apk.py` writes the binary `AndroidManifest.xml`, `resources.arsc` (adaptive icon + dark theme), an aligned ZIP and an **APK Signature Scheme v2** signature.
- **Instead of Java/Kotlin**, `classes.dex` is emitted directly as Dalvik bytecode: `CalmaServisi` (foreground service + audio focus listener), `MedyaGeriCagri` (MediaSession callbacks) and `AutoServisi` (MediaBrowserService for Android Auto). Each method does one thing: call the matching `extern "system"` function on the Rust side.

You need Rust (stable + `rust-src`), `clang-18`/`lld`, and Python 3 with `cryptography`.

```bash
./build.sh Ahenk.apk
adb install -r -g Ahenk.apk
```

The first build creates the signing key `android/ahenk_key.pem` (not committed).

## Patched dependencies (`vendor/`)

- **winit 0.30.13**: on Android, the main loop exits when the activity is destroyed, and a new `EventLoop` can be created in the same process (so the app can be closed and reopened while music keeps playing in the background).
- **eframe 0.38.0**: fixes the `winit window doesn't exist` panic when shutting down while suspended (windowless).
- **ndk-context**: lets the activity set the Android context again after the service has cold-started the process from a media button.

## License

[MIT](LICENSE)
