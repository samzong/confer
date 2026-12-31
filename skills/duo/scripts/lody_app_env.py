import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess

ENDPOINT_RE = re.compile(
    r'assignEnvIfPresent\(\w+,\s*"(LODY_AUTH_URL|LODY_AUTH_SITE_URL|LODY_SERVER_URL|SITE_URL|LODY_LORO_STREAMS_BASE_URL)",\s*"([^"]+)"\)'
)
CLOUD_ENDPOINT_MAP = {
    'VITE_CONVEX_DEPLOY_URL': 'LODY_AUTH_URL',
    'VITE_CONVEX_SITE_URL': 'LODY_AUTH_SITE_URL',
    'VITE_SERVER_URL': 'LODY_SERVER_URL',
    'VITE_SITE_URL': 'SITE_URL',
    'VITE_LORO_STREAMS_BASE_URL': 'LODY_LORO_STREAMS_BASE_URL',
}
CLOUD_ENDPOINT_RE = re.compile(
    r"""["']?(VITE_CONVEX_DEPLOY_URL|VITE_CONVEX_SITE_URL|VITE_SERVER_URL|VITE_SITE_URL|VITE_LORO_STREAMS_BASE_URL)["']?\s*:\s*["'](https?://[^"']+)["']"""
)


def _asar_js_nodes(tree):
    if not isinstance(tree, dict):
        return
    files = tree.get('files')
    if not isinstance(files, dict):
        return
    for name, node in files.items():
        if not isinstance(node, dict):
            continue
        if 'files' in node:
            yield from _asar_js_nodes(node)
        elif name.endswith('.js') and 'offset' in node and 'size' in node:
            yield node


def asar_endpoints(app_path):
    asar = Path(app_path) / 'Contents' / 'Resources' / 'app.asar'
    if not asar.is_file():
        return {}
    try:
        with asar.open('rb') as handle:
            prefix = handle.read(16)
            if len(prefix) != 16:
                return {}
            _, header_size, _, json_len = struct.unpack('<IIII', prefix)
            if header_size < 8 or header_size > 16 * 1024 * 1024 + 16:
                return {}
            if json_len <= 0 or json_len > 16 * 1024 * 1024:
                return {}
            header = json.loads(handle.read(json_len).decode('utf-8'))
            main_tree = header
            for key in ('files', 'out', 'files', 'main'):
                if not isinstance(main_tree, dict):
                    return {}
                main_tree = main_tree.get(key)
            if not isinstance(main_tree, dict):
                return {}
            base = 8 + header_size
            found = {}
            for node in _asar_js_nodes(main_tree):
                try:
                    offset = int(node['offset'])
                    size = int(node['size'])
                except (TypeError, ValueError):
                    continue
                if offset < 0 or size <= 0 or size > 32 * 1024 * 1024:
                    continue
                handle.seek(base + offset)
                text = handle.read(size).decode('utf-8', 'replace')
                for key, value in ENDPOINT_RE.findall(text):
                    found[key] = value
                for vite_key, value in CLOUD_ENDPOINT_RE.findall(text):
                    found.setdefault(CLOUD_ENDPOINT_MAP[vite_key], value)
                if 'LODY_AUTH_URL' in found:
                    return {'LODY_PLATFORM': 'cloud', **found}
    except (OSError, ValueError, TypeError, KeyError, AttributeError, struct.error):
        return {}
    return {}


def select_lody_app(applications=Path('/Applications'), environment=None):
    env = os.environ if environment is None else environment
    apps = sorted(applications.glob('Lody*.app'))
    info = {app: plistlib.loads((app / 'Contents' / 'Info.plist').read_bytes()) for app in apps}
    bundle = env.get('__CFBundleIdentifier')
    if len(apps) > 1 and bundle:
        apps = [app for app in apps if info[app].get('CFBundleIdentifier') == bundle]
    if len(apps) > 1:
        try:
            ps = subprocess.run(['ps', '-axo', 'command='], capture_output=True, text=True, timeout=2)
            if ps.returncode == 0:
                running = [app for app in apps if (str(app) + '/') in ps.stdout]
                if running:
                    apps = running
        except (OSError, subprocess.SubprocessError):
            pass
    if len(apps) != 1:
        raise ValueError(f'Expected one Lody app in {applications} or lody on PATH; found {len(apps)}.')
    return apps[0], info[apps[0]]


def lody_command(applications=Path('/Applications'), environment=None):
    env = os.environ if environment is None else environment
    installed = shutil.which('lody', path=env.get('PATH'))
    if installed:
        return [installed]
    app, plist = select_lody_app(applications, env)
    executable = plist['CFBundleExecutable']
    helper_bin = app / 'Contents' / 'Frameworks' / f'{executable} Helper.app' / 'Contents' / 'MacOS' / f'{executable} Helper'
    binary = helper_bin if helper_bin.is_file() else app / 'Contents' / 'MacOS' / executable
    cli = app / 'Contents' / 'Resources' / 'app.asar.unpacked/resources/cli/index.js'
    return ['env', 'ELECTRON_RUN_AS_NODE=1', str(binary), str(cli)]


def _app_root_from_command(command):
    for part in command:
        if '.app/' not in str(part):
            continue
        for parent in Path(part).parents:
            if parent.name.endswith('.app') and (parent / 'Contents' / 'Resources' / 'app.asar').is_file():
                return parent
    return None


def lody_environment(command, environment=None):
    env = dict(os.environ if environment is None else environment)
    if (env.get('LODY_AUTH_URL') or '').strip():
        return env
    app_root = _app_root_from_command(command)
    if not app_root:
        return env
    for key, value in asar_endpoints(app_root).items():
        if not (env.get(key) or '').strip():
            env[key] = value
    return env
