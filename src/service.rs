//! Ön plan servisi (arka planda çalma) ve medya bildirimi.
//!
//! APK'daki minik `com.ugur.ahenk.CalmaServisi` sınıfı (elle üretilmiş DEX) yalnızca
//! `onStartCommand` geldiğinde buradaki `native_komut` fonksiyonunu çağırır; bildirimin
//! kurulması, düğme işlemleri ve servis yaşam döngüsü tamamen Rust tarafında.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::Mutex;

use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::{jclass, jobject};
use jni::{jni_sig, jni_str, Env, JavaVM, NativeMethod};

static CLASS: Mutex<Option<Global<JClass<'static>>>> = Mutex::new(None);
static SERVICE: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
static CB_CLASS: Mutex<Option<Global<JClass<'static>>>> = Mutex::new(None);
static SESSION: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);
static FOCUS_REQ: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);

const CHANNEL: &str = "ahenk_calma";
const MEDIA_BUTTON: &str = "android.intent.action.MEDIA_BUTTON";
const IC_BILDIRIM: i32 = 0x7f01_0001;
const IC_PLAY: i32 = 0x0108_0024;
const IC_PAUSE: i32 = 0x0108_0023;
const IC_NEXT: i32 = 0x0108_0022;
const IC_PREV: i32 = 0x0108_0025;
const IC_CLOSE: i32 = 0x0108_0038;

fn vm() -> JavaVM {
    let ctx = ndk_context::android_context();
    unsafe { JavaVM::from_raw(ctx.vm().cast()) }
}

fn run<R>(what: &str, f: impl for<'j> FnOnce(&mut Env<'j>) -> jni::errors::Result<R>) -> Option<R> {
    let r = vm().attach_current_thread(|env: &mut Env<'_>| {
        let r = f(env);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        r
    });
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("{what}: {e:?}");
            None
        }
    }
}

fn activity<'j>(env: &mut Env<'j>) -> JObject<'j> {
    let raw = ndk_context::android_context().context() as jobject;
    unsafe { JObject::from_raw(env, raw) }
}

/// android_main başında çağrılır: servis sınıfını uygulama sınıf yükleyicisiyle bul,
/// yerel metodu kaydet.
pub fn init() {
    if CLASS.lock().unwrap().is_some() {
        return;
    }
    run("servis init", |env| {
        let act = activity(env);
        let cl = env.call_method(&act, jni_str!("getClassLoader"), jni_sig!("()Ljava/lang/ClassLoader;"), &[])?.l()?;
        let mut load = |env: &mut Env<'_>, n: &str| -> jni::errors::Result<jni::sys::jobject> {
            let name = env.new_string(n)?;
            Ok(env.call_method(&cl, jni_str!("loadClass"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"), &[(&name).into()])?.l()?.into_raw())
        };
        let (a, b, c) = (load(env, "com.ugur.ahenk.CalmaServisi")?, load(env, "com.ugur.ahenk.MedyaGeriCagri")?, load(env, "com.ugur.ahenk.AutoServisi")?);
        let r = unsafe { register(env, a, b, c) };
        std::mem::forget(act);
        r
    });
}

/// Yerel metotları kaydet, servis ve geri çağrı sınıflarını sakla
unsafe fn register(env: &mut Env<'_>, svc: jni::sys::jobject, cb: jni::sys::jobject, auto: jni::sys::jobject) -> jni::errors::Result<()> {
    let cls: JClass = unsafe { JClass::from_raw(env, svc) };
    let methods = [
        unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("nativeKomut"),
                jni_str!("(Landroid/app/Service;Landroid/content/Intent;)V"),
                native_komut as *mut c_void,
            )
        },
        unsafe { NativeMethod::from_raw_parts(jni_str!("nativeOdak"), jni_str!("(I)V"), native_odak as *mut c_void) },
    ];
    unsafe { env.register_native_methods(&cls, &methods)? };
    let g = env.new_global_ref(&cls)?;
    // medya oturumu geri çağrı sınıfı
    let cls2: JClass = unsafe { JClass::from_raw(env, cb) };
    let m2 = [
        unsafe { NativeMethod::from_raw_parts(jni_str!("nativeKontrol"), jni_str!("(IJ)V"), native_kontrol as *mut c_void) },
        unsafe { NativeMethod::from_raw_parts(jni_str!("nativeMedya"), jni_str!("(ILjava/lang/String;)V"), native_medya as *mut c_void) },
    ];
    unsafe { env.register_native_methods(&cls2, &m2)? };
    let g2 = env.new_global_ref(&cls2)?;
    // Android Auto gezinme servisi
    let cls3: JClass = unsafe { JClass::from_raw(env, auto) };
    let m3 = [
        unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("nativeAutoOlustur"),
                jni_str!("(Landroid/service/media/MediaBrowserService;)V"),
                native_auto_olustur as *mut c_void,
            )
        },
        unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("nativeAutoKok"),
                jni_str!("()Landroid/service/media/MediaBrowserService$BrowserRoot;"),
                native_auto_kok as *mut c_void,
            )
        },
        unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("nativeAutoCocuklar"),
                jni_str!("(Ljava/lang/String;Landroid/service/media/MediaBrowserService$Result;)V"),
                native_auto_cocuklar as *mut c_void,
            )
        },
    ];
    unsafe { env.register_native_methods(&cls3, &m3)? };
    *CLASS.lock().unwrap() = Some(g);
    *CB_CLASS.lock().unwrap() = Some(g2);
    log::info!("CalmaServisi kaydedildi");
    Ok(())
}

