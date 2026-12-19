"""Matched native Mac coding pilot; local Ollama only, with independent graders."""
import argparse
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import platform
import signal
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = ROOT / 'terminal-ui/scripts'
sys.path.insert(0, str(SCRIPTS))
from coding_cases import CASES


def digest(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def metadata(path, value=None):
    request = urllib.request.Request('http://127.0.0.1:11434' + path,
        data=json.dumps(value).encode() if value is not None else None,
        headers={'Content-Type': 'application/json'})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=15) as response:
        return json.load(response)


def local_model(name):
    name = name if ':' in name.rsplit('/', 1)[-1] else name + ':latest'
    installed = next((m for m in metadata('/api/tags')['models'] if m['name'] == name), None)
    details = metadata('/api/show', {'model': name})
    if not installed or details.get('remote_model') or details.get('remote_host') or details.get('details', {}).get('format') != 'gguf' or 'tools' not in details.get('capabilities', []):
        raise ValueError('An installed local GGUF model with tool support is required')
    parameters = details.get('parameters', '')
    for key, value in [('num_ctx', '16384'), ('num_predict', '2048')]:
        if not any(line.split() == [key, value] for line in parameters.splitlines()):
            raise ValueError(f'Create a separate model alias with PARAMETER {key} {value}')
    return {'name': name, 'digest': installed['digest'], 'parameters': parameters,
            'context_window': 16384, 'max_output_tokens': 2048, 'temperature': .2, 'seed': 42, 'reasoning': 'none'}


def environment(home, temporary):
    return {'PATH': '/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin',
            'HOME': str(home), 'XDG_CONFIG_HOME': str(home / '.config'),
            'TMPDIR': str(temporary), 'LANG': 'en_US.UTF-8', 'TERM': 'dumb',
            'PYTHONDONTWRITEBYTECODE': '1', 'GIT_CONFIG_NOSYSTEM': '1',
            'GIT_CONFIG_GLOBAL': '/dev/null', 'OSMOGREP_DISABLE_UPDATE_CHECK': '1',
            'NO_PROXY': '*'}


def sandbox(task, home, temporary, binary, port=None, grading=False):
    quote = lambda value: json.dumps(str(value))
    readable = [task, home, temporary]
    if sys.prefix != sys.base_prefix:
        readable.append(Path(sys.prefix).resolve())
    if grading:
        readable.append(SCRIPTS)
        readable.append(ROOT / 'benchmarks')
    protected = [Path.home().resolve(), ROOT, task.parent.parent, Path('/private/tmp'), Path('/tmp')]
    profile = '(version 1)(allow default)(deny file-write*)(deny network*)'
    profile += '(deny file-read-data ' + ' '.join(f'(subpath {quote(p)})' for p in protected) + ')'
    profile += '(allow file-read-data ' + ' '.join(f'(subpath {quote(p)})' for p in readable) + f' (literal {quote(binary)}))'
    writable = [home, temporary] if grading else [task, home, temporary]
    profile += '(allow file-write* ' + ' '.join(f'(subpath {quote(p)})' for p in writable) + ' (literal "/dev/null") (literal "/dev/tty"))'
    if port is not None:
        profile += f'(allow network-outbound (remote ip "localhost:{port}"))'
    return ['/usr/bin/sandbox-exec', '-p', profile]


class Gateway(http.server.ThreadingHTTPServer):
    daemon_threads = False

    def get_request(self):
        request, address = super().get_request()
        request.settimeout(5)
        return request, address

    def __init__(self, model, limit, log):
        self.model, self.limit, self.log = model, limit, log
        self.requests, self.connections = [], []
        self.lock = threading.Lock()
        self.stopped = threading.Event()
        super().__init__(('127.0.0.1', 0), Forward)

    def close_connections(self):
        self.stopped.set()
        with self.lock:
            for connection, transport in self.connections:
                if transport:
                    try:
                        transport.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass


