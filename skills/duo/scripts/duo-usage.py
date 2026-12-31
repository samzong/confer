#!/usr/bin/env python3

import argparse
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

SLUG_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")

LODY_SOURCE_MAP = {
    "antigravity": "antigravity-cli",
    "antigravity-cli": "antigravity-cli",
    "agy": "antigravity-cli",
    "claude": "claude-code",
    "claude-code": "claude-code",
    "codex": "codex",
    "grok": "grok",
    "cursor": "cursor",
    "cursor-agent": "cursor",
    "opencode": "opencode",
    "devin": "devin",
    "kimi": "kimi-code",
    "kimi-code": "kimi-code",
    "copilot": "copilot-cli",
    "copilot-cli": "copilot-cli",
}

TERMINAL_STATUSES = {"merged", "completed"}


def state_root() -> Path:
    base = os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state")
    return Path(base) / "duo"


def parse_ts_ms(val) -> int | None:
    if val is None or isinstance(val, bool):
        return None
    if isinstance(val, (int, float)):
        n = float(val)
        if n <= 0:
            return None
        return int(n if n > 1e12 else n * 1000)
    if isinstance(val, str):
        s = val.strip()
        if not s:
            return None
        try:
            n = float(s)
            return int(n if n > 1e12 else n * 1000) if n > 0 else None
        except ValueError:
            pass
        try:
            from datetime import datetime

            iso = s[:-1] + "+00:00" if s.endswith("Z") else s
            return int(datetime.fromisoformat(iso).timestamp() * 1000)
        except ValueError:
            return None
    return None


def collect_dag_session_ids(obj, out: set[str]) -> None:
    if isinstance(obj, dict):
        for k, v in obj.items():
            if "session_id" in k and isinstance(v, str) and len(v) == 36:
                out.add(v)
            elif "session_id" in k and isinstance(v, list):
                for item in v:
                    if isinstance(item, str) and len(item) == 36:
                        out.add(item)
            else:
                collect_dag_session_ids(v, out)
    elif isinstance(obj, list):
        for item in obj:
            collect_dag_session_ids(item, out)


def dag_nodes(dag: dict) -> list[dict]:
    nodes = dag.get("nodes")
    if isinstance(nodes, dict):
        return [v for v in nodes.values() if isinstance(v, dict)]
    if isinstance(nodes, list):
        return [v for v in nodes if isinstance(v, dict)]
    return []


def skill_dir() -> Path:
    here = Path(__file__).resolve()
    for parent in here.parents:
        shim = parent / "scripts" / "lody-shim"
        lib = parent / "scripts" / "lody_shim_lib.py"
        if shim.is_file() and lib.is_file() and (parent / "SKILL.md").is_file():
            return parent
    raise RuntimeError("Duo skill directory not found. Keep scripts/lody-shim and scripts/lody_shim_lib.py in this skill.")


