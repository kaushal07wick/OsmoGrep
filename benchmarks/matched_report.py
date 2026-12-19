"""Summarize a matched pilot without discarding failed or incomplete attempts."""
import argparse
from collections import Counter
import json
from pathlib import Path


def summarize(record):
    trials = record['trials']
    labels = list(record['binaries'])
    seen = set()
    for trial in trials:
        key = (trial['harness'], trial['case'], trial['attempt'])
        if trial['harness'] not in labels or key in seen:
            raise ValueError('Unknown harness or duplicate trial; refusing to inflate the sample')
        seen.add(key)
    results = {}
    for label in labels:
        rows = [r for r in trials if r['harness'] == label]
        passed = sum(r['passed'] is True for r in rows)
        complete_usage = bool(rows) and all(r['usage_complete'] is True for r in rows)
        seconds = sum(r['seconds'] for r in rows)
        results[label] = {'attempts': len(rows), 'passed': passed,
            'outcomes': dict(Counter(r['outcome'] for r in rows)),
            'seconds_all_attempts': seconds,
            'seconds_per_verified_completion': seconds / passed if passed else None,
            'model_requests': sum(r['model_requests'] for r in rows),
            'input_tokens': sum(r['input_tokens'] for r in rows) if complete_usage else None,
            'output_tokens': sum(r['output_tokens'] for r in rows) if complete_usage else None,
            'attempts_with_incomplete_usage': sum(not r['usage_complete'] for r in rows),
            'original_file_preservation_failures': sum(not r['original_files_preserved'] for r in rows)}
    paired = Counter()
    if len(labels) == 2:
        by_pair = {}
        for trial in trials:
            by_pair.setdefault((trial['case'], trial['attempt']), {})[trial['harness']] = trial['passed'] is True
        for pair in by_pair.values():
            if len(pair) != 2:
                paired['incomplete_pair'] += 1
            elif all(pair.values()):
                paired['both_passed'] += 1
            elif not any(pair.values()):
                paired['both_failed'] += 1
            else:
                paired[next(label for label in labels if pair[label]) + '_only_passed'] += 1
    return {'scope': record['scope'], 'harnesses': results, 'paired_attempts': dict(paired),
            'interpretation': 'Authored diagnostic tasks, repeated on one local model. Repeats share tasks and are not independent repository samples. No general superiority or API-dollar saving is established.'}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('report', type=Path)
    args = parser.parse_args()
    print(json.dumps(summarize(json.loads(args.report.read_text())), indent=2))


if __name__ == '__main__':
    main()
