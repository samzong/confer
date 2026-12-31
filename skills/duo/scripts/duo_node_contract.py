import copy

VALID_REVIEW_TIERS = ('T0', 'T1', 'T2')
VALID_HIGH_RISK_SURFACES = frozenset({
    'migration_schema', 'auth', 'billing', 'public_api_contract', 'live_entrypoint',
})

ALLOWED_META_FIELDS = frozenset({
    'baseline_branch', 'head_session_id', 'workspace_id', 'wave_titles',
    'milestone_audit_policy', 'forbidden_branch', 'authority_evidence',
    'extra_pr_auth', 'notes', 'project_path', 'canonical_repo',
    'started_at', 'started_at_ts', 'completed_at_ts',
})

ALLOWED_NODE_FIELDS = frozenset({
    'title', 'wave_hint', 'is_fix', 'branch', 'depends_on', 'status',
    'owned_paths', 'required_gates', 'review_tier', 'slot_hint',
    'high_risk_surfaces', 'max_additions', 'why_indivisible', 'large_diff_auth',
    'pr_number', 'pr_url', 'delivery_id', 'session_id', 'session_title',
    'reviewer_session_ids', 'append_reviewer_session_id', 'assigned_slot',
    'worktree_path', 'head_sha', 'merge_sha', 'merged_at', 'started_at',
    'started_at_ts', 'watchdog_checkpoint_ts', 'worktree_cleaned', 'notes',
    'failover_from_session_id', 'failover_reason',
})


def dedupe_clean_list(items):
    return list(dict.fromkeys(x.strip() if isinstance(x, str) else x for x in items))


def normalize_node(raw, now, require_fn, *, require_gate_contract=False):
    require_fn(isinstance(raw, dict) and isinstance(raw.get('id'), str) and raw['id'].strip(), 'Node requires non-empty string id.')
    defaults = {
        'title': raw['id'].strip(), 'wave_hint': 1, 'status': 'pending',
        'branch': None, 'pr_number': None, 'pr_url': None, 'delivery_id': None,
        'session_id': None, 'assigned_slot': None, 'worktree_path': None,
        'head_sha': None, 'merge_sha': None,
    }
    node = {**defaults, **copy.deepcopy(raw), 'id': raw['id'].strip(), 'updated_at': now}
    node['is_fix'] = bool(node.get('is_fix', False))
    for field in ('depends_on', 'reviewer_session_ids'):
        if isinstance(node.get(field), list):
            node[field] = dedupe_clean_list(node[field])
        elif node.get(field) is None:
            node[field] = []
    if isinstance(node.get('owned_paths'), list):
        node['owned_paths'] = [x.strip() if isinstance(x, str) else x for x in node['owned_paths']]
    elif node.get('owned_paths') is None:
        node['owned_paths'] = []
    for field in ('required_gates', 'high_risk_surfaces'):
        if isinstance(node.get(field), list):
            node[field] = dedupe_clean_list(node[field])
    if isinstance(node.get('review_tier'), str):
        node['review_tier'] = node['review_tier'].strip()
    if isinstance(node.get('slot_hint'), str):
        node['slot_hint'] = node['slot_hint'].strip() or None
    if require_gate_contract:
        nid = node['id']
        require_fn(
            isinstance(node.get('owned_paths'), list) and bool(node['owned_paths'])
            and all(isinstance(x, str) and x.strip() for x in node['owned_paths']),
            f'Node {nid!r} requires a non-empty owned_paths list.',
        )
        require_fn(
            isinstance(node.get('required_gates'), list) and bool(node['required_gates'])
            and all(isinstance(x, str) and x.strip() for x in node['required_gates']),
            f'Node {nid!r} requires a non-empty required_gates list.',
        )
        require_fn(
            node.get('review_tier') in VALID_REVIEW_TIERS,
            f'Node {nid!r} requires review_tier in {list(VALID_REVIEW_TIERS)}.',
        )
    return node


def validate_node_contract(node, nid, legacy, check_str_list, errors, missing_gates, missing_tiers):
    if 'required_gates' in node and node['required_gates'] is not None:
        gates = check_str_list(node['required_gates'], f'node {nid!r}.required_gates', errors)
        if isinstance(node['required_gates'], list) and not gates:
            errors.append(f'node {nid!r}.required_gates must contain at least one gate command.')
    elif not legacy:
        missing_gates.append(nid)

    if 'review_tier' in node and node['review_tier'] is not None:
        if node['review_tier'] not in VALID_REVIEW_TIERS:
            errors.append(f'node {nid!r}.review_tier must be one of {list(VALID_REVIEW_TIERS)}, got {node["review_tier"]!r}.')
    elif not legacy:
        missing_tiers.append(nid)

    if node.get('slot_hint') is not None and (not isinstance(node['slot_hint'], str) or not node['slot_hint'].strip()):
        errors.append(f'node {nid!r}.slot_hint must be a non-empty string or null.')

    if node.get('high_risk_surfaces') is not None:
        surfaces = check_str_list(node['high_risk_surfaces'], f'node {nid!r}.high_risk_surfaces', errors)
        bad_surfaces = sorted(set(surfaces) - VALID_HIGH_RISK_SURFACES)
        if bad_surfaces:
            errors.append(f'node {nid!r}.high_risk_surfaces has unsupported values: {bad_surfaces}.')
        if surfaces and node.get('review_tier') in ('T0', 'T1'):
            errors.append(f'node {nid!r} declares high_risk_surfaces and requires review_tier="T2".')

    if node.get('max_additions') is not None:
        max_add = node['max_additions']
        if not isinstance(max_add, int) or isinstance(max_add, bool) or max_add <= 0:
            errors.append(f'node {nid!r}.max_additions must be a positive integer or null.')


def apply_node_field(target, key, val, require_fn):
    if key == 'required_gates':
        require_fn(isinstance(val, list) and bool(val), 'required_gates must be a non-empty list.')
        target[key] = dedupe_clean_list(val)
    elif key in ('depends_on', 'reviewer_session_ids', 'high_risk_surfaces'):
        require_fn(isinstance(val, list), f'{key} must be a list.')
        target[key] = dedupe_clean_list(val)
    elif key == 'owned_paths':
        require_fn(isinstance(val, list) and bool(val), 'owned_paths must be a non-empty list.')
        target[key] = [x.strip() if isinstance(x, str) else x for x in val]
    elif key == 'review_tier':
        require_fn(isinstance(val, str) and val.strip() in VALID_REVIEW_TIERS, f'review_tier must be one of {list(VALID_REVIEW_TIERS)}.')
        target[key] = val.strip()
    elif key == 'slot_hint' and isinstance(val, str):
        target[key] = val.strip() or None
    else:
        target[key] = copy.deepcopy(val)


def validate_updated_node(target, changes, nid, require_fn):
    if ('review_tier' in changes or 'high_risk_surfaces' in changes) and target.get('high_risk_surfaces'):
        require_fn(
            target.get('review_tier') == 'T2',
            f'node {nid!r} declares high_risk_surfaces and requires review_tier="T2".',
        )
