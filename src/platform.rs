//! Android'e özgü JNI çağrıları (izinler, SDK sürümü).

use jni::objects::{JObject, JString, JValue};
use jni::strings::JNIString;
use jni::{jni_sig, jni_str, Env, JavaVM};

fn with_activity<R>(f: impl for<'j> FnOnce(&mut Env<'j>, &JObject<'j>) -> jni::errors::Result<R>) -> Option<R> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    let raw = ctx.context() as jni::sys::jobject;
    let r = vm.attach_current_thread(|env: &mut Env<'_>| {
        let act = unsafe { JObject::from_raw(env, raw) };
        let r = f(env, &act);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        // from_raw ile sarılan global referansı serbest bırakmamak için unut
        std::mem::forget(act);
        r
    });
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("JNI hatası: {e:?}");
            None
        }
    }
}

pub fn sdk_int() -> i32 {
    with_activity(|env, _| env.get_static_field(jni_str!("android/os/Build$VERSION"), jni_str!("SDK_INT"), jni_sig!("I"))?.i()).unwrap_or(33)
}

fn audio_perm() -> &'static str {
    if sdk_int() >= 33 {
        "android.permission.READ_MEDIA_AUDIO"
    } else {
        "android.permission.READ_EXTERNAL_STORAGE"
    }
}

pub fn has_audio_permission() -> bool {
    let p = audio_perm();
    with_activity(|env, act| {
        let s = env.new_string(p)?;
        env.call_method(act, jni_str!("checkSelfPermission"), jni_sig!("(Ljava/lang/String;)I"), &[JValue::Object(&s)])?.i()
    })
    .map(|r| r == 0)
    .unwrap_or(false)
}

pub fn request_permissions() {
    let mut perms = vec![audio_perm()];
    if sdk_int() >= 33 {
        perms.push("android.permission.POST_NOTIFICATIONS");
    }
    with_activity(|env, act| {
        let arr = env.new_object_array(perms.len() as i32, jni_str!("java/lang/String"), JObject::null())?;
        for (i, p) in perms.iter().enumerate() {
            let s: JString = env.new_string(*p)?;
            arr.set_element(env, i, &s)?;
        }
        env.call_method(act, jni_str!("requestPermissions"), jni_sig!("([Ljava/lang/String;I)V"), &[JValue::Object(&arr), JValue::Int(7)])?;
        Ok(())
    });
}

/// Sistem çubukları + klavye boşlukları (piksel): (üst, alt)
pub fn insets() -> Option<(i32, i32)> {
    with_activity(|env, act| {
        let win = env.call_method(act, jni_str!("getWindow"), jni_sig!("()Landroid/view/Window;"), &[])?.l()?;
        let decor = env.call_method(&win, jni_str!("getDecorView"), jni_sig!("()Landroid/view/View;"), &[])?.l()?;
        let wi = env.call_method(&decor, jni_str!("getRootWindowInsets"), jni_sig!("()Landroid/view/WindowInsets;"), &[])?.l()?;
        if wi.is_null() {
            return Ok((0, 0));
        }
        // systemBars (1|2|4) | displayCutout (128) ve ime (8)
        let bars = env.call_method(&wi, jni_str!("getInsets"), jni_sig!("(I)Landroid/graphics/Insets;"), &[JValue::Int(1 | 2 | 4 | 128)])?.l()?;
        let ime = env.call_method(&wi, jni_str!("getInsets"), jni_sig!("(I)Landroid/graphics/Insets;"), &[JValue::Int(8)])?.l()?;
        let top = env.get_field(&bars, jni_str!("top"), jni_sig!("I"))?.i()?;
        let b1 = env.get_field(&bars, jni_str!("bottom"), jni_sig!("I"))?.i()?;
        let b2 = env.get_field(&ime, jni_str!("bottom"), jni_sig!("I"))?.i()?;
        Ok((top, b1.max(b2)))
    })
}

