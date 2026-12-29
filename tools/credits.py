"""Writes CREDITS.txt: every library inside the apps, with its license. Run it after changing dependencies.
usage: python tools/credits.py   (needs cargo)"""
import json, os, re, subprocess

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
run = lambda *a: subprocess.run(a, cwd=ROOT, capture_output=True, text=True, encoding='utf8', check=True).stdout
packages = {(p['name'], p['version']): p for p in json.loads(run('cargo', 'metadata', '--format-version', '1', '--locked'))['packages']}


def used(package, target):
    out = run('cargo', 'tree', '--locked', '-p', package, '--target', target, '-e', 'normal', '--prefix', 'none', '--format', '{p}')
    names = {(m[1], m[2]) for m in re.finditer(r'(?m)^(\S+) v(\S+)', out)}
    return {n for n in names if packages[n]['source']}


phone, windows = used('camcore-android', 'aarch64-linux-android') | used('camcore-android', 'armv7-linux-androideabi'), used('cctv-manager', 'x86_64-pc-windows-gnu')
texts, standard = {}, {}
for n in sorted(phone | windows):
    p = packages[n]
    here = os.path.dirname(p['manifest_path'])
    files = [os.path.join(d, f) for d, _, fs in os.walk(here) for f in fs
             if re.search(r'licen[cs]e|copying|notice|copyright|^ofl|^ufl|^hack.*txt', f, re.I) and f.rsplit('.', 1)[-1].lower() not in ('rs', 'toml', 'json')]
    for f in files:
        raw = open(f, 'rb').read()
        if b'\0' in raw: continue  # a program library whose name only sounds like a license
        t = raw.decode('utf8', errors='replace').replace('\r', '').strip()
        # The long Apache text is the same everywhere, so it is kept once.
        if 'Apache License' in t[:300] and 'END OF TERMS' in t: standard.setdefault('Apache License 2.0', t.split('END OF TERMS AND CONDITIONS')[0].strip() + '\n\nEND OF TERMS AND CONDITIONS'); continue
        if t.startswith('Boost Software License'): standard.setdefault('Boost Software License 1.0', t)
        texts.setdefault(re.sub(r'\s+', ' ', t), [t, set()])[1].add(p['name'])

line = lambda n: f"{n[0]} {n[1]}, {packages[n]['license']}" + (f"\n{packages[n]['repository']}" if packages[n]['repository'] else '')
part = lambda title, body: f'# {title}\n\n{body}\n\n'
out = part('CCTV Manager', 'Copyright (c) 2026 CCTV Manager contributors, under the MIT license. The name, the icon and the drawings were made for this project.\n\nIt stands on the work of many people. Thank you!\n\nWhere a library offers a choice of licenses, this project uses it under the MIT license when that text is printed below, and otherwise under the Apache License 2.0 or the one named.')
out += part('In the phone app', '''AndroidX and Jetpack Compose, with the Material Icons, Apache License 2.0
Copyright The Android Open Source Project
https://developer.android.com/jetpack

Kotlin and kotlinx.coroutines, Apache License 2.0
Copyright JetBrains s.r.o. and contributors
https://kotlinlang.org

JetBrains Annotations, JSpecify and Guava ListenableFuture, Apache License 2.0
https://jspecify.dev and https://github.com/google/guava''')
out += part('In the Windows app', '''FFmpeg, a separate program that comes with the download, GNU General Public License 3
https://ffmpeg.org, built by https://www.gyan.dev/ffmpeg/builds

MinGW-w64 runtime and winpthreads, MIT and Zope Public License
https://www.mingw-w64.org

GCC runtime library, GPL 3 with the GCC Runtime Library Exception
https://gcc.gnu.org''')
out += part('Rust standard library, in both apps', 'MIT or Apache License 2.0\nhttps://www.rust-lang.org')
both = phone & windows
for title, s in (('Rust libraries in both apps', both), ('Rust libraries only in the phone app', phone - both), ('Rust libraries only in the Windows app', windows - both)):
    out += part(title, '\n\n'.join(line(n) for n in sorted(s)))
for t, who in sorted(texts.values(), key=lambda x: sorted(x[1])[0].lower()):
    out += part('License of ' + ', '.join(sorted(who)), re.sub(r'(?m)^# ', '', t))
for k, t in standard.items():
    out += part(k, t)
assert not re.search(r'[\x00-\x08\x0b-\x1f\ufffd]', out), 'something that is not text slipped in'
open(os.path.join(ROOT, 'CREDITS.txt'), 'w', encoding='utf8', newline='\n').write(out.strip() + '\n')
print(len(phone), 'libraries in the phone app,', len(windows), 'in the Windows app,', len(texts), 'license texts,', len(out) // 1024, 'KB')
odd = [n[0] for n in phone | windows if not re.search(r'MIT|Apache|ISC|BSD|Zlib|BSL|Unicode', packages[n]['license'] or '')]
print('needs a look:', odd or 'none')
