# Architecture Decision Records

A change that touches an architectural point starts with a **review card** in
its pull request, which the project owner approves point by point; the ADR
follows the code and records the decision as built, with the alternatives it
beat.

## The review card

Three to seven points, each one sentence, each tagged with a category, with the
alternative it beats and what reversing it would cost. A point belongs on the
card when it is expensive to reverse **and**

- **trust:** moves a trust boundary (what leaves the machine, what a download
  may do, what an MCP client may read); the point says what an attacker gains
  if it is wrong;
- **concept:** fixes what a core term *is* (a finding, a segment, a policy);
- **contract:** fixes an outside contract (the JSON schema, the policy file,
  the placeholder format, CLI flags and output that scripts read, exit codes);
- **term:** adds a user-visible level, mode, switch or action.

A last line lists what the agent decided on its own.

## Status values

| Status | Meaning |
|---|---|
| `Proposed` | Written, not yet agreed. |
| `Accepted` | Its card points were approved by the owner. Code builds on it. |
| `Recorded` | Written down after the fact; a fact, not a verdict. |
| `Open` | A recorded question with the options laid out. Nothing builds on either side. |
| `Superseded by ADR-NNNN` | Reversed. The file stays. |

## Numbering and format

Four digits, monotonic, never reused. Copy [`0000-template.md`](0000-template.md),
keep it to about a page.

## Index

