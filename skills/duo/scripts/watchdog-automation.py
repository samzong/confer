#!/usr/bin/env python3

import argparse
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import time

def skill_dir():
    here = Path(__file__).resolve()
    for parent in here.parents:
        shim = parent / 'scripts' / 'lody-shim'
        lib = parent / 'scripts' / 'lody_shim_lib.py'
        if shim.is_file() and lib.is_file() and (parent / 'SKILL.md').is_file():
            return parent
    raise SystemExit('Duo skill directory not found. Keep scripts/lody-shim and scripts/lody_shim_lib.py in this skill.')


ROOT_DIR = skill_dir()
_dag_spec = importlib.util.spec_from_file_location('_duo_dag', Path(__file__).with_name('duo-dag.py'))
_dag_mod = importlib.util.module_from_spec(_dag_spec)
_dag_spec.loader.exec_module(_dag_mod)

DagError = _dag_mod.DagError
default_state_root = _dag_mod.default_state_root
require = _dag_mod.require
resolve_task_dir = _dag_mod.resolve_task_dir
DEFAULT_LAND_DB = Path.home() / '.local' / 'state' / 'land' / 'queue.sqlite3'


def canonical_repo(repo_raw):
    cleaned = repo_raw.strip().rstrip('/')
    for prefix in ('https://github.com/', 'github.com/'):
        if cleaned.startswith(prefix):
            cleaned = cleaned[len(prefix):]
    return f'github.com/{cleaned}'


def load_dag(state_root, slug):
    task_dir = resolve_task_dir(state_root, slug)
    dag_path = task_dir / 'wave-dag.json'
    require(dag_path.is_file(), f'Missing {dag_path}.')
    data = json.loads(dag_path.read_text(encoding='utf-8'))
    require(isinstance(data, dict) and isinstance(data.get('nodes'), list), f'{dag_path} requires a nodes array.')
    repo = data.get('repo')
    baseline = data.get('baseline_branch') or data.get('base_branch')
    require(isinstance(repo, str) and '/' in repo.strip(), 'wave-dag.json requires repo.')
    require(isinstance(baseline, str) and baseline.strip(), 'wave-dag.json requires baseline_branch.')
    return task_dir, data, repo.strip(), baseline.strip()


def read_land_deliveries(land_db, canon_repo):
    db_path = Path(land_db).expanduser().resolve()
    if not db_path.is_file():
        return []
    try:
        with sqlite3.connect(db_path.as_uri() + '?mode=ro', uri=True, timeout=5) as conn:
            conn.row_factory = sqlite3.Row
            rows = conn.execute(
                'SELECT id, pr, executor, state, receipt FROM deliveries WHERE repo = ? ORDER BY id DESC',
                (canon_repo,),
            ).fetchall()
            return [dict(r) for r in rows]
    except sqlite3.Error:
        return []


def read_github_prs(repo_short):
    env = dict(os.environ)
    home_bin = str(Path.home() / '.local' / 'bin')
    env['PATH'] = str(ROOT_DIR / 'scripts') + ':' + home_bin + ':/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:' + env.get('PATH', '')
    try:
        proc = subprocess.run(
            ['gh', 'pr', 'list', '-R', repo_short, '--state', 'all', '--limit', '60',
             '--json', 'number,headRefName,baseRefName,state,mergeCommit,url'],
            capture_output=True, text=True, timeout=20, env=env,
        )
        if proc.returncode == 0 and proc.stdout.strip().startswith('['):
            return json.loads(proc.stdout)
    except (OSError, subprocess.SubprocessError, ValueError):
        pass
    return []


def read_lody_children(head_session_id):
    lib_path = ROOT_DIR / 'scripts' / 'lody_shim_lib.py'
    if not head_session_id or not lib_path.is_file():
        return {}
    try:
        spec = importlib.util.spec_from_file_location('_lody_lib', lib_path)
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        cmd = mod.lody_command()
        env = {k: v for k, v in mod.lody_environment(cmd).items() if k not in mod.SESSION_ENV}
        payload = mod.lody_json(cmd, 'session', 'list', '--opened-by', head_session_id, timeout=10, environment=env)
        items = payload.get('items') or []
        return {item['id']: item for item in items if isinstance(item, dict) and isinstance(item.get('id'), str)}
    except Exception:
        return {}


