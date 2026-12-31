import importlib.util
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile
import time

SESSION_ENV = (
    'LODY_SESSION_ID',
    'LODY_AGENT_SESSION_ID',
    'LODY_WORKSPACE_SESSION_ID',
    'LODY_PARENT_SESSION_ID',
    'LODY_OPENED_BY_SESSION_ID',
    'LODY_AGENT_ROLE_ID',
)
CACHE_TTL_SECONDS = 3600

_app_env_spec = importlib.util.spec_from_file_location('_lody_app_env', Path(__file__).with_name('lody_app_env.py'))
_app_env_mod = importlib.util.module_from_spec(_app_env_spec)
_app_env_spec.loader.exec_module(_app_env_mod)
ENDPOINT_RE = _app_env_mod.ENDPOINT_RE
CLOUD_ENDPOINT_MAP = _app_env_mod.CLOUD_ENDPOINT_MAP
CLOUD_ENDPOINT_RE = _app_env_mod.CLOUD_ENDPOINT_RE
asar_endpoints = _app_env_mod.asar_endpoints
select_lody_app = _app_env_mod.select_lody_app
lody_command = _app_env_mod.lody_command
lody_environment = _app_env_mod.lody_environment

_probe_spec = importlib.util.spec_from_file_location('_lody_local_probe', Path(__file__).with_name('lody_local_probe.py'))
_probe_mod = importlib.util.module_from_spec(_probe_spec)
_probe_spec.loader.exec_module(_probe_mod)
read_local_machine_id = _probe_mod.read_local_machine_id
probe_local_workspace = _probe_mod.probe_local_workspace


def classify_role(name):
    if not isinstance(name, str) or not name.strip():
        raise ValueError('Cannot verify Agent Role name from the Lody role catalog.')
    key = name.strip().casefold()
    if key in {'head', 'fast', 'reviewer'}:
        return key
    return 'standard'


def role_cache_path(environment=None):
    env = os.environ if environment is None else environment
    home = Path(env.get('HOME') or Path.home())
    base = Path(env.get('XDG_STATE_HOME') or (home / '.local' / 'state'))
    return base / 'lody-shim' / 'roles.json'


def _fresh_timestamp(raw_ts, now=None):
    try:
        ts = float(raw_ts)
    except (ValueError, TypeError):
        return None
    if not math.isfinite(ts):
        return None
    current = time.time() if now is None else now
    age = current - ts
    if age < -5.0 or age > CACHE_TTL_SECONDS:
        return None
    return ts


def _clean_roles(mapping):
    if not isinstance(mapping, dict):
        return {}
    return {
        key.strip(): value.strip()
        for key, value in mapping.items()
        if isinstance(key, str) and isinstance(value, str) and key.strip() and value.strip()
    }


def _read_cache_buckets(environment=None):
    path = role_cache_path(environment)
    try:
        data = json.loads(path.read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    now = time.time()
    buckets = {}
    raw_ws = data.get('workspaces')
    if isinstance(raw_ws, dict):
        for ws_id, entry in raw_ws.items():
            if not isinstance(ws_id, str) or not ws_id.strip() or not isinstance(entry, dict):
                continue
            ts = _fresh_timestamp(entry.get('updatedAt'), now)
            if ts is not None and isinstance(entry.get('roles'), dict):
                buckets[ws_id.strip()] = {'roles': _clean_roles(entry['roles']), 'updatedAt': ts}
        return buckets
    if isinstance(data.get('roles'), dict):
        ts = _fresh_timestamp(data.get('updatedAt'), now)
        if ts is not None:
            buckets['_default'] = {'roles': _clean_roles(data['roles']), 'updatedAt': ts}
    return buckets


def read_role_cache(environment=None, workspace=None):
    buckets = _read_cache_buckets(environment)
    if not buckets:
        return {}, 0.0
    ws = workspace.strip() if isinstance(workspace, str) and workspace.strip() else ''
    if ws:
        if ws in buckets:
            return dict(buckets[ws]['roles']), buckets[ws]['updatedAt']
        if '_default' in buckets and len(buckets) == 1:
            return dict(buckets['_default']['roles']), buckets['_default']['updatedAt']
        return {}, 0.0
    merged = {}
    for entry in buckets.values():
        merged |= entry['roles']
    return merged, min(entry['updatedAt'] for entry in buckets.values())


def write_role_cache(roles, environment=None, workspace=None):
    cleaned = _clean_roles(roles)
    path = role_cache_path(environment)
    buckets = _read_cache_buckets(environment)
    ws_key = workspace.strip() if isinstance(workspace, str) and workspace.strip() else '_default'
    if ws_key != '_default':
        buckets.pop('_default', None)
    buckets[ws_key] = {'roles': cleaned, 'updatedAt': time.time()}
    payload = {'workspaces': buckets}
    temp = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=path.parent, delete=False) as handle:
            temp = Path(handle.name)
            json.dump(payload, handle, indent=2, sort_keys=True)
            handle.write('\n')
        temp.chmod(0o600)
        temp.replace(path)
    except OSError:
        if temp is not None:
            temp.unlink(missing_ok=True)


