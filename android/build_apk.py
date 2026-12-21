#!/usr/bin/env python3
"""
Ahenk APK paketleyici — Android SDK (aapt2/zipalign/apksigner) olmadan APK üretir.

  * AndroidManifest.xml -> ikili AXML
  * tek bir drawable (uygulama ikonu) içeren resources.arsc
  * hizalı ZIP (resources.arsc 4 bayta hizalı, sıkıştırmasız)
  * APK Signature Scheme v2 imzası (RSA-2048 / SHA-256)

Kullanım: build_apk.py <libahenk.so> <çıktı.apk>
  (ikon android/ klasöründen: ikon.xml adaptif ikon + ikon_on.png / ikon_arka.png katmanları)
"""
import hashlib, os, struct, sys, zlib, datetime
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
ANDROID_NS = "http://schemas.android.com/apk/res/android"
PKG_ID = 0x7F
ICON_RES_ID = 0x7F010000  # @drawable/icon

ATTR_IDS = {}
for line in open(os.path.join(HERE, "attrs.txt")):
    n, i = line.split()
    ATTR_IDS[n] = int(i, 16)

ANDROID_STYLES = {"Theme.Material.NoActionBar": 0x0103022E,
                  "Theme.DeviceDefault.NoActionBar": 0x01030129}

# ---------------------------------------------------------------- string pool
def string_pool(strings):
    offs, data = [], b""
    for s in strings:
        offs.append(len(data))
        u = s.encode("utf-16-le")
        n = len(u) // 2
        if n > 0x7FFF:
            raise ValueError("string too long")
        data += struct.pack("<H", n) + u + b"\0\0"
    while len(data) % 4:
        data += b"\0"
    hdr = 28
    strings_start = hdr + 4 * len(strings)
    size = strings_start + len(data)
    return (struct.pack("<HHIIIIII", 0x0001, hdr, size, len(strings), 0, 0, strings_start, 0)
            + b"".join(struct.pack("<I", o) for o in offs) + data)

# ---------------------------------------------------------------- AXML
T_REF, T_STR, T_DEC, T_HEX, T_BOOL = 0x01, 0x03, 0x10, 0x11, 0x12
CONFIG_FLAGS = {"mcc": 0x1, "mnc": 0x2, "locale": 0x4, "touchscreen": 0x8, "keyboard": 0x10,
                "keyboardHidden": 0x20, "navigation": 0x40, "orientation": 0x80, "screenLayout": 0x100,
                "uiMode": 0x200, "screenSize": 0x400, "smallestScreenSize": 0x800, "density": 0x1000,
                "layoutDirection": 0x2000, "fontScale": 0x40000000}
ENUMS = {"launchMode": {"standard": 0, "singleTop": 1, "singleTask": 2, "singleInstance": 3},
         "screenOrientation": {"unspecified": -1, "landscape": 0, "portrait": 1, "sensor": 4, "user": 2},
         "windowSoftInputMode": {"adjustResize": 0x10, "adjustPan": 0x20, "adjustNothing": 0x30}}
FLAG_ATTRS = {"foregroundServiceType": {"mediaPlayback": 0x2}}
INT_ATTRS = {"versionCode", "minSdkVersion", "targetSdkVersion", "maxSdkVersion"}
BOOL_ATTRS = {"hasCode", "extractNativeLibs", "exported", "debuggable", "allowBackup"}


def typed_value(name, raw):
    if name in BOOL_ATTRS:
        return T_BOOL, 0xFFFFFFFF if raw == "true" else 0
    if name in INT_ATTRS:
        return T_DEC, int(raw)
    if name == "configChanges":
        v = 0
        for p in raw.split("|"):
            v |= CONFIG_FLAGS[p]
        return T_HEX, v
    if name in FLAG_ATTRS:
        v = 0
        for p in raw.split("|"):
            v |= FLAG_ATTRS[name][p]
        return T_HEX, v
    if name in ENUMS:
        return T_DEC, ENUMS[name][raw] & 0xFFFFFFFF
    if raw.startswith("@drawable/"):
        return T_REF, ICON_RES_ID + DRAWABLES.index(raw.split("/", 1)[1])
    if raw == "@xml/automotive_app_desc":
        return T_REF, XML_ID
    if raw == "@style/AhenkTema":
        return T_REF, STYLE_ID
    if raw.startswith("@android:style/"):
        return T_REF, ANDROID_STYLES[raw.split("/", 1)[1]]
    return T_STR, None


