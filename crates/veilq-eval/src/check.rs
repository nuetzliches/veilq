//! Measures veilq against the truth of a corpus (ADR-0013).
//!
//! A piece of personal data in the truth is **covered** when findings in the
//! same place (the same file, JSON value or CSV cell) cover all of its bytes:
//! nothing of it would be left in the output. Recall is covered over all,
//! per type; it is the gate, since a missed value leaks and an extra one
//! costs only readability. **typed** counts the covered ones a finding of the
//! same type overlaps. A finding that overlaps no truth is a false positive.
//!
//! In a picture (ADR-0023) a value is the box of its ink, at its part and
//! page or frame; it is covered when the boxes found there cover at least
//! [`COVER`] of it. A picture's `METADATA` (the whole picture) covers and
//! explains only `METADATA`. Pictures are read only with `--ocr`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veilq_core::{Engine, Format, Location, Policy};

use crate::generate::{TruthFile, truth_path};

#[derive(Debug, Default, Clone, Serialize)]
pub struct Stat {
    pub truth: usize,
    pub covered: usize,
    pub typed: usize,
    /// Truths at least one finding touches: what the findings that are not
    /// false stand for, each truth once however many boxes lie on it.
    pub hit: usize,
    pub false_positives: usize,
}

impl Stat {
    pub fn recall(&self) -> f64 {
        if self.truth == 0 {
            1.0
        } else {
            self.covered as f64 / self.truth as f64
        }
    }
}

/// A truth no finding covers, or a finding no truth explains. The corpus is
/// synthetic, so the value is shown: it is what the tuning needs to see.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub file: String,
    pub entity: String,
    pub location: String,
    pub value: String,
    /// For a false positive: the detector.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detector: Option<String>,
}

/// What one profile of the corpus reached (#161): its documents, values and
/// findings over all types.
#[derive(Debug, Default, Clone, Serialize)]
pub struct ProfileStat {
    pub files: usize,
    pub truth: usize,
    pub covered: usize,
    pub findings: usize,
    /// Truths at least one finding touches (see [`Stat::hit`]).
    pub hit: usize,
    pub false_positives: usize,
    /// Cells filled for their column that no truth explains (ADR-0088):
    /// not in [`precision`](Self::precision).
    pub column_fills: usize,
    /// Findings the learned decider marked as likely no personal data
    /// (#175).
    pub marked: usize,
    /// Truths still covered, and findings still false, were the marked
    /// findings dropped.
    pub covered_if_dropped: usize,
    pub hit_if_dropped: usize,
    pub false_if_dropped: usize,
}

impl ProfileStat {
    /// [`recall`](Self::recall) were the marked findings dropped.
    pub fn recall_if_dropped(&self) -> f64 {
        if self.truth == 0 {
            1.0
        } else {
            self.covered_if_dropped as f64 / self.truth as f64
        }
    }

    /// [`precision`](Self::precision) were the marked findings dropped.
    pub fn precision_if_dropped(&self) -> f64 {
        precision(self.false_if_dropped, self.hit_if_dropped)
    }

    pub fn recall(&self) -> f64 {
        if self.truth == 0 {
            1.0
        } else {
            self.covered as f64 / self.truth as f64
        }
    }

    pub fn precision(&self) -> f64 {
        precision(self.false_positives, self.hit)
    }