/// Kütüphane yüklenince (etkinlik ya da — kulaklık düğmesiyle soğuk başlatmada —
/// CalmaServisi'nin static bloğu tarafından): yerel metotları hemen kaydet.
#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(vm: *mut jni::sys::JavaVM, _: *mut c_void) -> jni::sys::jint {
    crate::init_log();
    let vm = unsafe { JavaVM::from_raw(vm) };
    let r = vm.attach_current_thread(|env: &mut Env<'_>| -> jni::errors::Result<()> {
        let a = env.find_class(jni_str!("com/ugur/ahenk/CalmaServisi"))?.into_raw();
        let b = env.find_class(jni_str!("com/ugur/ahenk/MedyaGeriCagri"))?.into_raw();
        let c = env.find_class(jni_str!("com/ugur/ahenk/AutoServisi"))?.into_raw();
        unsafe { register(env, a, b, c) }
    });
    if let Err(e) = r {
        // sınıf yükleyicisi uygulamanınki değilse init() sonra dener
        log::info!("JNI_OnLoad kayıt ertelendi: {e:?}");
        let _ = vm.attach_current_thread(|env: &mut Env<'_>| -> jni::errors::Result<()> {
            if env.exception_check() {
                env.exception_clear();
            }
            Ok(())
        });
    }
    jni::sys::JNI_VERSION_1_6
}