def build_axml(path):
    root = ET.parse(path).getroot()
    # 1) collect android attribute names (must come first, mapped by resource map)
    attr_names, others = [], []
    def walk(e):
        for k in e.attrib:
            if k.startswith("{" + ANDROID_NS + "}"):
                n = k.split("}")[1]
                if n not in attr_names:
                    attr_names.append(n)
        for c in e:
            walk(c)
    walk(root)
    attr_names.sort(key=lambda n: ATTR_IDS[n])
    strings = list(attr_names)
    def sidx(s):
        if s not in strings:
            strings.append(s)
        return strings.index(s)
    sidx("android"); sidx(ANDROID_NS)

    chunks = []
    def node(e):
        tag = e.tag
        attrs = []
        for k, v in e.attrib.items():
            if k.startswith("{"):
                ns, n = k[1:].split("}")
                attrs.append((ATTR_IDS[n], ns, n, v))
            else:
                attrs.append((0xFFFFFFFF, None, k, v))
        attrs.sort(key=lambda a: a[0])
        body = b""
        for rid, ns, n, v in attrs:
            t, d = typed_value(n, v)
            raw = sidx(v) if t == T_STR else 0xFFFFFFFF
            if t == T_STR:
                d = raw
            body += struct.pack("<IIIHBBI", sidx(ns) if ns else 0xFFFFFFFF, sidx(n), raw, 8, 0, t, d)
        ext = struct.pack("<IIHHHHHH", 0xFFFFFFFF, sidx(tag), 20, 20, len(attrs), 0, 0, 0)
        chunks.append(struct.pack("<HHIII", 0x0102, 16, 16 + len(ext) + len(body), 1, 0xFFFFFFFF) + ext + body)
        for c in e:
            node(c)
        chunks.append(struct.pack("<HHIIIII", 0x0103, 16, 24, 1, 0xFFFFFFFF, 0xFFFFFFFF, sidx(tag)))

    # pre-register strings in a deterministic walk, then build
    node(root)
    chunks = []
    ns_start = struct.pack("<HHIIIII", 0x0100, 16, 24, 1, 0xFFFFFFFF, sidx("android"), sidx(ANDROID_NS))
    node(root)
    ns_end = struct.pack("<HHIIIII", 0x0101, 16, 24, 1, 0xFFFFFFFF, sidx("android"), sidx(ANDROID_NS))
    pool = string_pool(strings)
    resmap = struct.pack("<HHI", 0x0180, 8, 8 + 4 * len(attr_names)) + b"".join(
        struct.pack("<I", ATTR_IDS[n]) for n in attr_names)
    body = pool + resmap + ns_start + b"".join(chunks) + ns_end
    return struct.pack("<HHI", 0x0003, 8, 8 + len(body)) + body

# ---------------------------------------------------------------- ARSC
# (ad, APK içindeki dosya) — sıra = kimlik: 0x7f010000, 0x7f010001, ...
# "icon" adaptif ikondur (minSdk 28 ≥ 26): zemin + ön plan katmanı, başlatıcı şekle kırpar.
DRAWABLE_FILES = [("icon", "res/drawable/icon.xml"), ("ic_bildirim", "res/drawable/ic_bildirim.png"),
                  ("ikon_on", "res/drawable/ikon_on.png"), ("ikon_arka", "res/drawable/ikon_arka.png")]
DRAWABLES = [d for d, _ in DRAWABLE_FILES]
STYLE_ID = 0x7F020000  # @style/AhenkTema
BG = 0xFF0C0E0C
T_COLOR = 0x1C
THEME_PARENT = 0x0103022E  # Theme.Material.NoActionBar
THEME_ITEMS = [  # (attr id, type, data)  — sıralı olmalı
    (0x01010031, T_COLOR, BG),   # colorBackground
    (0x01010054, T_COLOR, BG),   # windowBackground
    (0x01010451, T_COLOR, BG),   # statusBarColor
    (0x01010452, T_COLOR, BG),   # navigationBarColor
    (0x0101062C, T_COLOR, BG),   # windowSplashScreenBackground
    (0x01010630, T_COLOR, BG),   # windowSplashScreenIconBackgroundColor
]


