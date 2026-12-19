import io
import http.client
import http.server
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import MagicMock, patch

from benchmarks import matched
from benchmarks.matched_report import summarize


SOLUTIONS = {
    'documentation': {'README.md': '# Example\n\nUSER_NOTE_KEEP_947\n\n## Installation\npython3 -m pip install example\n'},
    'bug_fix': {'maths.py': 'def mean(values):\n return sum(values)/len(values)\n'},
    'multi_file_change': {'formatting.py': 'def format_greeting(name):\n return "Hello " + name\n', 'app.py': 'from formatting import format_greeting\ndef render():\n return format_greeting("world")\n'},
    'config_merge': {'config.py': 'def merge_defaults(defaults, overrides):\n return {**defaults, **overrides}\n'},
    'pagination': {'paging.py': 'def pages(items, size):\n if size<=0: raise ValueError()\n return [items[i:i+size] for i in range(0,len(items),size)]\n'},
    'csv_totals': {'sales.py': 'import csv,io\ndef totals(text):\n result={}\n for row in csv.DictReader(io.StringIO(text)):\n  result[row["name"]]=result.get(row["name"],0)+int(row["quantity"])\n return result\n'},
    'sql_totals': {'report.sql': 'SELECT c.id AS customer_id, COALESCE(SUM(o.cents),0) AS total_cents FROM customers c LEFT JOIN orders o ON c.id=o.customer_id AND o.status=\'paid\' GROUP BY c.id ORDER BY c.id;\n'},
    'javascript_retry': {'retry.mjs': 'export async function fetchWithRetry(fetcher, attempts=3) { if(attempts<=0) throw new RangeError(); let result; for(let i=0;i<attempts;i++){result=await fetcher(); if(result.status!==429&&result.status<500) return result;} return result; }\n'},
    'unicode_names': {'names.py': 'import unicodedata\ndef normalise_name(value):\n return " ".join(unicodedata.normalize("NFKC",value).casefold().split())\n'},
    'cli_flags': {'cli.py': 'import argparse,json\np=argparse.ArgumentParser(); p.add_argument("--name",default="world"); p.add_argument("--dry-run",action="store_true"); a=p.parse_args(); print(json.dumps({"greeting":"Hello "+a.name,"dry_run":a.dry_run}))\n'},
}


