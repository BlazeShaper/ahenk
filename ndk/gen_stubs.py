#!/usr/bin/env python3
"""Stub .so üretici: bionic map dosyalarından libc/libm/libdl, diğerleri önek kuralıyla."""
import re, sys, subprocess, os, json
D = os.path.dirname(os.path.abspath(__file__))
LEVEL = {'LIBC':9,'LIBC_N':24,'LIBC_O':26,'LIBC_P':28,'LIBC_Q':29,'LIBC_R':30,'LIBC_S':31,'LIBC_T':33,'LIBC_U':34,'LIBC_V':35,'LIBC_W':36,'LIBC_X':37,'LIBC_OMR1':27}
def parse(path):
    syms = {}; cur = 9
    for line in open(os.path.join(D,'maps',path)):
        m = re.match(r'^(\w+)\s*\{', line)
        if m:
            cur = LEVEL.get(m.group(1), 9 if m.group(1).startswith('LIB') and '_' not in m.group(1) else 99)
            continue
        m = re.match(r'^\s+([A-Za-z_][\w]*);(.*)$', line)
        if not m: continue
        name, tags = m.group(1), m.group(2)
        toks = set(tags.replace('#',' ').split())
        archs = toks & {'arm','arm64','x86','x86_64','riscv64','lp32','lp64'}
        if archs and not (archs & {'arm64','lp64'}): continue
        if 'platform-only' in tags or 'llndk' in tags and 'apex' in tags: pass
        lvl = cur
        mi = re.search(r'introduced-arm64=(\w+)', tags) or re.search(r'introduced=(\w+)', tags)
        if mi:
            v = mi.group(1); lvl = int(v) if v.isdigit() else {'O':26,'P':28,'Q':29,'R':30,'S':31,'T':33,'U':34,'V':35}.get(v,99)
        syms[name] = (lvl, 'var' in tags)
    return syms
MAPS = {'c':parse('libc.map.txt'),'m':parse('libm.map.txt'),'dl':parse('libdl.map.txt')}
def libfor(s):
    if s in MAPS['dl']: return 'dl'
    if s in MAPS['m'] and s not in MAPS['c']: return 'm'
    if s in MAPS['c']: return 'c'
    if s.startswith('AAudio'): return 'aaudio'
    if s.startswith('__android_log'): return 'log'
    if s.startswith('egl'): return 'EGL'
    if s.startswith('gl'): return 'GLESv3'
    if s.startswith('A') and s[1:2].isupper(): return 'android'
    if s.startswith('_Unwind'): return None
    return '?'
def build(undef, minsdk):
    groups = {}
    bad = []
    for s in undef:
        l = libfor(s)
        if l is None: continue
        if l == '?': bad.append(s); continue
        groups.setdefault(l, set()).add(s)
        for k in ('c','m','dl'):
            if s in MAPS[k] and MAPS[k][s][0] > minsdk: bad.append(f"{s} (API {MAPS[k][s][0]})")
    for l in ['c','m','dl','log','android','aaudio','EGL','GLESv3']:
        syms = groups.get(l, set())
        src = ''.join(
            (f'int {s} = 0;\n' if (l in MAPS and MAPS[l].get(s,(0,False))[1]) else f'void {s}(void){{}}\n')
            for s in sorted(syms))
        cfile = f'{D}/lib/_{l}.c'; open(cfile,'w').write(src)
        subprocess.check_call(['clang-18','--target=aarch64-linux-android26','-shared','-nostdlib','-fuse-ld=lld','-fno-builtin','-w',
            f'-Wl,-soname,lib{l}.so',cfile,'-o',f'{D}/lib/lib{l}.so'])
    return bad
if __name__ == '__main__':
    undef = [x for x in open(sys.argv[1]).read().split() if x]
    bad = build(undef, int(sys.argv[2]))
    if bad: print("UYARI çözülemeyen/yüksek API sembolleri:", bad, file=sys.stderr)
