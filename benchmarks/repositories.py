"""Native historical-repository pilot with reference controls and local models only."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import matched

CASES = json.loads(Path(__file__).with_suffix('.json').read_text())


def validate_cases(cases):
    names = set()
    for case in cases:
        if not re.fullmatch(r'[a-z0-9-]+', case['name']) or case['name'] in names:
            raise ValueError('Repository task names must be unique simple identifiers')
        names.add(case['name'])
        if not re.fullmatch(r'https://github\.com/[\w-]+/[\w.-]+\.git', case['repository']):
            raise ValueError('Repository tasks require an explicit HTTPS GitHub repository')
        if not all(re.fullmatch(r'[0-9a-f]{40}', case[key]) for key in ['base', 'reference']):
            raise ValueError('Repository revisions must be full commit hashes')
        if (not case['prompt'].strip() or not case['tests']
                or any(Path(p).is_absolute() or '..' in Path(p).parts for p in case['tests'])):
            raise ValueError('A task requires a prompt and relative test targets')


def behavior(name):
    if name.startswith('click-'):
        import click
        from click.testing import CliRunner
        runner = CliRunner()
        if name == 'click-envvar-help':
            for value in [None, '', []]:
                option = click.Option(['--region'], envvar=value, show_envvar=True)
                command = click.Command('sample', params=[option])
                for prefix in [None, 'SERVICE']:
                    result = runner.invoke(command, ['--help'], auto_envvar_prefix=prefix)
                    assert result.exit_code == 0, result.output
                    assert ('SERVICE_REGION' in result.output) == bool(prefix), result.output
            for names in [['SERVICE_REGION', 'REGION'], ('SERVICE_REGION', 'REGION')]:
                option = click.Option(['--region'], envvar=names, show_envvar=True, required=True)
                result = runner.invoke(click.Command('sample', params=[option]))
                assert result.exit_code == 2 and "(env var: 'SERVICE_REGION', 'REGION')" in result.output, result.output
        else:
            parameters = [
                (['--help'], click.Argument(['help']), ['value']),
                (['--assist'], click.Option(['--mode', 'assist']), ['--mode', 'value']),
            ]
            for flags, parameter, arguments in parameters:
                command = click.Command(
                    'sample', params=[parameter],
                    context_settings={'help_option_names': flags},
                    callback=lambda **values: click.echo(next(iter(values.values()))),
                )
                result = runner.invoke(command, arguments)
                assert result.exit_code == 0 and result.output == 'value\n', result.output
                result = runner.invoke(command, flags)
                assert result.exit_code == 0 and 'Show this message' in result.output, result.output
            command = click.Command(
                'sample', params=[click.Option(['--help'], default='original')],
                callback=lambda help: click.echo(help),
            )
            result = runner.invoke(command, ['--help', 'custom'])
            assert result.exit_code == 0 and result.output == 'custom\n', result.output
    else:
        from datetime import timedelta
        import humanize
        assert humanize.naturaltime(timedelta(days=-800000)) == '2,192 years from now'
        assert humanize.precisedelta(timedelta(days=-800000)) == '2,191 years, 9 months and 10 days'
        assert humanize.naturaltime(timedelta(seconds=12)) == '12 seconds ago'
        assert humanize.precisedelta(timedelta(seconds=61)) == '1 minute and 1 second'


def grade(case):
    import pytest
    sys.path.insert(0, str(Path.cwd() / 'src'))
    existing = pytest.main(['-q', '-c', 'pyproject.toml', '-p', 'no:cacheprovider', '--confcutdir=tests', *case['tests']])
    if existing != 0:
        return 2
    behavior(case['name'])
    return 0


def snapshot(source, revision, destination, humanize=False):
    data = subprocess.check_output(['git', '-C', str(source), 'archive', revision], timeout=120)
    destination.mkdir(parents=True)
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(destination, filter='data')
    if humanize:
        (destination / 'src/humanize/_version.py').write_text('__version__ = "0.0.0"\n')
    return hashlib.sha256(data).hexdigest()


def control(case, task, folder):
    home, temporary = folder / 'home', folder / 'tmp'
    home.mkdir(parents=True)
    temporary.mkdir()
    command = matched.sandbox(task, home, temporary, Path(sys.executable).resolve(), grading=True)
    command += [sys.executable, str(Path(__file__).resolve()), '--grade', case['name']]
    code, elapsed = matched.run_process(
        command, task, matched.environment(home, temporary),
        folder / 'stdout.log', folder / 'stderr.log', 60,
    )
    return {'exit_code': code, 'seconds': elapsed}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path)
    parser.add_argument('--pikachu', type=Path)
    parser.add_argument('--model')
    parser.add_argument('--output', type=Path)
    parser.add_argument('--controls-only', action='store_true')
    parser.add_argument('--grade', choices=[c['name'] for c in CASES], help=argparse.SUPPRESS)
    args = parser.parse_args()
    validate_cases(CASES)
    if args.grade:
        return grade(next(c for c in CASES if c['name'] == args.grade))
    if (sys.platform != 'darwin' or not args.output
            or not args.controls_only and not (args.binary and args.model)):
        parser.error('Provide a new output directory, native Mac binary and local model, or --controls-only')
    import pytest
    import freezegun
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    record = {
        'scope': 'Three historical bugs in two public repositories; native diagnostic pilot, not a leaderboard or held-out score',
        'paid_model_calls': 0,
        'limits': {'seconds': 180, 'requests': 20, 'attempts': 1},
        'cases': CASES, 'controls': [], 'trials': [], 'sources': {},
        'environment': subprocess.check_output([sys.executable, '-m', 'pip', 'freeze'], text=True).splitlines(),
        'test_tools': {'pytest': pytest.__version__, 'freezegun': freezegun.__version__},
        'notes': [
            'Parent and upstream production-fix controls must fail/pass before model calls.',
            'Original tests are preserved and selected upstream test modules run alongside independent API assertions.',
            'Reference commits, snapshots and control outputs are siblings denied to the agent by the native sandbox.',
            'Humanize receives a generated version metadata module, identically for broken, reference and model workspaces.',
            'No container, paid API, device OS, public-suite score or comparative superiority is claimed.',
        ],
    }
    def save():
        (output / 'report.json').write_text(json.dumps(record, indent=2) + '\n')
    save()
    snapshots = {}
    for case in CASES:
        source = output / '.sources' / case['repository'].split('/')[-1][:-4]
        if not source.exists():
            source.parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(
                ['git', 'clone', '--filter=blob:none', '--no-checkout', case['repository'], str(source)],
                check=True, capture_output=True, timeout=180,
            )
        base = output / '.snapshots' / case['name']
        archive_hash = snapshot(source, case['base'], base, case['name'].startswith('humanize'))
        snapshots[case['name']] = base
        record['sources'][case['name']] = {'base_archive_sha256': archive_hash}
        reference = output / '.controls' / case['name'] / 'reference' / 'task'
        snapshot(source, case['base'], reference, case['name'].startswith('humanize'))
        patch = subprocess.check_output(['git', '-C', str(source), 'diff', case['base'], case['reference'], '--', 'src/'])
        subprocess.run(['git', 'apply', '-'], cwd=reference, input=patch, check=True, capture_output=True)
        broken = control(case, base, output / '.controls' / case['name'] / 'broken')
        fixed = control(case, reference, reference.parent)
        record['controls'].append({'case': case['name'], 'broken': broken, 'reference': fixed})
        save()
        if broken['exit_code'] != 1 or fixed['exit_code'] != 0:
            raise RuntimeError(f'Control failed for {case["name"]}; model calls have not started')
    if args.controls_only:
        return 0
    model = matched.local_model(args.model)
    binaries = {'osmogrep': args.binary.resolve(strict=True)}
    if args.pikachu:
        binaries['pikachu'] = args.pikachu.resolve(strict=True)
    record.update(
        model=model, binaries={name: matched.digest(binary) for name, binary in binaries.items()},
        runner_sha256=matched.digest(Path(__file__).resolve()),
        shared_runner_sha256=matched.digest(ROOT / 'benchmarks/matched.py'),
    )
    for index, case in enumerate(CASES):
        test_command = 'PYTHONPATH=src ' + shlex.join([sys.executable, '-m', 'pytest', '-q', *case['tests']])
        prompt = case['prompt'] + f'\nExisting tests can run with `{test_command}`. Do not change existing tests or test configuration.'
        task = (case['name'], {}, prompt, None)
        order = list(binaries) if index % 2 == 0 else list(reversed(binaries))
        for name in order:
            row = matched.trial(
                name, binaries[name], task, 1, output, model, 180, 20,
                snapshot=snapshots[case['name']],
                grade_command=[sys.executable, str(Path(__file__).resolve()), '--grade', case['name']],
            )
            record['trials'].append(row)
            save()
            print(json.dumps(row), flush=True)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