/// Süreç yalnızca servis için başlatıldıysa (etkinlik yok): Android bağlamını ve
/// çekirdeği servisten kur.
fn cold_start(env: &mut Env<'_>, svc: &JObject<'_>) -> jni::errors::Result<()> {
    if ndk_context_ready() {
        return Ok(());
    }
    let app = env.call_method(svc, jni_str!("getApplicationContext"), jni_sig!("()Landroid/content/Context;"), &[])?.l()?;
    let dir = env.call_method(&app, jni_str!("getFilesDir"), jni_sig!("()Ljava/io/File;"), &[])?.l()?;
    let ds = env.call_method(&dir, jni_str!("getAbsolutePath"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
    let ds: JString = unsafe { JString::from_raw(env, ds.into_raw()) };
    let data_dir = ds.try_to_string(env)?;
    let g = env.new_global_ref(&app)?.into_raw();
    let vm = env.get_java_vm()?;
    unsafe { ndk_context::initialize_android_context(vm.get_raw().cast(), g.cast()) };
    log::info!("soğuk başlatma (servis): {data_dir}");
    crate::core::core(data_dir.into());
    Ok(())
}

fn _env_vm(env: *mut jni::sys::JNIEnv) -> *mut jni::sys::JavaVM {
    let mut vm: *mut jni::sys::JavaVM = std::ptr::null_mut();
    unsafe { ((**env).v1_1.GetJavaVM)(env, &mut vm) };
    vm
}

fn ndk_context_ready() -> bool {
    ndk_context::is_initialized()
}

extern "system" fn native_komut(_env: *mut jni::sys::JNIEnv, _cls: jclass, svc: jobject, intent: jobject) {
    if !ndk_context_ready() {
        let vm = unsafe { JavaVM::from_raw(_env_vm(_env)) };
        let _ = vm.attach_current_thread(|env: &mut Env<'_>| -> jni::errors::Result<()> {
            let svc_o = unsafe { JObject::from_raw(env, svc) };
            let r = cold_start(env, &svc_o);
            std::mem::forget(svc_o);
            if env.exception_check() {
                env.exception_describe();
                env.exception_clear();
            }
            r
        });
    }
    let action = run("nativeKomut", |env| {
        let svc_o = unsafe { JObject::from_raw(env, svc) };
        let g = env.new_global_ref(&svc_o)?;
        *SERVICE.lock().unwrap() = Some(g);
        RUNNING.store(true, Relaxed);
        if let Err(e) = ensure_session(env, &svc_o) {
            log::warn!("medya oturumu: {e:?}");
            if env.exception_check() {
                env.exception_describe();
                env.exception_clear();
            }
        }
        let mut action = None;
        let mut key = None;
        if !intent.is_null() {
            let it = unsafe { JObject::from_raw(env, intent) };
            let a = env.call_method(&it, jni_str!("getAction"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            if !a.is_null() {
                let s: JString = unsafe { JString::from_raw(env, a.into_raw()) };
                action = Some(s.try_to_string(env)?);
            }
            if action.as_deref() == Some(MEDIA_BUTTON) {
                let k = env.new_string("android.intent.extra.KEY_EVENT")?;
                let ev = env
                    .call_method(&it, jni_str!("getParcelableExtra"), jni_sig!("(Ljava/lang/String;)Landroid/os/Parcelable;"), &[(&k).into()])?
                    .l()?;
                if !ev.is_null() {
                    let code = env.call_method(&ev, jni_str!("getKeyCode"), jni_sig!("()I"), &[])?.i()?;
                    let act = env.call_method(&ev, jni_str!("getAction"), jni_sig!("()I"), &[])?.i()?;
                    let rep = env.call_method(&ev, jni_str!("getRepeatCount"), jni_sig!("()I"), &[])?.i()?;
                    key = Some((code, act, rep));
                }
            }
            std::mem::forget(it);
        }
        Ok((action, key))
    })
    .unwrap_or((None, None));
    let (action, key) = action;
    if let Some(c) = crate::core::try_core() {
        // yedek medya düğmesi alıcısı: yalnızca ilk basış (ACTION_DOWN, tekrar yok)
        if let Some((code, 0, 0)) = key {
            log::info!("medya düğmesi (yedek alıcı): {code}");
            let playing = c.status().playing.load(Relaxed);
            match code {
                // HEADSETHOOK, PLAY_PAUSE
                79 | 85 => c.media_control(if playing { 2 } else { 1 }, 0),
                126 => c.media_control(1, 0),
                127 | 86 => c.media_control(2, 0),
                87 => c.next(),
                88 => c.prev(),
                _ => {}
            }
        }
        match action.as_deref() {
            Some("ahenk.OYNAT") => c.toggle(),
            Some("ahenk.SONRAKI") => c.next(),
            Some("ahenk.ONCEKI") => c.prev(),
            Some("ahenk.KAPAT") => {
                c.close_playback();
                stop();
                return;
            }
            _ => {}
        }
        // startForeground 5 sn içinde çağrılmalı: hemen bildirim kur
        let (title, text, playing) = c.notification_info();
        let playing = match action.as_deref() {
            Some("ahenk.OYNAT") => !playing,
            _ => playing,
        };
        let st = c.status();
        let (dur, pos) = ((st.dur() * 1000.0) as i64, (st.pos() * 1000.0) as i64);
        post(&title, &text, playing, dur, pos, None);
    } else {
        post("Ahenk", "", false, 0, 0, None);
    }
}

extern "system" fn native_odak(_env: *mut jni::sys::JNIEnv, _cls: jclass, change: jni::sys::jint) {
    if let Some(c) = crate::core::try_core() {
        c.on_audio_focus(change);
    }
}

extern "system" fn native_kontrol(_env: *mut jni::sys::JNIEnv, _cls: jclass, code: jni::sys::jint, arg: jni::sys::jlong) {
    log::info!("medya kontrolü: {code} {arg}");
    if let Some(c) = crate::core::try_core() {
        c.media_control(code, arg);
    }
}

fn jstring_arg(env: &mut Env<'_>, raw: jobject) -> jni::errors::Result<String> {
    if raw.is_null() {
        return Ok(String::new());
    }
    let s: JString = unsafe { JString::from_raw(env, raw) };
    let r = s.try_to_string(env);
    std::mem::forget(s);
    r
}

extern "system" fn native_medya(_env: *mut jni::sys::JNIEnv, _cls: jclass, code: jni::sys::jint, arg: jobject) {
    let s = run("nativeMedya", |env| jstring_arg(env, arg)).unwrap_or_default();
    if let Some(c) = crate::core::try_core() {
        // ağır iş: ana iş parçacığını bekletme
        std::thread::spawn(move || c.media_request(code, &s));
    }
}

extern "system" fn native_auto_olustur(_env: *mut jni::sys::JNIEnv, _cls: jclass, svc: jobject) {
    run("Auto oluştur", |env| {
        let s = unsafe { JObject::from_raw(env, svc) };
        ensure_session(env, &s)?;
        if let Some(ses) = SESSION.lock().unwrap().as_ref() {
            let tok = env.call_method(ses.as_obj(), jni_str!("getSessionToken"), jni_sig!("()Landroid/media/session/MediaSession$Token;"), &[])?.l()?;
            env.call_method(&s, jni_str!("setSessionToken"), jni_sig!("(Landroid/media/session/MediaSession$Token;)V"), &[(&tok).into()])?;
        }
        std::mem::forget(s);
        log::info!("Android Auto bağlandı");
        Ok(())
    });
}

extern "system" fn native_auto_kok(_env: *mut jni::sys::JNIEnv, _cls: jclass) -> jobject {
    run("Auto kök", |env| {
        let id = env.new_string("kok")?;
        let root = env.new_object(
            jni_str!("android/service/media/MediaBrowserService$BrowserRoot"),
            jni_sig!("(Ljava/lang/String;Landroid/os/Bundle;)V"),
            &[(&id).into(), JValue::Object(&JObject::null())],
        )?;
        Ok(root.into_raw())
    })
    .unwrap_or(std::ptr::null_mut())
}

fn media_item<'j>(env: &mut Env<'j>, id: &str, title: &str, sub: &str, flags: i32) -> jni::errors::Result<JObject<'j>> {
    let b = env.new_object(jni_str!("android/media/MediaDescription$Builder"), jni_sig!("()V"), &[])?;
    let jid = env.new_string(id)?;
    let jt = env.new_string(title)?;
    env.call_method(&b, jni_str!("setMediaId"), jni_sig!("(Ljava/lang/String;)Landroid/media/MediaDescription$Builder;"), &[(&jid).into()])?;
    env.call_method(&b, jni_str!("setTitle"), jni_sig!("(Ljava/lang/CharSequence;)Landroid/media/MediaDescription$Builder;"), &[(&jt).into()])?;
    if !sub.is_empty() {
        let js = env.new_string(sub)?;
        env.call_method(&b, jni_str!("setSubtitle"), jni_sig!("(Ljava/lang/CharSequence;)Landroid/media/MediaDescription$Builder;"), &[(&js).into()])?;
    }
    let d = env.call_method(&b, jni_str!("build"), jni_sig!("()Landroid/media/MediaDescription;"), &[])?.l()?;
    env.new_object(jni_str!("android/media/browse/MediaBrowser$MediaItem"), jni_sig!("(Landroid/media/MediaDescription;I)V"), &[(&d).into(), JValue::Int(flags)])
}

extern "system" fn native_auto_cocuklar(_env: *mut jni::sys::JNIEnv, _cls: jclass, parent: jobject, result: jobject) {
    run("Auto içerik", |env| {
        let parent = jstring_arg(env, parent)?;
        let res = unsafe { JObject::from_raw(env, result) };
        let list = env.new_object(jni_str!("java/util/ArrayList"), jni_sig!("()V"), &[])?;
        if let Some(c) = crate::core::try_core() {
            if parent == "kok" {
                for (id, title, sub) in c.auto_categories() {
                    let flags = if id == "akis" { 2 } else { 1 };
                    let it = media_item(env, &id, &title, &sub, flags)?;
                    env.call_method(&list, jni_str!("add"), jni_sig!("(Ljava/lang/Object;)Z"), &[(&it).into()])?;
                    env.delete_local_ref(it);
                }
            } else {
                let paths = c.auto_tracks(&parent);
                let lib = c.lib.read().unwrap();
                for (i, p) in paths.iter().enumerate().take(500) {
                    let (t, a) = lib.get(p).map(|t| (t.title.clone(), t.artist.clone())).unwrap_or_default();
                    let id = format!("parca:{parent}\u{1f}{i}");
                    let it = media_item(env, &id, &t, &a, 2)?;
                    env.call_method(&list, jni_str!("add"), jni_sig!("(Ljava/lang/Object;)Z"), &[(&it).into()])?;
                    env.delete_local_ref(it);
                }
            }
        }
        env.call_method(&res, jni_str!("sendResult"), jni_sig!("(Ljava/lang/Object;)V"), &[(&list).into()])?;
        std::mem::forget(res);
        Ok(())
    });
}

/// Medya oturumunu kur (ana iş parçacığında, servis başladığında)
fn ensure_session(env: &mut Env<'_>, svc: &JObject<'_>) -> jni::errors::Result<()> {
    if SESSION.lock().unwrap().is_some() {
        return Ok(());
    }
    let cbc = CB_CLASS.lock().unwrap();
    let Some(cbc) = cbc.as_ref() else { return Ok(()) };
    let tag = env.new_string("Ahenk")?;
    // oturum süreç boyunca yaşar: durdurulan servisi değil uygulama bağlamını tutsun
    let app = env.call_method(svc, jni_str!("getApplicationContext"), jni_sig!("()Landroid/content/Context;"), &[])?.l()?;
    let ms = env.new_object(
        jni_str!("android/media/session/MediaSession"),
        jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
        &[(&app).into(), (&tag).into()],
    )?;
    let cls_obj: &JObject = cbc.as_obj();
    let local = env.new_local_ref(cls_obj)?.into_raw();
    let cls_ref: JClass = unsafe { JClass::from_raw(env, local) };
    let cb = env.new_object(&cls_ref, jni_sig!("()V"), &[])?;
    let looper = env
        .call_static_method(jni_str!("android/os/Looper"), jni_str!("getMainLooper"), jni_sig!("()Landroid/os/Looper;"), &[])?
        .l()?;
    let handler = env.new_object(jni_str!("android/os/Handler"), jni_sig!("(Landroid/os/Looper;)V"), &[(&looper).into()])?;
    env.call_method(
        &ms,
        jni_str!("setCallback"),
        jni_sig!("(Landroid/media/session/MediaSession$Callback;Landroid/os/Handler;)V"),
        &[(&cb).into(), (&handler).into()],
    )?;
    // Yedek medya düğmesi alıcısı: oturum "medya düğmesi oturumu" olmaktan çıktığında
    // (uzun duraklatma, servis kapanması, ses yolu değişimi) kulaklığın Oynat'ı yine bize gelsin.
    if let Some(cls) = CLASS.lock().unwrap().as_ref() {
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/Class;)V"),
            &[svc.into(), JValue::Object(cls.as_obj())],
        )?;
        let a = env.new_string(MEDIA_BUTTON)?;
        env.call_method(&intent, jni_str!("setAction"), jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"), &[(&a).into()])?;
        // FLAG_MUTABLE (sistem KeyEvent ekler) | FLAG_UPDATE_CURRENT
        let pi = env
            .call_static_method(
                jni_str!("android/app/PendingIntent"),
                jni_str!("getForegroundService"),
                jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"),
                &[svc.into(), JValue::Int(9), (&intent).into(), JValue::Int(0x0200_0000 | 0x0800_0000)],
            )?
            .l()?;
        env.call_method(&ms, jni_str!("setMediaButtonReceiver"), jni_sig!("(Landroid/app/PendingIntent;)V"), &[(&pi).into()])?;
    }
    env.call_method(&ms, jni_str!("setActive"), jni_sig!("(Z)V"), &[JValue::Bool(true)])?;
    let g = env.new_global_ref(&ms)?;
    *SESSION.lock().unwrap() = Some(g);
    log::info!("medya oturumu kuruldu");
    Ok(())
}

