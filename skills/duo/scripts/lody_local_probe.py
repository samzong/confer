import http.client
import json
from pathlib import Path
import socket


class _UnixHTTPConnection(http.client.HTTPConnection):
    def __init__(self, socket_path, timeout=2.0):
        super().__init__('localhost', timeout=timeout)
        self._socket_path = str(socket_path)

    def connect(self):
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        sock.settimeout(self.timeout)
        try:
            sock.connect(self._socket_path)
        except OSError:
            sock.close()
            raise
        self.sock = sock


def read_local_machine_id(environment):
    home = Path(environment.get('HOME') or Path.home())
    data_dir = Path(environment.get('LODY_DATA_DIR') or (home / '.lody'))
    machine_file = data_dir / 'machine-id'
    try:
        value = machine_file.read_text(encoding='utf-8').strip()
    except OSError:
        return None
    return value or None


def probe_local_workspace(workspace, local_machine, environment):
    home = Path(environment.get('HOME') or Path.home())
    data_dir = Path(environment.get('LODY_DATA_DIR') or (home / '.lody'))
    run_file = data_dir / 'run' / 'daemon.json'
    try:
        run_data = json.loads(run_file.read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return False, 'local_daemon_offline'
    if not isinstance(run_data, dict):
        return False, 'local_daemon_offline'
    socket_path = run_data.get('socketPath')
    token = run_data.get('token')
    if not isinstance(socket_path, str) or not socket_path.strip():
        return False, 'local_daemon_offline'
    headers = {'x-lody-local-token': token} if isinstance(token, str) and token else {}
    conn = _UnixHTTPConnection(socket_path.strip(), timeout=2.0)
    try:
        conn.request('GET', '/state', headers=headers)
        response = conn.getresponse()
        raw = response.read(1024 * 1024 + 1)
        status = response.status
    except (OSError, http.client.HTTPException):
        return False, 'local_daemon_offline'
    finally:
        conn.close()
    if status != 200 or len(raw) > 1024 * 1024:
        return False, 'local_daemon_offline'
    try:
        state = json.loads(raw.decode('utf-8'))
    except (UnicodeDecodeError, ValueError):
        return False, 'local_daemon_offline'
    if not isinstance(state, dict):
        return False, 'local_daemon_offline'
    probe_machine = state.get('machineId')
    if local_machine and isinstance(probe_machine, str) and probe_machine.strip() and probe_machine.strip() != local_machine:
        return False, 'local_machine_mismatch'
    phase = state.get('phase')
    if phase not in {'running', 'degraded'}:
        safe_phase = phase.strip() if isinstance(phase, str) and phase.strip().replace('_', '').isalnum() else ''
        return False, f'local_daemon_{safe_phase}' if safe_phase else 'local_daemon_not_ready'
    connected = state.get('connectedWorkspaces')
    if not isinstance(connected, list) or not any(
        isinstance(item, dict) and item.get('id') == workspace and item.get('backendConnection') == 'connected'
        for item in connected
    ):
        return False, 'local_workspace_disconnected'
    return True, None