def role_ids(arguments):
    if not isinstance(arguments, dict):
        return []
    nested = [arguments.get('defaults')]
    if isinstance(arguments.get('items'), list):
        nested += arguments['items']
    return [arguments.get('agentRoleId'), *(value.get('agentRoleId') for value in nested if isinstance(value, dict))]


def _parse_json_output(stdout):
    try:
        value = json.loads(stdout)
        if isinstance(value, dict):
            return value
    except ValueError:
        pass
    objects = []
    for line in stdout.splitlines():
        try:
            item = json.loads(line)
        except ValueError:
            continue
        if isinstance(item, dict):
            objects.append(item)
    if len(objects) == 1:
        return objects[0]
    first = stdout.find('{')
    last = stdout.rfind('}')
    if first != -1 and last > first:
        try:
            value = json.loads(stdout[first:last + 1])
            if isinstance(value, dict):
                return value
        except ValueError:
            pass
    return None


def lody_json(command, *args, stdin=None, environment=None, timeout=None):
    result = subprocess.run([*command, *args, '--json'], input=stdin or '', capture_output=True, text=True, env=environment, timeout=timeout)
    value = _parse_json_output(result.stdout)
    if result.returncode != 0 or not isinstance(value, dict) or value.get('ok') is False:
        detail = value.get('error') if isinstance(value, dict) else result.stderr.strip() or result.stdout.strip()
        raise ValueError(f'lody {args[0]} {args[1]} failed with exit {result.returncode}: {detail}')
    return value


def resolve_role_names(role_id_set, environment=None, command=None):
    env = os.environ if environment is None else environment
    ws_hint = (env.get('LODY_MCP_WORKSPACE_ID') or env.get('LODY_WORKSPACE_ID') or '').strip()
    roles, _ = read_role_cache(env, workspace=ws_hint)
    needed = {rid.strip() for rid in role_id_set if isinstance(rid, str) and rid.strip()}
    if not needed or not (needed - set(roles)):
        return roles
    if env.get('LODY_SHIM_OFFLINE') != '1':
        try:
            cmd = command or lody_command(environment=env)
            run_env = lody_environment(cmd, env)
            detached = {key: value for key, value in run_env.items() if key not in SESSION_ENV}
            try:
                catalog = lody_json(cmd, 'agent-role', 'list', '--all-pages', *(['--workspace', ws_hint] if ws_hint else []), environment=detached, timeout=25)
            except ValueError:
                current = (env.get('LODY_SESSION_ID') or '').strip()
                if not current or ws_hint:
                    raise
                shown = lody_json(cmd, 'session', 'show', current, environment=run_env, timeout=25)
                ws_hint = shown['workspace']['id']
                catalog = lody_json(cmd, 'agent-role', 'list', '--all-pages', '--workspace', ws_hint, environment=detached, timeout=25)
            raw_roles = catalog.get('items') or catalog.get('roles') or []
            fetched = {
                item['id'].strip(): item['name'].strip()
                for item in raw_roles
                if isinstance(item, dict) and isinstance(item.get('id'), str) and isinstance(item.get('name'), str) and item['id'].strip() and item['name'].strip()
            }
            cat_ws = catalog.get('workspaceId') if isinstance(catalog.get('workspaceId'), str) else ''
            resolved_ws = (cat_ws or ws_hint or '_default').strip()
            write_role_cache(fetched, env, workspace=resolved_ws)
            cached, _ = read_role_cache(env, workspace=ws_hint)
            return cached if cached or not fetched else fetched
        except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
            pass
    return roles


def _candidates_text(items, sort_items=False):
    entries = [f'{item["name"]} ({item["id"]})' for item in items if isinstance(item, dict) and item.get('id') and item.get('name')]
    if sort_items:
        entries.sort()
    return ', '.join(entries) or 'none'


def _match_item(items, selector, label, plural, keys=('name',), hint='', sort_items=False):
    needle = str(selector).strip()
    matches = [item for item in items if item.get('id') == needle]
    if not matches:
        for exact in (True, False):
            matches = [
                item for item in items
                if any(isinstance(item.get(k), str) and (item[k] == needle if exact else item[k].casefold() == needle.casefold()) for k in keys)
            ]
            if matches:
                break
    if len(matches) == 1:
        return matches[0]
    reason = 'ambiguous' if matches else 'not found'
    raise ValueError(f'{label} {reason}: {needle}.{hint} Available {plural}: {_candidates_text(items, sort_items)}.')


def resolve_workspace(command, selector, environment):
    catalog = lody_json(command, 'workspace', 'list', environment=environment)
    workspaces = catalog.get('workspaces') or catalog.get('items') or []
    if selector is None or not str(selector).strip():
        if len(workspaces) == 1:
            return workspaces[0]['id']
        raise ValueError(f'Pass --workspace <id|slug|name>. Available workspaces: {_candidates_text(workspaces)}.')
    return _match_item(workspaces, selector, 'Workspace', 'workspaces', ('slug', 'name'))['id']