/// Çalmaya başlarken ses odağını iste (çağrı/başka uygulama gelince haber alırız)
pub fn request_focus() {
    let svc = SERVICE.lock().unwrap();
    let Some(svc) = svc.as_ref() else { return };
    run("ses odağı", |env| {
        let s = env.new_local_ref(svc.as_obj())?;
        let ab = env.new_object(jni_str!("android/media/AudioAttributes$Builder"), jni_sig!("()V"), &[])?;
        env.call_method(&ab, jni_str!("setUsage"), jni_sig!("(I)Landroid/media/AudioAttributes$Builder;"), &[JValue::Int(1)])?;
        env.call_method(&ab, jni_str!("setContentType"), jni_sig!("(I)Landroid/media/AudioAttributes$Builder;"), &[JValue::Int(2)])?;
        let attrs = env.call_method(&ab, jni_str!("build"), jni_sig!("()Landroid/media/AudioAttributes;"), &[])?.l()?;
        let fb = env.new_object(jni_str!("android/media/AudioFocusRequest$Builder"), jni_sig!("(I)V"), &[JValue::Int(1)])?;
        env.call_method(&fb, jni_str!("setAudioAttributes"), jni_sig!("(Landroid/media/AudioAttributes;)Landroid/media/AudioFocusRequest$Builder;"), &[(&attrs).into()])?;
        env.call_method(
            &fb,
            jni_str!("setOnAudioFocusChangeListener"),
            jni_sig!("(Landroid/media/AudioManager$OnAudioFocusChangeListener;)Landroid/media/AudioFocusRequest$Builder;"),
            &[(&s).into()],
        )?;
        let req = env.call_method(&fb, jni_str!("build"), jni_sig!("()Landroid/media/AudioFocusRequest;"), &[])?.l()?;
        let an = env.new_string("audio")?;
        let am = env.call_method(&s, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[(&an).into()])?.l()?;
        let r = env.call_method(&am, jni_str!("requestAudioFocus"), jni_sig!("(Landroid/media/AudioFocusRequest;)I"), &[(&req).into()])?.i()?;
        log::info!("ses odağı isteği: {r}");
        *FOCUS_REQ.lock().unwrap() = Some(env.new_global_ref(&req)?);
        Ok(())
    });
}

