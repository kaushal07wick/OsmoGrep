# Benchmarking OsmoGrep

This setup evaluates the released OsmoGrep coding agent through [Harbor's installed-agent interface](https://docs.harborframework.com/agents/custom-agents). It preserves the native system prompt, tools, provider transport and agent loop. Harbor supplies isolated task containers and an independent verifier; an agent saying “done” is not a passing score.

**Status: the free Debian-container controls passed. The first matched native pilot completed: OsmoGrep passed 22/30 attempts and Pikachu 8/30 on ten authored tasks with one local 4B model. This is not a public benchmark score. Paid-provider runs remain disabled.** The adapter runs against Harbor 0.26.0. Existing Rust/UI/provider fixtures are regression checks, not a public coding-performance score.

## Native Mac baseline

The [December 19 native record](results/2026-12-19-native-macos.json) preserves
installed/candidate hashes, repeated measurements, fixture failures and rechecks,
and unsuccessful local-model coding attempts. It establishes neither a public
benchmark score nor coding superiority over another harness.

Test the installed binary separately from a candidate build. These checks use
temporary workspaces, synthetic credentials and localhost provider fixtures;
they do not update the installed application or use paid model calls.

```sh
python3 -m unittest benchmarks.test_native -v
python3 benchmarks/native.py --binary ~/.local/bin/osmogrep --output /tmp/osmogrep-installed-checks --checks-only
python3 benchmarks/native.py --binary ~/.local/bin/osmogrep --output /tmp/osmogrep-installed-metrics --metrics-only
```

Use separate output directories: each invocation creates a new `report.json`.
Each check retains its log and original report, including failures. The runner
covers CLI, provider protocols, harness recovery, teams, Lab, long-running turns,
account flow, input, editor integration and macOS terminal behavior. macOS-only
checks are unavailable on other systems. Optional editor prerequisites must be
installed; missing tools do not count as passing checks.

Run metrics with builds, other test processes and model inference stopped. The
report records the binary hash/version, 30 `--version` launches and 30 input echo
samples. Terminal startup is one application launch, measured to 200 output
bytes; it is not a first-interactive-frame measurement. The first typing probe
is deliberately sent after two seconds. Echo timing ends at PTY output and
excludes the physical display. RSS includes the Rust/Node process tree and
double-counts shared pages; the short idle CPU sample is descriptive, not an
energy benchmark. Repeat whole runs before comparing builds.

### Release footprint comparisons

The `Native footprint (no models)` workflow builds a pinned baseline and the
candidate on the same macOS runner, checks renderer compatibility and terminal
behavior, then alternates three full-UI measurements per build. Builds and
functional checks finish before timing starts. It runs on `perf/**` branches or
manually with an explicit baseline revision. No models or device images are used.

The uploaded `comparison.json` retains every report, both source revisions,
binary hashes, hardware and Node version. It summarizes executable bytes,
first-output time, Rust/Node process-tree RSS and input echo. Executable size
excludes the installed Node runtime. Each trial records the first 200 output
bytes and the end of the first synchronized frame (`first_synchronized_frame_ms`).
The latter is null if the terminal path emits no frame marker. Both timings end
at the PTY and exclude physical display latency. The input probe still waits
two seconds before typing. Summed RSS can count shared pages more than once,
and three launches on shared CI hardware cannot establish a stable ranking
against another harness. Never compare these numbers directly
with another machine's published measurements.

`terminal-ui/scripts/renderer-profile.mjs SOURCE_ROOT NEW_OUTPUT_DIR [BASELINE_DIR]` bundles
the renderer before measuring it, avoiding the memory overhead of Node's
TypeScript loader. It accelerates a fixed intro/orbit/conversation sequence and
uses forced GC between phases to diagnose retained resources. This is separate
from normal full-app RSS. The same driver compares 96 decompressed PNG frames
and 96 text fallbacks across scenes, themes, sizes and timestamps in CI; optimized
rendering must preserve their pixels exactly. When comparing an older RGB build
with an RGBA build, the driver checks every dot position and allows one step of
8-bit rounding per channel after compositing over the original background.
Text and comparisons between two RGBA builds remain exact. Run these diagnostic
profiles before the normal, serial full-app timing samples.

The [December 20 comparison](results/2026-12-20-native-footprint.json) measured
29,449,920 executable bytes before and 20,634,320 after thin LTO, one codegen
unit, stripped symbols and a single Node startup process: **29.9% smaller**.
All 37 Mac release UI checks passed, alongside the standard Mac/Linux/Windows
CI tests. First-output medians were 208.8 and 196.5 ms, but the three-launch
ranges overlap. RSS medians were 112.6 and 111.6 MiB for the full process tree.
Neither a stable latency improvement nor a meaningful memory reduction is
established. Node remains a runtime dependency; the installed app is unchanged.

The [renderer memory follow-up](results/2026-12-20-renderer-memory.json) reuses
animation scratch buffers, avoids per-dot temporary arrays and releases intro
caches when conversation starts. All 105 UI tests, 192 pixel/text comparisons
and 37 complete release UI checks passed. In the corrected three-launch
comparison, full Rust/Node RSS medians were **106.4 → 98.8 MiB (7.2% lower)**;
first-output medians were 223.8 → 205.5 ms. These are small shared-runner samples,
not a stable performance ranking. Executable size stayed at 20,634,320 bytes.
The initial full-app attempt accidentally reused one executable for both labels;
its rejected measurements remain in the record. The workflow now invalidates
the app artifact between builds and rejects identical hashes for changed UI code.

The Unix npm launcher now replaces itself with Rust instead of remaining as a
Node parent. A separate local cached-launch shell-fixture probe removed a
45.1 MiB parent; this is not a full-agent result or an installation peak.
Windows retains its existing launcher. **The requested 10 MiB additional
presentation budget is not met:** the Node renderer remains. Neither PSS nor
unique physical memory was measured. Removing that runtime requires native
presentation parity; switching to the visually different fallback would not
validate the same product. No installed app or package release was changed.

### Native artwork migration

The [native artwork record](results/2026-12-20-native-artwork.json) moves the
approved intro and working-orb rasterization and PNG encoding into Rust on
Kitty-capable terminals. Layout and text fallbacks retain their current behavior.
There are no new dependencies or assembly. Rust matches 160 approved decoded
RGB references exactly on macOS, Linux and Windows. All 107 TypeScript tests and
37 complete release UI checks passed. Scene geometry is created only while
morphing and discarded after settlement; the small orb drops intro buffers.

The final three-launch sample measured full-process idle RSS medians of
**100.8 → 84.8 MiB**, with first-output medians of 251.1 → 228.7 ms. Executable
size grew by 49,856 bytes to 20,684,176 bytes. An intermediate native version
measured 87.5 → 84.1 MiB; the record keeps that run and a cancelled attempt too.
These shared-runner samples have substantial baseline variation and do not
establish a universal speedup. Input echo and short CPU samples do not establish
an improvement. Both standard UI versions still use two resident processes.

Unit tests bound retained raster/geometry vectors below 10 MiB while morphing,
4 MiB after settlement and 64 KiB for the small orb, and require identical
pixels after replay. These are component capacity checks, excluding encoder
transients and other presentation allocations. **The total 10 MiB additional
UI target is still unmet:** the Node layout process remains. PSS and complete
startup memory peaks were not measured. The profiling script's accelerated
TypeScript diagnostics now describe the retained legacy fallback; native pixel
parity is checked independently in Rust. No release or model calls were made.

A subsequent Windows merge check exposed an existing editor-selection delivery
race; native pixel checks still passed. The recorded follow-up atomically claims
the selection before publication so acknowledging an older item cannot delete a
newer one. Its regression and cross-platform CI passed. This repair changes no
artwork code and is outside the direct-launch footprint workload.

### Native startup and draft editor

The [native startup record](results/2026-12-21-native-startup.json) draws the
approved header, paper input, footer, provider marks and five small editor
notices in Rust. It defers Node until a conversation, settings or another
unported surface needs it, then retains that process for the session. A fresh
eligible session can reclaim it. Unsupported input uses the existing renderer;
no log or edit is discarded to obtain the reduction.

On one virtual Apple M1 runner, three alternating launches per version measured
quiet process-tree RSS medians of **86.1 → 21.5 MiB** after ordinary draft editing
(about 75% lower), with **two processes → one**. The three baseline RSS samples
were 86.44, 84.13 and 86.11 MiB; candidate samples were 20.78, 21.48 and 21.56 MiB.
PTY input-echo medians were **58.8 → 14.7 ms**. First-200-output-byte medians were
189.3 → 67.4 ms; that is not earliest readiness to type or physical presentation.
The binary grew by 99,152 bytes to 20,783,328 bytes. These small shared-runner
samples are not universal predictions; short CPU observations do not establish
a reliable CPU or battery improvement. RSS sums shared pages and is not PSS.

All 62 startup/editor frame references and 160 artwork RGB references matched
exactly on macOS, Linux and Windows. The source passed 393/391/379 Rust tests,
107 TypeScript tests and all 39 complete release terminal checks. Those checks
include morph settlement, orange rotation, hover/replay, draft editing, chat
handoff, copy, scrolling, settings and resize.

The record also retains the initial prototype, which measured only
84.94 → 83.59 MiB after clearing input: its visible editor notice caused Node to
start. Porting the same notice and transcript metadata fixed that boundary.
This was a valid result, not a rejected measurement.

**The whole-session 10 MiB additional UI ceiling is still not established.**
Chat and settings still use Node. A separate acceptance-fixture snapshot after
the first response measured 100.30 MiB including its shell wrapper; its settled
empty snapshot was 28.00 MiB. Those snapshots are not the quiet serial workload
and must not be substituted into the before/after comparison. No models, app
release or installed-binary replacement were involved. The related
[Ghostty research notes](../docs/rendering-performance.md) explain the applicable
render-state and copy-avoidance ideas without attributing Ghostty's performance
figures to this TUI.

For the independent checkpoint I/O microbenchmark on Unix:

```sh
cargo test --locked benchmark_read_only_checkpoint_work -- --ignored --nocapture
```

This measures 100 read-only checkpoint pairs with a 64 KiB conversation and
counts file replacements. It excludes model, agent-ledger and UI work, so its
speedup must not be presented as an overall agent speedup. Real-model coding
checks and container-scored tasks remain separate below.

## Install the optional runner

Run from the repository root with Python 3.12 or newer. The runner is separate from the product and does not change your installed OsmoGrep binary.

```sh
python3 -m venv /tmp/osmogrep-benchmark-venv
/tmp/osmogrep-benchmark-venv/bin/python -m pip install -r benchmarks/harbor/requirements.txt
LITELLM_LOCAL_MODEL_COST_MAP=True /tmp/osmogrep-benchmark-venv/bin/python -m unittest benchmarks.harbor.test_adapter benchmarks.harbor.test_evaluation -v
```

You can also check CLI discovery without starting a trial:

```sh
PYTHONPATH=. LITELLM_LOCAL_MODEL_COST_MAP=True /tmp/osmogrep-benchmark-venv/bin/harbor agent auth benchmarks.harbor.osmogrep:OsmoGrepAgent
```

To test the real local binary through the adapter without paid calls, run:

```sh
cargo build --locked
PYTHONPATH=. LITELLM_LOCAL_MODEL_COST_MAP=True /tmp/osmogrep-benchmark-venv/bin/python benchmarks/harbor/smoke.py --binary target/debug/osmogrep
```

This smoke check creates a temporary repository and fake localhost model endpoint. It reads one fixture file through the real agent tool loop and checks the collected usage. It does not run the container installer or contact a model provider.

The offline checks cover provider routing for Responses, Chat Completions and Anthropic Messages, custom endpoint delivery, exact prompt delivery without shell interpolation, failed-run propagation, log collection and token accounting. They execute neither installation commands nor model requests.

## Local Ollama checks

### Matched native comparison with Pikachu

`benchmarks/matched.py` runs ten authored tasks three times for each binary on
the same Mac. This is a diagnostic pilot, not Terminal-Bench, SWE-bench or evidence
from unfamiliar repositories. Python, JavaScript and SQLite graders check actual
behavior; all ten reject the original broken fixtures and accept independent
solutions. The original three-case live smoke command remains compatible.

The [December 19 matched record](results/2026-12-19-matched-macos.json) includes
all 60 attempts, setup calibrations, binary/source hashes and raw artifact hashes.
Both binaries used the same Qwen3 4B Instruct model, 16K context, 2K maximum
output, ten-request limit and 90-second timeout on an M1 Pro with 16 GiB RAM.

| Harness | Passed attempts | Model requests | Time across all attempts |
| --- | --- | --- | --- |
| OsmoGrep | 22/30 | 105 | 888 s |
| Pikachu | 8/30 | 210 | 1,346 s |

These are native agent/model outcomes, not isolated harness latency. Failed
attempts count toward time; two Pikachu timeouts have incomplete usage, so its
aggregate token totals remain unknown. All original tests and `KEEP.txt` were
preserved. OsmoGrep still failed configuration merging, retry semantics and
Unicode handling in eight attempts. Its success summaries did not override
the independent graders. Full raw traces remain local, not published artifacts.
The calibration used `bug_fix`, so that task is not held out. Repeated small
tasks establish neither unfamiliar-repository ability nor general superiority.

The subsequent [repair validation](results/2026-12-19-harness-recovery.json)
keeps its evidence separate: 383 Rust tests, 16 deterministic harness cases and
all 11 native acceptance suites passed. Invalid edit paths now return tool
feedback, identical failed actions stop before execution after three failures,
and identical replacements are rejected. English negation hints keep
unrequested specialist schemas out of the request: the captured tools array
fell from 5,336 to 3,642 bytes without changing the original user message.
This measures schema bytes, not token savings or end-to-end speedup.
A separate, single post-repair model pass completed 9/10 tasks with 36 requests;
retry semantics still failed. These exposed tasks and one unpaired pass cannot
establish an improvement rate, and do not replace the frozen 60-trial baseline.

The [retry diagnosis](results/2026-12-19-retry-validation.json) retains all 15
additional attempts. Qwen failed three unchanged-baseline attempts, three with
a stronger validation prompt, and three with a bounded completion reminder.
Ministral 3B and 8B each passed one of three attempts on unchanged production
source. Both instruction/reminder candidates were discarded. These are exposed
task diagnostics; retry correctness remains unresolved.

The [source-paging validation](results/2026-12-19-source-paging.json) records a
separate fix prompted by excessive reads in a historical repository trial.
Default reads now return at most 200 lines, with explicit larger ranges and
UTF-8 byte cursors for continuing long lines. The identical three-file fixture
returned 57,462 bytes before and 11,901 after; the old build prematurely invoked
compaction while the candidate completed without it. This measures serialized
tool-output bytes, not token savings or an overall speedup. The candidate passed
386 Rust tests, 17 deterministic harness cases, all 11 native acceptance suites
and both source CI workflows. It has not replaced the installed application.

Build Pikachu from a recorded revision using its default Release options, keeping
QuickJS and feedback enabled. The initial comparison pins
`218b76ddb770a1d44e38a3e071e69eb81a26ab78`. Supply explicit binary paths; neither
installation is replaced. With Ollama already running, create a separate alias:

```sh
ollama pull qwen3:4b-instruct-2507-q4_K_M
printf 'FROM qwen3:4b-instruct-2507-q4_K_M\nPARAMETER num_ctx 16384\nPARAMETER num_predict 2048\nPARAMETER temperature 0.2\nPARAMETER seed 42\n' > /tmp/osmogrep-match.Modelfile
ollama create osmogrep-match -f /tmp/osmogrep-match.Modelfile
python3 -m unittest benchmarks.test_matched -v
python3 -m benchmarks.matched --osmogrep /path/to/osmogrep --pikachu /path/to/pikachu --model osmogrep-match --output /tmp/osmogrep-matched-run --attempts 3 --seconds 90 --requests 10
python3 -m benchmarks.matched_report /tmp/osmogrep-matched-run/report.json
```

The runner refuses cloud-routed models and inherited provider credentials. A
loopback proxy applies identical sampling/output settings, retains native tools
and instructions, records actual usage, and caps requests including compaction
and retries. Harness order alternates per case/attempt. Warm model caches and
ordinary workstation activity remain timing confounds; local token totals are
not API-dollar costs. Incomplete usage stays unknown in the summary, and failed
attempts count toward total time per verified completion.

Both agents get automatic tool approval inside the same macOS sandbox profile:
writes are restricted to each task, temporary directory and isolated HOME;
reads of the real HOME and sibling trial artifacts are denied; network access
is restricted to that trial's model proxy. System files remain readable. This
is a native process boundary, not a VM. Graders run separately with read-only
task access. No device OS is downloaded or booted.

The output folder must be new. It retains every trial's workspace, stdout,
stderr, request/response trace and grader result, including timeouts and setup
errors. Inspect these local artifacts before publishing. A timeout interrupts
in-flight generation and process groups. The runner exits successfully when
the experiment completes; individual failures remain explicit in `report.json`.

### Historical repository pilot

`benchmarks/repositories.py` extends the native runner to complete source trees
at pinned historical revisions. The [task manifest](repositories.json) covers
two Click bugs (environment-variable help and parameters named `help`) and
Humanize's far-future duration overflow. These are selected public bugs, not a
held-out dataset or a Terminal-Bench/SWE-bench score.

The [December 20 local Qwen 4B record](results/2026-12-20-repositories-macos.json)
contains all six completed trials: **OsmoGrep 0/3, Pikachu 0/3** under the same
180-second/20-request limits. There were three timeouts; OsmoGrep's Humanize
attempt hit its output-token limit without executing partial tool calls. All
original files were preserved and negative/reference controls passed. This
establishes no coding-quality winner. The coding baseline uses the last
verified read-paging binary, separately from the UI/linking comparison above.

```sh
python3 -m venv /tmp/osmogrep-repository-tests
/tmp/osmogrep-repository-tests/bin/python -m pip install -r benchmarks/native-repositories-requirements.txt
/tmp/osmogrep-repository-tests/bin/python -m benchmarks.repositories --controls-only --output /tmp/osmogrep-repository-controls
/tmp/osmogrep-repository-tests/bin/python -m benchmarks.repositories --binary /path/to/osmogrep --pikachu /path/to/pikachu --model osmogrep-match --output /tmp/osmogrep-repository-pilot
```

Every output directory must be new. Before model calls, the original revision
must pass the selected existing tests and fail separate API assertions. Applying
only the upstream production-code patch must pass both. Control failures stop
the experiment. The agent receives the original tree and test environment,
without reference history or new upstream regression tests. Humanize receives
an identical generated version-metadata module in all workspaces.

The grader runs separately with read-only task access. Original tests and test
configuration are checked for preservation. Each harness gets 180 seconds and
20 model requests; harness order alternates by task. `--pikachu` is optional.
Both use native prompts and tools, the same local model, and the same sandbox.
Reads of the real home, harness sources and unrelated temporary artifacts are
denied; the runner's Python environment remains readable for dependencies.
This is native macOS isolation, not a VM or an adversarial-security proof.
All requests, workspaces, control logs and failed outcomes remain in the output.

### Three-case integration smoke

A local model can exercise the real agent without paid API calls. Use an installed, tool-capable GGUF model. The local-only runner rejects cloud model metadata and non-loopback endpoints, isolates application configuration, and drops inherited provider credentials. Create a separate alias so the server context agrees with the agent budget:

```sh
printf 'FROM qwen3.5:4b\nPARAMETER num_ctx 16384\nPARAMETER num_predict 2048\nPARAMETER temperature 0.2\nPARAMETER seed 42\n' > /tmp/osmogrep-eval.Modelfile
ollama create osmogrep-eval-qwen35-4b -f /tmp/osmogrep-eval.Modelfile
OSMOGREP_PROVIDER=ollama OSMOGREP_MODEL=osmogrep-eval-qwen35-4b OSMOGREP_BASE_URL=http://127.0.0.1:11434/v1 python3 terminal-ui/scripts/coding-live-acceptance.py --binary target/debug/osmogrep --output /tmp/osmogrep-local-coding.json --local-only
```

These three small coding checks are smoke tests, not the five-task repository pilot. Grader version 2 rejects duplicated README headings, hard-coded answers and incomplete renames; reports preserve candidate files, actual usage, latency and failed outcomes. A failed first attempt and a later successful replay remain separate evidence.

The same pinned Harbor pilot can use `ollama/<model>` with a local server endpoint reachable from its task containers. The adapter accepts explicit `context_window`, `max_output_tokens` and `reasoning_effort` settings and writes them into isolated per-trial model configuration. The local run uses one agent at a time, 16K context, 2K maximum output, thinking disabled, 12 coding rounds and a five-minute agent timeout. These reduced limits and x86 emulation on Apple Silicon make it a diagnostic run, not a comparable Terminal-Bench leaderboard submission. Record setup failures separately from coding failures. Ollama must continue using local weights; a localhost address alone does not rule out a cloud-routed model.

### First local pilot: November 16, 2026

The [recorded results](results/2026-11-16-local-qwen35-4b.json) retain all five attempts with released OsmoGrep 0.3.9 and local Qwen3.5 4B. Four tasks received zero verifier reward; one could not start Kafka. All attempts ended with exceptions: three context-summary connection failures, one agent timeout, and one environment startup failure. The requested 300-second agent timeout did not bound observed phase time on this emulated host; those durations remain in the report. These results establish neither harness parity nor a useful comparative score.

Investigation found that context summarization discarded explicit `reasoning = "none"`. The repair preserves that setting without enabling expensive reasoning options. Its regression checks are separate from the original pilot; the five tasks have not been rerun with the repair. A separate tiny documentation replay exposed a weak grader: it had accepted a duplicated heading. Grader version 2 correctly rejects that replay. Earlier successful smoke checks are not upgraded into stronger scores retroactively.

A post-repair real Ollama handoff check confirmed `reasoning_effort: none` on the wire, but still failed completion: the model reread the file after its first summary and its second summary hit the output limit. A separate 256-token summary was also rejected as truncated. These failures remain in the results; preserving a setting does not establish useful context retention or improved coding success.

## Pilot command — only after approving model spending

A running Docker engine with x86_64 Linux support is required. On Apple Silicon this first adapter requires amd64 emulation; use an x86_64 Linux host for comparable performance. From 0.3.9, Linux release builds target glibc 2.35+ (Ubuntu 22.04 and Debian 12 are compatible). Older releases require glibc 2.39+. The installer checks the requirement before downloading. Other task images need a binary built for that image and `--ak skip_install=true`; do not silently change benchmark task images to make the agent fit.

Load a provider key through your normal secret manager or shell environment; never put it in the command or a committed job file. The adapter reuses Harbor's provider/key routing. `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, or explicit `--api-key-name` work. Endpoint overrides use `--base-url` and protocol overrides use `--api-format`.

The fixed pilot uses five CPU coding tasks from Terminal-Bench 4.0.0, each pinned to its content digest in [pilot.json](harbor/pilot.json):

| Task | What it exercises |
| --- | --- |
| payments-pipeline-fix | Distributed worker startup and correct notifications |
| html-js-filter | Implementing a constrained feature with adversarial cases |
| session-window-debug | Understanding unfamiliar architecture while preserving read-only files |
| wal-recovery-ordering | Stateful recovery, ordering and strict API constraints |
| vf2-speedup-networkx | A compatible multi-function implementation with performance requirements |

The source dataset resolves to `sha256:39d9f44b40420cde8fdcc087579c0d72a7e14fa3656d603c3f0d22fb35e27732`. Selection was based on coding coverage, CPU resources, and available task metadata, before any OsmoGrep outcomes. A GUI billing task was excluded after inspecting its category. The pilot is not a representative leaderboard sample or a private held-out suite. Benchmark task instructions, tests and solutions are not copied into this repository.

The committed config selects **nop**, so it makes no model calls by default. It runs the independent task verifiers to establish an unchanged-workspace baseline; the containers and verifiers may still take time and download dependencies.

For an actual coding run, the command below is **not offline** and must wait for explicit model-spending authorization. Replace the model with an exact available ID. Other harnesses use the same pinned config with their own `-a`, version and supported reasoning controls. Keep those settings and all results.

```sh
PYTHONPATH=. /tmp/osmogrep-benchmark-venv/bin/harbor run \
  -c benchmarks/harbor/pilot.json \
  -a benchmarks.harbor.osmogrep:OsmoGrepAgent \
  -m openai/EXACT_MODEL_ID \
  --ak version=0.3.9 --ak max_iterations=90 \
  --job-name osmogrep-pilot
```

Summarize a completed job without contacting a provider:

```sh
python3 benchmarks/harbor/report.py /tmp/osmogrep-benchmark-results/osmogrep-pilot --output /tmp/osmogrep-pilot-report.json
```

The report retains failures/errors/ungraded trials and records task checksums, model/version/settings, measured agent time, reported input/output/cache, tool calls and read targets. Missing cost or usage stays unknown. Native response counts include reported successful responses, not every retry or failed request. Repeated reads alone do not prove wasted work. Only direct trial results are read; agent-created result files cannot add passing trials. Multi-step reward interpretation is not supported yet; this pilot uses single-step tasks.

## Free container validation

[contract.json](harbor/contract.json) runs a tiny, locally authored task three ways in separate Debian 12 containers: no-op must fail, the fixture solution must pass, and the real native agent using a deterministic localhost model must pass. The grader checks actual code behavior and preservation of user content. This calibrates infrastructure, not model intelligence.

The `Benchmark infrastructure (no paid models)` CI job builds a compatible binary on Ubuntu 22.04, validates the pinned configs, runs these controls through Harbor, checks native tool/usage delivery, and uploads the full evidence. It uses no provider secret. Locally, with a compatible Linux binary and Docker:

```sh
cp /path/to/linux/osmogrep benchmarks/harbor/tasks/adapter-contract/environment/osmogrep
PYTHONPATH=. LITELLM_LOCAL_MODEL_COST_MAP=True OSMOGREP_FIXTURE_KEY=fixture-key /tmp/osmogrep-benchmark-venv/bin/harbor run -c benchmarks/harbor/contract.json
python3 benchmarks/harbor/report.py /tmp/osmogrep-harbor-contract/osmogrep-adapter-contract --check-contract --output /tmp/osmogrep-contract-report.json
```

The existing `harness-acceptance.py` and `long-run-acceptance.py` CI checks cover repeated compaction, preserved instructions, cancellation, ownership, crash recovery and 100+ model rounds using local deterministic fixtures. Those remain separate from graded real-model performance and actual multi-hour endurance.

The installer downloads the pinned Linux release and verifies its SHA-256 sidecar before extracting. Full tool permissions apply inside the task container only; the adapter does not change interactive permissions, enable teams or load your personal sessions. Each trial uses its own configuration directory. The task instruction is uploaded as a file, not interpolated into a shell command. Headless mode never opens the interactive updater.

Keep `events.jsonl`, `stderr.log`, Harbor's job configuration, verifier output and per-task results. Events and task files may contain sensitive material; inspect them before publishing. Input totals include cached input; cache is a subset, not extra tokens. Unknown usage and dollar cost stay unknown. A 90-iteration limit is not a dollar cap; Harbor's task timeout and concurrency controls are not spending limits either.

## A comparison we can defend

1. Start with five fixed tasks to check installation, provider requests, logs and independent grading. Report this as a pilot, not a leaderboard result.
2. Compare harnesses on identical tasks, model snapshot, reasoning settings, tools/network access, resources, request/token limits and timeout. Preserve each harness's native prompt and disclose it; no per-task prompt fixes or selected successful retries.
3. Run the complete pinned dataset, preferably with multiple attempts. Publish pass rate with uncertainty, errors/refusals separately, all attempts, reported tokens, measured runtime and measured cost. Count failed attempts too.
4. Use [SWE-bench Verified](https://www.swebench.com/SWE-bench/) separately for repository issue-to-patch work. Its scores are not interchangeable with Terminal-Bench.

The official [Terminal-Bench 4.0 release](https://www.tbench.ai/news/terminal-bench-4-0) explains that major dataset/resource changes require fresh trials. We pin 4.0.0 here to match the version claimed by Unharnessed, not whichever dataset happens to be latest.

## What the Unharnessed result establishes

Checked 2026-11-16 against the [site](https://unharnessed.dev/en#bench) and [published run records](https://unharnessed.dev/run): 47 passing records out of 66 is 71.2%. The per-task costs sum to about $804.52. Its persistent Python REPL and batching are plausible useful design choices.

The records also disclose mixed Opus versions on `atrx-vep-crispr` and `formal-crypto`, an OOM rerun for `jax-speedrun-gpu`, and a prompt-change rerun for `production-planning`. The landing-page comparison graphic contains a “Placeholder data” label. These are reasons to distinguish a self-reported demonstration from a reproduced, matched comparison; they do not by themselves invalidate every result. A shell-capable harness can already batch Python work, so the claim that fixed tools necessarily require one model call per file is too broad.

We have not reproduced their runs or verified their reported bills. These checks do not establish that OsmoGrep generally outperforms another harness.
