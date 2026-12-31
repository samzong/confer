#!/usr/bin/env python3

import argparse
import contextlib
import copy
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import time

SCHEMA_VERSION = 1
SLUG_RE = re.compile(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$')
VALID_STATUSES = ('pending', 'in_progress', 'ready_handoff', 'merged')
CHECKPOINT_STATUSES = ('pending', 'in_progress', 'auditing', 'fixes_in_progress', 'completed')

_CONTRACT_SPEC = importlib.util.spec_from_file_location(
    '_duo_node_contract',
    Path(__file__).with_name('duo_node_contract.py'),
)
_CONTRACT = importlib.util.module_from_spec(_CONTRACT_SPEC)
_CONTRACT_SPEC.loader.exec_module(_CONTRACT)

VALID_REVIEW_TIERS = _CONTRACT.VALID_REVIEW_TIERS
VALID_HIGH_RISK_SURFACES = _CONTRACT.VALID_HIGH_RISK_SURFACES
ALLOWED_META_FIELDS = _CONTRACT.ALLOWED_META_FIELDS
ALLOWED_NODE_FIELDS = _CONTRACT.ALLOWED_NODE_FIELDS


class DagError(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise DagError(message)


def default_state_root():
    raw = os.environ.get('XDG_STATE_HOME', '').strip()
    base = Path(raw).expanduser() if raw else (Path.home() / '.local' / 'state')
    return (base / 'duo').resolve()


def resolve_task_dir(state_root, slug):
    clean = (slug or '').strip()
    require(bool(SLUG_RE.match(clean)), f'Invalid task slug: {slug!r}.')
    root = Path(state_root).expanduser().resolve()
    target = (root / clean).resolve()
    require(target.parent == root, f'Task slug escapes state root: {slug!r}.')
    return target


@contextlib.contextmanager
def lock_task(task_dir):
    task_dir.mkdir(parents=True, exist_ok=True)
    fd = os.open(str(task_dir / 'wave-dag.lock'), os.O_CREAT | os.O_RDWR, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        fcntl.flock(fd, fcntl.LOCK_UN)
        os.close(fd)


def atomic_write_json(path, payload):
    encoded = (json.dumps(payload, indent=2, ensure_ascii=False) + '\n').encode('utf-8')
    temp_path = None
    try:
        with tempfile.NamedTemporaryFile(mode='wb', dir=str(path.parent), prefix='.wave-dag.', suffix='.tmp', delete=False) as handle:
            temp_path = Path(handle.name)
            handle.write(encoded)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(str(temp_path), 0o644)
        os.replace(str(temp_path), str(path))
        dir_fd = os.open(str(path.parent), os.O_RDONLY)
        try:
            os.fsync(dir_fd)
        finally:
            os.close(dir_fd)
    except Exception:
        if temp_path is not None:
            temp_path.unlink(missing_ok=True)
        raise


def _path_prefix(pattern):
    cleaned = pattern.strip().lstrip('./').strip('/')
    parts = []
    for seg in cleaned.split('/'):
        if not seg or seg == '.':
            continue
        if any(ch in seg for ch in '*?['):
            break
        parts.append(seg)
    return '/'.join(parts)


def patterns_overlap(left, right):
    if left.strip() == right.strip():
        return True
    pa = _path_prefix(left)
    pb = _path_prefix(right)
    if not pa or not pb or pa == pb:
        return True
    return pa.startswith(pb + '/') or pb.startswith(pa + '/')


def _find_cycles_and_ancestors(dep_map):
    state, stack, cycles, ancestors = {}, [], [], {}

    def dfs(nid):
        state[nid] = 1
        stack.append(nid)
        for dep in dep_map.get(nid, ()):
            if dep not in dep_map:
                continue
            if state.get(dep, 0) == 1:
                cycles.append(' -> '.join(stack[stack.index(dep):] + [dep]))
            elif state.get(dep, 0) == 0:
                dfs(dep)
        stack.pop()
        state[nid] = 2

    for node_id in dep_map:
        if state.get(node_id, 0) == 0:
            dfs(node_id)

    if not cycles:
        def collect(nid):
            if nid not in ancestors:
                acc = set()
                for dep in dep_map.get(nid, ()):
                    if dep in dep_map:
                        acc.add(dep)
                        acc |= collect(dep)
                ancestors[nid] = acc
            return ancestors[nid]

        for node_id in dep_map:
            collect(node_id)
    return cycles, ancestors


def _check_str_list(val, label, errors):
    if not isinstance(val, list) or any(not isinstance(x, str) or not x.strip() for x in val):
        errors.append(f'{label} must be a list of non-empty strings.')
        return []
    return [x.strip() for x in val]


def analyze_dag(data, slug, task_dir=None):
    errors = []
    warnings = []
    if not isinstance(data, dict):
        return {'ok': False, 'slug': slug, 'errors': ['Top-level wave-dag.json must be a JSON object.']}

    legacy = 'schema_version' not in data
    version = data.get('schema_version')
    if not legacy and version != SCHEMA_VERSION:
        errors.append(f'Unsupported schema_version: {version!r} (expected {SCHEMA_VERSION}).')
    revision = data.get('revision', 0 if legacy else None)
    if not legacy and (not isinstance(revision, int) or isinstance(revision, bool) or revision < 1):
        errors.append('Top-level revision must be a positive integer.')
    if task_dir is not None and (task_dir / 'state.json').is_file():
        warnings.append('Legacy state.json exists alongside wave-dag.json; board reads wave-dag.json only.')

    repo = data.get('repo')
    if not isinstance(repo, str) or '/' not in repo.strip():
        errors.append('Top-level repo must be a non-empty "<owner>/<repo>" string.')
    baseline = data.get('baseline_branch')
    if not isinstance(baseline, str) or not baseline.strip():
        if isinstance(data.get('base_branch'), str) and data['base_branch'].strip():
            warnings.append('Top-level uses legacy base_branch instead of baseline_branch.')
            baseline = data['base_branch'].strip()
        else:
            errors.append('Top-level baseline_branch must be a non-empty branch name.')

    raw_nodes = data.get('nodes')
    if not isinstance(raw_nodes, list):
        errors.append('Top-level nodes must be a JSON array.')
        return {'ok': False, 'slug': slug, 'legacy_schema': legacy, 'errors': errors, 'warnings': warnings}

    counts = {k: 0 for k in VALID_STATUSES}
    by_id = {}
    dep_map = {}
    assigned_slots = []
    unassigned_active = []
    missing_gates = []
    missing_tiers = []

    for idx, node in enumerate(raw_nodes):
        if not isinstance(node, dict) or not isinstance(node.get('id'), str) or not node['id'].strip():
            errors.append(f'nodes[{idx}] must be an object with a non-empty string id.')
            continue
        nid = node['id'].strip()
        if nid in by_id:
            errors.append(f'Duplicate node id: {nid!r}.')
            continue
        by_id[nid] = node
        st = node.get('status')
        if st not in VALID_STATUSES:
            errors.append(f'node {nid!r}.status must be one of {list(VALID_STATUSES)}, got {st!r}.')
        else:
            counts[st] += 1
        deps = _check_str_list(node.get('depends_on', []), f'node {nid!r}.depends_on', errors)
        if nid in deps:
            errors.append(f'node {nid!r} cannot depend on itself.')
        dep_map[nid] = deps
        _check_str_list(node.get('owned_paths', []), f'node {nid!r}.owned_paths', errors)
        _CONTRACT.validate_node_contract(node, nid, legacy, _check_str_list, errors, missing_gates, missing_tiers)
        if node.get('reviewer_session_ids') is not None:
            _check_str_list(node['reviewer_session_ids'], f'node {nid!r}.reviewer_session_ids', errors)

        pr_num = node.get('pr_number')
        if pr_num is not None and (not isinstance(pr_num, int) or isinstance(pr_num, bool) or pr_num <= 0):
            errors.append(f'node {nid!r}.pr_number must be a positive integer or null.')
        if st == 'merged' and (not pr_num or not isinstance(node.get('merge_sha'), str) or not node['merge_sha'].strip()):
            errors.append(f'node {nid!r} is merged but missing pr_number or merge_sha.')
        elif st == 'ready_handoff' and (not pr_num or not isinstance(node.get('head_sha'), str) or not node['head_sha'].strip()):
            errors.append(f'node {nid!r} is ready_handoff but missing pr_number or head_sha.')
        elif st == 'in_progress':
            slot = node.get('assigned_slot')
            if isinstance(slot, str) and slot.strip():
                assigned_slots.append({'node_id': nid, 'slot': slot.strip()})
            else:
                unassigned_active.append(nid)

    for nid, deps in dep_map.items():
        for dep in deps:
            if dep not in by_id:
                errors.append(f'node {nid!r} depends on unknown node {dep!r}.')

    if missing_gates:
        warnings.append(f'Nodes without required_gates: {missing_gates}.')
    if missing_tiers:
        warnings.append(f'Nodes without review_tier: {missing_tiers}.')

    cycles, ancestors = _find_cycles_and_ancestors(dep_map)
    for cyc in cycles:
        errors.append(f'Dependency cycle detected: {cyc}.')

    policy = data.get('milestone_audit_policy')
    if policy is not None:
        cps = policy.get('checkpoints') if isinstance(policy, dict) else None
        if not isinstance(cps, list):
            errors.append('milestone_audit_policy must be an object with a checkpoints array.')
        else:
            for idx, cp in enumerate(cps):
                if not isinstance(cp, dict) or not isinstance(cp.get('id'), str) or not cp['id'].strip():
                    errors.append(f'checkpoints[{idx}] requires a non-empty string id.')
                elif cp.get('status', 'pending') not in CHECKPOINT_STATUSES:
                    errors.append(f'checkpoint {cp["id"]!r} has invalid status {cp.get("status")!r}.')

    overlaps = []
    ready = []
    if not cycles:
        ids = list(by_id)
        for i, aid in enumerate(ids):
            if by_id[aid].get('status') == 'merged':
                continue
            apaths = [p for p in (by_id[aid].get('owned_paths') or []) if isinstance(p, str)]
            for bid in ids[i + 1:]:
                if by_id[bid].get('status') == 'merged' or aid in ancestors[bid] or bid in ancestors[aid]:
                    continue
                bpaths = [p for p in (by_id[bid].get('owned_paths') or []) if isinstance(p, str)]
                hits = sorted({pa if pa == pb else f'{pa} <-> {pb}' for pa in apaths for pb in bpaths if patterns_overlap(pa, pb)})
                if hits:
                    overlaps.append({'nodes': [aid, bid], 'overlaps': hits})
        for nid, node in by_id.items():
            if node.get('status') == 'pending' and all(by_id.get(d, {}).get('status') == 'merged' for d in dep_map[nid]):
                ready.append({'id': nid, 'depends_on': dep_map[nid], 'upstream_merge_shas': {d: by_id[d].get('merge_sha') for d in dep_map[nid]}})

    return {
        'ok': not errors, 'slug': slug, 'repo': repo, 'baseline_branch': baseline,
        'schema_version': version, 'legacy_schema': legacy, 'revision': revision,
        'counts': {'total': len(raw_nodes), **counts},
        'active_slots': {'assigned': assigned_slots, 'unassigned_in_progress': unassigned_active},
        'dag_ready_candidates': ready, 'path_overlaps': overlaps,
        'warnings': warnings, 'errors': errors,
    }


def _normalize_node(raw, now, *, require_gate_contract=False):
    return _CONTRACT.normalize_node(raw, now, require, require_gate_contract=require_gate_contract)


def _apply_op(dag, op_obj, now):
    require(isinstance(op_obj, dict), 'Operation must be a JSON object.')
    op = op_obj.get('op')
    require(op in ('set_meta', 'update_node', 'add_node', 'add_seam_fix'), f'Unsupported op: {op!r}.')

    if op == 'set_meta':
        fields = op_obj.get('fields')
        require(isinstance(fields, dict) and fields, 'set_meta requires non-empty fields.')
        unknown = sorted(set(fields) - ALLOWED_META_FIELDS)
        require(not unknown, f'Unsupported meta fields: {unknown}.')
        dag.update(copy.deepcopy(fields))
        return

    nodes = dag['nodes']
    by_id = {n['id']: n for n in nodes}

    if op == 'update_node':
        nid = (op_obj.get('id') or '').strip() if isinstance(op_obj.get('id'), str) else ''
        require(nid in by_id, f'Node not found: {nid!r}.')
        changes = op_obj.get('set')
        require(isinstance(changes, dict) and changes, 'update_node requires non-empty set object.')
        unknown = sorted(set(changes) - ALLOWED_NODE_FIELDS)
        require(not unknown, f'Unsupported node fields: {unknown}.')
        target = by_id[nid]
        if 'failover_from_session_id' in changes:
            old_sess = str(changes['failover_from_session_id'] or '').strip()
            new_sess = str(changes.get('session_id') or '').strip()
            require(old_sess and target.get('session_id') == old_sess,
                    f'Node {nid!r} session_id {target.get("session_id")!r} does not match failover_from_session_id {old_sess!r}.')
            require(new_sess and new_sess != old_sess, 'Failover requires a distinct non-empty session_id.')
            target.setdefault('failover_history', []).append({
                'from_session_id': old_sess, 'to_session_id': new_sess,
                'reason': str(changes.get('failover_reason') or 'vendor_policy_failover'), 'at': now,
            })
        for key, val in changes.items():
            if key in ('failover_from_session_id', 'failover_reason'):
                continue
            if key == 'append_reviewer_session_id':
                require(isinstance(val, str) and val.strip(), 'append_reviewer_session_id requires non-empty string.')
                revs = list(target.get('reviewer_session_ids') or [])
                if val.strip() not in revs:
                    revs.append(val.strip())
                target['reviewer_session_ids'] = revs
            else:
                _CONTRACT.apply_node_field(target, key, val, require)
        _CONTRACT.validate_updated_node(target, changes, nid, require)
        target['updated_at'] = now
        return

    raw_node = copy.deepcopy(op_obj.get('node'))
    require(isinstance(raw_node, dict), f'{op} requires a node object.')
    if op == 'add_seam_fix':
        raw_node['is_fix'] = True
    node = _normalize_node(raw_node, now, require_gate_contract=True)
    require(node['id'] not in by_id, f'Duplicate node id: {node["id"]!r}.')
    blocks = op_obj.get('block_dependents', [])
    require(isinstance(blocks, list) and all(isinstance(x, str) and x.strip() for x in blocks), 'Invalid block_dependents.')
    clean_blocks = list(dict.fromkeys(x.strip() for x in blocks))
    for bid in clean_blocks:
        require(bid != node['id'] and bid in by_id, f'Unknown or self dependent in block_dependents: {bid!r}.')
        require(by_id[bid].get('status') == 'pending',
                f'Cannot retroactively gate non-pending dependent {bid!r} (status={by_id[bid].get("status")!r}).')
    nodes.append(node)
    for bid in clean_blocks:
        if node['id'] not in by_id[bid]['depends_on']:
            by_id[bid]['depends_on'].append(node['id'])
            by_id[bid]['updated_at'] = now


def run_apply(state_root, slug, expect_rev, payload):
    require(isinstance(expect_rev, int) and expect_rev >= 0 and isinstance(payload, dict), 'Invalid apply arguments.')
    task_dir = resolve_task_dir(state_root, slug)
    dag_path = task_dir / 'wave-dag.json'
    now = round(time.time(), 3)
    with lock_task(task_dir):
        if expect_rev == 0:
            require(not dag_path.exists(), f'{dag_path} already exists.')
            require(not (task_dir / 'state.json').exists(), f'Refusing to initialize alongside legacy state.json in {task_dir}.')
            src = payload['dag'] if payload.get('op') == 'init' and isinstance(payload.get('dag'), dict) else payload
            candidate = copy.deepcopy(src)
            candidate.pop('op', None)
            require(isinstance(candidate.get('nodes'), list), 'Initialization requires a nodes array.')
            candidate.update({'schema_version': SCHEMA_VERSION, 'revision': 1, 'slug': slug.strip(), 'updated_at': now})
            candidate.setdefault('head_session_id', None)
            candidate.setdefault('workspace_id', None)
            candidate['nodes'] = [_normalize_node(n, now, require_gate_contract=True) for n in candidate['nodes']]
        else:
            require(dag_path.is_file(), f'Missing {dag_path}.')
            current = json.loads(dag_path.read_text(encoding='utf-8'))
            require(isinstance(current, dict) and current.get('schema_version') == SCHEMA_VERSION,
                    f'Refusing to mutate legacy or unsupported schema_version={current.get("schema_version")!r}.')
            require(current.get('revision') == expect_rev,
                    f'Revision mismatch for {slug!r}: expected {expect_rev}, found {current.get("revision")!r}.')
            ops = payload.get('ops') if 'ops' in payload else ([payload] if 'op' in payload else None)
            require(isinstance(ops, list) and ops, 'Mutation requires non-empty ops list or single op.')
            candidate = copy.deepcopy(current)
            for item in ops:
                _apply_op(candidate, item, now)
            candidate['revision'] = expect_rev + 1
            candidate['updated_at'] = now
        report = analyze_dag(candidate, slug.strip(), task_dir=task_dir)
        require(report['ok'], 'Validation failed: ' + '; '.join(report['errors']))
        atomic_write_json(dag_path, candidate)
        return report


def main(argv=None):
    parser = argparse.ArgumentParser(description='Validate and atomically update Duo wave-dag.json state.')
    parser.add_argument('--state-root', type=Path, default=default_state_root())
    sub = parser.add_subparsers(dest='command', required=True)
    sub.add_parser('check').add_argument('slug')
    app = sub.add_parser('apply')
    app.add_argument('slug')
    app.add_argument('--expect-revision', type=int, required=True)
    app.add_argument('--file', default='-')
    args = parser.parse_args(argv)
    try:
        if args.command == 'check':
            task_dir = resolve_task_dir(args.state_root, args.slug)
            dag_path = task_dir / 'wave-dag.json'
            require(dag_path.is_file(), f'Missing {dag_path}.')
            report = analyze_dag(json.loads(dag_path.read_text(encoding='utf-8')), args.slug.strip(), task_dir=task_dir)
            print(json.dumps(report, indent=2, ensure_ascii=False))
            return 0 if report['ok'] else 1
        raw = sys.stdin.read() if args.file == '-' else Path(args.file).read_text(encoding='utf-8')
        report = run_apply(args.state_root, args.slug, args.expect_revision, json.loads(raw))
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return 0
    except (DagError, OSError, ValueError) as exc:
        print(json.dumps({'ok': False, 'error': str(exc)}, ensure_ascii=False), file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