fn abandon_focus(env: &mut Env<'_>, s: &JObject<'_>) -> jni::errors::Result<()> {
    if let Some(req) = FOCUS_REQ.lock().unwrap().take() {
        let an = env.new_string("audio")?;
        let am = env.call_method(s, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[(&an).into()])?.l()?;
        env.call_method(&am, jni_str!("abandonAudioFocusRequest"), jni_sig!("(Landroid/media/AudioFocusRequest;)I"), &[JValue::Object(req.as_obj())])?;
    }
    Ok(())
}

/// Kilit ekranı / hızlı ayarlar oynatıcısı için çalma durumu
pub fn update_state(playing: bool, pos_ms: i64) {
    let ses = SESSION.lock().unwrap();
    let Some(ses) = ses.as_ref() else { return };
    run("çalma durumu", |env| {
        let b = env.new_object(jni_str!("android/media/session/PlaybackState$Builder"), jni_sig!("()V"), &[])?;
        // PLAY|PAUSE|PREV|NEXT|SEEK_TO|PLAY_PAUSE|STOP
        let actions: i64 = 4 | 2 | 16 | 32 | 256 | 512 | 1;
        env.call_method(&b, jni_str!("setActions"), jni_sig!("(J)Landroid/media/session/PlaybackState$Builder;"), &[JValue::Long(actions)])?;
        env.call_method(
            &b,
            jni_str!("setState"),
            jni_sig!("(IJF)Landroid/media/session/PlaybackState$Builder;"),
            &[JValue::Int(if playing { 3 } else { 2 }), JValue::Long(pos_ms), JValue::Float(if playing { 1.0 } else { 0.0 })],
        )?;
        let st = env.call_method(&b, jni_str!("build"), jni_sig!("()Landroid/media/session/PlaybackState;"), &[])?.l()?;
        env.call_method(ses.as_obj(), jni_str!("setPlaybackState"), jni_sig!("(Landroid/media/session/PlaybackState;)V"), &[(&st).into()])?;
        Ok(())
    });
}