def _type_chunks(type_id, entries):
    """entries: list of bytes (each a full entry). Returns typeSpec + type chunk."""
    n = len(entries)
    spec = struct.pack("<HHIBBHI", 0x0202, 16, 16 + 4 * n, type_id, 0, 0, n) + struct.pack("<I", 0) * n
    config = struct.pack("<I", 64) + b"\0" * 60
    hdr_size = 8 + 1 + 1 + 2 + 4 + 4 + len(config)
    entries_start = hdr_size + 4 * n
    offs, body = b"", b""
    for e in entries:
        offs += struct.pack("<I", len(body))
        body += e
    typ = struct.pack("<HHIBBHII", 0x0201, hdr_size, entries_start + len(body), type_id, 0, 0, n, entries_start) \
        + config + offs + body
    return spec + typ


XML_ID = 0x7F030000  # @xml/automotive_app_desc


def build_arsc():
    gpool = string_pool([f for _, f in DRAWABLE_FILES] + ["res/xml/automotive_app_desc.xml"])
    type_strings = string_pool(["drawable", "style", "xml"])
    keys = DRAWABLES + ["AhenkTema", "automotive_app_desc"]
    key_strings = string_pool(keys)
    draw_entries = [struct.pack("<HHI", 8, 0, i) + struct.pack("<HBBI", 8, 0, T_STR, i) for i in range(len(DRAWABLES))]
    style = struct.pack("<HHIII", 16, 0x0001, len(DRAWABLES), THEME_PARENT, len(THEME_ITEMS))
    for attr, t, d in THEME_ITEMS:
        style += struct.pack("<I", attr) + struct.pack("<HBBI", 8, 0, t, d)
    xml_entry = struct.pack("<HHI", 8, 0, len(DRAWABLES) + 1) + struct.pack("<HBBI", 8, 0, T_STR, len(DRAWABLES))
    chunks = _type_chunks(1, draw_entries) + _type_chunks(2, [style]) + _type_chunks(3, [xml_entry])
    name = "com.ugur.ahenk".encode("utf-16-le").ljust(256, b"\0")
    pkg_hdr = 288
    type_off = pkg_hdr
    key_off = type_off + len(type_strings)
    pkg_body = type_strings + key_strings + chunks
    pkg = struct.pack("<HHII", 0x0200, pkg_hdr, pkg_hdr + len(pkg_body), PKG_ID) + name + \
        struct.pack("<IIIII", type_off, 3, key_off, len(keys), 0) + pkg_body
    body = gpool + pkg
    return struct.pack("<HHII", 0x0002, 12, 12 + len(body), 1) + body

# ---------------------------------------------------------------- DEX (tek sınıflık ön plan servisi)
def uleb(v):
    out = b""
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            out += bytes([b | 0x80])
        else:
            return out + bytes([b])


SERVICE = "Lcom/ugur/ahenk/CalmaServisi;"
CALLBACK = "Lcom/ugur/ahenk/MedyaGeriCagri;"
FOCUS_IF = "Landroid/media/AudioManager$OnAudioFocusChangeListener;"
SVC = "Landroid/app/Service;"
MSCB = "Landroid/media/session/MediaSession$Callback;"
INTENT = "Landroid/content/Intent;"
AUTO = "Lcom/ugur/ahenk/AutoServisi;"
MBS = "Landroid/service/media/MediaBrowserService;"
ROOT = "Landroid/service/media/MediaBrowserService$BrowserRoot;"
RESULT = "Landroid/service/media/MediaBrowserService$Result;"
STR = "Ljava/lang/String;"
BUNDLE = "Landroid/os/Bundle;"


def _shorty(t):
    return t if len(t) == 1 else "L"


# Sınıf tanımları: (sınıf, üst sınıf, arayüzler, [yöntemler])
# yöntem: (ad, dönüş, [param], erişim, kod) ; kod = None (native) ya da
#   (registers, ins, outs, [insn birimleri; ("M", sınıf, ad, dönüş, params) yöntem indeksi yer tutucu])
def _kontrol(code):
    # onPlay vb.: const/4 v0,#code ; const-wide/16 v1,#0 ; invoke-static {v0,v1,v2} nativeKontrol(IJ)V ; return-void
    return (4, 1, 3, [(code << 12) | 0x12, 0x0116, 0x0000, 0x3071, ("M", CALLBACK, "nativeKontrol", "V", ["I", "J"]), 0x0210, 0x000e])


