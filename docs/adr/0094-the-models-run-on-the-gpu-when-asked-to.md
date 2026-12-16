# ADR-0094: The models run on the GPU when asked to

- **Status:** Accepted (review card, seven points, approved by the owner in the conversation, 2026-12-16; the correctness point changed after the spike, also approved)
- **Date:** 2026-12-16
- **Deciders:** project owner
- **Related:** [ADR-0005](0005-models-are-fetched-explicitly-and-pinned-in-the-binary.md), [ADR-0022](0022-ner-is-gliner-in-onnx-optional-and-pinned.md), [ADR-0079](0079-onnx-runtime-comes-from-microsofts-wheels-on-pypi.md)

## Context

Every model veilq runs (NER, OCR, handwriting, faces, signatures) runs in
ONNX Runtime, and until now always on the CPU: no execution provider was
registered, and the pinned runtime is the CPU build. A corpus with scans and
screenshots takes minutes per run.

A spike on a GPU of the pool (RTX PRO 4000, CUDA 13.0, driver 580) read
`eval/` and held-out seed 7001 three times:

| Run | `check --ner --ocr` | `candidates` |
|---|---|---|
| CPU, pinned runtime | 276 s | 141 s |
| CPU, the GPU build's library | 279 s | 155 s |
| CUDA | 50 s | 25 s |

The GPU build on the CPU gave the same 2123 candidates. CUDA did not: 291
of 2097 confidences differed (most below 0.005, at most 0.196), OCR read
some scanned lines slightly differently (offsets by one, one line merged,
another misreading of a misread word), NER found one name less on one
screenshot. No verdict crossed a threshold; recall, misses and false
positives of the evaluation were the same, with 646 instead of 648
findings.

## Decision

1. **Opt-in:** the models run on the GPU only when asked: `--device gpu`
   (a global option) or `VEILQ_DEVICE=gpu`; the default stays `cpu`. An
   environment variable instead of a key in the policy, because the device
   belongs to the machine and a policy travels with a project.
2. **Fail closed:** a GPU that was asked for and cannot be used (no build
   for the platform, its runtime not fetched, CUDA or cuDNN missing, the
   execution provider not registering) is an error that names the cause;
   veilq never falls back to the CPU on its own.
3. **Platforms:** CUDA on Windows and Linux x86_64, CoreML on macOS with
   Apple silicon. DirectML (no build of 1.31.1), Windows ML (providers the
   system downloads unpinned), AMD, Intel and Linux arm64 stay out; each
   is a card of its own.
4. **Trust boundary:** the CUDA build is a download of its own,
   `veilq models fetch gpu`: `onnxruntime-gpu` 1.31.1 (MIT) from PyPI,
   the same host as the CPU runtime (ADR-0079), pinned by SHA-256. CUDA 13
   and cuDNN 9 come from the system and are never downloaded by veilq
   (NVIDIA's licence is not MIT-compatible, and they are gigabytes). macOS
   needs nothing: CoreML is part of the pinned runtime.
5. **Format:** of each wheel the runtime and its two CUDA providers are
   installed side by side under `onnxruntime-gpu-1.31.1/`, beside the CPU
   runtime, which stays as it is. `fetch` downloads the wheel once for the
   three and keeps it until the last is installed.
6. **Correctness: the gates, not equality.** CUDA does not compute
   bit-identically, so equality with the CPU cannot be the measure. The GPU
   counts as correct when it passes the same gates as the CPU:
   `gate-ner` with and without `--redact` and `--drop`, and the handwriting
   gate, each with the held-out seeds 7001 to 7005. They ran on a GPU of
   the pool before the merge; CI and the evaluation stay on the CPU.
7. **Visible:** `veilq models list` names the GPU build and the device;
   a run on the GPU says `veilq: models run on gpu (CUDA)` once on standard
   error. The JSON report does not change.

Decided by the agent: the option is global (one place for every command
that loads models, the MCP server and the web UI included), and `veilq-eval`
reads `VEILQ_DEVICE` the same way, so that the gates can run on a GPU.

## Consequences

- The gates of point 6 passed with `--device gpu` on a GPU of the pool,
  the GPU build fetched with `veilq models fetch gpu`: `gate-ner` recall
  0.993 to 0.996 over `eval/` and the five held-out seeds (125 s for all
  six), with `--redact` likewise (213 s), the handwriting gate (19 s);
  `--drop` has no class to check yet.
- On a machine with an NVIDIA GPU a corpus of scans runs about five times
  faster; on one without, nothing changes.
- Two runs of one file, one on the CPU and one on the GPU, can differ in a
  confidence or in how a scanned line is read. A redaction that must be
  repeatable runs on one device.
- CUDA 13 needs NVIDIA driver 580 or later; an older driver is the error
  of point 2.
- No CI runner has a GPU: the gates on the GPU are a step before a merge
  that touches the runtime, the models or the reading of pictures, on a
  GPU of the pool. CoreML was not measured; the first run on a Mac is
  that check.

## Enforced by

- `crates/veilq-core/src/runtime.rs` (`Device`, `resolve`,
  `select_device`, `builder`), tests `a_device_is_cpu_or_gpu`,
  `the_gpu_without_its_runtime_is_an_error`
- `crates/veilq-core/src/models.rs` (`GPU`, the `gpu` pins, `gpu_runtime`),
  tests `urls_are_complete`,
  `the_gpu_build_is_one_wheel_per_platform_with_the_runtime_first`
- `crates/veilq/src/main.rs` (`--device`, `VEILQ_DEVICE`, `select_device`),
  `crates/veilq/src/fetch.rs` (one download per wheel)
- `crates/veilq-eval/src/check.rs` (`VEILQ_DEVICE` for the gates)
