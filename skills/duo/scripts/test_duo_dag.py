import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

_SPEC = importlib.util.spec_from_file_location(
    'duo_dag',
    Path(__file__).with_name('duo-dag.py'),
)
duo_dag = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(duo_dag)


def base_node(node_id='N1', **overrides):
    item = {
        'id': node_id,
        'title': f'[Builder] {node_id}',
        'wave_hint': 1,
        'branch': f'feat/{node_id.lower()}',
        'depends_on': [],
        'owned_paths': [f'crates/{node_id.lower()}/**'],
        'required_gates': ['cargo test --locked'],
        'review_tier': 'T1',
        'slot_hint': 'slot-a',
    }
    item.update(overrides)
    return item


class DuoDagContractTest(unittest.TestCase):
    def test_init_and_add_node_enforce_required_gates_and_review_tier(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for bad_patch in (
                {'required_gates': None},
                {'required_gates': []},
                {'required_gates': ['']},
                {'review_tier': None},
                {'review_tier': 'T9'},
                {'owned_paths': []},
                {'review_tier': 'T1', 'high_risk_surfaces': ['auth']},
            ):
                with self.assertRaises(duo_dag.DagError):
                    duo_dag.run_apply(root, 'demo-task', 0, {
                        'repo': 'samzong/demo',
                        'baseline_branch': 'main',
                        'nodes': [base_node(**bad_patch)],
                    })

            report = duo_dag.run_apply(root, 'demo-task', 0, {
                'repo': 'samzong/demo',
                'baseline_branch': 'main',
                'nodes': [base_node(review_tier='T2', high_risk_surfaces=['auth'])],
            })
            self.assertTrue(report['ok'])
            self.assertEqual(report['warnings'], [])

            with self.assertRaises(duo_dag.DagError):
                duo_dag.run_apply(root, 'demo-task', 1, {
                    'op': 'add_seam_fix',
                    'node': {
                        'id': 'FIX-1',
                        'owned_paths': ['crates/fix/**'],
                    },
                })

            added = duo_dag.run_apply(root, 'demo-task', 1, {
                'op': 'add_seam_fix',
                'node': base_node('FIX-1', owned_paths=['crates/fix/**']),
                'block_dependents': ['N1'],
            })
            self.assertTrue(added['ok'])
            self.assertEqual(added['warnings'], [])

    def test_existing_ledger_warns_until_backfilled_via_update_node(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            task_dir = root / 'legacy-v1'
            task_dir.mkdir(parents=True)
            (task_dir / 'wave-dag.json').write_text(json.dumps({
                'schema_version': 1,
                'revision': 3,
                'slug': 'legacy-v1',
                'repo': 'samzong/demo',
                'baseline_branch': 'dev',
                'nodes': [{
                    'id': 'S3-A1',
                    'title': '[Builder] S3-A1',
                    'wave_hint': 2,
                    'is_fix': False,
                    'status': 'pending',
                    'depends_on': [],
                    'owned_paths': ['crates/wal/**'],
                    'high_risk_surfaces': ['migration_schema'],
                    'reviewer_session_ids': [],
                }],
            }), encoding='utf-8')

            checked = duo_dag.analyze_dag(
                json.loads((task_dir / 'wave-dag.json').read_text(encoding='utf-8')),
                'legacy-v1',
                task_dir=task_dir,
            )
            self.assertTrue(checked['ok'])
            self.assertEqual(len(checked['warnings']), 2)

            status_only = duo_dag.run_apply(root, 'legacy-v1', 3, {
                'op': 'update_node',
                'id': 'S3-A1',
                'set': {'status': 'in_progress', 'assigned_slot': 'slot-b'},
            })
            self.assertTrue(status_only['ok'])
            self.assertEqual(len(status_only['warnings']), 2)

            for bad_update in (
                {'required_gates': []},
                {'required_gates': None},
                {'review_tier': None},
                {'high_risk_surfaces': ['auth']},
            ):
                with self.assertRaises(duo_dag.DagError):
                    duo_dag.run_apply(root, 'legacy-v1', 4, {
                        'op': 'update_node',
                        'id': 'S3-A1',
                        'set': bad_update,
                    })

            backfilled = duo_dag.run_apply(root, 'legacy-v1', 4, {
                'op': 'update_node',
                'id': 'S3-A1',
                'set': {
                    'required_gates': ['cargo test -p wal', 'cargo test -p wal'],
                    'review_tier': 'T2',
                    'slot_hint': 'slot-b',
                    'high_risk_surfaces': ['migration_schema'],
                },
            })
            self.assertTrue(backfilled['ok'])
            self.assertEqual(backfilled['warnings'], [])
            saved = json.loads((task_dir / 'wave-dag.json').read_text(encoding='utf-8'))
            self.assertEqual(saved['nodes'][0]['required_gates'], ['cargo test -p wal'])
            self.assertEqual(saved['nodes'][0]['review_tier'], 'T2')
            self.assertEqual(saved['nodes'][0]['slot_hint'], 'slot-b')

            with self.assertRaises(duo_dag.DagError):
                duo_dag.run_apply(root, 'legacy-v1', 5, {
                    'op': 'update_node',
                    'id': 'S3-A1',
                    'set': {'review_tier': None},
                })


if __name__ == '__main__':
    unittest.main()