def resolve_role(command, workspace, selector, environment, cache_env):
    catalog = lody_json(command, 'agent-role', 'list', '--workspace', workspace, '--all-pages', environment=environment)
    roles = [role for role in (catalog.get('items') or catalog.get('roles') or []) if isinstance(role, dict)]
    write_role_cache({role['id']: role['name'] for role in roles if role.get('id') and role.get('name')}, cache_env, workspace=workspace)
    if selector is None:
        raise ValueError(f'Pass --role <name|id> or --no-role outside a Lody session. Available roles: {_candidates_text(roles, True)}.')
    matched = _match_item(roles, selector, 'Agent Role', 'roles', ('name',), sort_items=True)
    availability = matched.get('availability')
    if isinstance(availability, dict) and availability.get('state') and availability['state'] != 'available':
        state = availability['state']
        reason = availability.get('reason')
        if state == 'unknown' and reason == 'presence_unavailable':
            local_machine = read_local_machine_id(cache_env)
            raw_role_machine = matched.get('machineId')
            pinned_machine = raw_role_machine.strip() if matched.get('machineCount') == 1 and isinstance(raw_role_machine, str) and raw_role_machine.strip() else None
            if not local_machine or not pinned_machine or pinned_machine == local_machine:
                expected_machine = local_machine or pinned_machine
                ok, probe_reason = probe_local_workspace(workspace, expected_machine, cache_env)
                if not ok:
                    raise ValueError(f'Agent Role {matched["name"]} ({matched["id"]}) is not available: {probe_reason}.')
            return matched
        detail = f'{state} ({reason})' if isinstance(reason, str) and reason.strip() else state
        raise ValueError(f'Agent Role {matched["name"]} ({matched["id"]}) is not available: {detail}.')
    return matched


def resolve_machine(command, workspace, selector, environment):
    machines = lody_json(command, 'machine', 'list', '--workspace', workspace, '--all-pages', environment=dict(environment))['items']
    return _match_item(machines, selector, 'Machine', 'machines', ('name',), ' Pass a machine id.')['id']


def resolve_single_machine(command, workspace, environment):
    machines = lody_json(command, 'machine', 'list', '--workspace', workspace, '--all-pages', environment=dict(environment))['items']
    if len(machines) == 1:
        return machines[0]['id']
    raise ValueError(f'Pass --machine <id|name>. Available machines: {_candidates_text(machines)}.')


def _git_output(directory, *args):
    try:
        result = subprocess.run(['git', '-C', str(directory), *args], capture_output=True, text=True, timeout=3)
    except (OSError, subprocess.SubprocessError):
        return None
    if result.returncode != 0:
        return None
    output = result.stdout.strip()
    return output or None


def _verified_git_roots(directory):
    raw = _git_output(directory, 'rev-parse', '--path-format=absolute', '--show-toplevel', '--git-dir', '--git-common-dir')
    lines = raw.splitlines() if raw else []
    if len(lines) != 3:
        return None, None
    top_path, git_dir, common_dir = (Path(line).resolve() for line in lines)
    dot_git = (top_path / '.git').resolve()
    if git_dir == common_dir == dot_git:
        return top_path, top_path
    if common_dir.name == '.git' and git_dir.parent == (common_dir / 'worktrees').resolve():
        try:
            backlink = (git_dir / 'gitdir').read_text(encoding='utf-8').strip()
        except OSError:
            return None, None
        if backlink and (git_dir / Path(backlink)).resolve() == dot_git:
            return top_path, common_dir.parent.resolve()
    return None, None


def resolve_local_directory_project(command, workspace, directory, environment, auto_add=False):
    resolved_dir = Path(directory).resolve()
    candidates = [resolved_dir]
    toplevel, main_root = _verified_git_roots(resolved_dir)
    if toplevel and toplevel not in candidates:
        candidates.append(toplevel)
    if main_root and main_root not in candidates:
        candidates.append(main_root)
    listed = lody_json(command, 'project', 'list', environment=environment)
    workspaces = (listed.get('result') or {}).get('workspaces') or []
    projects = next((ws.get('projects') or [] for ws in workspaces if ws.get('workspaceId') == workspace), [])
    by_root = {}
    for item in projects:
        root_raw = item.get('rootPath')
        project_id = item.get('localProjectId')
        if isinstance(root_raw, str) and isinstance(project_id, str) and project_id:
            by_root[Path(root_raw).resolve()] = project_id
    for candidate in candidates:
        if candidate in by_root:
            return by_root[candidate]
    repo_root = main_root or toplevel
    if auto_add and repo_root is not None:
        added = lody_json(command, 'project', 'add', str(repo_root), '--workspace', workspace, environment=environment)
        return (added.get('result') or {}).get('localProjectId') or str(repo_root)
    raise ValueError(f'Directory {resolved_dir} is not a registered Lody local project; pass --project <id|name|path> or --repo <owner/repo>.')