pub fn is_running() -> bool {
    RUNNING.load(Relaxed)
}

/// Çalma başladığında servisi başlat
pub fn start() {
    if RUNNING.load(Relaxed) {
        return;
    }
    let cls = CLASS.lock().unwrap();
    let Some(cls) = cls.as_ref() else { return };
    run("servis başlat", |env| {
        let act = activity(env);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/Class;)V"),
            &[(&act).into(), JValue::Object(cls.as_obj())],
        )?;
        env.call_method(&act, jni_str!("startForegroundService"), jni_sig!("(Landroid/content/Intent;)Landroid/content/ComponentName;"), &[(&intent).into()])?;
        std::mem::forget(act);
        Ok(())
    });
}

/// Uzun süre duraklatılınca servisi ve bildirimi kaldır
pub fn stop() {
    let svc = SERVICE.lock().unwrap().take();
    RUNNING.store(false, Relaxed);
    if let Some(s) = svc {
        run("servis durdur", |env| {
            let _ = abandon_focus(env, s.as_obj());
            // Medya oturumu bilerek serbest bırakılmaz: süreç yaşadıkça kulaklık/Bluetooth
            // "Oynat" düğmesi bu oturuma gelmeye devam etsin (yoksa başka uygulamaya gider).
            env.call_method(s.as_obj(), jni_str!("stopForeground"), jni_sig!("(I)V"), &[JValue::Int(1)])?;
            env.call_method(s.as_obj(), jni_str!("stopSelf"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        update_state(false, 0);
    }
}

fn pending_service<'j>(env: &mut Env<'j>, svc: &JObject<'j>, cls: &JObject<'_>, action: &str, req: i32) -> jni::errors::Result<JObject<'j>> {
    let intent = env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Landroid/content/Context;Ljava/lang/Class;)V"),
        &[svc.into(), JValue::Object(cls)],
    )?;
    let a = env.new_string(action)?;
    env.call_method(&intent, jni_str!("setAction"), jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"), &[(&a).into()])?;
    // FLAG_IMMUTABLE | FLAG_UPDATE_CURRENT
    env.call_static_method(
        jni_str!("android/app/PendingIntent"),
        jni_str!("getService"),
        jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"),
        &[svc.into(), JValue::Int(req), (&intent).into(), JValue::Int(0x0400_0000 | 0x0800_0000)],
    )?
    .l()
}

fn action<'j>(env: &mut Env<'j>, svc: &JObject<'j>, cls: &JObject<'_>, icon: i32, title: &str, act: &str, req: i32) -> jni::errors::Result<JObject<'j>> {
    let pi = pending_service(env, svc, cls, act, req)?;
    let ic = env
        .call_static_method(
            jni_str!("android/graphics/drawable/Icon"),
            jni_str!("createWithResource"),
            jni_sig!("(Landroid/content/Context;I)Landroid/graphics/drawable/Icon;"),
            &[svc.into(), JValue::Int(icon)],
        )?
        .l()?;
    let t = env.new_string(title)?;
    let b = env.new_object(
        jni_str!("android/app/Notification$Action$Builder"),
        jni_sig!("(Landroid/graphics/drawable/Icon;Ljava/lang/CharSequence;Landroid/app/PendingIntent;)V"),
        &[(&ic).into(), (&t).into(), (&pi).into()],
    )?;
    env.call_method(&b, jni_str!("build"), jni_sig!("()Landroid/app/Notification$Action;"), &[])?.l()
}

