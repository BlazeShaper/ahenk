#!/bin/bash
D="$(cd "$(dirname "$0")" && pwd)"
MINSDK=${AHENK_MINSDK:-28}
# ilk çalıştırmada başlangıç nesnesi ve unwind taslağını üret
mkdir -p "$D/lib"
if [ ! -f "$D/lib/crt_stub.o" ]; then
  clang-18 --target=aarch64-linux-android26 -c -fPIC "$D/crt.c" -o "$D/lib/crt_stub.o" || exit 1
  clang-18 --target=aarch64-linux-android26 -O2 -fPIC -c "$D/uw.c" -o "$D/lib/uw.o" || exit 1
  llvm-ar-18 rc "$D/lib/libunwind_stub.a" "$D/lib/uw.o" || exit 1
fi
[ -f "$D/lib/libc.so" ] || python3 "$D/gen_stubs.py" /dev/null $MINSDK || exit 1
args=(); out=""; prev=""
for a in "$@"; do
  case "$a" in -lgcc|-lgcc_s|-lunwind) ;; *) args+=("$a");; esac
  [ "$prev" = "-o" ] && out="$a"; prev="$a"
done
CL=(clang-18 --target=aarch64-linux-android$MINSDK -fuse-ld=lld -nostdlib -nostartfiles -L$D/lib "${args[@]}" $D/lib/crt_stub.o $D/lib/libunwind_stub.a -Wl,-z,max-page-size=16384 -Wl,--build-id=sha1 -Wl,--hash-style=both)
# 1. geçiş: tanımsız sembolleri topla
"${CL[@]}" -Wl,--unresolved-symbols=ignore-all -o "$out.pass1" || exit 1
llvm-nm-18 -D --undefined-only "$out.pass1" | awk '{print $2}' | sed 's/@.*//' | sort -u > "$out.undef"
rm -f "$out.pass1"
python3 $D/gen_stubs.py "$out.undef" $MINSDK || exit 1
# 2. geçiş: gerçek bağlama (tanımsız sembol kalırsa hata)
exec "${CL[@]}" -Wl,-z,defs
