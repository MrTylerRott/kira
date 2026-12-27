#!/usr/bin/env python3
"""Тексты лицензий библиотек Rust, которые входят в программу: rust/tools/licenses.py > rust/LICENSES-RUST.txt

Берёт только то, что попадает в сборки Windows, Mac и Linux. Одинаковые тексты пишет один раз."""
import glob, hashlib, json, os, re, subprocess, sys

here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
def cargo(*a):
    r = subprocess.run([here + '/build.sh', 'cargo', *a], cwd=here, capture_output=True, text=True)
    if r.returncode: sys.exit(r.stderr[-2000:])
    return r.stdout
used = set()
for t in ('x86_64-pc-windows-msvc', 'i686-pc-windows-msvc', 'aarch64-pc-windows-msvc', 'aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu'):
    for l in cargo('tree', '-p', 'kira', '-e', 'normal', '--target', t, '--prefix', 'none', '--locked').splitlines():
        m = re.match(r'(\S+) v(\S+)', l)
        if m: used.add(m.groups())
out = cargo('metadata', '--format-version', '1', '--locked')
meta = json.loads(next(l for l in out.splitlines() if l.startswith('{')))
src = os.path.expanduser('~/.cache/kira-build')
texts, bare = {}, []
for p in sorted(meta['packages'], key=lambda p: p['name']):
    if (p['name'], p['version']) not in used or p['name'].startswith('kira'): continue
    d = os.path.dirname(p['manifest_path']).replace('/usr/local/cargo', src)
    files = sorted(f for f in glob.glob(d + '/*') if re.match(r'(licen[sc]e|copying|unlicense|notice|copyright)', os.path.basename(f), re.I) and os.path.isfile(f))
    name = f"{p['name']} {p['version']} ({p['license'] or 'см. файл'})"
    if not files: bare.append(f"{name} — {p['repository'] or ''}")
    for f in files:
        t = open(f, errors='replace').read().strip()
        texts.setdefault(hashlib.sha256(' '.join(t.split()).encode()).hexdigest(), (t, []))[1].append(name)
print('Rust libraries included in Kira and their licence texts\n')
for t, names in sorted(texts.values(), key=lambda x: -len(x[1])):
    print('=' * 80 + '\n' + '\n'.join(sorted(set(names))) + '\n' + '-' * 80 + '\n' + t + '\n')
if bare: print('=' * 80 + '\nPackages published without a licence file; the licence is stated in their manifest\n' + '\n'.join(bare))
print(f'библиотек {len(used)}, текстов {len(texts)}, без файла {len(bare)}', file=sys.stderr)