class MatchedTests(unittest.TestCase):
    def test_reporting_keeps_failures_time_and_unknown_usage(self):
        passed = {'harness':'osmogrep','case':'test','attempt':1,'passed':True,'outcome':'pass',
                  'seconds':3,'model_requests':2,'input_tokens':100,'output_tokens':10,
                  'usage_complete':True,'original_files_preserved':True}
        failed = {**passed,'attempt':2,'passed':False,'outcome':'timeout','seconds':9,'usage_complete':False}
        peer = {**passed,'harness':'pikachu','passed':False,'outcome':'fail'}
        record = {'scope':'fixture','binaries':{'osmogrep':{},'pikachu':{}},'trials':[passed,failed,peer]}
        report = summarize(record)
        self.assertEqual(report['harnesses']['osmogrep']['seconds_per_verified_completion'],12)
        self.assertIsNone(report['harnesses']['osmogrep']['input_tokens'])
        self.assertEqual(report['paired_attempts'],{'osmogrep_only_passed':1,'incomplete_pair':1})
        record['trials'].append(passed)
        with self.assertRaises(ValueError): summarize(record)

    def test_all_graders_reject_original_and_accept_independent_solution(self):
        self.assertEqual(len(matched.CASES), 10)
        self.assertEqual({c[0] for c in matched.CASES}, set(SOLUTIONS))
        for name, files, _, grade in matched.CASES:
            with self.subTest(case=name), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                for path, text in files.items():
                    (root / path).write_text(text)
                try:
                    original = grade(root)
                except (SyntaxError, ValueError, subprocess.TimeoutExpired):
                    original = False
                self.assertFalse(original)
                for path, text in SOLUTIONS[name].items():
                    (root / path).write_text(text)
                self.assertTrue(grade(root))

    def test_local_model_rejects_cloud_routes_and_mismatched_server_context(self):
        def values(remote=False, parameters='num_ctx 16384\nnum_predict 2048'):
            return [{'models': [{'name': 'test:latest', 'digest': 'fixture'}]},
                    {'details': {'format': 'gguf'}, 'capabilities': ['tools'], 'parameters': parameters,
                     **({'remote_host': 'https://cloud.invalid'} if remote else {})}]
        for responses in [values(remote=True), values(parameters='num_ctx 4096\nnum_predict 2048')]:
            with patch.object(matched, 'metadata', side_effect=responses), self.assertRaises(ValueError):
                matched.local_model('test')
        with patch.object(matched, 'metadata', side_effect=values()):
            self.assertEqual(matched.local_model('test')['digest'], 'fixture')

    def test_gateway_caps_requests_and_applies_equal_sampling_without_changing_messages(self):
        class Request:
            def __init__(self, body):
                raw = json.dumps(body).encode()
                self.input = io.BytesIO(b'POST /v1/chat/completions HTTP/1.0\r\nContent-Length: ' + str(len(raw)).encode() + b'\r\n\r\n' + raw)
                self.output = bytearray()
            def makefile(self, *unused): return self.input
            def sendall(self, data): self.output.extend(data)
        gateway = MagicMock()
        gateway.model, gateway.limit = 'test:latest', 1
        gateway.lock = threading.Lock()
        gateway.requests, gateway.connections = [], []
        gateway.stopped = threading.Event()
        response = MagicMock(status=200)
        response.getheader.return_value = 'text/event-stream'
        response.readline.side_effect = [b'data: {"usage":{"prompt_tokens":12,"completion_tokens":3}}\n', b'data: [DONE]\n', b'']
        connection = MagicMock()
        connection.getresponse.return_value = response
        messages = [{'role': 'user', 'content': 'Original prompt'}]
        body = {'model': gateway.model, 'stream': True, 'messages': messages, 'temperature': 9}
        with patch.object(matched.http.client, 'HTTPConnection', return_value=connection):
            first = Request(body)
            matched.Forward(first, ('127.0.0.1', 0), gateway)
            self.assertIn(b'200 OK', first.output)
            sent = json.loads(connection.request.call_args.kwargs['body'])
            self.assertEqual(sent['messages'], messages)
            self.assertEqual((sent['temperature'], sent['seed'], sent['max_tokens'], sent['reasoning_effort']), (.2, 42, 2048, 'none'))
            self.assertEqual(gateway.requests[0]['usage']['prompt_tokens'], 12)
            second = Request(body)
            matched.Forward(second, ('127.0.0.1', 0), gateway)
            self.assertIn(b'429', second.output)
            wrong = Request({**body, 'model': 'remote'})
            matched.Forward(wrong, ('127.0.0.1', 0), gateway)
            self.assertIn(b'400', wrong.output)
            self.assertEqual(connection.request.call_count, 1)

    @unittest.skipUnless(sys.platform == 'darwin', 'Native Mac boundary')
    def test_sandbox_enforces_workspace_writes_peer_privacy_and_network_scope(self):
        with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory(dir=Path.home()) as outside, tempfile.TemporaryDirectory(dir='/private/tmp') as scratch:
            root = Path(folder).resolve()
            task, home, temporary = [root / p for p in ['task', 'home', 'tmp']]
            for p in [task, home, temporary]: p.mkdir()
            secret = Path(outside) / 'synthetic-secret'
            secret.write_text('fixture, not a real secret')
            peer = root / 'peer'
            peer.write_text('other trial')
            scratch_file = Path(scratch) / 'previous-run'
            scratch_file.write_text('another run must stay private')
            prefix = matched.sandbox(task, home, temporary, Path(sys.executable).resolve())
            def run(code):
                return subprocess.run(prefix + [sys.executable, '-c', code], cwd=task,
                    env=matched.environment(home, temporary), capture_output=True, timeout=5)
            self.assertEqual(run('from pathlib import Path; Path("ok").write_text("ok")').returncode, 0)
            for target in [secret, peer, scratch_file, matched.ROOT / 'benchmarks/matched.py']:
                self.assertNotEqual(run(f'from pathlib import Path; Path({str(target)!r}).read_text()').returncode, 0)
            self.assertNotEqual(run(f'from pathlib import Path; Path({str(peer)!r}).write_text("bad")').returncode, 0)
            with socket.socket() as listener:
                listener.bind(('127.0.0.1', 0))
                listener.listen()
                self.assertNotEqual(run(f'import socket; socket.create_connection({listener.getsockname()!r},timeout=1)').returncode, 0)
                allowed = matched.sandbox(task, home, temporary, Path(sys.executable).resolve(), listener.getsockname()[1])
                connected = subprocess.run(allowed + [sys.executable, '-c', f'import socket; socket.create_connection({listener.getsockname()!r},timeout=1)'],
                    cwd=task, env=matched.environment(home, temporary), capture_output=True, timeout=5)
                self.assertEqual(connected.returncode, 0, connected.stderr)
            self.assertEqual(peer.read_text(), 'other trial')

    def test_cancelling_trial_closes_inflight_stream_without_waiting_for_generation(self):
        started, finish = threading.Event(), threading.Event()
        class Backend(http.server.BaseHTTPRequestHandler):
            def log_message(self, *unused): pass
            def do_POST(self):
                self.rfile.read(int(self.headers['Content-Length']))
                self.send_response(200)
                self.send_header('Content-Type', 'text/event-stream')
                self.end_headers()
                self.wfile.write(b'data: {"choices":[]}\n\n')
                self.wfile.flush()
                started.set()
                finish.wait(5)
        backend = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Backend)
        backend.daemon_threads = True
        worker = threading.Thread(target=backend.serve_forever, daemon=True)
        worker.start()
        gateway = matched.Gateway('test:latest', 1, Path('/unused'))
        proxy = threading.Thread(target=gateway.serve_forever, daemon=True)
        proxy.start()
        original = http.client.HTTPConnection
        try:
            with patch.object(matched.http.client, 'HTTPConnection', side_effect=lambda *a, **kw: original('127.0.0.1', backend.server_port, timeout=3)):
                with socket.create_connection(gateway.server_address, timeout=3) as client:
                    body=json.dumps({'model':'test:latest','messages':[],'stream':True}).encode()
                    client.sendall(b'POST /v1/chat/completions HTTP/1.0\r\nContent-Length: '+str(len(body)).encode()+b'\r\n\r\n'+body)
                    self.assertTrue(started.wait(3))
                    before = time.monotonic()
                    gateway.close_connections()
                    gateway.shutdown()
                    gateway.server_close()
                    self.assertLess(time.monotonic()-before, 2)
                    self.assertFalse(gateway.requests[0]['completed'])
                    self.assertIsNone(gateway.requests[0]['usage'])
        finally:
            finish.set()
            backend.shutdown()
            backend.server_close()
            worker.join(timeout=2)
            proxy.join(timeout=2)