| ADR | Title | Status |
|---|---|---|
| [0001](0001-pseudonyms-are-a-keyed-hash-in-the-shape-type-hex8.md) | Pseudonyms are a keyed hash in the shape `[TYPE:hex8]` | Accepted |
| [0002](0002-a-finding-never-carries-the-value.md) | A finding never carries the value it found | Accepted |
| [0003](0003-exit-codes-0-1-2-and-veilq-fails-closed.md) | Exit codes 0, 1, 2, and veilq fails closed | Accepted |
| [0004](0004-the-policy-is-veilq-toml-in-the-current-directory-or-the-git-root.md) | The policy is `veilq.toml`, in the current directory or the git root | Accepted |
| [0005](0005-models-are-fetched-explicitly-and-pinned-in-the-binary.md) | Models are fetched explicitly and pinned in the binary | Accepted |
| [0006](0006-four-actions-mask-by-default.md) | Four actions, `mask` by default | Accepted |
| [0007](0007-the-mcp-server-reads-under-one-root-and-http-needs-a-token.md) | The MCP server reads under one root, and HTTP needs a token | Accepted |
| [0008](0008-the-web-ui-is-local-token-bound-and-reads-under-one-root.md) | The web UI is local, token-bound, and reads under one root | Accepted |
| [0009](0009-entity-types-are-locale-neutral-detectors-name-the-locale.md) | Entity types are locale-neutral; detectors name the locale | Accepted |
| [0010](0010-built-in-patterns-are-locale-packs-in-the-policy-format.md) | Built-in patterns are locale packs in the policy's format | Accepted |
| [0011](0011-policy-patterns-take-context-and-a-validator-a-policy-names-its-locales.md) | Policy patterns take context and a validator; a policy names its locales | Accepted |
| [0012](0012-a-failed-check-lowers-the-confidence-it-does-not-drop-the-finding.md) | A failed check lowers the confidence; it does not drop the finding | Accepted |
| [0013](0013-a-synthetic-corpus-with-truth-and-golden-outputs-gates-recall.md) | A synthetic corpus with truth and golden outputs gates recall | Accepted |
| [0014](0014-tuning-by-an-agent-reads-the-synthetic-corpus-only.md) | Tuning by an agent reads the synthetic corpus only | Accepted |
| [0015](0015-scan-and-redact-output-and-exit-codes.md) | `scan` and `redact`: what they print and how they end | Accepted |
| [0016](0016-the-mcp-server-returns-redacted-content-and-reports-only.md) | The MCP server returns redacted content and reports only | Accepted |
| [0017](0017-mcp-over-http-a-token-from-the-environment-loopback-no-browser.md) | MCP over HTTP: a token from the environment, loopback, no browser | Accepted |
| [0018](0018-the-mapping-file-is-age-encrypted-and-revealed-by-the-cli-only.md) | The mapping file is age-encrypted, and revealed by the CLI only | Accepted |
| [0019](0019-office-files-are-edited-in-place-every-part-read.md) | Office files are edited in place, every part read | Accepted |
| [0020](0020-mail-headers-bodies-and-attachments-are-read-and-written-as-mime.md) | Mail headers, bodies and attachments are read and written as MIME | Accepted |
| [0021](0021-the-ui-token-can-be-kept-in-a-file-across-starts.md) | The UI's token can be kept in a file across starts | Accepted |
| [0022](0022-ner-is-gliner-in-onnx-optional-and-pinned.md) | NER is GLiNER in ONNX, optional and pinned | Accepted |
| [0023](0023-pictures-are-read-with-ocr-and-redacted-with-black-boxes.md) | Pictures are read with OCR and redacted with black boxes | Accepted |
| [0024](0024-a-body-carries-its-verdict-in-its-first-line.md) | A body carries its verdict in its first line | Accepted |
| [0025](0025-an-address-cut-short-is-still-an-address.md) | An address cut short is still an address | Accepted |
| [0026](0026-a-picture-is-filled-until-a-round-finds-nothing-new.md) | A picture is filled until a round finds nothing new | Accepted |
| [0027](0027-a-double-click-opens-the-ui-and-setup-installs-for-the-user.md) | A double click opens the UI, and setup installs for the user | Accepted |
| [0028](0028-a-user-policy-edited-in-the-ui-and-folders-redacted-whole.md) | A user policy, edited in the UI, and folders redacted whole | Accepted |
| [0029](0029-veilq-shows-its-ui-in-a-window-of-its-own.md) | veilq shows its UI in a window of its own | Accepted |
| [0030](0030-a-gif-frame-is-read-where-it-changed.md) | A GIF frame is read where it changed | Accepted |
| [0031](0031-a-click-starts-veilq-without-a-console-window.md) | A click starts veilq without a console window | Accepted |
| [0032](0032-the-ui-shows-at-once-and-a-run-waits-for-the-models.md) | The UI shows at once, and a run waits for the models | Accepted |
| [0033](0033-the-ui-is-one-working-surface-for-people-without-a-command-line.md) | The UI is one working surface for people without a command line | Accepted |
| [0034](0034-scan-explains-what-it-read-and-why-it-decided.md) | `scan --explain` says what veilq read and why it decided | Accepted |
| [0035](0035-a-release-is-signed-in-its-own-environment-once-switched-on.md) | A release is signed in its own environment, once switched on | Accepted |
| [0036](0036-input-and-output-are-one-view.md) | Input and output are one view | Accepted |
| [0037](0037-a-misread-checksum-and-a-compound-label-still-redact.md) | A misread checksum and a compound label still redact | Accepted |
| [0038](0038-faces-in-pictures-are-found-and-filled-black.md) | Faces in pictures are found and filled black | Accepted |
| [0039](0039-veilq-is-offered-in-the-microsoft-store-as-msix.md) | veilq is offered in the Microsoft Store as MSIX | Accepted |
| [0040](0040-purposes-are-built-in-policy-packs.md) | Purposes are built-in policy packs | Accepted |
| [0041](0041-a-cell-of-a-table-in-a-picture-is-read-whole.md) | A cell of a table in a picture is read whole | Accepted |
| [0042](0042-a-column-of-a-list-names-what-its-cells-hold.md) | A column of a list names what its cells hold | Accepted |
| [0043](0043-a-given-name-alone-after-a-cue-is-a-name.md) | A given name alone after a cue is a name | Accepted |
| [0044](0044-a-deny-list-names-the-people-a-text-can-name.md) | A deny list names the people a text can name | Accepted |
| [0045](0045-text-read-badly-is-reviewed-filled-or-stops-the-run.md) | Text read badly is reviewed, filled or stops the run | Accepted |
| [0046](0046-one-threshold-for-one-run-from-a-slider-or-a-flag.md) | One threshold for one run, from a slider or a flag | Accepted |
| [0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md) | A name found once is found wherever the file names it | Accepted |
| [0048](0048-handwritten-signatures-in-pictures-are-found-and-filled-black.md) | Handwritten signatures in pictures are found and filled black | Accepted |
| [0049](0049-small-text-in-a-picture-is-read-larger.md) | Small text in a picture is read larger | Accepted |
| [0050](0050-a-redacted-picture-names-veilq-and-its-version.md) | A redacted picture names veilq and its version | Accepted |
| [0051](0051-file-numbers-by-their-label-cut-names-and-boxes-that-grow.md) | File numbers by their label, names cut short, boxes that grow | Accepted |
| [0052](0052-a-possessive-and-a-noun-are-no-name.md) | A possessive and a noun are no name | Accepted |
| [0053](0053-every-detector-reads-the-picture-before-anything-is-filled.md) | Every detector reads the picture before anything is filled | Accepted |
| [0054](0054-a-mark-acts-on-its-document-is-kept-as-a-case-and-proposes-rules.md) | A mark acts on its document, is kept as a case, and proposes rules | Accepted |
| [0055](0055-a-verify-round-learns-no-names-and-a-field-label-is-no-name.md) | A verify round learns no names, and a field label is no name | Accepted |
| [0056](0056-an-area-takes-a-face-or-a-signature-and-the-policy-sets-how-long-excerpts-stay.md) | An area takes a face or a signature, and the policy sets how long excerpts stay | Accepted |
| [0057](0057-an-area-is-marked-on-a-gifs-frame-and-stays-while-its-pixels-do.md) | An area is marked on a GIF's frame and stays while its pixels do | Accepted |
| [0058](0058-a-rule-from-an-area-names-the-words-ocr-read-inside-it.md) | A rule from an area names the words OCR read inside it | Accepted |
| [0059](0059-a-files-values-firms-as-parties-and-lines-cut-by-the-edge.md) | A file's values, firms as parties, and lines cut by the edge | Accepted |
| [0060](0060-a-line-read-badly-is-read-again-as-handwriting.md) | A line read badly is read again as handwriting | Accepted |
| [0061](0061-a-name-broken-across-lines-kin-words-and-saints.md) | A name broken across lines, kin words and saints | Accepted |
| [0062](0062-points-from-the-review-before-0-7-0.md) | Points from the review before 0.7.0 | Accepted |
| [0063](0063-what-a-document-says-besides-its-text-is-read-removed-or-reported.md) | What a document says besides its text is read, removed or reported | Accepted |
| [0064](0064-points-from-the-review-before-0-4-1.md) | Points from the review before 0.4.1 | Accepted |
| [0065](0065-a-weak-face-box-is-shown-to-a-verifier.md) | A weak face box is shown to a verifier | Accepted |
| [0066](0066-small-print-in-a-scanned-page-is-read-whole-and-its-glued-words-count.md) | Small print in a scanned page is read whole, and its glued words count | Accepted |
| [0067](0067-a-line-read-badly-is-read-again-in-black-and-white.md) | A line read badly is read again in black and white | Accepted |
| [0068](0068-a-wide-picture-is-read-in-tiles-for-signatures.md) | A wide picture is read in tiles for signatures | Accepted |
| [0069](0069-points-from-the-review-before-0-8-0.md) | Points from the review before 0.8.0 | Accepted |
| [0070](0070-the-patches-of-the-detection-are-listed-switchable-and-measured-per-profile.md) | The patches of the detection are listed, switchable, and measured per profile | Accepted |
| [0071](0071-precision-patches-that-change-nothing-are-removed.md) | Precision patches that change nothing are removed | Accepted |
| [0072](0072-a-second-reading-as-handwriting-near-the-first-and-a-cut-line-over-ink.md) | A second reading as handwriting counts near the first, and a cut line grows over ink only | Accepted |
| [0073](0073-office-files-from-office-open-again-names-tables-and-pivot-caches.md) | Office files from Office open again: fonts, tables and pivot caches | Accepted |
| [0074](0074-points-from-the-review-before-0-9-0.md) | Points from the review before 0.9.0 | Accepted |
| [0075](0075-screenshots-of-app-windows-are-drawn-with-spread.md) | Screenshots of app windows are drawn with spread | Accepted |
| [0076](0076-the-learned-heads-data-values-in-a-pictures-truth-and-measures-per-candidate.md) | The learned head's data: values in a picture's truth and measures per candidate | Accepted |
| [0077](0077-the-learned-decider-marks-weak-findings-in-pictures.md) | The learned decider marks weak findings in pictures | Accepted |
| [0078](0078-marked-findings-may-be-dropped-per-class-by-the-policy.md) | Marked findings may be dropped per class, by the policy | Accepted |
| [0079](0079-onnx-runtime-comes-from-microsofts-wheels-on-pypi.md) | ONNX Runtime comes from Microsoft's wheels on PyPI | Accepted |
| [0080](0080-a-box-grows-only-over-a-hands-sparse-ink.md) | A box grows only over a hand's sparse ink | Accepted |
| [0081](0081-a-review-reason-carries-a-code-and-its-values.md) | A review reason carries a code and its values | Accepted |
| [0082](0082-findings-are-released-in-a-batch-by-one-explicit-run.md) | Findings are released in a batch, by one explicit run | Accepted |
| [0083](0083-a-name-across-the-cells-of-a-pictures-row-is-none.md) | A name across the cells of a picture's row is none | Accepted |
| [0084](0084-a-towns-qualifier-in-parentheses-belongs-to-the-address.md) | A town's qualifier in parentheses belongs to the address | Accepted |
| [0085](0085-a-number-after-its-word-is-a-customer-number.md) | A number after its word is a customer number | Accepted |
| [0086](0086-a-word-before-surname-and-comma-is-not-learned.md) | A word before "Surname, Given" is not learned | Accepted |
| [0087](0087-precision-counts-each-truth-once.md) | Precision counts each truth once | Accepted |
| [0088](0088-a-column-with-personal-data-is-filled-whole.md) | A column with personal data is filled whole | Accepted |
| [0089](0089-a-spreadsheets-column-with-personal-data-is-filled-whole.md) | A spreadsheet's column with personal data is filled whole | Accepted |
| [0090](0090-a-pictures-column-with-personal-data-is-filled-whole.md) | A picture's column with personal data is filled whole | Accepted |
| [0091](0091-a-line-two-readings-agree-on-is-read.md) | A line two readings agree on is read, and an icon is no line | Accepted |
| [0092](0092-a-paragraph-below-a-table-is-none-of-its-columns.md) | A paragraph below a table is none of its columns | Accepted |
| [0093](0093-a-name-only-ner-guessed-in-one-word-is-not-learned.md) | A name only NER guessed in one word is not learned | Accepted |
| [0094](0094-the-models-run-on-the-gpu-when-asked-to.md) | The models run on the GPU when asked to | Accepted |
