# ADR-0079: ONNX Runtime comes from Microsoft's wheels on PyPI

- **Status:** Accepted (review card in #174, six points, approved by the owner in the conversation, 2026-11-29)
- **Date:** 2026-11-29
- **Deciders:** project owner
- **Related:** #174, [ADR-0005](0005-models-are-fetched-explicitly-and-pinned-in-the-binary.md), [ADR-0022](0022-ner-is-gliner-in-onnx-optional-and-pinned.md)

## Context

veilq loads ONNX Runtime 1.31.1 for every model it runs (NER, OCR,
handwriting, faces, signatures) and fetched it from the release archives of
`github.com/microsoft/onnxruntime`, pinned by SHA-256 (ADR-0005). Since
2026-11-27 every URL of that repository answers 404, so `veilq models fetch`
failed for every user who had no runtime installed yet. Microsoft publishes
the same version on PyPI, as one wheel per platform; each holds the
library veilq loads (`onnxruntime/capi/...`). The spike of #170 already ran
veilq on Linux with the library from that wheel.

## Decision

1. **The source:** ONNX Runtime 1.31.1 (MIT) comes from the PyPI wheels on
   `files.pythonhosted.org`, one per platform veilq pins (Windows x64,
   Linux x64 and arm64, macOS arm64), the `cp312` wheels, each pinned by
   its SHA-256. The library is the same in every Python version's wheel.
   Only the library is installed from the wheel, at the same path as
   before, so an installed runtime stays valid.
2. **The trust boundary:** one more host in the download, for these four
   files only (a test holds the hosts). Nothing of Python is needed, run or
   installed; the wheel is opened as a zip and the one member taken out.
3. **The format:** `unpack` reads a `.whl` as the zip it is.
4. **The platforms**, by the wheels' tags: Linux with glibc 2.28 or later,
   macOS 14 or later; Windows as before. The README says so.
5. **One source per file:** there is no fallback to GitHub. A second pin
   for the same file would be another checksum, and the check would no
   longer say which file was meant. If GitHub returns, PyPI stays until a
   pull request changes it.
6. **Offline:** `veilq models install --from <dir>` now expects the wheels
   by their names. Who kept the GitHub archives needs the wheels; the error
   names the file it misses.

## Consequences

- `veilq models fetch` works again. Checked on native Windows: OCR, faces
  and signatures were fetched into an empty model directory with the
  runtime out of the wheel, and a picture was scanned with them.
- CI does not download the runtime again: its model cache keeps the
  library at the same path, and `fetch` leaves an installed archive member
  as it is. A new installation goes through the new source; the check on
  native Windows stands in for CI here.
- A Linux older than glibc 2.28 or a macOS before 14 can no longer load
  the runtime veilq fetches. veilq's own Linux builds link a glibc older
  than that, so the runtime sets the floor.

## Enforced by

- `crates/veilq-core/src/models.rs` (`ORT_*`, the runtime's `PINNED`
  entries, `unpack`), tests `urls_are_complete`,
  `an_archive_member_is_extracted`
- `README.md` (Optional models)