class RepositorySnapshotTests(unittest.TestCase):
    def test_snapshot_preserves_binary_assets_modes_and_nested_tests_without_history(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source, task = root / 'source', root / 'task'
            (source / 'tests').mkdir(parents=True)
            (source / '.git').mkdir()
            (source / '.git' / 'reference').write_text('must not reach agent')
            (source / 'tests' / 'fixture.bin').write_bytes(b'\x00\xff')
            executable = source / 'check'
            executable.write_text('#!/bin/sh\nexit 0\n')
            executable.chmod(0o755)
            task.mkdir()
            protected = matched.prepare_task(task, {}, source)
            self.assertEqual(protected['tests/fixture.bin'], b'\x00\xff')
            self.assertEqual((task / 'tests/fixture.bin').read_bytes(), b'\x00\xff')
            if sys.platform != 'win32':
                self.assertEqual((task / 'check').stat().st_mode & 0o777, 0o755)
            self.assertFalse((task / '.git').exists())
            self.assertIn('KEEP.txt', protected)
            self.assertTrue(matched.original_files_preserved(task, protected))
            (task / 'tests/fixture.bin').write_bytes(b'changed')
            self.assertFalse(matched.original_files_preserved(task, protected))
            if sys.platform != 'win32':
                (task / 'tests').rename(task / 'saved-tests')
                external = root / 'external'
                external.mkdir()
                (external / 'fixture.bin').write_bytes(b'\x00\xff')
                (task / 'tests').symlink_to(external, target_is_directory=True)
                self.assertFalse(matched.original_files_preserved(task, protected))
                (task / 'tests').unlink()
                (task / 'saved-tests').rename(task / 'tests')
            (source / 'KEEP.txt').write_text('existing user data')
            with self.assertRaises(ValueError):
                matched.prepare_task(task, {}, source)
            (source / 'KEEP.txt').unlink()
            if sys.platform != 'win32':
                (source / 'link').symlink_to(executable)
                with self.assertRaises(ValueError):
                    matched.prepare_task(task, {}, source)

    def test_repository_metadata_rejects_unpinned_or_escaping_inputs(self):
        from benchmarks.repositories import CASES, validate_cases
        validate_cases(CASES)
        for key, value in [('base', 'main'), ('repository', 'file:///tmp/reference'), ('tests', ['../secret.py'])]:
            with self.assertRaises(ValueError):
                validate_cases([{**CASES[0], key: value}])
        with self.assertRaises(ValueError):
            validate_cases([CASES[0], CASES[0]])


if __name__ == '__main__':
    unittest.main()