CLASSES = [
    (SERVICE, SVC, [FOCUS_IF], [
        # static {}: System.loadLibrary("ahenk") — süreç yalnızca servis için (kulaklık düğmesiyle)
        # başlatıldığında da Rust kütüphanesi yüklensin. const-string v0 ; invoke-static {v0} ; return-void
        ("<clinit>", "V", [], 0x10008, (1, 0, 1, [0x001a, ("S", "ahenk"), 0x1071, ("M", "Ljava/lang/System;", "loadLibrary", "V", [STR]), 0x0000, 0x000e])),
        ("<init>", "V", [], 0x10001, (1, 1, 1, [0x1070, ("M", SVC, "<init>", "V", []), 0x0000, 0x000e])),
        ("nativeKomut", "V", [SVC, INTENT], 0x109, None),
        ("nativeOdak", "V", ["I"], 0x109, None),
        ("onBind", "Landroid/os/IBinder;", [INTENT], 0x1, (3, 2, 0, [0x0012, 0x0011])),
        ("onStartCommand", "I", [INTENT, "I", "I"], 0x1,
         (5, 4, 2, [0x2071, ("M", SERVICE, "nativeKomut", "V", [SVC, INTENT]), 0x0021, 0x2012, 0x000f])),
        ("onAudioFocusChange", "V", ["I"], 0x1,
         (2, 2, 1, [0x1071, ("M", SERVICE, "nativeOdak", "V", ["I"]), 0x0001, 0x000e])),
    ]),
    (CALLBACK, MSCB, [], [
        ("<init>", "V", [], 0x10001, (1, 1, 1, [0x1070, ("M", MSCB, "<init>", "V", []), 0x0000, 0x000e])),
        ("nativeKontrol", "V", ["I", "J"], 0x109, None),
        ("onPlay", "V", [], 0x1, _kontrol(1)),
        ("onPause", "V", [], 0x1, _kontrol(2)),
        ("onSkipToNext", "V", [], 0x1, _kontrol(3)),
        ("onSkipToPrevious", "V", [], 0x1, _kontrol(4)),
        ("onStop", "V", [], 0x1, _kontrol(5)),
        # onSeekTo(J): const/4 v0,#6 ; invoke-static {v0,v2,v3} ; return-void
        ("onSeekTo", "V", ["J"], 0x1, (4, 3, 3, [0x6012, 0x3071, ("M", CALLBACK, "nativeKontrol", "V", ["I", "J"]), 0x0320, 0x000e])),
        ("nativeMedya", "V", ["I", STR], 0x109, None),
        # onPlayFromMediaId(String, Bundle): const/4 v0,#7 ; invoke-static {v0, v2} nativeMedya(I,String) ; return-void
        ("onPlayFromMediaId", "V", [STR, BUNDLE], 0x1, (4, 3, 2, [0x7012, 0x2071, ("M", CALLBACK, "nativeMedya", "V", ["I", STR]), 0x0020, 0x000e])),
        # onPlayFromSearch(String, Bundle): kod 6
        ("onPlayFromSearch", "V", [STR, BUNDLE], 0x1, (4, 3, 2, [0x6012, 0x2071, ("M", CALLBACK, "nativeMedya", "V", ["I", STR]), 0x0020, 0x000e])),
    ]),
    (AUTO, MBS, [], [
        ("<init>", "V", [], 0x10001, (1, 1, 1, [0x1070, ("M", MBS, "<init>", "V", []), 0x0000, 0x000e])),
        ("nativeAutoOlustur", "V", [MBS], 0x109, None),
        ("nativeAutoKok", ROOT, [], 0x109, None),
        ("nativeAutoCocuklar", "V", [STR, RESULT], 0x109, None),
        # onCreate: super.onCreate(); nativeAutoOlustur(this)
        ("onCreate", "V", [], 0x1, (1, 1, 1, [0x106f, ("M", MBS, "onCreate", "V", []), 0x0000,
                                              0x1071, ("M", AUTO, "nativeAutoOlustur", "V", [MBS]), 0x0000, 0x000e])),
        # onGetRoot(String,int,Bundle): return nativeAutoKok()
        ("onGetRoot", ROOT, [STR, "I", BUNDLE], 0x1, (5, 4, 0, [0x0071, ("M", AUTO, "nativeAutoKok", ROOT, []), 0x0000, 0x000c, 0x0011])),
        # onLoadChildren(String, Result): nativeAutoCocuklar(p1, p2)
        ("onLoadChildren", "V", [STR, RESULT], 0x1, (3, 3, 2, [0x2071, ("M", AUTO, "nativeAutoCocuklar", "V", [STR, RESULT]), 0x0021, 0x000e])),
    ]),
]


