"""Joint Standalone checks with a matching UI test suite and real client assets."""
import argparse
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess

from web import exercise


class UI:
    def __init__(self, suite, node, bundle):
        self.suite = suite
        self.node = node
        self.bundle = bundle
        spec = importlib.util.spec_from_file_location('host_contract', suite / 'host_contract.py')
        self.contract = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.contract)

    def assets(self, get):
        # Compare against the selected bundle independently of the UI checkout.
        for file in self.bundle.rglob('*'):
            path = file.relative_to(self.bundle).as_posix()
            if file.is_file() and path != 'manifest.json':
                assert get('/' + path) == file.read_bytes(), path

    def run(self, url, expected=None):
        preview = expected is not None
        payload = json.dumps(dict(url=url, expected=expected)) if preview else url
        subprocess.run([self.node, 'standalone.mjs'], cwd=self.suite, input=payload,
                       text=True, check=True, timeout=35 if preview else 95)
        print('PASS UI', 'agent preview' if preview else 'DOM')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ui-tests', required=True, type=Path, help='directory with UI test scripts')
    parser.add_argument('--bundle', required=True, type=Path, help='the embedded Standalone v1 bundle')
    parser.add_argument('--node', default='node', help='Node executable (default: node on PATH)')
    args = parser.parse_args()
    for script in ('host_contract.py', 'standalone.mjs'):
        if not (args.ui_tests / script).is_file():
            parser.error(f'--ui-tests is missing {script} in {args.ui_tests}')
    for name in ('index.html', 'licenses.txt', 'manifest.json'):
        if not (args.bundle / name).is_file():
            parser.error(f'--bundle is missing {name} in {args.bundle}')
    node = shutil.which(args.node)
    if not node:
        parser.error(f'--node executable not found: {args.node}')
    ui = UI(args.ui_tests.resolve(), Path(node).resolve(), args.bundle.resolve())
    exercise(both=True, assets=ui.assets, ui=ui)