/// "Tüm dosyalara erişim" (etiket düzenleme için dosyaya yazma) verilmiş mi
pub fn has_all_files_access() -> bool {
    with_activity(|env, _| {
        env.call_static_method(jni_str!("android/os/Environment"), jni_str!("isExternalStorageManager"), jni_sig!("()Z"), &[])?.z()
    })
    .unwrap_or(false)
}

/// Ayarlar'da bu uygulamanın "Tüm dosyalara erişim" sayfasını aç
pub fn request_all_files_access() {
    with_activity(|env, act| {
        let action = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
        let uri_s = env.new_string("package:com.ugur.ahenk")?;
        let uri = env
            .call_static_method(jni_str!("android/net/Uri"), jni_str!("parse"), jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"), &[(&uri_s).into()])?
            .l()?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[(&action).into(), (&uri).into()],
        )?;
        env.call_method(act, jni_str!("startActivity"), jni_sig!("(Landroid/content/Intent;)V"), &[(&intent).into()])?;
        Ok(())
    });
}

/// Telefonun dil kodu ("tr", "en", ...)
pub fn system_language() -> Option<String> {
    with_activity(|env, _| {
        let loc = env
            .call_static_method(jni_str!("java/util/Locale"), jni_str!("getDefault"), jni_sig!("()Ljava/util/Locale;"), &[])?
            .l()?;
        let l = env.call_method(&loc, jni_str!("getLanguage"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        let l: JString = unsafe { JString::from_raw(env, l.into_raw()) };
        l.try_to_string(env)
    })
}

/// Kulaklık / Bluetooth / USB gibi harici bir ses çıkışı bağlı mı (None: sorgulanamadı)
pub fn has_external_output() -> Option<bool> {
    // AudioDeviceInfo.TYPE_*: kablolu kulaklık 3/4, hat 5/6, BT SCO 7, BT A2DP 8, HDMI 9, USB 11/12/22,
    // dock 13, aux 19, işitme cihazı 23, BLE 26/27/30
    const HARICI: [i32; 16] = [3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 19, 22, 23, 26, 27, 30];
    with_activity(|env, act| {
        let an = env.new_string("audio")?;
        let am = env.call_method(act, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[(&an).into()])?.l()?;
        // GET_DEVICES_OUTPUTS = 2
        let arr = env.call_method(&am, jni_str!("getDevices"), jni_sig!("(I)[Landroid/media/AudioDeviceInfo;"), &[JValue::Int(2)])?.l()?;
        let arr = jni::objects::JObjectArray::<JObject>::cast_local(env, arr)?;
        let n = arr.len(env)?;
        let mut found = false;
        for i in 0..n {
            let d = arr.get_element(env, i)?;
            let t = env.call_method(&d, jni_str!("getType"), jni_sig!("()I"), &[])?.i()?;
            env.delete_local_ref(d);
            if HARICI.contains(&t) {
                found = true;
                break;
            }
        }
        Ok(found)
    })
}

/// Medya tarayıcısına dosyaları yeniden taratır (silinenler MediaStore'dan düşer)
pub fn scan_files(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    with_activity(|env, act| {
        let arr = env.new_object_array(paths.len() as i32, jni_str!("java/lang/String"), JObject::null())?;
        for (i, p) in paths.iter().enumerate() {
            let s: JString = env.new_string(p)?;
            arr.set_element(env, i, &s)?;
        }
        env.call_static_method(
            jni_str!("android/media/MediaScannerConnection"),
            jni_str!("scanFile"),
            jni_sig!("(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V"),
            &[act.into(), JValue::Object(&arr), JValue::Object(&JObject::null()), JValue::Object(&JObject::null())],
        )?;
        Ok(())
    });
}

/// Geri tuşu: uygulamayı kapatmadan arka plana al (müzik sürsün)
pub fn move_to_back() {
    with_activity(|env, act| {
        env.call_method(act, jni_str!("moveTaskToBack"), jni_sig!("(Z)Z"), &[JValue::Bool(true)])?;
        Ok(())
    });
}

#[allow(dead_code)]
pub fn jstr(s: &str) -> JNIString {
    JNIString::new(s)
}