def _mutf8_key(s):
    return [ord(c) for c in s]


def build_dex():
    # --- tüm referansları topla
    method_refs = set()
    for cls, sup, ifs, meths in CLASSES:
        for name, ret, params, acc, code in meths:
            method_refs.add((cls, name, ret, tuple(params)))
            if code:
                for u in code[3]:
                    if isinstance(u, tuple) and u[0] == "M":
                        method_refs.add((u[1], u[2], u[3], tuple(u[4])))
    types = set()
    protos = set()
    for cls, sup, ifs, _ in CLASSES:
        types.update([cls, sup] + ifs)
    for c, n, r, ps in method_refs:
        types.update([c, r] + list(ps))
        protos.add((r, ps))
    strings = set(types) | {n for _, n, _, _ in method_refs}
    for _, _, _, meths in CLASSES:
        for m in meths:
            if m[4]:
                strings.update(u[1] for u in m[4][3] if isinstance(u, tuple) and u[0] == "S")
    for r, ps in protos:
        strings.add(_shorty(r) + "".join(_shorty(p) for p in ps))
    strings = sorted(strings, key=_mutf8_key)
    S = {x: i for i, x in enumerate(strings)}
    types = sorted(types, key=lambda t: S[t])
    T = {t: i for i, t in enumerate(types)}
    protos = sorted(protos, key=lambda p: (T[p[0]], [T[x] for x in p[1]]))
    P = {p: i for i, p in enumerate(protos)}
    methods = sorted(method_refs, key=lambda m: (T[m[0]], S[m[1]], P[(m[2], m[3])]))
    M = {m: i for i, m in enumerate(methods)}
    classes = sorted(CLASSES, key=lambda c: T[c[0]])  # üst sınıflar framework'te, sıra serbest

    HDR = 0x70
    off = HDR
    string_ids_off = off; off += 4 * len(strings)
    type_ids_off = off; off += 4 * len(types)
    proto_ids_off = off; off += 12 * len(protos)
    method_ids_off = off; off += 8 * len(methods)
    class_defs_off = off; off += 32 * len(classes)
    data_off = off
    data = bytearray()

    def align4():
        while (data_off + len(data)) % 4:
            data.append(0)

    def put(b):
        align4()
        o = data_off + len(data)
        data.extend(b)
        return o

    # kod öğeleri
    code_offs = {}
    first_code = None
    ncode = 0
    for cls, sup, ifs, meths in classes:
        for name, ret, params, acc, code in meths:
            if not code:
                continue
            regs, ins, outs, units = code
            words = []
            for u in units:
                if isinstance(u, tuple):
                    words.append(S[u[1]] if u[0] == "S" else M[(u[1], u[2], u[3], tuple(u[4]))])
                else:
                    words.append(u)
            b = struct.pack("<HHHHII", regs, ins, outs, 0, 0, len(words)) + b"".join(struct.pack("<H", w) for w in words)
            o = put(b)
            first_code = first_code or o
            ncode += 1
            code_offs[(cls, name)] = o
    # tip listeleri
    tl_offs = {}
    tl_first = None
    lists = [tuple(p[1]) for p in protos if p[1]] + [tuple(c[2]) for c in classes if c[2]]
    for lst in lists:
        if lst in tl_offs:
            continue
        o = put(struct.pack("<I", len(lst)) + b"".join(struct.pack("<H", T[t]) for t in lst))
        tl_first = tl_first or o
        tl_offs[lst] = o
    sd_first = data_off + len(data)
    sd_offs = []
    for x in strings:
        sd_offs.append(data_off + len(data))
        data.extend(uleb(len(x)) + x.encode() + b"\0")
    cd_first = data_off + len(data)
    cd_offs = {}
    for cls, sup, ifs, meths in classes:
        cd_offs[cls] = data_off + len(data)
        ms = [(M[(cls, n, r, tuple(ps))], acc, (cls, n)) for n, r, ps, acc, code in meths]
        direct = sorted([m for m in ms if m[1] & 0x10008 or m[2][1] == "<init>"], key=lambda m: m[0])
        virtual = sorted([m for m in ms if m not in direct], key=lambda m: m[0])
        cd = uleb(0) + uleb(0) + uleb(len(direct)) + uleb(len(virtual))
        for group in (direct, virtual):
            prev = 0
            for idx, acc, key in group:
                cd += uleb(idx - prev) + uleb(acc) + uleb(code_offs.get(key, 0))
                prev = idx
        data.extend(cd)
    align4()
    map_off = data_off + len(data)
    entries = [(0x0000, 1, 0), (0x0001, len(strings), string_ids_off), (0x0002, len(types), type_ids_off),
               (0x0003, len(protos), proto_ids_off), (0x0005, len(methods), method_ids_off),
               (0x0006, len(classes), class_defs_off), (0x2001, ncode, first_code), (0x1001, len(tl_offs), tl_first),
               (0x2002, len(strings), sd_first), (0x2000, len(classes), cd_first), (0x1000, 1, map_off)]
    data.extend(struct.pack("<I", len(entries)) + b"".join(struct.pack("<HHII", t, 0, n, o) for t, n, o in entries))

    body = bytearray()
    body += b"".join(struct.pack("<I", o) for o in sd_offs)
    body += b"".join(struct.pack("<I", S[t]) for t in types)
    for r, ps in protos:
        sh = _shorty(r) + "".join(_shorty(p) for p in ps)
        body += struct.pack("<III", S[sh], T[r], tl_offs[tuple(ps)] if ps else 0)
    for c, n, r, ps in methods:
        body += struct.pack("<HHI", T[c], P[(r, ps)], S[n])
    for cls, sup, ifs, meths in classes:
        body += struct.pack("<IIIIIIII", T[cls], 0x1, T[sup], tl_offs[tuple(ifs)] if ifs else 0, 0xFFFFFFFF, 0, cd_offs[cls], 0)
    assert HDR + len(body) == data_off
    file_size = data_off + len(data)
    hdr = bytearray(b"dex\n035\0") + b"\0" * 4 + b"\0" * 20
    hdr += struct.pack("<IIIIII", file_size, HDR, 0x12345678, 0, 0, map_off)
    hdr += struct.pack("<II", len(strings), string_ids_off)
    hdr += struct.pack("<II", len(types), type_ids_off)
    hdr += struct.pack("<II", len(protos), proto_ids_off)
    hdr += struct.pack("<II", 0, 0)
    hdr += struct.pack("<II", len(methods), method_ids_off)
    hdr += struct.pack("<II", len(classes), class_defs_off)
    hdr += struct.pack("<II", len(data), data_off)
    dex = bytearray(hdr + body + data)
    dex[12:32] = hashlib.sha1(dex[32:]).digest()
    dex[8:12] = struct.pack("<I", zlib.adler32(bytes(dex[12:])) & 0xFFFFFFFF)
    return bytes(dex)