    /// False findings per document.
    pub fn false_per_file(&self) -> f64 {
        if self.files == 0 {
            0.0
        } else {
            self.false_positives as f64 / self.files as f64
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Evaluation {
    pub files: usize,
    pub per_entity: BTreeMap<String, Stat>,
    /// Per profile ([`profile`]): a kind of document in one language and
    /// format, the letters, the scans of a fax, a news page.
    pub per_profile: BTreeMap<String, ProfileStat>,
    /// Per class of the learned decider (a weak detector, ADR-0078): its
    /// marked findings and what dropping them alone would give.
    pub per_class: BTreeMap<String, ClassStat>,
    pub misses: Vec<Item>,
    pub false_positives: Vec<Item>,
    /// Cells filled because their column holds personal data (ADR-0088)
    /// that no truth explains: meant, so not false, but shown.
    pub column_fills: Vec<Item>,
}

/// What dropping one class's marked findings would give (ADR-0078).
#[derive(Debug, Default, Clone, Serialize)]
pub struct ClassStat {
    /// Findings of the class the learned decider marked.
    pub marked: usize,
    /// Of them, findings no truth explains.
    pub false_marked: usize,
    /// Truths no longer covered were they dropped: must be 0 before the
    /// class may drop.
    pub truths_lost: usize,
}

/// The profile of a document in the corpus (#161): its path without the
/// number of its copy, `de/pdf/scan-fax` for `de/pdf/scan-fax-1.pdf`.
pub fn profile(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    match stem.rsplit_once('-') {
        Some((kind, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
            kind.to_owned()
        }
        _ => stem.to_owned(),
    }
}

impl Evaluation {
    pub fn total(&self) -> Stat {
        self.per_entity.values().fold(Stat::default(), |a, s| Stat {
            truth: a.truth + s.truth,
            covered: a.covered + s.covered,
            typed: a.typed + s.typed,
            hit: a.hit + s.hit,
            false_positives: a.false_positives + s.false_positives,
        })
    }

    /// See [`precision`].
    pub fn precision(&self) -> f64 {
        let t = self.total();
        precision(t.false_positives, t.hit)
    }
}

/// The share of right among the right and the wrong (ADR-0087): each truth
/// a finding touches counts once however many boxes lie on it, each false
/// finding counts. A box that only doubles a right one changes nothing.
pub fn precision(false_positives: usize, hit: usize) -> f64 {
    let all = false_positives + hit;
    if all == 0 {
        1.0
    } else {
        1.0 - false_positives as f64 / all as f64
    }
}

/// What the corpus must reach (`eval/gate.toml`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub recall: RecallGate,
    pub precision: PrecisionGate,
    /// What a profile must reach on its own (#161). A profile named here is
    /// measured apart: left out of the totals, so that a profile added to
    /// measure what veilq does badly today starts at its own numbers and
    /// the totals hold the rest of the corpus as before.
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileGate>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileGate {
    #[serde(default)]
    pub recall: Option<f64>,
    #[serde(default)]
    pub precision: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecallGate {
    pub default: f64,
    #[serde(default)]
    pub entities: BTreeMap<String, f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecisionGate {
    pub min: f64,
}

/// The share of a value's ink box that findings must cover in a picture.
pub const COVER: f64 = 0.98;

/// A box in pixels: x, y, width, height.
type Bounds = (u32, u32, u32, u32);

/// A region's place (part, frame) and box.
fn region(location: &Location) -> Option<((String, u64), Bounds)> {
    match location {
        Location::Region {
            part,
            frame,
            x,
            y,
            width,
            height,
        } => Some((
            (part.clone().unwrap_or_default(), frame.unwrap_or(0)),
            (*x, *y, *width, *height),
        )),
        _ => None,
    }
}

fn intersects(a: Bounds, b: Bounds) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// The share of `t` that the boxes `found` cover.
fn covered_share(t: Bounds, found: &[Bounds]) -> f64 {
    let area = u64::from(t.2) * u64::from(t.3);
    if area == 0 {
        return 1.0;
    }
    let mut n = 0u64;
    for y in t.1..t.1 + t.3 {
        for x in t.0..t.0 + t.2 {
            if found
                .iter()
                .any(|f| x >= f.0 && x < f.0 + f.2 && y >= f.1 && y < f.1 + f.3)
            {
                n += 1;
            }
        }
    }
    n as f64 / area as f64
}

/// Where a location is, as a key two locations of one place share, and its
/// byte range there.
fn place(location: &Location, json_document: bool) -> ((u8, String, u64, u64), (u64, u64)) {
    match location {
        Location::Span {
            part: None,
            start,
            end,
            ..
        } => ((0, String::new(), 0, 0), (*start, *end)),
        Location::Span {
            part: Some(p),
            start,
            end,
            line,
            ..
        } => (
            (1, p.clone(), if json_document { 0 } else { *line }, 0),
            (*start, *end),
        ),
        Location::Cell {
            row,
            column,
            start,
            end,
            ..
        } => ((2, String::new(), *row, *column), (*start, *end)),
        Location::Region { .. } => ((3, String::new(), 0, 0), (0, 0)),
    }
}

fn describe(location: &Location) -> String {
    match location {
        Location::Span {
            part: None,
            line,
            column,
            ..
        } => format!("{line}:{column}"),
        Location::Span {
            part: Some(p),
            line,
            ..
        } => format!("line {line} {p}"),
        Location::Cell { row, column, .. } => format!("row {row}, column {column}"),
        Location::Region {
            part,
            frame,
            x,
            y,
            width,
            height,
        } => format!(
            "{}{}{width}x{height} at {x},{y}",
            part.as_ref().map(|p| format!("{p}, ")).unwrap_or_default(),
            frame.map(|f| format!("frame {f}, ")).unwrap_or_default()
        ),
    }
}

/// The track of the forms filled in by hand (#59), under the corpus.
pub const HANDWRITING: &str = "handwriting";

/// The documents under `dir` (their truth beside them), sorted, those under
/// `only` (a path prefix like `de/csv`) if given.
pub fn documents(dir: &Path, only: Option<&str>) -> anyhow::Result<Vec<PathBuf>> {
    // The forms filled in by hand (#59) are a track of their own, with a
    // gate of their own: read only when `only` names them.
    let handwriting = only.is_some_and(|o| o.starts_with(HANDWRITING));
    fn walk(
        root: &Path,
        d: &Path,
        handwriting: bool,
        out: &mut Vec<PathBuf>,
    ) -> anyhow::Result<()> {
        for e in std::fs::read_dir(d)? {
            let p = e?.path();
            if p.is_dir() {
                let skip = p.file_name().is_some_and(|n| n == "golden")
                    || (!handwriting && p == root.join(HANDWRITING));
                if !skip {
                    walk(root, &p, handwriting, out)?;
                }
            } else if truth_path(&p).is_file() {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, handwriting, &mut out)?;
    out.sort();
    if let Some(prefix) = only {
        out.retain(|p| relative(dir, p).starts_with(prefix));
    }
    Ok(out)
}

pub fn relative(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The engine every evaluation and golden test runs: the built-in defaults,
/// a fixed seed; with `ner`, the installed NER model (an error without one).
pub fn engine_with(ner: bool) -> anyhow::Result<Engine> {
    let engine = Engine::new(&Policy::default(), None, b"veilq eval", None)?;
    if !ner {
        return Ok(engine);
    }
    select_device()?;
    with_ner(engine)
}

/// `VEILQ_DEVICE=gpu` runs the models on the GPU, as `veilq --device gpu`
/// does (ADR-0094): the gates on a GPU of the pool. Unset or `cpu`: the CPU.
fn select_device() -> anyhow::Result<()> {
    #[cfg(any(feature = "ner", feature = "ocr"))]
    {
        use veilq_core::runtime;
        let choice: runtime::Choice = std::env::var("VEILQ_DEVICE")
            .ok()
            .filter(|v| !v.is_empty())
            .as_deref()
            .unwrap_or("cpu")
            .parse()?;
        let device = runtime::resolve(choice, &veilq_core::models::model_dir())?;
        runtime::select_device(device)?;
    }
    Ok(())
}

/// The engine of `check --ocr`: OCR, the face and signature detectors and
/// PDFium as installed (an error without them), and NER with `ner`.
pub fn engine_for(ner: bool, ocr: bool) -> anyhow::Result<Engine> {
    let engine = engine_with(ner)?;
    if !ocr {
        return Ok(engine);
    }
    select_device()?;
    #[cfg(feature = "ocr")]
    {
        let dir = veilq_core::models::model_dir();
        let (det, rec, dict, runtime) = veilq_core::models::ocr_files(&dir)
            .ok_or_else(|| anyhow::anyhow!("OCR is not installed in {}", dir.display()))?;
        let ocr = veilq_core::ocr::Ocr::load(&veilq_core::ocr::ModelFiles {
            det: &det,
            rec: &rec,
            dict: &dict,
            runtime: &runtime,
        })?;
        // Handwriting is read where its recogniser is installed (#59).
        let ocr = match veilq_core::models::htr_files(&dir) {
            Some((model, config, runtime)) => {
                ocr.with_htr(veilq_core::ocr::Htr::load(&veilq_core::ocr::HtrFiles {
                    model: &model,
                    config: &config,
                    runtime: &runtime,
                })?)
            }
            None => ocr,
        };
        let (model, runtime) = veilq_core::models::face_files(&dir).ok_or_else(|| {
            anyhow::anyhow!("the face detector is not installed in {}", dir.display())
        })?;
        let mut faces = veilq_core::face::Faces::load(&veilq_core::face::ModelFiles {
            model: &model,
            runtime: &runtime,
        })?;
        // Weak boxes are verified where the verifier is installed (ADR-0065).
        if let Some((model, runtime)) = veilq_core::models::face_verify_files(&dir) {
            faces = faces.with_verifier(veilq_core::face::Verifier::load(
                &veilq_core::face::ModelFiles {
                    model: &model,
                    runtime: &runtime,
                },
            )?);
        }
        let (model, runtime) = veilq_core::models::signature_files(&dir).ok_or_else(|| {
            anyhow::anyhow!(
                "the signature detector is not installed in {}",
                dir.display()
            )
        })?;
        let signatures =
            veilq_core::signature::Signatures::load(&veilq_core::signature::ModelFiles {
                model: &model,
                runtime: &runtime,
            })?;
        let library = veilq_core::models::pdf_library(&dir)
            .ok_or_else(|| anyhow::anyhow!("PDFium is not installed in {}", dir.display()))?;
        // The head veilq brings that marks weak findings in pictures (#175);
        // the check reports what dropping its marks would give.
        Ok(engine
            .with_demoter(veilq_core::decider::demote_head())
            .with_ocr(std::sync::Arc::new(ocr))
            .with_faces(std::sync::Arc::new(faces))
            .with_signatures(std::sync::Arc::new(signatures))
            .with_pdfium(veilq_core::pdf::pdfium(&library)?))
    }
    #[cfg(not(feature = "ocr"))]
    anyhow::bail!("this build has no OCR")
}

fn with_ner(engine: Engine) -> anyhow::Result<Engine> {
    #[cfg(feature = "ner")]
    {
        // Loaded once per process: the model is a gigabyte.
        static NER: std::sync::OnceLock<std::sync::Arc<veilq_core::ner::Ner>> =
            std::sync::OnceLock::new();
        let ner = match NER.get() {
            Some(n) => n.clone(),
            None => {
                let dir = veilq_core::models::model_dir();
                let (model, tokenizer, runtime) = veilq_core::models::ner_files(&dir)
                    .ok_or_else(|| anyhow::anyhow!("NER is not installed in {}", dir.display()))?;
                let ner = veilq_core::ner::Ner::load(&veilq_core::ner::ModelFiles {
                    model: &model,
                    tokenizer: &tokenizer,
                    runtime: &runtime,
                })?;
                NER.get_or_init(|| std::sync::Arc::new(ner)).clone()
            }
        };
        Ok(engine.with_ner(ner))
    }
    #[cfg(not(feature = "ner"))]
    {
        let _ = engine;
        anyhow::bail!("this build has no NER")
    }
}

/// The pattern-only engine of the golden tests: the same on every machine.
pub fn engine() -> anyhow::Result<Engine> {
    engine_with(false)
}

/// Evaluates every document under `dir`; returns the evaluation and the
/// number of findings.
///
/// With `redact`, the findings are a redaction's, not a scan's (#108): a
/// picture's faces and signatures are filled as a redaction fills them, and
/// it is read again until a round finds nothing new (ADR-0026). A scan fills
/// nothing, so it cannot see a value a filled region took the context of.
///
/// The profiles in `apart` (those with a gate of their own, #161) count in
/// [`Evaluation::per_profile`] only: their documents, values and findings
/// are left out of the totals, which the gate holds as before.
pub fn evaluate(
    dir: &Path,
    only: Option<&str>,
    ner: bool,
    ocr: bool,
    redact: bool,
    drop: bool,
    apart: &std::collections::BTreeSet<String>,
) -> anyhow::Result<(Evaluation, usize)> {
    let mut engine = engine_for(ner, ocr)?;
    // Every class the head veilq brings may drop, dropped (ADR-0078): the
    // findings measured are those still filled.
    if drop {
        let mut policy = engine.policy().clone();
        policy.decider.drop = drop_classes()?;
        engine = engine.with_policy(&policy)?;
    }
    let mut eval = Evaluation::default();
    let mut findings_total = 0;
    for doc in documents(dir, only)? {
        let name = relative(dir, &doc);
        let bytes = std::fs::read(&doc)?;
        let truth: TruthFile = serde_json::from_str(&std::fs::read_to_string(truth_path(&doc))?)?;
        let format = Format::from_path(&doc)?;
        if format.is_picture() && !ocr {
            continue;
        }
        let json_document = format == Format::Json;
        // A container's values are not shown (they are in its parts).
        let content = if format.is_container() {
            String::new()
        } else {
            String::from_utf8(bytes.clone()).map_err(|_| anyhow::anyhow!("{name}: not UTF-8"))?
        };
        let found = engine
            .run_bytes(&bytes, format, redact)
            .map_err(|e| anyhow::anyhow!("{name}: {e}"))?
            .1
            .report
            .findings;
        let kind = profile(&name);
        // A profile measured apart (#161) counts in its own numbers only.
        let shared = !apart.contains(&kind);
        if shared {
            findings_total += found.len();
            eval.files += 1;
        }
        let doc = Document {
            name: &name,
            truth: &truth,
            content: &content,
            format,
            json_document,
        };
        let (stats, misses, falses, fills) = doc.score(&found);
        // What dropping the findings the learned decider marked would give
        // (#175): measured before the head may drop anything.
        let kept: Vec<_> = found.iter().filter(|f| !f.likely_false).cloned().collect();
        let (if_dropped, _, falses_if_dropped, _) = doc.score(&kept);
        // Per class, what dropping its marked findings alone would give
        // (ADR-0078): the measure a class must pass before it may drop.
        let covered = stats.values().map(|s| s.covered).sum::<usize>();
        for class in veilq_core::decider::WEAK_DETECTORS {
            let kept: Vec<_> = found
                .iter()
                .filter(|f| !(f.likely_false && f.detector == class))
                .cloned()
                .collect();
            let (s, _, f, _) = doc.score(&kept);
            let c = eval.per_class.entry(class.to_owned()).or_default();
            c.marked += found.len() - kept.len();
            c.false_marked += falses.len() - f.len();
            c.truths_lost += covered - s.values().map(|s| s.covered).sum::<usize>();
        }
        let p = eval.per_profile.entry(kind).or_default();
        p.files += 1;
        p.truth += stats.values().map(|s| s.truth).sum::<usize>();
        p.covered += covered;
        p.findings += found.len();
        p.hit += stats.values().map(|s| s.hit).sum::<usize>();
        p.false_positives += falses.len();
        p.column_fills += fills.len();
        p.marked += found.len() - kept.len();
        p.covered_if_dropped += if_dropped.values().map(|s| s.covered).sum::<usize>();
        p.hit_if_dropped += if_dropped.values().map(|s| s.hit).sum::<usize>();
        p.false_if_dropped += falses_if_dropped.len();
        eval.misses.extend(misses);
        eval.false_positives.extend(falses);
        eval.column_fills.extend(fills);
        if shared {
            for (k, s) in stats {
                let a = eval.per_entity.entry(k).or_default();
                a.truth += s.truth;
                a.covered += s.covered;
                a.typed += s.typed;
                a.hit += s.hit;
                a.false_positives += s.false_positives;
            }
        }
    }
    Ok((eval, findings_total))
}

/// The classes the head veilq brings may drop (ADR-0078).
pub fn drop_classes() -> anyhow::Result<Vec<String>> {
    let head = veilq_core::decider::demote_head();
    Ok(head.drop_classes().into_iter().map(str::to_owned).collect())
}

/// One document of the corpus with its truth, scored against findings.
struct Document<'a> {
    name: &'a str,
    truth: &'a TruthFile,
    content: &'a str,
    format: Format,
    json_document: bool,
}

impl Document<'_> {
    /// Per type, what of the truth `found` covers and how many findings no
    /// truth explains; the truths it misses, the findings it explains not,
    /// and the cells filled for their column that no truth explains
    /// (ADR-0088).
    fn score(
        &self,
        found: &[veilq_core::Finding],
    ) -> (BTreeMap<String, Stat>, Vec<Item>, Vec<Item>, Vec<Item>) {
        let (name, truth, content, format, json_document) = (
            self.name,
            self.truth,
            self.content,
            self.format,
            self.json_document,
        );
        let mut stats: BTreeMap<String, Stat> = BTreeMap::new();
        let mut misses = Vec::new();
        let mut falses = Vec::new();
        let mut fills = Vec::new();
        let found_places: Vec<_> = found
            .iter()
            .map(|f| place(&f.location, json_document))
            .collect();
        let metadata = |e: &veilq_core::EntityType| e.as_str() == "METADATA";
        for t in &truth.findings {
            let (key, (s, e)) = place(&t.location, json_document);
            let stat = stats.entry(t.entity.as_str().to_owned()).or_default();
            stat.truth += 1;
            if let Some((at, tb)) = region(&t.location) {
                let here: Vec<_> = found
                    .iter()
                    .filter(|f| metadata(&f.entity) == metadata(&t.entity))
                    .filter_map(|f| region(&f.location).map(|(p, b)| (p, b, f)))
                    .filter(|(p, _, _)| *p == at)
                    .collect();
                let boxes: Vec<Bounds> = here.iter().map(|(_, b, _)| *b).collect();
                if boxes.iter().any(|b| intersects(*b, tb)) {
                    stat.hit += 1;
                }
                let share = covered_share(tb, &boxes);
                if share >= COVER {
                    stat.covered += 1;
                    if here
                        .iter()
                        .any(|(_, b, f)| f.entity == t.entity && intersects(*b, tb))
                    {
                        stat.typed += 1;
                    }
                } else {
                    misses.push(Item {
                        file: name.to_owned(),
                        entity: t.entity.as_str().to_owned(),
                        location: describe(&t.location),
                        value: format!("{:.0} % covered", share * 100.0),
                        detector: None,
                    });
                }
                continue;
            }
            let mut here: Vec<(u64, u64, &str)> = found_places
                .iter()
                .zip(found)
                .filter(|((k, _), _)| *k == key)
                .map(|((_, r), f)| (r.0, r.1, f.entity.as_str()))
                .collect();
            here.sort();
            if here.iter().any(|(fs, fe, _)| *fs < e && *fe > s) {
                stat.hit += 1;
            }
            let mut at = s;
            for (fs, fe, _) in &here {
                if *fs <= at && *fe > at {
                    at = *fe;
                }
            }
            if at >= e {
                stat.covered += 1;
                if here
                    .iter()
                    .any(|(fs, fe, ent)| *fs < e && *fe > s && *ent == t.entity.as_str())
                {
                    stat.typed += 1;
                }
            } else {
                misses.push(Item {
                    file: name.to_owned(),
                    entity: t.entity.as_str().to_owned(),
                    location: describe(&t.location),
                    value: value_at(content, format, &t.location),
                    detector: None,
                });
            }
        }
        for (f, (key, (s, e))) in found.iter().zip(&found_places) {
            let explained = match region(&f.location) {
                Some((at, fb)) => truth.findings.iter().any(|t| {
                    metadata(&t.entity) == metadata(&f.entity)
                        && region(&t.location).is_some_and(|(p, tb)| p == at && intersects(fb, tb))
                }),
                None => truth.findings.iter().any(|t| {
                    let (k, (ts, te)) = place(&t.location, json_document);
                    k == *key && ts < *e && te > *s
                }),
            };
            // A cell filled because its column holds personal data
            // (ADR-0088) is meant to be filled: counted apart, not false.
            if !explained && f.detector == veilq_core::engine::COLUMN_DETECTOR {
                fills.push(Item {
                    file: name.to_owned(),
                    entity: f.entity.as_str().to_owned(),
                    location: describe(&f.location),
                    value: value_at(content, format, &f.location),
                    detector: Some(f.detector.clone()),
                });
            } else if !explained {
                stats
                    .entry(f.entity.as_str().to_owned())
                    .or_default()
                    .false_positives += 1;
                falses.push(Item {
                    file: name.to_owned(),
                    entity: f.entity.as_str().to_owned(),
                    location: describe(&f.location),
                    value: value_at(content, format, &f.location),
                    detector: Some(f.detector.clone()),
                });
            }
        }
        (stats, misses, falses, fills)
    }
}

/// The text a location names, for the report of a synthetic corpus.
pub fn value_at(content: &str, format: Format, location: &Location) -> String {
    let slice = |s: &str, a: u64, b: u64| s.get(a as usize..b as usize).unwrap_or("?").to_owned();
    match location {
        Location::Span {
            part: None,
            start,
            end,
            ..
        } => slice(content, *start, *end),
        Location::Span {
            part: Some(p),
            start,
            end,
            line,
            ..
        } => {
            let doc = if format == Format::Ndjson {
                content.lines().nth(*line as usize - 1).unwrap_or("")
            } else {
                content
            };
            serde_json::from_str::<serde_json::Value>(doc)
                .ok()
                .and_then(|v| {
                    v.pointer(p)
                        .map(|x| x.as_str().map_or(x.to_string(), str::to_owned))
                })
                .map_or("?".into(), |v| slice(&v, *start, *end))
        }
        Location::Cell {
            row,
            column,
            start,
            end,
            ..
        } => {
            let d = if content.lines().next().unwrap_or("").contains(';') {
                ';'
            } else {
                ','
            };
            let line = content.lines().nth(*row as usize - 1).unwrap_or("");
            let mut cells = Vec::new();
            let (mut cell, mut quoted) = (String::new(), false);
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '"' if quoted && chars.peek() == Some(&'"') => {
                        cell.push('"');
                        chars.next();
                    }
                    '"' => quoted = !quoted,
                    c if c == d && !quoted => cells.push(std::mem::take(&mut cell)),
                    c => cell.push(c),
                }
            }
            cells.push(cell);
            cells
                .get(*column as usize - 1)
                .map_or("?".into(), |c| slice(c, *start, *end))
        }
        Location::Region { .. } => "?".into(),
    }
}

/// The gate's verdict: one line per failure, empty when it passes.
pub fn judge(eval: &Evaluation, gate: &Gate) -> Vec<String> {
    let mut failures = Vec::new();
    for (entity, stat) in &eval.per_entity {
        let min = gate
            .recall
            .entities
            .get(entity)
            .copied()
            .unwrap_or(gate.recall.default);
        if stat.truth > 0 && stat.recall() < min {
            failures.push(format!("recall {entity} {:.3} < {min}", stat.recall()));
        }
    }
    let precision = eval.precision();
    if precision < gate.precision.min {
        failures.push(format!("precision {precision:.3} < {}", gate.precision.min));
    }
    for (name, g) in &gate.profiles {
        // A profile the run did not read (`--only`, no `--ocr`) is not judged.
        let Some(p) = eval.per_profile.get(name) else {
            continue;
        };
        if let Some(min) = g.recall
            && p.recall() < min
        {
            failures.push(format!("recall of {name} {:.3} < {min}", p.recall()));
        }
        if let Some(min) = g.precision
            && p.precision() < min
        {
            failures.push(format!("precision of {name} {:.3} < {min}", p.precision()));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_the_path_without_the_copy() {
        assert_eq!(profile("de/pdf/scan-fax-1.pdf"), "de/pdf/scan-fax");
        assert_eq!(profile("de/png/news-1.png"), "de/png/news");
        assert_eq!(profile("de/text/app-3.log"), "de/text/app");
        assert_eq!(profile("handwriting/form.png"), "handwriting/form");
    }

    #[test]
    fn a_profile_below_its_gate_fails_and_one_not_read_does_not() {
        let gate: Gate = toml::from_str(
            "[recall]\ndefault = 0.9\n[precision]\nmin = 0.5\n\
             [profiles.\"de/png/news\"]\nprecision = 0.9\n\
             [profiles.\"de/png/inbox\"]\nprecision = 0.9\n",
        )
        .unwrap();
        let mut eval = Evaluation::default();
        eval.per_profile.insert(
            "de/png/news".into(),
            ProfileStat {
                files: 1,
                truth: 2,
                covered: 2,
                findings: 4,
                hit: 2,
                false_positives: 2,
                ..ProfileStat::default()
            },
        );
        let failures = judge(&eval, &gate);
        assert_eq!(failures, vec!["precision of de/png/news 0.500 < 0.9"]);
    }

    #[test]
    fn precision_counts_a_truth_once_however_many_boxes_lie_on_it() {
        // One name filled by three boxes (its given name, its surname, the
        // whole), one false box: one value right, one wrong.
        let region = |x, w| Location::Region {
            part: None,
            frame: None,
            x,
            y: 0,
            width: w,
            height: 20,
        };
        let truth = TruthFile {
            version: 1,
            seed: 1,
            findings: vec![crate::generate::Truth {
                entity: veilq_core::EntityType::new("PERSON").unwrap(),
                location: region(0, 100),
                value: None,
            }],
        };
        let found = |x, w| veilq_core::Finding {
            entity: veilq_core::EntityType::new("PERSON").unwrap(),
            location: region(x, w),
            confidence: 0.9,
            detector: "ner".into(),
            pseudonym: None,
            likely_false: false,
            dropped: false,
        };
        let doc = Document {
            name: "de/png/news-1.png",
            truth: &truth,
            content: "",
            format: Format::Png,
            json_document: false,
        };
        let (stats, _, falses, _) =
            doc.score(&[found(0, 40), found(50, 50), found(0, 100), found(400, 30)]);
        let p = ProfileStat {
            files: 1,
            truth: 1,
            covered: 1,
            findings: 4,
            hit: stats["PERSON"].hit,
            false_positives: falses.len(),
            ..ProfileStat::default()
        };
        assert_eq!((p.hit, p.false_positives), (1, 1));
        assert_eq!(p.precision(), 0.5);
        // A box on no truth at all is false whatever lies beside it.
        let (stats, _, falses, _) = doc.score(&[found(400, 30)]);
        assert_eq!((stats["PERSON"].hit, falses.len()), (0, 1));
    }

    #[test]
    fn a_cell_filled_for_its_column_is_counted_apart() {
        // ADR-0088: a cell without truth, filled because its column holds
        // personal data, is no false finding; a detector's is.
        let cell = |row, start, end| Location::Cell {
            sheet: None,
            row,
            column: 2,
            start,
            end,
        };
        let truth = TruthFile {
            version: 1,
            seed: 1,
            findings: vec![crate::generate::Truth {
                entity: veilq_core::EntityType::new("PERSON").unwrap(),
                location: cell(2, 0, 11),
                value: None,
            }],
        };
        let found = |row, detector: &str| veilq_core::Finding {
            entity: veilq_core::EntityType::new("PERSON").unwrap(),
            location: cell(row, 0, 5),
            confidence: 1.0,
            detector: detector.into(),
            pseudonym: None,
            likely_false: false,
            dropped: false,
        };
        let doc = Document {
            name: "de/csv/bookings-1.csv",
            truth: &truth,
            content: "id;name\n1;Mira Albers\n2;folgt\n3;offen\n",
            format: Format::Csv { delimiter: None },
            json_document: false,
        };
        let (stats, _, falses, fills) = doc.score(&[
            found(2, veilq_core::engine::COLUMN_DETECTOR),
            found(3, veilq_core::engine::COLUMN_DETECTOR),
            found(4, "ner"),
        ]);
        assert_eq!(stats["PERSON"].hit, 1);
        assert_eq!((falses.len(), fills.len()), (1, 1));
        assert_eq!(stats["PERSON"].false_positives, 1);
    }
}
