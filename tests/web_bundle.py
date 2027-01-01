"""Build, reject and serve synthetic Standalone bundles with one Cargo target."""
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MIME = {
    '.html': 'text/html; charset=utf-8', '.txt': 'text/plain',
    '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml',
    '.png': 'image/png', '.woff': 'font/woff', '.woff2': 'font/woff2',
}
BUILD = ['cargo', 'build', '--locked', '--release', '--features', 'web', '--bin', '4dt']


def fixture(label):
    return {
        'index.html': (b'<meta name="application-name" content="4dt-standalone-v1">'
                       b'<script src="/assets/main.js"></script><link href="/assets/main.css">'),
        'licenses.txt': b'Test notices\n',
        'assets/main.js': f'console.log("{label}")'.encode(),
        'assets/main.css': b'body { color: green }',
        'assets/font.woff': b'\x00\xffwoff',
        'assets/font.woff2': b'\xff\x00woff2',
        'assets/image.png': b'\x89PNG',
        'brand/icon.svg': b'<svg id="icon"/>',
        'brand/logo.svg': b'<svg id="logo"/>',
    }


def write_bundle(directory, files):
    entries = []
    for name, data in files.items():
        file = directory / name
        file.parent.mkdir(exist_ok=True, parents=True)
        file.write_bytes(data)
        entries.append(dict(path=name, sha256=sha256(data).hexdigest()))
    manifest = dict(formatVersion=1, profile='standalone', httpApiVersion=1, files=entries)
    (directory / 'manifest.json').write_text(json.dumps(manifest), encoding='utf-8')
    return manifest


def build(core, bundle=None, *errors):
    env = os.environ.copy()
    if bundle is None:
        env.pop('FOURDT_UI_DIR', None)
    else:
        env['FOURDT_UI_DIR'] = str(bundle)
    proc = subprocess.run(BUILD, cwd=core, env=env, stderr=subprocess.PIPE, text=True)
    print('build', bundle, 'exit', proc.returncode, flush=True)
    if errors:
        assert proc.returncode != 0, errors
        for text in (*errors, 'Set FOURDT_UI_DIR'):
            assert text in proc.stderr, (text, proc.stderr)
        print('PASS rejection:', proc.stderr.split('Caused by:')[-1].strip(), flush=True)
    elif proc.returncode:
        raise RuntimeError(proc.stderr)


def serve(directory, files, *, processes=False):
    from web import exercise

    def compare(get):
        for name, expected in files.items():
            assert get('/' + name, mime=MIME[Path(name).suffix]) == expected, name
        route = '/projects/local/knowledge/test/edit'
        assert get(route, mime=MIME['.html']) == files['index.html']
        print('PASS deep link, all bytes and MIME types, manifest 404, JS:',
              files['assets/main.js'].decode(), flush=True)

    moved = directory.rename(directory.with_name('moved'))
    try:
        exercise(assets=compare)
        if processes:
            subprocess.run([sys.executable, '-B', ROOT / 'tests/processes.py'], check=True)
    finally:
        moved.rename(directory)


def reject_incomplete(core, bundle):
    # Simulate files lost before the producer inventories and hashes its output.
    files = fixture('review')
    for missing in ('assets/main.js', 'assets/main.css', 'brand/icon.svg', 'brand/logo.svg'):
        write_bundle(bundle, files)
        (bundle / missing).unlink()
        manifest = write_bundle(bundle, {k: v for k, v in files.items() if k != missing})
        assert not (bundle / missing).exists()
        assert missing not in {entry['path'] for entry in manifest['files']}
        reason = 'index.html: missing local resource' if missing.startswith('assets/') else 'missing'
        build(core, bundle, reason, missing)

    # A different file with the right extension cannot satisfy a second reference.
    for tag, missing in [
        (b"<SCRIPT type=module defer\n SRC = '/assets/other.js?v=2'></SCRIPT>", 'assets/other.js'),
        (b"<link crossorigin href=/assets/other.css#theme rel=stylesheet>", 'assets/other.css'),
        (b"<link rel='modulepreload' href='/assets/chunk.js'>", 'assets/chunk.js'),
    ]:
        write_bundle(bundle, files | {'index.html': files['index.html'] + tag})
        build(core, bundle, 'index.html: missing local resource', missing)


