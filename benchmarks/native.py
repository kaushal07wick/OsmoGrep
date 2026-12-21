"""Benchmark a native OsmoGrep binary with isolated fixture settings and no paid calls."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
CHECKS = [
    ('cli', False, []), ('provider', False, []), ('harness', False, []),
    ('team', False, []), ('lab', False, []), ('long-run', False, []),
    ('account', False, []), ('input', False, []),
    ('workspace', True, []), ('mac', True, []),
    ('mac-editor', True, ['tmux', 'nvim']),
]

def digest(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def run(command, log, timeout=300):
    started = time.perf_counter()
    with log.open('wb') as output:
        process = subprocess.Popen(command, cwd=ROOT, stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            code = process.wait(timeout=timeout)
            return {'status': 'pass' if code == 0 else 'fail', 'exit_code': code, 'seconds': round(time.perf_counter()-started, 3)}
        except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
            if isinstance(error, KeyboardInterrupt):
                raise
            return {'status': 'timeout', 'seconds': round(time.perf_counter()-started, 3)}


def checks(binary, output, save):
    results = []
    for name, directory, requirements in CHECKS:
        if sys.platform == 'win32':
            result = {'name': name, 'status': 'unavailable', 'reason': 'Native PTY fixture requires Unix'}
        elif name in ('mac', 'mac-editor') and sys.platform != 'darwin':
            result = {'name': name, 'status': 'unavailable', 'reason': 'macOS acceptance fixture'}
        elif any(not shutil.which(tool) for tool in requirements):
            result = {'name': name, 'status': 'unavailable', 'reason': 'Missing optional editor prerequisites'}
        else:
            destination = output/name if directory else output/(name+'.json')
            command = [sys.executable, str(ROOT/'terminal-ui/scripts'/f'{name}-acceptance.py'), '--binary', str(binary), '--output', str(destination)]
            result = {'name': name, **run(command, output/(name+'.log'))}
        results.append(result)
        save(results)
        print(json.dumps(result), flush=True)
    return results


def summary(values):
    ordered = sorted(values)
    return {'samples': len(values), 'p50': statistics.median(ordered), 'p95': ordered[math.ceil(len(ordered)*.95)-1], 'min': ordered[0], 'max': ordered[-1], 'values': values}


def cpu_seconds(text):
    days, clock = text.split('-', 1) if '-' in text else ('0', text)
    return int(days)*86400 + sum(float(part)*60**index for index, part in enumerate(reversed(clock.split(':'))))


def process_tree(pid):
    result = subprocess.run(['ps', '-axo', 'pid=,ppid=,rss=,time='], capture_output=True, text=True, check=True)
    records = {}
    for line in result.stdout.splitlines():
        fields = line.split()
        if len(fields) == 4:
            records[int(fields[0])] = (int(fields[1]), int(fields[2]), cpu_seconds(fields[3]))
    selected = {pid} if pid in records else set()
    while True:
        children = {p for p, record in records.items() if record[0] in selected}
        if children <= selected:
            break
        selected |= children
    return {p: records[p] for p in selected}


def isolated_environment(home):
    # Provider fixtures never inherit real credentials, proxy settings or login state.
    environment = {key: os.environ[key] for key in ['PATH', 'LANG', 'LC_ALL', 'TMPDIR', 'SYSTEMROOT'] if key in os.environ}
    environment.update(HOME=str(home), XDG_CONFIG_HOME=str(home/'.config'), TERM='xterm-ghostty', TERM_PROGRAM='ghostty',
                       OSMOGREP_PROVIDER='ollama', OSMOGREP_MODEL='local-metrics-fixture', OLLAMA_API_KEY='fixture-only',
                       OSMOGREP_BASE_URL='http://127.0.0.1:1/v1', OSMOGREP_DISABLE_UPDATE_CHECK='1', NO_PROXY='127.0.0.1,localhost')
    return environment


def metrics(binary, output, repetitions):
    import fcntl
    import pty
    import select
    import struct
    import termios
    timings = []
    for _ in range(3):
        subprocess.run([str(binary), '--version'], capture_output=True, check=True, timeout=10)
    for _ in range(repetitions):
        start = time.perf_counter_ns()
        subprocess.run([str(binary), '--version'], capture_output=True, check=True, timeout=10)
        timings.append((time.perf_counter_ns()-start)/1e6)
    measured = {'version_ms': summary(timings), 'binary_bytes': binary.stat().st_size,
                'scope': 'Native host measurements; startup and complete Rust/Node process tree; no model calls',
                'warmup_runs': 3, 'cache_note': 'Repeated launches, not a dropped OS filesystem cache'}
    with tempfile.TemporaryDirectory(prefix='osmogrep-native-metrics-') as folder:
        root = Path(folder).resolve()
        home = root/'home'; home.mkdir()
        config = home/('Library/Application Support/osmogrep' if sys.platform == 'darwin' else '.config/osmogrep')
        config.mkdir(parents=True)
        (config/'config.toml').write_text('[workspace]\n')
        environment = isolated_environment(home)
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 36, 120, 1080, 720))
        def terminal():
            os.setsid(); fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        started = time.perf_counter()
        child = subprocess.Popen([str(binary)], cwd=root, env=environment, stdin=slave, stdout=slave, stderr=slave, preexec_fn=terminal)
        os.close(slave)
        collected = bytearray()
        first = first_frame = None
        end_frame = b'\x1b[?2026l'
        def drain(seconds):
            nonlocal first, first_frame
            end = time.perf_counter()+seconds
            while time.perf_counter() < end:
                if select.select([master], [], [], min(.01, max(0, end-time.perf_counter())))[0]:
                    try:
                        data = os.read(master, 1_000_000)
                    except OSError:
                        break
                    if not data:
                        break
                    offset = len(collected)
                    collected.extend(data)
                    # The synchronized output marker can cross PTY read boundaries.
                    if first_frame is None and collected.find(end_frame, max(0, offset-len(end_frame)+1)) >= 0:
                        first_frame = (time.perf_counter()-started)*1000
                    if first is None and len(collected) >= 200:
                        first = (time.perf_counter()-started)*1000
                    if b'\x1b[6n' in data:
                        os.write(master, b'\x1b[1;1R')
        try:
            drain(2)
            probe = b'initial_native_probe'
            begin = time.perf_counter()
            os.write(master, probe)
            end = begin+10
            while probe not in collected and time.perf_counter() < end:
                drain(.01)
                if child.poll() is not None:
                    raise RuntimeError('Native terminal exited before accepting input')
            if probe not in collected:
                raise RuntimeError('First input was not visibly rendered within 10 seconds')
            measured['first_200_bytes_ms'] = first
            measured['first_synchronized_frame_ms'] = first_frame
            measured['initial_input_echo_ms'] = (time.perf_counter()-begin)*1000
            measured['ready_to_accept_test_input_ms'] = (time.perf_counter()-started)*1000
            measured['readiness_note'] = 'Probe deliberately sent after 2 s; an upper bound, not the earliest possible readiness time'
            os.write(master, b'\x15')
            drain(10)  # Let the optional intro settle before idle measurements.
            before = process_tree(child.pid); observed = time.perf_counter()
            memory = []
            for _ in range(5):
                drain(.25)
                sample = process_tree(child.pid)
                memory.append(sum(record[1] for record in sample.values())/1024)
            after = process_tree(child.pid)
            wall = time.perf_counter()-observed
            measured['idle_tree_rss_mib'] = summary(memory)
            measured['idle_root_rss_mib'] = after[child.pid][1]/1024
            measured['idle_processes'] = len(after)
            measured['idle_observation_seconds'] = wall
            measured['idle_cpu_percent'] = max(0, sum(record[2]-before.get(pid, (0,0,0))[2] for pid,record in after.items()))/wall*100
            measured['memory_note'] = 'Summed resident sets, including shared pages; not unique physical memory or proportional set size'
            echoes = []
            for index in range(repetitions):
                marker = f'native_echo_probe_{index:03d}'.encode()
                start = time.perf_counter()
                offset = len(collected)
                os.write(master, marker)
                while marker not in collected[offset:] and time.perf_counter()-start < 2:
                    drain(.005)
                if marker not in collected[offset:]:
                    raise RuntimeError(f'Input sample {index} was not visibly rendered')
                echoes.append((time.perf_counter()-start)*1000)
                os.write(master, b'\x15'); drain(.05)
            measured['idle_input_echo_ms'] = summary(echoes)
            measured['echo_note'] = 'Key write to matching PTY output bytes; excludes display scan-out and physical keyboard latency'
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGTERM)
                try:
                    child.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    os.killpg(child.pid, signal.SIGKILL); child.wait()
            os.close(master)
            (output/'native-terminal.ansi').write_bytes(collected)
    return measured


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--metrics-only', action='store_true')
    parser.add_argument('--checks-only', action='store_true')
    parser.add_argument('--repetitions', type=int, default=30)
    args = parser.parse_args()
    if args.metrics_only and args.checks_only or not 5 <= args.repetitions <= 200:
        parser.error('Choose one phase and 5–200 repetitions')
    binary = args.binary.resolve(strict=True)
    output = args.output.resolve(); output.mkdir(parents=True, exist_ok=True)
    version = subprocess.run([str(binary), '--version'], capture_output=True, text=True, check=True, timeout=10).stdout.strip()
    report = {'schema_version': 1, 'binary_version': version, 'binary_sha256': digest(binary), 'host': {'os': platform.platform(), 'architecture': platform.machine(), 'python': platform.python_version()},
              'paid_model_calls': 0, 'real_model_coding_score': None, 'checks': [], 'note': 'Fixture checks are reliability evidence, not a coding benchmark score.'}
    def save(results):
        report['checks'] = results
        (output/'report.json').write_text(json.dumps(report, indent=2)+'\n')
    save([])
    if not args.metrics_only:
        checks(binary, output, save)
    if not args.checks_only:
        try:
            report['metrics'] = metrics(binary, output, args.repetitions)
        except Exception as error:
            report['metrics'] = {'status': 'error', 'error': str(error)}
    save(report['checks'])
    failed = any(result['status'] in ('fail', 'timeout') for result in report['checks']) or report.get('metrics', {}).get('status') == 'error'
    print(json.dumps({'report': str(output/'report.json'), 'failed': failed}), flush=True)
    return int(failed)

if __name__ == '__main__':
    raise SystemExit(main())