def check_evidence(task_dir, nid):
    events = []
    for base in (task_dir, task_dir / 'evidence'):
        for suffix, ev in (('-blocked.json', 'blocked_file'), ('-done.json', 'done_file'), ('-result.json', 'result')):
            path = base / f'{nid}{suffix}'
            if not path.is_file():
                continue
            if ev != 'result':
                events.append({'node': nid, 'event': ev, 'path': str(path)})
                continue
            try:
                st = str((json.loads(path.read_text(encoding='utf-8')) or {}).get('status') or '')
            except (OSError, ValueError, AttributeError):
                st = ''
            if st in ('merged', 'ready-only', 'ready_handoff', 'blocked', 'failed'):
                events.append({'node': nid, 'event': f'result_{st}', 'path': str(path)})
    return events


def probe_task(state_root, slug, land_db=DEFAULT_LAND_DB, stall_seconds=1200, probe_lody=True):
    task_dir, dag, repo_raw, baseline = load_dag(state_root, slug)
    forbidden = str(dag.get('forbidden_branch') or '').strip()
    active = [n for n in dag['nodes'] if isinstance(n, dict) and n.get('status') in ('in_progress', 'running') and isinstance(n.get('id'), str)]
    if not active:
        return {'wake': False, 'slug': slug, 'active_count': 0, 'events': []}

    now = time.time()
    events = []
    canon = canonical_repo(repo_raw)
    deliveries = read_land_deliveries(land_db, canon)
    prs = read_github_prs(canon[len('github.com/'):])
    prs_by_num = {p['number']: p for p in prs if isinstance(p, dict) and isinstance(p.get('number'), int)}
    prs_by_branch = {}
    for p in prs:
        if isinstance(p, dict) and isinstance(p.get('headRefName'), str) and p['headRefName']:
            prs_by_branch.setdefault(p['headRefName'], p)

    head_sess = str(dag.get('head_session_id') or '').strip()
    children = read_lody_children(head_sess) if (probe_lody and head_sess) else {}

    for node in active:
        nid = node['id'].strip()
        sess_id = str(node.get('session_id') or '').strip()
        branch = str(node.get('branch') or '').strip()
        pr_num = node.get('pr_number') if isinstance(node.get('pr_number'), int) else None

        hits = check_evidence(task_dir, nid)
        if hits:
            events.extend(hits)
            continue

        pr = prs_by_num.get(pr_num) if pr_num else prs_by_branch.get(branch)
        if pr:
            base_ref = str(pr.get('baseRefName') or '')
            st = str(pr.get('state') or '')
            if st == 'OPEN' and base_ref and (base_ref != baseline or (forbidden and base_ref == forbidden)):
                events.append({'node': nid, 'event': 'wrong_base_branch', 'pr_number': pr.get('number'), 'actual_base': base_ref})
                continue
            if st == 'MERGED':
                oid = (pr.get('mergeCommit') or {}).get('oid') if isinstance(pr.get('mergeCommit'), dict) else None
                events.append({'node': nid, 'event': 'pr_merged', 'pr_number': pr.get('number'), 'merge_sha': oid})
                continue
            if st == 'CLOSED':
                events.append({'node': nid, 'event': 'pr_closed_unmerged', 'pr_number': pr.get('number')})
                continue

        eff_pr = pr_num or (pr.get('number') if isinstance(pr, dict) else None)
        matched_queue = False
        for d in deliveries:
            if not ((eff_pr and d.get('pr') == eff_pr) or (sess_id and d.get('executor') == sess_id)):
                continue
            dst = d.get('state')
            rcpt = json.loads(d['receipt']) if isinstance(d.get('receipt'), str) and d['receipt'].strip() else {}
            if dst in ('uncertain', 'merged') or (dst == 'withdrawn' and rcpt.get('outcome') == 'ready-only'):
                ev = 'ready_only_handoff' if dst == 'withdrawn' else f'land_{dst}'
                events.append({'node': nid, 'event': ev, 'delivery_id': d.get('id'), 'pr_number': d.get('pr')})
                matched_queue = True
                break
        if matched_queue:
            continue

        ts = node.get('updated_at') or node.get('watchdog_checkpoint_ts') or node.get('started_at_ts')
        age = (now - float(ts)) if isinstance(ts, (int, float)) else 0.0
        child = children.get(sess_id)
        if child and age >= 60.0:
            exec_st = str(child.get('executionState') or child.get('status') or '')
            live = child.get('live') if isinstance(child.get('live'), dict) else {}
            if exec_st == 'idle' and not live.get('working') and not eff_pr:
                events.append({'node': nid, 'event': 'lody_child_idle_before_pr', 'session_id': sess_id})
                continue
        if stall_seconds > 0 and age >= float(stall_seconds):
            events.append({'node': nid, 'event': 'stall_timeout', 'age_seconds': int(age)})

    if not events:
        return {'wake': False, 'slug': slug, 'active_count': len(active), 'events': []}
    brief = ', '.join(f'{e["node"]}:{e["event"]}' for e in events[:8])
    msg = (
        f'Wave-DAG watchdog ({slug}): {brief}. '
        'Verify merged PRs on origin/<baseline_branch>, prune gmc worktrees, update wave-dag.json via duo-dag.py apply, and unlock ready nodes; '
        'for idle/stalled sessions inspect tail output first—if blocked by cybersecurity/Daybreak vendor refusal, '
        'do not resend, quiesce and withdraw/recover any land-queue delivery, then failover to BuildX/ReviewX.'
    )
    return {'wake': True, 'slug': slug, 'active_count': len(active), 'events': events, 'resumeText': msg}