def load_lody_sessions() -> list[dict]:
    lib_path = skill_dir() / "scripts" / "lody_shim_lib.py"
    spec = importlib.util.spec_from_file_location("lody_shim_lib", lib_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {lib_path}")
    lib = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lib)
    cmd = lib.lody_command()
    env = lib.lody_environment(cmd)
    proc = subprocess.run(
        cmd + ["session", "list", "--all", "--offline", "--json", "--limit", "500"],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if proc.returncode != 0:
        raise RuntimeError((proc.stderr or proc.stdout or f"lody exited {proc.returncode}").strip())
    payload = json.loads(proc.stdout)
    sessions = payload.get("sessions", payload) if isinstance(payload, dict) else payload
    if not isinstance(sessions, list):
        raise RuntimeError("unexpected lody session list payload")
    if sessions and not any("acpSessionId" in s or "openedBySessionId" in s for s in sessions if isinstance(s, dict)):
        raise RuntimeError("lody session list omitted acpSessionId/openedBySessionId contract fields")
    return sessions


def resolve_recall_bin() -> str:
    env_bin = os.environ.get("DUO_RECALL_BIN", "").strip()
    if env_bin:
        return env_bin
    found = shutil.which("recall")
    if found:
        return found
    cargo_bin = Path.home() / ".cargo" / "bin" / "recall"
    if cargo_bin.is_file():
        return str(cargo_bin)
    raise RuntimeError("recall binary not found on PATH or ~/.cargo/bin/recall")


def query_recall_usage(seeds: list[dict]) -> dict:
    recall_bin = resolve_recall_bin()
    jsonl = "\n".join(json.dumps(s, separators=(",", ":")) for s in seeds) + ("\n" if seeds else "")
    proc = subprocess.run(
        [recall_bin, "usage", "--json", "--no-sync", "--sessions-file", "-", "--related"],
        input=jsonl,
        capture_output=True,
        text=True,
        timeout=60,
    )
    if proc.returncode != 0:
        raise RuntimeError((proc.stderr or proc.stdout or f"recall exited {proc.returncode}").strip())
    return json.loads(proc.stdout)


def atomic_write_json(path: Path, data: dict) -> None:
    tmp = path.with_name(f".{path.name}.tmp.{os.getpid()}")
    tmp.write_text(json.dumps(data, indent=2, sort_keys=False) + "\n", encoding="utf-8")
    os.replace(tmp, path)


def compute_stage_times(dag: dict, prev: dict | None, lody_matched: list[dict], recall_cov: dict, now_ms: int) -> dict:
    nodes = dag_nodes(dag)
    all_merged = bool(nodes) and all(str(n.get("status", "")).lower() in TERMINAL_STATUSES for n in nodes)

    prev_stage = prev.get("stage", {}) if isinstance(prev, dict) else {}
    dag_starts = [
        parse_ts_ms(dag.get("created_at")),
        parse_ts_ms(dag.get("started_at")),
        parse_ts_ms(dag.get("started_at_ts")),
        *(parse_ts_ms(n.get("dispatched_at")) or parse_ts_ms(n.get("started_at_ts")) or parse_ts_ms(n.get("started_at")) for n in nodes),
    ]
    dag_starts = [t for t in dag_starts if t]

    lody_starts = [t for t in (parse_ts_ms(s.get("createdAt")) for s in lody_matched) if t]
    recall_start = parse_ts_ms(recall_cov.get("earliest_started_at"))
    prev_start = parse_ts_ms(prev_stage.get("started_at_ms"))

    if dag_starts:
        started_at_ms = min(dag_starts)
        started_source = "ledger"
    else:
        cands = [t for t in (*lody_starts, recall_start, prev_start) if t]
        started_at_ms = min(cands) if cands else now_ms
        started_source = "sessions" if (lody_starts or recall_start) else "observed"

    prev_finished = parse_ts_ms(prev_stage.get("finished_at_ms"))
    if all_merged:
        if prev_finished:
            finished_at_ms = prev_finished
        else:
            end_cands = [
                parse_ts_ms(dag.get("completed_at")),
                parse_ts_ms(dag.get("completed_at_ts")),
                parse_ts_ms(dag.get("updated_at")),
                *(parse_ts_ms(n.get("merged_at")) or parse_ts_ms(n.get("updated_at")) for n in nodes),
            ]
            end_cands = [t for t in end_cands if t]
            finished_at_ms = max(end_cands) if end_cands else now_ms
    else:
        finished_at_ms = None

    return {
        "started_at_ms": started_at_ms,
        "started_source": started_source,
        "finished_at_ms": finished_at_ms,
        "all_merged": all_merged,
    }


def resolve_slug_dir(slug: str) -> Path:
    clean = str(slug or "").strip()
    if not SLUG_RE.fullmatch(clean):
        raise ValueError(f"invalid task slug: {slug!r}")
    root = state_root().resolve()
    target = (root / clean).resolve()
    if target.parent != root:
        raise ValueError(f"task slug escapes state root: {slug!r}")
    return target


def refresh_slug(slug: str, force: bool = False, lody_cache: list[dict] | None = None) -> tuple[Path, list[dict] | None]:
    slug_dir = resolve_slug_dir(slug)
    dag_path = slug_dir / "wave-dag.json"
    out_path = slug_dir / "usage.json"
    if not dag_path.is_file():
        raise FileNotFoundError(f"missing {dag_path}")

    dag = json.loads(dag_path.read_text(encoding="utf-8"))
    prev = None
    if out_path.is_file():
        try:
            prev = json.loads(out_path.read_text(encoding="utf-8"))
        except Exception:
            prev = None

    nodes = dag_nodes(dag)
    all_merged = bool(nodes) and all(str(n.get("status", "")).lower() in TERMINAL_STATUSES for n in nodes)
    if (
        not force
        and all_merged
        and isinstance(prev, dict)
        and prev.get("status") == "ok"
        and prev.get("stage", {}).get("all_merged") is True
        and prev.get("coverage", {}).get("unresolved_count") == 0
    ):
        return out_path, lody_cache

    now_ms = int(time.time() * 1000)
    dag_sids: set[str] = set()
    collect_dag_session_ids(dag, dag_sids)
    head_sid = dag.get("head_session_id")
    if isinstance(head_sid, str) and len(head_sid) == 36:
        dag_sids.add(head_sid)

    try:
        if lody_cache is None:
            lody_cache = load_lody_sessions()
        by_id = {s["id"]: s for s in lody_cache if isinstance(s, dict) and isinstance(s.get("id"), str)}
        children: dict[str, list[str]] = {}
        for s in by_id.values():
            parent = s.get("openedBySessionId")
            if isinstance(parent, str) and parent:
                children.setdefault(parent, []).append(s["id"])

        tree_sids: set[str] = set()
        queue = list(dag_sids)
        while queue:
            cur = queue.pop()
            if cur in tree_sids:
                continue
            tree_sids.add(cur)
            queue.extend(children.get(cur, ()))

        lody_matched = [by_id[sid] for sid in sorted(tree_sids) if sid in by_id]
        seeds: list[dict] = []
        seen_seeds: set[tuple[str, str]] = set()
        lody_missing_acp = 0
        for s in lody_matched:
            acp_id = s.get("acpSessionId")
            agent_type = s.get("agentType")
            if not isinstance(acp_id, str) or not acp_id.strip() or not isinstance(agent_type, str) or not agent_type.strip():
                lody_missing_acp += 1
                continue
            source = LODY_SOURCE_MAP.get(agent_type.strip().lower(), agent_type.strip())
            key = (source, acp_id.strip())
            if key not in seen_seeds:
                seen_seeds.add(key)
                seeds.append({"source": source, "source_id": acp_id.strip()})

        report = query_recall_usage(seeds)
        cov = report.get("coverage", {})
        stage = compute_stage_times(dag, prev, lody_matched, cov, now_ms)
        stage["dag_sessions_count"] = len(dag_sids)
        stage["lody_sessions_count"] = len(tree_sids)
        stage["lody_missing_acp_count"] = lody_missing_acp

        payload = {
            "schema_version": 1,
            "slug": slug,
            "status": "ok",
            "updated_at_ms": now_ms,
            "stage": stage,
            "coverage": cov,
            "summary": report.get("summary", {}),
            "by_source": report.get("by_source", []),
            "by_model": report.get("by_model", []),
        }
        atomic_write_json(out_path, payload)
        return out_path, lody_cache
    except Exception as exc:
        if isinstance(prev, dict):
            stale = dict(prev)
            stale["status"] = "stale"
            stale["last_error"] = str(exc)
            stale["last_attempt_at_ms"] = now_ms
            atomic_write_json(out_path, stale)
            return out_path, lody_cache
        raise


def main() -> int:
    parser = argparse.ArgumentParser(description="Refresh read-only stage usage snapshot for Duo board.")
    parser.add_argument("slug", nargs="?", help="Duo task slug under $XDG_STATE_HOME/duo/")
    parser.add_argument("--all", action="store_true", help="Refresh all task slugs with wave-dag.json")
    parser.add_argument("--force", action="store_true", help="Recompute even if stage is already frozen")
    args = parser.parse_args()

    if not args.slug and not args.all:
        parser.error("provide <slug> or --all")

    slugs = [args.slug] if args.slug else sorted(
        p.parent.name for p in state_root().glob("*/wave-dag.json") if not p.parent.name.startswith(".")
    )
    lody_cache = None
    exit_code = 0
    for slug in slugs:
        try:
            out_path, lody_cache = refresh_slug(slug, force=args.force, lody_cache=lody_cache)
            print(out_path)
        except Exception as exc:
            print(f"error ({slug}): {exc}", file=sys.stderr)
            exit_code = 1
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