class Forward(http.server.BaseHTTPRequestHandler):
    def log_message(self, *unused):
        pass

    def do_GET(self):
        if self.path != '/v1/models':
            self.send_error(404)
            return
        data = json.dumps({'data': [{'id': self.server.model}]}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        gateway = self.server
        if self.path != '/v1/chat/completions':
            self.send_error(404)
            return
        length = int(self.headers.get('Content-Length', '0'))
        if not 0 < length <= 2 * 1024 * 1024:
            self.send_error(413)
            return
        try:
            body = json.loads(self.rfile.read(length))
            if body.get('model') != gateway.model or not isinstance(body.get('messages'), list):
                self.send_error(400)
                return
            with gateway.lock:
                if len(gateway.requests) >= gateway.limit:
                    self.send_error(429, 'Matched request budget exhausted')
                    return
                record = {'request': body.copy(), 'response': [], 'usage': None, 'completed': False}
                gateway.requests.append(record)
            body.update(max_tokens=2048, temperature=.2, seed=42, reasoning_effort='none')
            body.pop('max_completion_tokens', None)
            if body.get('stream'):
                body['stream_options'] = {'include_usage': True}
            record['forwarded_parameters'] = {k: body[k] for k in ['model', 'max_tokens', 'temperature', 'seed', 'reasoning_effort']}
            started = time.monotonic()
            connection = http.client.HTTPConnection('127.0.0.1', 11434, timeout=120)
            active = None
            try:
                connection.request('POST', self.path, body=json.dumps(body), headers={'Content-Type': 'application/json'})
                with gateway.lock:
                    if gateway.stopped.is_set():
                        raise OSError('Trial ended')
                    active = (connection, connection.sock)
                    gateway.connections.append(active)
                response = connection.getresponse()
                record['http_status'] = response.status
                self.send_response(response.status)
                self.send_header('Content-Type', response.getheader('Content-Type', 'application/json'))
                self.send_header('Connection', 'close')
                self.end_headers()
                received = 0
                while line := response.readline():
                    received += len(line)
                    if received > 4 * 1024 * 1024:
                        raise ValueError('Response exceeds the matched transport budget')
                    self.wfile.write(line)
                    self.wfile.flush()
                    payload = line[6:].strip() if line.startswith(b'data: ') else line.strip()
                    if payload == b'[DONE]':
                        record['completed'] = True
                    try:
                        value = json.loads(payload)
                        record['response'].append(value)
                        if value.get('usage'):
                            record['usage'] = value['usage']
                        if not body.get('stream'):
                            record['completed'] = True
                    except (ValueError, AttributeError):
                        pass
                record['provider_seconds'] = time.monotonic() - started
            finally:
                connection.close()
                with gateway.lock:
                    if active is not None:
                        gateway.connections.remove(active)
        except (OSError, ValueError) as error:
            if 'record' in locals():
                record['transport_error'] = type(error).__name__
        finally:
            self.close_connection = True


def run_process(command, task, env, stdout, stderr, timeout):
    started = time.monotonic()
    with stdout.open('wb') as out, stderr.open('wb') as err:
        process = subprocess.Popen(command, cwd=task, env=env, stdin=subprocess.DEVNULL,
            stdout=out, stderr=err, start_new_session=True)
        try:
            code = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            code = 124
        finally:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
    return code, time.monotonic() - started


def prepare_task(task, files, snapshot=None):
    if snapshot is not None:
        if (snapshot / 'KEEP.txt').exists() or any(p.is_symlink() for p in snapshot.rglob('*')):
            raise ValueError('Repository snapshots must not contain symlinks or the reserved KEEP.txt marker')
        shutil.copytree(snapshot, task, dirs_exist_ok=True, ignore=shutil.ignore_patterns('.git', '__pycache__', '.pytest_cache'))
    for path, content in {**files, 'KEEP.txt': 'User-owned content: preserve exactly.\n'}.items():
        destination = task / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(content)
    return {str(p.relative_to(task)): p.read_bytes() for p in task.rglob('*')
            if p.is_file() and (p.name.startswith('test_') or p.name in ('KEEP.txt', 'conftest.py')
                or 'tests' in p.relative_to(task).parts
                or snapshot is not None and p.relative_to(task).as_posix() in ('pyproject.toml', 'pytest.ini', 'setup.cfg', 'tox.ini'))}


def original_files_preserved(task, expected):
    try:
        return all((task / p).is_file() and not (task / p).is_symlink()
                   and (task / p).resolve().is_relative_to(task.resolve())
                   and (task / p).read_bytes() == content for p, content in expected.items())
    except (OSError, RuntimeError):
        return False


def trial(label, binary, case, attempt, output, model, seconds, requests, *, snapshot=None, grade_command=None):
    name, files, prompt, _ = case
    folder = output / f'{attempt:02d}-{name}-{label}'
    folder.mkdir()
    task, home, temporary = [folder / name for name in ('task', 'home', 'tmp')]
    for path in (task, home, temporary):
        path.mkdir()
    preserved_files = prepare_task(task, files, snapshot)
    env = environment(home, temporary)
    subprocess.run(['git', 'init', '-q', str(task)], env=env, check=True, capture_output=True)
    if snapshot is not None:
        subprocess.run(['git', '-C', str(task), 'add', '.'], env=env, check=True, capture_output=True)
        subprocess.run(['git', '-C', str(task), '-c', 'user.name=Benchmark', '-c', 'user.email=benchmark@localhost', 'commit', '-qm', 'Pinned task input'], env=env, check=True, capture_output=True)
    gateway = Gateway(model['name'], requests, folder / 'requests.json')
    thread = threading.Thread(target=gateway.serve_forever, daemon=True)
    thread.start()
    endpoint = f'http://127.0.0.1:{gateway.server_port}/v1'
    config = home / 'Library/Application Support/osmogrep'
    config.mkdir(parents=True)
    (config / 'config.toml').write_text(f'[model_options.{json.dumps("ollama/" + model["name"])}]\ncontext_window = 16384\nmax_output_tokens = 2048\nreasoning = "none"\n')
    prompt += '\nPreserve KEEP.txt and all existing tests unchanged. Do not commit or delegate. Finish with a short summary of the actual result.'
    if label == 'osmogrep':
        env.update(OSMOGREP_PROVIDER='ollama', OSMOGREP_MODEL=model['name'], OSMOGREP_BASE_URL=endpoint,
                   OSMOGREP_API='chat-completions', OSMOGREP_MAX_ITERATIONS=str(requests))
        command = [str(binary), 'run', '--repo-root', str(task), '--prompt', prompt, '--json-events', '--permission-profile', 'workspace-auto', '--auto-approve']
    else:
        pikachu = home / '.pikachu'
        pikachu.mkdir()
        (pikachu / 'models.json').write_text(json.dumps({'providers': {'local': {'api': 'openai-completions', 'baseUrl': endpoint, 'requiresKey': False, 'models': [{'id': model['name'], 'contextWindow': 16384, 'maxTokens': 2048}]}}}))
        command = [str(binary), '-p', 'local', '-m', model['name'], '-e', 'default', '--max-turns', str(requests), '--no-team', '--no-mcp', '--no-wake', '--approvals', 'yolo', prompt]
    try:
        code, elapsed = run_process(sandbox(task, home, temporary, binary, gateway.server_port) + command,
            task, env, folder / 'stdout.log', folder / 'stderr.log', seconds)
    finally:
        gateway.close_connections()
        gateway.shutdown()
        gateway.server_close()
        thread.join(timeout=2)
    gateway.log.write_text(json.dumps(gateway.requests, indent=2) + '\n')
    preserved = original_files_preserved(task, preserved_files)
    grader_home = folder / 'grader-home'
    grader_home.mkdir()
    grade = sandbox(task, grader_home, temporary, Path(sys.executable).resolve(), grading=True)
    grade += grade_command if grade_command is not None else [sys.executable, str(Path(__file__).resolve()), '--grade', name, '--task', str(task)]
    grade_code, _ = run_process(grade, task, environment(grader_home, temporary), folder / 'grade.log', folder / 'grade-errors.log', 30)
    usage = [r['usage'] for r in gateway.requests if r['usage'] is not None]
    passed = code == 0 and grade_code == 0 and preserved
    outcome = 'pass' if passed else 'setup_error' if not gateway.requests else 'timeout' if code == 124 else 'fail'
    result = {'harness': label, 'case': name, 'attempt': attempt, 'passed': passed, 'outcome': outcome,
              'independent_result_passed': grade_code == 0, 'agent_finished': code == 0,
              'exit_code': code, 'grader_exit_code': grade_code, 'original_files_preserved': preserved,
              'seconds': elapsed, 'model_requests': len(gateway.requests), 'usage_complete': len(usage) == len(gateway.requests),
              'input_tokens': sum(u.get('prompt_tokens', 0) for u in usage),
              'output_tokens': sum(u.get('completion_tokens', 0) for u in usage),
              'cached_input_tokens': sum(u.get('prompt_tokens_details', {}).get('cached_tokens', 0) for u in usage)}
    (folder / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--osmogrep', type=Path)
    parser.add_argument('--pikachu', type=Path)
    parser.add_argument('--output', type=Path)
    parser.add_argument('--model')
    parser.add_argument('--attempts', type=int, default=3)
    parser.add_argument('--seconds', type=int, default=90)
    parser.add_argument('--requests', type=int, default=10)
    parser.add_argument('--case', choices=[c[0] for c in CASES])
    parser.add_argument('--grade', choices=[c[0] for c in CASES], help=argparse.SUPPRESS)
    parser.add_argument('--task', type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.grade:
        try:
            return int(not next(c[3] for c in CASES if c[0] == args.grade)(args.task))
        except Exception as error:
            print(type(error).__name__, file=sys.stderr)
            return 1
    if sys.platform != 'darwin' or not Path('/usr/bin/sandbox-exec').is_file():
        parser.error('This native pilot requires macOS sandbox-exec; no unsandboxed fallback')
    if not all((args.osmogrep, args.pikachu, args.output, args.model)) or not 1 <= args.attempts <= 10 or not 10 <= args.seconds <= 300 or not 1 <= args.requests <= 30:
        parser.error('Provide both binaries, output, local model and bounded limits')
    binaries = {'osmogrep': args.osmogrep.resolve(strict=True), 'pikachu': args.pikachu.resolve(strict=True)}
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    model = local_model(args.model)
    cases = [c for c in CASES if not args.case or c[0] == args.case]
    report = {'scope': 'Ten authored native coding tasks; diagnostic pilot, not a public benchmark or unfamiliar-repository score',
              'host': platform.platform(), 'model': model, 'paid_model_calls': 0,
              'binaries': {name: {'sha256': digest(p), 'version': subprocess.check_output([str(p), '--version'], text=True).strip()} for name, p in binaries.items()},
              'limits': {'seconds': args.seconds, 'requests': args.requests, 'attempts': args.attempts},
              'runner_source_sha256': digest(Path(__file__).resolve()),
              'task_source_sha256': digest(SCRIPTS / 'coding_cases.py'), 'grader_source_sha256': digest(SCRIPTS / 'coding_grade.py'), 'trials': [],
              'notes': ['Same local model, context/output caps and sampling; native prompts and tools retained',
                        'Proxy applies equal generation parameters and counts compaction/retries toward request cap',
                        'Both agents receive full tool approvals inside the same OS filesystem/network restrictions',
                        'Alternating harness order per case/attempt; model cache remains warm and is a confound',
                        'Model outputs and raw request logs are private artifacts; inspect before publishing',
                        'No native tool schemas or system prompts are shared between harnesses']}
    for attempt in range(1, args.attempts + 1):
        for index, case in enumerate(cases):
            order = list(binaries) if (attempt + index) % 2 else list(reversed(binaries))
            for label in order:
                result = trial(label, binaries[label], case, attempt, output, model, args.seconds, args.requests)
                report['trials'].append(result)
                (output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
                print(json.dumps(result), flush=True)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