# ---------------------------------------------------------------- ZIP
def dos_time():
    return (0 << 11) | (0 << 5), ((2026 - 1980) << 9) | (1 << 5) | 1


def build_zip(entries):
    """entries: list of (name, data, compress, align)"""
    out = bytearray()
    cd = bytearray()
    t, d = dos_time()
    for name, data, compress, align in entries:
        nb = name.encode()
        crc = zlib.crc32(data) & 0xFFFFFFFF
        if compress:
            co = zlib.compressobj(9, zlib.DEFLATED, -15)
            cdata = co.compress(data) + co.flush()
            method = 8
        else:
            cdata, method = data, 0
        off = len(out)
        extra = b""
        if align:
            data_start = off + 30 + len(nb)
            pad = (-data_start) % align
            extra = b"\0" * pad
        out += struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, 0, method, t, d, crc, len(cdata), len(data),
                           len(nb), len(extra)) + nb + extra + cdata
        cd += struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 20, 20, 0, method, t, d, crc, len(cdata),
                          len(data), len(nb), 0, 0, 0, 0, 0, off) + nb
    cd_off = len(out)
    eocd = struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries), len(cd), cd_off, 0)
    return bytes(out), bytes(cd), eocd

# ---------------------------------------------------------------- v2 signing
def load_or_create_key():
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import rsa
    from cryptography.x509.oid import NameOID
    kp, cp = os.path.join(HERE, "ahenk_key.pem"), os.path.join(HERE, "ahenk_cert.der")
    if os.path.exists(kp) and os.path.exists(cp):
        key = serialization.load_pem_private_key(open(kp, "rb").read(), None)
        return key, open(cp, "rb").read()
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Ahenk"),
                      x509.NameAttribute(NameOID.COUNTRY_NAME, "TR")])
    now = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now)
            .not_valid_after(now + datetime.timedelta(days=365 * 30)).sign(key, hashes.SHA256()))
    der = cert.public_bytes(serialization.Encoding.DER)
    open(kp, "wb").write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                           serialization.NoEncryption()))
    open(cp, "wb").write(der)
    return key, der