def build_registration(state_root, slug, land_db=DEFAULT_LAND_DB, interval_ms=45000, expires_ms=7200000, stall_seconds=1200):
    require(interval_ms >= 10000 and expires_ms > 0 and stall_seconds >= 60, 'Invalid watchdog timing parameters.')
    load_dag(state_root, slug)
    registered_at = int(time.time() * 1000)
    spec = json.dumps({
        'command': sys.executable,
        'args': [
            str(Path(__file__).resolve()), '--state-root', str(Path(state_root).expanduser().resolve()),
            '--land-db', str(Path(land_db).expanduser().resolve()), 'probe', slug.strip(),
            '--stall-seconds', str(stall_seconds),
        ],
    })
    program = (
        'async ({ ctx }) => { try { '
        f'const r = await ctx.exec({spec}); '
        'if (!r || r.exitCode !== 0 || !r.stdout) return false; '
        'const d = JSON.parse(r.stdout); '
        'return (d && d.wake === true && d.resumeText) ? { resumeText: d.resumeText, payload: d } : false; '
        '} catch (_err) { return false; } }'
    )
    return {'command': {'type': 'register', 'reason': f'Watch Wave-DAG {slug.strip()}', 'intervalMs': interval_ms, 'expiresAt': registered_at + expires_ms, 'program': program}}


def main(argv=None):
    parser = argparse.ArgumentParser(description='Generate or run the single master Lody watchdog condition for a Duo Wave-DAG.')
    parser.add_argument('--state-root', type=Path, default=default_state_root())
    parser.add_argument('--land-db', type=Path, default=DEFAULT_LAND_DB)
    sub = parser.add_subparsers(dest='command', required=True)
    reg = sub.add_parser('register')
    reg.add_argument('slug')
    reg.add_argument('--interval-ms', type=int, default=45000)
    reg.add_argument('--expires-ms', type=int, default=7200000)
    reg.add_argument('--stall-seconds', type=int, default=1200)
    prb = sub.add_parser('probe')
    prb.add_argument('slug')
    prb.add_argument('--stall-seconds', type=int, default=1200)
    prb.add_argument('--no-lody-cli', action='store_true')
    args = parser.parse_args(argv)
    try:
        if args.command == 'register':
            print(json.dumps(build_registration(args.state_root, args.slug, args.land_db, args.interval_ms, args.expires_ms, args.stall_seconds), ensure_ascii=False))
            return 0
        print(json.dumps(probe_task(args.state_root, args.slug, args.land_db, args.stall_seconds, not args.no_lody_cli), ensure_ascii=False))
        return 0
    except (DagError, OSError, ValueError) as exc:
        if args.command == 'probe':
            print(json.dumps({'wake': False, 'error': str(exc)}, ensure_ascii=False))
            return 0
        print(json.dumps({'ok': False, 'error': str(exc)}, ensure_ascii=False), file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