def reject_invalid(core, bundle):
    files = fixture('invalid')
    manifest_path = bundle / 'manifest.json'
    manifest = write_bundle(bundle, files)
    manifest_path.unlink()
    build(core, bundle, 'missing manifest.json')
    manifest_path.write_text('{', encoding='utf-8')
    build(core, bundle, 'invalid manifest.json')
    manifest_path.write_text(json.dumps(list(manifest.values())), encoding='utf-8')
    build(core, bundle, 'invalid manifest.json', 'expected an object')
    manifest_path.write_text('{"profile":"cloud",' + json.dumps(manifest)[1:], encoding='utf-8')
    build(core, bundle, 'invalid manifest.json', 'duplicate field')
    entries = manifest['files']
    for changes, reason in [
        ({'formatVersion': 2}, 'formatVersion'),
        ({'formatVersion': '1'}, 'invalid type'),
        ({'profile': 'cloud'}, 'profile standalone'),
        ({'httpApiVersion': 2}, 'httpApiVersion'),
        ({'extra': True}, 'unknown field'),
        ({'files': [list(entries[0].values())]}, 'files[0] must be an object'),
        ({'files': entries + entries[:1]}, 'duplicate "index.html"'),
        ({'files': entries[:-1]}, 'unlisted file "brand/logo.svg"'),
        ({'files': [dict(entries[0], sha256='0' * 64), *entries[1:]]}, 'SHA-256 mismatch for "index.html"'),
    ]:
        manifest_path.write_text(json.dumps(manifest | changes), encoding='utf-8')
        build(core, bundle, 'manifest.json', reason)
    for path in ('manifest.json', '../a.js', '/a.js', 'C:/a.js', 'assets/../a.js',
                 'assets//a.js', 'assets/./a.js', 'assets/a.js?x', 'assets/%2E.js',
                 'assets/NUL.js', r'assets\a.js', 'assets/a.js:stream'):
        extra = dict(entries[0], path=path)
        manifest_path.write_text(json.dumps(dict(manifest, files=[*entries, extra])), encoding='utf-8')
        build(core, bundle, 'invalid asset path', json.dumps(path))
    for marker in (b'4dt-cloud-v1', b'4dt-standalone-v10'):
        write_bundle(bundle, files | {'index.html': marker})
        build(core, bundle, 'index.html', 'missing 4dt-standalone-v1 marker')
    write_bundle(bundle, files)
    for path in ('assets/surprise.map', 'assets/MAIN.js'):
        extra = bundle / path
        if not extra.exists():  # A case-insensitive filesystem cannot create both spellings.
            extra.write_bytes(b'')
            build(core, bundle, 'unsupported file type' if path.endswith('.map') else 'ambiguous path')
            extra.unlink()
    if os.name == 'posix':
        for name in ('assets/main.js', 'brand', 'manifest.json'):
            entry = bundle / name
            other = entry.rename(bundle.parent / 'outside')
            entry.symlink_to(other)
            build(core, bundle, 'symlink', name)
            entry.unlink()
            other.rename(entry)
    brand = (bundle / 'brand').rename(bundle.parent / 'brand')
    build(core, bundle, 'read directory', 'brand')
    brand.rename(bundle / 'brand')
    (bundle / 'licenses.txt').unlink()
    write_bundle(bundle, {k: v for k, v in files.items() if k != 'licenses.txt'})
    build(core, bundle, 'missing licenses.txt')


def test(tmp):
    core = tmp / 'core'
    shutil.copytree(ROOT / 'src', core / 'src')
    for name in ('Cargo.toml', 'Cargo.lock'):
        shutil.copy2(ROOT / name, core)
    default = tmp / 'ui/dist/standalone'
    explicit = tmp / 'Готовый UI'
    relative = os.path.relpath(explicit, core)
    print(' '.join(BUILD), 'in', core, flush=True)
    build(core, None, 'standalone', 'read directory')
    write_bundle(default, fixture('default'))
    write_bundle(explicit, fixture('explicit'))
    build(core)
    serve(default, fixture('default'))
    build(core, relative)
    serve(explicit, fixture('explicit'))
    updated = fixture('updated')
    manifest = explicit / 'manifest.json'
    data = json.loads(manifest.read_text(encoding='utf-8'))
    js = updated['assets/main.js']
    (explicit / 'assets/main.js').write_bytes(js)
    next(f for f in data['files'] if f['path'] == 'assets/main.js')['sha256'] = sha256(js).hexdigest()
    manifest.write_text(json.dumps(data), encoding='utf-8')
    build(core, relative)
    serve(explicit, updated)
    (explicit / 'assets/main.js').unlink()
    build(core, relative, 'missing file "assets/main.js"')
    write_bundle(explicit, updated)
    build(core, relative)
    (explicit / 'assets/main.js').write_bytes(b'corrupt')
    build(core, relative, 'SHA-256 mismatch for "assets/main.js"')
    write_bundle(explicit, updated)
    build(core, relative)
    (explicit / 'assets/extra.js').write_bytes(b'extra')
    build(core, relative, 'unlisted file "assets/extra.js"')
    (explicit / 'assets/extra.js').unlink()
    build(core, 'missing', 'missing', 'read directory')
    build(core, '', 'invalid FOURDT_UI_DIR')
    reject_invalid(core, explicit)
    reject_incomplete(ROOT, explicit)
    complete = fixture('absolute')
    complete['index.html'] += (
        b"<!-- <script src='/missing.js'></script> -->"
        b"<script>const text = \"<link href='/missing.css'>\";</script>"
        b"<link rel='stylesheet' href='/assets/main.css?v=1'>"
    )
    write_bundle(explicit, complete)
    build(ROOT, explicit)
    serve(explicit, complete, processes=True)


if __name__ == '__main__':
    if not __debug__:
        sys.exit('Run with Python assertions enabled')
    with tempfile.TemporaryDirectory() as work:
        target = Path(os.getenv('CARGO_TARGET_DIR', Path(work) / 'target')).resolve()
        os.environ['CARGO_TARGET_DIR'] = str(target)
        os.environ['TEST_4DT'] = str(target / 'release' / ('4dt.exe' if os.name == 'nt' else '4dt'))
        test(Path(work))