def lp(b):
    return struct.pack("<I", len(b)) + b


def chunk_digest(sections):
    digests = []
    for sec in sections:
        for i in range(0, len(sec), 1 << 20):
            c = sec[i:i + (1 << 20)]
            digests.append(hashlib.sha256(b"\xa5" + struct.pack("<I", len(c)) + c).digest())
    return hashlib.sha256(b"\x5a" + struct.pack("<I", len(digests)) + b"".join(digests)).digest()


def sign_v2(body, cd, eocd):
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import padding
    key, cert = load_or_create_key()
    ALG = 0x0103  # RSASSA-PKCS1-v1_5 + SHA2-256
    digest = chunk_digest([body, cd, eocd])  # eocd cd-offset == len(body) == signing block start
    signed_data = lp(lp(struct.pack("<I", ALG) + lp(digest))) + lp(lp(cert)) + lp(b"")
    sig = key.sign(signed_data, padding.PKCS1v15(), hashes.SHA256())
    pub = key.public_key().public_bytes(serialization.Encoding.DER,
                                        serialization.PublicFormat.SubjectPublicKeyInfo)
    signer = lp(signed_data) + lp(lp(struct.pack("<I", ALG) + lp(sig))) + lp(pub)
    value = lp(lp(signer))
    pair = struct.pack("<QI", 4 + len(value), 0x7109871A) + value
    size = len(pair) + 8 + 16
    block = struct.pack("<Q", size) + pair + struct.pack("<Q", size) + b"APK Sig Block 42"
    new_eocd = eocd[:16] + struct.pack("<I", len(body) + len(block)) + eocd[20:]
    return body + block + cd + new_eocd


def main():
    so, out = sys.argv[1], sys.argv[-1]  # eski çağrı biçimi (so, icon, out) de çalışır
    entries = [
        ("AndroidManifest.xml", build_axml(os.path.join(HERE, "AndroidManifest.xml")), True, 0),
        ("resources.arsc", build_arsc(), False, 4),
        ("classes.dex", build_dex(), True, 0),
        ("res/xml/automotive_app_desc.xml", build_axml(os.path.join(HERE, "automotive_app_desc.xml")), True, 0),
        ("res/drawable/icon.xml", build_axml(os.path.join(HERE, "ikon.xml")), True, 0),
        ("res/drawable/ic_bildirim.png", open(os.path.join(HERE, "ic_bildirim.png"), "rb").read(), False, 4),
        ("res/drawable/ikon_on.png", open(os.path.join(HERE, "ikon_on.png"), "rb").read(), False, 4),
        ("res/drawable/ikon_arka.png", open(os.path.join(HERE, "ikon_arka.png"), "rb").read(), False, 4),
        ("lib/arm64-v8a/libahenk.so", open(so, "rb").read(), True, 0),
    ]
    body, cd, eocd = build_zip(entries)
    open(out, "wb").write(sign_v2(body, cd, eocd))
    print(f"APK yazıldı: {out} ({os.path.getsize(out) / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
