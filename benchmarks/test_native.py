import unittest
from pathlib import Path
from unittest.mock import patch
from benchmarks.native import cpu_seconds, isolated_environment, summary

class NativeBenchmarkTests(unittest.TestCase):
    def test_cpu_time_uses_day_and_clock_units(self):
        self.assertEqual(cpu_seconds('02:03.50'), 123.5)
        self.assertEqual(cpu_seconds('1-02:03:04.50'), 93784.5)

    def test_summary_preserves_outliers_and_sample_count(self):
        result = summary([1, 2, 3, 4, 200])
        self.assertEqual(result['samples'], 5)
        self.assertEqual(result['p50'], 3)
        self.assertEqual(result['p95'], 200)
        self.assertEqual(summary(list(range(1, 21)))['p95'], 19)
        self.assertEqual(result['values'], [1, 2, 3, 4, 200])

    def test_native_probes_cannot_inherit_provider_secrets_or_proxies(self):
        with patch.dict('os.environ', {'OPENAI_API_KEY': 'synthetic-secret', 'HTTPS_PROXY': 'https://unexpected.invalid', 'PATH': '/bin'}):
            environment = isolated_environment(Path('/tmp/fixture-home'))
        self.assertNotIn('OPENAI_API_KEY', environment)
        self.assertNotIn('HTTPS_PROXY', environment)
        self.assertEqual(environment['OSMOGREP_BASE_URL'], 'http://127.0.0.1:1/v1')
        self.assertEqual(environment['HOME'], '/tmp/fixture-home')

if __name__ == '__main__':
    unittest.main()