/// Bildirimi kur / güncelle (startForeground her çağrıda bildirimi yeniler)
pub fn post(title: &str, text: &str, playing: bool, dur_ms: i64, pos_ms: i64, cover: Option<&[u8]>) {
    let svc = SERVICE.lock().unwrap();
    let cls = CLASS.lock().unwrap();
    let (Some(svc), Some(cls)) = (svc.as_ref(), cls.as_ref()) else { return };
    let ses = SESSION.lock().unwrap().as_ref().map(|g| g.as_obj().as_raw());
    run("bildirim", |env| {
        let s = env.new_local_ref(svc.as_obj())?;
        // kapak resmi → Bitmap
        let mut bmp = JObject::null();
        if let Some(bytes) = cover {
            let arr = env.byte_array_from_slice(bytes)?;
            bmp = env
                .call_static_method(
                    jni_str!("android/graphics/BitmapFactory"),
                    jni_str!("decodeByteArray"),
                    jni_sig!("([BII)Landroid/graphics/Bitmap;"),
                    &[(&arr).into(), JValue::Int(0), JValue::Int(bytes.len() as i32)],
                )?
                .l()?;
        }
        // medya oturumu meta verisi
        if let Some(raw) = ses {
            let session = unsafe { JObject::from_raw(env, raw) };
            let mb = env.new_object(jni_str!("android/media/MediaMetadata$Builder"), jni_sig!("()V"), &[])?;
            for (k, v) in [("android.media.metadata.TITLE", title), ("android.media.metadata.ARTIST", text), ("android.media.metadata.DISPLAY_TITLE", title)] {
                let kk = env.new_string(k)?;
                let vv = env.new_string(v)?;
                env.call_method(&mb, jni_str!("putString"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/media/MediaMetadata$Builder;"), &[(&kk).into(), (&vv).into()])?;
            }
            let dk = env.new_string("android.media.metadata.DURATION")?;
            env.call_method(&mb, jni_str!("putLong"), jni_sig!("(Ljava/lang/String;J)Landroid/media/MediaMetadata$Builder;"), &[(&dk).into(), JValue::Long(dur_ms)])?;
            if !bmp.is_null() {
                let ak = env.new_string("android.media.metadata.ALBUM_ART")?;
                env.call_method(&mb, jni_str!("putBitmap"), jni_sig!("(Ljava/lang/String;Landroid/graphics/Bitmap;)Landroid/media/MediaMetadata$Builder;"), &[(&ak).into(), (&bmp).into()])?;
            }
            let md = env.call_method(&mb, jni_str!("build"), jni_sig!("()Landroid/media/MediaMetadata;"), &[])?.l()?;
            env.call_method(&session, jni_str!("setMetadata"), jni_sig!("(Landroid/media/MediaMetadata;)V"), &[(&md).into()])?;
            std::mem::forget(session);
        }
        let c: &JObject = cls.as_obj();
        // kanal
        let nm_name = env.new_string("notification")?;
        let nm = env.call_method(&s, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[(&nm_name).into()])?.l()?;
        let cid = env.new_string(CHANNEL)?;
        let cname = env.new_string(crate::dil::t("Çalan şarkı"))?;
        let ch = env.new_object(
            jni_str!("android/app/NotificationChannel"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/CharSequence;I)V"),
            &[(&cid).into(), (&cname).into(), JValue::Int(2)],
        )?;
        env.call_method(&ch, jni_str!("setShowBadge"), jni_sig!("(Z)V"), &[JValue::Bool(false)])?;
        env.call_method(&nm, jni_str!("createNotificationChannel"), jni_sig!("(Landroid/app/NotificationChannel;)V"), &[(&ch).into()])?;
        // builder
        let b = env.new_object(
            jni_str!("android/app/Notification$Builder"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
            &[(&s).into(), (&cid).into()],
        )?;
        let t = env.new_string(title)?;
        let x = env.new_string(text)?;
        env.call_method(&b, jni_str!("setSmallIcon"), jni_sig!("(I)Landroid/app/Notification$Builder;"), &[JValue::Int(IC_BILDIRIM)])?;
        env.call_method(&b, jni_str!("setContentTitle"), jni_sig!("(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;"), &[(&t).into()])?;
        env.call_method(&b, jni_str!("setContentText"), jni_sig!("(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;"), &[(&x).into()])?;
        env.call_method(&b, jni_str!("setOngoing"), jni_sig!("(Z)Landroid/app/Notification$Builder;"), &[JValue::Bool(playing)])?;
        env.call_method(&b, jni_str!("setShowWhen"), jni_sig!("(Z)Landroid/app/Notification$Builder;"), &[JValue::Bool(false)])?;
        env.call_method(&b, jni_str!("setOnlyAlertOnce"), jni_sig!("(Z)Landroid/app/Notification$Builder;"), &[JValue::Bool(true)])?;
        env.call_method(&b, jni_str!("setVisibility"), jni_sig!("(I)Landroid/app/Notification$Builder;"), &[JValue::Int(1)])?;
        env.call_method(&b, jni_str!("setColor"), jni_sig!("(I)Landroid/app/Notification$Builder;"), &[JValue::Int(0xFFFF8A5Cu32 as i32)])?;
        // bildirime dokununca uygulamayı aç
        let pm = env.call_method(&s, jni_str!("getPackageManager"), jni_sig!("()Landroid/content/pm/PackageManager;"), &[])?.l()?;
        let pkg = env.new_string("com.ugur.ahenk")?;
        let launch = env.call_method(&pm, jni_str!("getLaunchIntentForPackage"), jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"), &[(&pkg).into()])?.l()?;
        if !launch.is_null() {
            let pi = env
                .call_static_method(
                    jni_str!("android/app/PendingIntent"),
                    jni_str!("getActivity"),
                    jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"),
                    &[(&s).into(), JValue::Int(0), (&launch).into(), JValue::Int(0x0400_0000 | 0x0800_0000)],
                )?
                .l()?;
            env.call_method(&b, jni_str!("setContentIntent"), jni_sig!("(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;"), &[(&pi).into()])?;
        }
        // düğmeler
        let a1 = action(env, &s, c, IC_PREV, crate::dil::t("Önceki"), "ahenk.ONCEKI", 1)?;
        let a2 = if playing { action(env, &s, c, IC_PAUSE, crate::dil::t("Duraklat"), "ahenk.OYNAT", 2)? } else { action(env, &s, c, IC_PLAY, crate::dil::t("Çal"), "ahenk.OYNAT", 2)? };
        let a3 = action(env, &s, c, IC_NEXT, crate::dil::t("Sonraki"), "ahenk.SONRAKI", 3)?;
        let a4 = action(env, &s, c, IC_CLOSE, crate::dil::t("Kapat"), "ahenk.KAPAT", 4)?;
        for a in [&a1, &a2, &a3, &a4] {
            env.call_method(&b, jni_str!("addAction"), jni_sig!("(Landroid/app/Notification$Action;)Landroid/app/Notification$Builder;"), &[a.into()])?;
        }
        if !bmp.is_null() {
            env.call_method(&b, jni_str!("setLargeIcon"), jni_sig!("(Landroid/graphics/Bitmap;)Landroid/app/Notification$Builder;"), &[(&bmp).into()])?;
        }
        let ms = env.new_object(jni_str!("android/app/Notification$MediaStyle"), jni_sig!("()V"), &[])?;
        if let Some(raw) = ses {
            let session = unsafe { JObject::from_raw(env, raw) };
            let tok = env.call_method(&session, jni_str!("getSessionToken"), jni_sig!("()Landroid/media/session/MediaSession$Token;"), &[])?.l()?;
            env.call_method(&ms, jni_str!("setMediaSession"), jni_sig!("(Landroid/media/session/MediaSession$Token;)Landroid/app/Notification$MediaStyle;"), &[(&tok).into()])?;
            std::mem::forget(session);
        }
        let arr = env.new_int_array(3)?;
        arr.set_region(env, 0, &[0, 1, 2])?;
        env.call_method(&ms, jni_str!("setShowActionsInCompactView"), jni_sig!("([I)Landroid/app/Notification$MediaStyle;"), &[(&arr).into()])?;
        env.call_method(&b, jni_str!("setStyle"), jni_sig!("(Landroid/app/Notification$Style;)Landroid/app/Notification$Builder;"), &[(&ms).into()])?;
        let n = env.call_method(&b, jni_str!("build"), jni_sig!("()Landroid/app/Notification;"), &[])?.l()?;
        // FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK = 2
        env.call_method(&s, jni_str!("startForeground"), jni_sig!("(ILandroid/app/Notification;I)V"), &[JValue::Int(1), (&n).into(), JValue::Int(2)])?;
        Ok(())
    });
    drop(svc);
    drop(cls);
    update_state(playing, pos_ms);
}
