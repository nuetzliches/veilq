//! `extract -> detect -> decide -> apply -> verify` for line-oriented formats
//! (docs/plan.md §3): plain text, NDJSON, JSON and CSV.
//!
//! **extract** cuts the input into segments: a text chunk, a JSON string or
//! number, a CSV cell. Each knows its raw bytes in the input and its decoded
//! text, and a context that is not part of it (a cell's column name, a
//! value's key). **detect** and **decide** run on the decoded text
//! ([`Detector::findings`]). **apply** replaces the findings in the decoded
//! text and encodes the segment again in place: the rest of the input stays
//! byte for byte, its layout and quoting included. **verify** runs the
//! detector over every changed segment once more; a finding outside the
//! replacements stops the run (ADR-0003).
//!
//! Text, NDJSON and CSV stream in chunks of about [`CHUNK`] bytes at line or
//! record boundaries; a text chunk keeps its last lines for the next one, so
//! a value across the boundary is seen whole. JSON is read whole.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::ops::Range;
use std::path::Path;

use crate::detect::{Candidate, Detector, Source, Verdict};
use crate::fake::Faker;
use crate::finding::{EntityType, Finding, Location, Report};
use crate::mapping::Entry;
use crate::{Action, Error, Policy, PseudonymKey};

/// The size a chunk grows to before it is processed.
pub const CHUNK: usize = 64 << 10;
/// Lines a text chunk keeps for the next one.
const CARRY_LINES: usize = 3;

/// How often an input held whole is read for its names (ADR-0047): once,
/// and once more when a name was learned after it stood unfound.
const NAME_PASSES: usize = 2;

/// The review reason when a second reading still learned a name late.
const NAMES_LATE: &str = "a name found late in the file also stands earlier, where a second reading did not find it either: look for it";

/// The review reason of a streamed run that learned a name late.
const NAMES_LATE_STREAMED: &str = "a name found further on also stands earlier in the input, which was streamed and not read again: look for it there";

/// The review reason when OCR read a word in lower case one letter off a
/// name of the file (#138): not filled, since the text may hold that word.
const NAMES_DOUBTFUL: &str = "a word read off a picture in lower case is one letter off a name of the file and was not filled: look whether it is that name";

/// Adds `reason` to `report` once and asks for a review.
fn review(report: &mut Report, reason: crate::Reason) {
    report.add_reason(reason);
}

/// An input format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Ndjson,
    Json,
    /// `delimiter`: `None` to take the most frequent of `,`, `;` and tab in
    /// the first line.
    Csv {
        delimiter: Option<u8>,
    },
    /// Word, Excel and PowerPoint (ADR-0019), read whole.
    Docx,
    Xlsx,
    Pptx,
    /// A mail (ADR-0020), read whole.
    Eml,
    /// Images (ADR-0023), read whole; they need OCR.
    Png,
    Jpeg,
    Webp,
    /// An animated GIF (ADR-0023), frame by frame.
    Gif,
    /// Markdown (ADR-0024): text, with `mask` written as `\<TYPE\>` so that
    /// a renderer shows it instead of taking it for an HTML tag.
    Markdown,
    /// A PDF (ADR-0023), its pages rendered and read with OCR.
    Pdf,
}

impl Format {
    /// `text`, `ndjson`, `json`, `csv`, `tsv`.
    pub fn from_name(name: &str) -> Result<Self, Error> {
        Ok(match name {
            "text" => Self::Text,
            "markdown" | "md" => Self::Markdown,
            "ndjson" | "jsonl" => Self::Ndjson,
            "json" => Self::Json,
            "csv" => Self::Csv { delimiter: None },
            "tsv" => Self::Csv {
                delimiter: Some(b'\t'),
            },
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "pptx" => Self::Pptx,
            "eml" => Self::Eml,
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "webp" => Self::Webp,
            "gif" => Self::Gif,
            "pdf" => Self::Pdf,
            other => return Err(Error::UnsupportedFormat(other.to_owned())),
        })
    }

    /// The format a file's extension names. Anything else is an error: a
    /// format veilq does not know is not read as text (ADR-0003).
    pub fn from_path(path: &Path) -> Result<Self, Error> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "txt" | "log" | "text" => Ok(Self::Text),
            "md" | "markdown" => Ok(Self::Markdown),
            "" => Err(Error::UnsupportedFormat(format!(
                "{} (no extension; name one with --format)",
                path.display()
            ))),
            other => Self::from_name(other)
                .map_err(|_| Error::UnsupportedFormat(format!(".{other} ({})", path.display()))),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Markdown => "markdown",
            Self::Ndjson => "ndjson",
            Self::Json => "json",
            Self::Csv {
                delimiter: Some(b'\t'),
            } => "tsv",
            Self::Csv { .. } => "csv",
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Eml => "eml",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Pdf => "pdf",
        }
    }

    /// Whether the format is an image or a PDF, read with OCR (ADR-0023).
    pub fn is_picture(self) -> bool {
        matches!(
            self,
            Self::Png | Self::Jpeg | Self::Webp | Self::Gif | Self::Pdf
        )
    }

    /// Whether the format is read whole as bytes ([`Engine::run_bytes`]),
    /// not streamed as text.
    pub fn is_container(self) -> bool {
        !matches!(
            self,
            Self::Text | Self::Markdown | Self::Ndjson | Self::Json | Self::Csv { .. }
        )
    }
}

/// The result of a run over a whole input in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Redacted {
    /// The output; for a scan, empty.
    pub text: String,
    pub report: Report,
    /// Per finding, its byte range in the input.
    pub input_spans: Vec<Range<usize>>,
    /// Per finding, the byte range of its replacement in the output.
    pub output_spans: Vec<Range<usize>>,
}

/// Where an engine writes what it read and decided (`scan --explain`, #40):
/// shared by the clones of one engine, so a picture's lines and a PDF's
/// pages land in one list, in the order they were read.
#[derive(Clone, Default)]
pub struct Explain(std::sync::Arc<std::sync::Mutex<Vec<Reading>>>);

impl Explain {
    pub fn new() -> Self {
        Self::default()
    }

    /// The readings so far; the list is emptied.
    pub fn take(&self) -> Vec<Reading> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn record(&self, text: &str, context: &str, decisions: &[crate::detect::Decision], pass: Pass) {
        let reading = Reading {
            text: text.to_owned(),
            context: context.to_owned(),
            verify: pass == Pass::Check,
            again: match pass {
                Pass::Again(how) => Some(how.to_owned()),
                _ => None,
            },
            candidates: decisions
                .iter()
                .map(|d| Explained {
                    start: d.candidate.start,
                    end: d.candidate.end,
                    value: text[d.candidate.start..d.candidate.end].to_owned(),
                    entity: d.candidate.entity.as_str().to_owned(),
                    detector: d.candidate.detector.clone(),
                    confidence: d.candidate.confidence,
                    threshold: d.threshold,
                    verdict: d.verdict,
                    raised: d.raised,
                    features: d.features.clone(),
                    lifted: d.lifted,
                    measures: text_measures(&text[d.candidate.start..d.candidate.end]),
                })
                .collect(),
        };
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(reading);
    }

    /// Adds measures of a picture's candidate (#175: its box, how often its
    /// value is read) to the first reading of `text` that holds a candidate
    /// at `start..end` without a box yet; a measure it has already stays.
    pub(crate) fn measure(
        &self,
        text: &str,
        (start, end): (usize, usize),
        measures: &crate::decider::Measures,
    ) {
        let mut readings = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // The first reading of the text not measured yet: the same line may
        // stand in several places of a picture, each its own reading, and
        // the picture's reader measures them in the order they were read.
        if let Some(c) = readings
            .iter_mut()
            .filter(|r| r.text == text)
            .flat_map(|r| r.candidates.iter_mut())
            .find(|c| c.start == start && c.end == end && !c.measures.contains_key("box.x"))
        {
            for (k, v) in measures {
                c.measures.entry(k).or_insert(*v);
            }
        }
    }
}

/// Where a picture's candidate stands as named measures (#175): its box
/// `(x0, y0, x1, y1)` in shares of the picture `(w, h)`, and the share of
/// the picture below it.
pub(crate) fn box_measures(
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    (w, h): (u32, u32),
) -> crate::decider::Measures {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    crate::decider::Measures::from([
        ("box.x", x0 as f32 / w),
        ("box.y", y0 as f32 / h),
        ("box.w", (x1 - x0) as f32 / w),
        ("box.h", (y1 - y0) as f32 / h),
        ("box.below", (h - y1 as f32).max(0.0) / h),
    ])
}

/// The shape of a candidate's text as named measures (#175): its length in
/// characters, its words, the shares of capitals and digits among its
/// characters, and whether every word starts with a capital.
pub fn text_measures(value: &str) -> std::collections::BTreeMap<&'static str, f32> {
    let n = value.chars().count().max(1) as f32;
    let words: Vec<&str> = value.split_whitespace().collect();
    std::collections::BTreeMap::from([
        ("text.len", value.chars().count() as f32),
        ("text.words", words.len() as f32),
        (
            "text.caps",
            value.chars().filter(|c| c.is_uppercase()).count() as f32 / n,
        ),
        (
            "text.digits",
            value.chars().filter(|c| c.is_ascii_digit()).count() as f32 / n,
        ),
        (
            "text.title",
            if !words.is_empty()
                && words
                    .iter()
                    .all(|w| w.chars().next().is_some_and(char::is_uppercase))
            {
                1.0
            } else {
                0.0
            },
        ),
    ])
}

/// One text the detector read (a line, a cell, a picture's OCR line, a
/// verify round's new text) and every candidate in it. Holds the values in
/// clear: never part of a report.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Reading {
    pub text: String,
    /// What stood before the text and was read as its context (a column's
    /// name, a picture's neighbouring lines).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub context: String,
    /// A reading of a check: a verify round's new text, or a picture read
    /// again after its boxes were filled. What it finds was mostly found by
    /// a reading before it already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub verify: bool,
    /// Another reading of a line OCR read badly (ADR-0067): `contrast`, its
    /// box read again in black and white. What only it finds counts where
    /// the line was read badly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<String>,
    pub candidates: Vec<Explained>,
}

/// What kind of reading a text is to the decider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// A first reading: what it finds may go on the file's lists.
    First,
    /// A check of veilq's own output (a verify round): it learns nothing.
    Check,
    /// Another reading of a line OCR read badly (ADR-0067), named so: it
    /// learns nothing either.
    Again(&'static str),
}

/// A candidate in a [`Reading`], with the policy's verdict on it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Explained {
    /// Byte offsets into the reading's text.
    pub start: usize,
    pub end: usize,
    pub value: String,
    pub entity: String,
    pub detector: String,
    pub confidence: f32,
    pub threshold: f32,
    pub verdict: Verdict,
    /// A birth date beside a name lifted its confidence.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub raised: bool,
    /// The hand rules that hold for it ([`crate::detect::FEATURES`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<&'static str>,
    /// Below its threshold, lifted into the findings by the learned
    /// decider (#35).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lifted: bool,
    /// Named measures of it for a learned head (#175): its text's shape
    /// (`text.*`) and, in a picture, its box (`box.*`, shares of the picture).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub measures: std::collections::BTreeMap<&'static str, f32>,
}

/// An area of a picture in its pixels: of a still image (`frame` `None`) or
/// of a PDF's page `frame` (from 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Area {
    #[serde(default)]
    pub frame: Option<u64>,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The areas a user marked on a picture for one run (#34).
#[derive(Debug, Clone, Default)]
pub struct PictureMarks {
    /// Personal data left: filled and reported as the type.
    pub missed: Vec<(Area, EntityType)>,
    /// No personal data: what is found inside is left.
    pub released: Vec<Area>,
}

/// The highest threshold a run may set (ADR-0046): a finding at 1.0 (a
/// valid checksum, a policy's list) never drops out.
pub const MAX_RUN_CONFIDENCE: f32 = 0.95;

/// The pipeline of one run: detector, policy, key and faker.
#[derive(Clone)]
pub struct Engine {
    detector: Detector,
    key: Option<PseudonymKey>,
    faker: Faker,
    action: Option<Action>,
    /// Writes `mask` as `\<TYPE\>` (the format `markdown`).
    markdown: bool,
    /// A picture whose last verify round still found something is written
    /// with that filled too, for a review, instead of failing.
    unverified: bool,
    /// Switched off for this run (`--no-watermark`) or for the parts of a
    /// container: a picture written carries no mark (ADR-0050).
    no_watermark: bool,
    /// Where each reading and its decisions go, for `scan --explain` (#40).
    explain: Option<Explain>,
    /// The names of the file being read (ADR-0047), shared by the clones
    /// that read its parts; `None` outside a run.
    names: Option<std::sync::Arc<crate::names::Names>>,
    /// The areas a user marked on a picture's pages for this run (#34).
    picture_marks: std::sync::Arc<PictureMarks>,
    /// How many candidates the learned decider lifted in this run (#35),
    /// shared by the clones that read its parts; `None` outside a run.
    lifted: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    /// The head that marks weak findings in pictures (#175).
    demoter: Option<std::sync::Arc<crate::decider::Decider>>,
    /// A table's columns to fill whole (ADR-0088), by their key, with the
    /// type each is filled as; `None` before the columns are known.
    columns: Option<std::sync::Arc<std::collections::HashMap<String, EntityType>>>,
    /// The reading that finds a table's columns (ADR-0088): an object's
    /// keys are no cells, and are not read.
    column_scan: bool,
    #[cfg(feature = "ocr")]
    ocr: Option<std::sync::Arc<crate::ocr::Ocr>>,
    #[cfg(feature = "ocr")]
    faces: Option<std::sync::Arc<crate::face::Faces>>,
    #[cfg(feature = "ocr")]
    signatures: Option<std::sync::Arc<crate::signature::Signatures>>,
    #[cfg(feature = "pdf")]
    pdfium: Option<&'static pdfium_render::prelude::Pdfium>,
}

impl Engine {
    /// `fake_seed` makes `fake`'s stand-ins (random per run, or derived from
    /// the key); `action` overrides the policy's actions.
    pub fn new(
        policy: &Policy,
        key: Option<PseudonymKey>,
        fake_seed: &[u8],
        action: Option<Action>,
    ) -> Result<Self, Error> {
        let pseudonymizes = match action {
            Some(a) => a == Action::Pseudonymize,
            None => {
                policy.defaults.action == Action::Pseudonymize
                    || policy
                        .entities
                        .values()
                        .any(|r| r.action == Some(Action::Pseudonymize))
            }
        };
        if pseudonymizes && key.is_none() {
            return Err(Error::KeyMissing);
        }
        Ok(Self {
            detector: Detector::new(policy)?,
            key,
            faker: Faker::new(fake_seed),
            action,
            markdown: false,
            unverified: false,
            no_watermark: false,
            explain: None,
            names: None,
            picture_marks: std::sync::Arc::default(),
            lifted: None,
            demoter: None,
            columns: None,
            column_scan: false,
            #[cfg(feature = "ocr")]
            ocr: None,
            #[cfg(feature = "ocr")]
            faces: None,
            #[cfg(feature = "ocr")]
            signatures: None,
            #[cfg(feature = "pdf")]
            pdfium: None,
        })
    }

    pub(crate) fn action_for(&self, c: &Candidate) -> Action {
        self.action_for_entity(&c.entity)
    }

    /// The confidence a finding of `entity` needs.
    pub(crate) fn threshold(&self, entity: &EntityType) -> f32 {
        self.detector.threshold(entity)
    }

    pub(crate) fn action_for_entity(&self, entity: &EntityType) -> Action {
        self.action
            .unwrap_or_else(|| self.detector.policy().action_for(entity))
    }

    /// `input` redacted as a whole, with the spans a viewer marks.
    pub fn redact_str(&self, input: &str, format: Format) -> Result<Redacted, Error> {
        self.whole(
            |engine| {
                let mut out = Vec::new();
                let run = engine.run(input.as_bytes(), Some(&mut out), format)?;
                Ok(Redacted {
                    text: String::from_utf8(out).expect("the output is built from strings"),
                    report: run.report,
                    input_spans: run.input_spans,
                    output_spans: run.output_spans,
                })
            },
            |r| &mut r.report,
        )
    }

    /// The findings in `input`, nothing replaced.
    pub fn scan_str(&self, input: &str, format: Format) -> Result<Redacted, Error> {
        self.whole(
            |engine| {
                let run = engine.run(input.as_bytes(), None, format)?;
                Ok(Redacted {
                    text: String::new(),
                    report: run.report,
                    input_spans: run.input_spans,
                    output_spans: Vec::new(),
                })
            },
            |r| &mut r.report,
        )
    }

    /// A run over an input held whole, with one list of names for the file
    /// (ADR-0047): when a name was learned after it already stood unfound,
    /// the input is read once more with the list known from the start. A
    /// run inside another (a part of a container) shares the outer list.
    fn whole<T>(
        &self,
        once: impl Fn(&Engine) -> Result<T, Error>,
        report: impl Fn(&mut T) -> &mut Report,
    ) -> Result<T, Error> {
        // A run inside another counts its lifted candidates into the outer's.
        if self.lifted.is_some() {
            return self.whole_names(once, report);
        }
        let lifted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut engine = self.clone();
        engine.lifted = Some(lifted.clone());
        let mut out = engine.whole_names(once, &report)?;
        let n = lifted.load(std::sync::atomic::Ordering::Relaxed);
        if n > 0 {
            review(report(&mut out), crate::decider::lifted_reason(n));
        }
        Ok(out)
    }

    /// [`whole`](Self::whole)'s reading with one list of names for the file.
    fn whole_names<T>(
        &self,
        once: impl Fn(&Engine) -> Result<T, Error>,
        report: impl Fn(&mut T) -> &mut Report,
    ) -> Result<T, Error> {
        if self.names.is_some() || !self.policy().names.everywhere {
            return once(self);
        }
        let mut names = std::sync::Arc::new(self.new_names());
        for pass in 1..=NAME_PASSES {
            let mut engine = self.clone();
            engine.names = Some(names.clone());
            // A second reading counts again from nothing.
            if let Some(lifted) = &self.lifted {
                lifted.store(0, std::sync::atomic::Ordering::Relaxed);
            }
            let mut out = once(&engine)?;
            let last = !names.late() || pass == NAME_PASSES;
            if last && names.doubtful() {
                review(
                    report(&mut out),
                    crate::Reason::new("names_doubtful", NAMES_DOUBTFUL),
                );
            }
            if !names.late() {
                return Ok(out);
            }
            if pass == NAME_PASSES {
                review(
                    report(&mut out),
                    crate::Reason::new("names_late", NAMES_LATE),
                );
                return Ok(out);
            }
            // The second reading's explanation replaces the first's.
            if let Some(explain) = &self.explain {
                explain.take();
            }
            names = std::sync::Arc::new(names.seeded());
        }
        unreachable!("the last pass returns")
    }

    /// A container format, read whole: the output (empty for a scan) and
    /// what the run found. Text formats go through [`Engine::run`].
    pub fn run_bytes(
        &self,
        input: &[u8],
        format: Format,
        apply: bool,
    ) -> Result<(Vec<u8>, Run), Error> {
        self.whole(
            |engine| engine.run_bytes_once(input, format, apply),
            |(_, run)| &mut run.report,
        )
    }

    fn run_bytes_once(
        &self,
        input: &[u8],
        format: Format,
        apply: bool,
    ) -> Result<(Vec<u8>, Run), Error> {
        if !format.is_container() {
            let mut out = Vec::new();
            let run = self.run(input, apply.then_some(&mut out as &mut dyn Write), format)?;
            return Ok((out, run));
        }
        let o = match format {
            Format::Eml => crate::mail::process(self, input, apply)?,
            Format::Png | Format::Jpeg | Format::Webp | Format::Gif => self.image(input, apply)?,
            Format::Pdf => self.pdf(input, apply)?,
            _ => crate::office::process(self, input, apply)?,
        };
        self.every_area_marked(&o.findings)?;
        let report = self.report(o.findings, o.review_reasons);
        Ok((
            o.output,
            Run {
                report,
                input_spans: Vec::new(),
                output_spans: Vec::new(),
                mapping: o.mapping,
            },
        ))
    }

    /// Reads `input` in chunks; with `output`, writes it redacted (a
    /// redaction), else only finds (a scan). On an error, what was written
    /// so far is redacted, but incomplete; the caller removes it where it
    /// can.
    pub fn run(
        &self,
        mut input: impl BufRead,
        mut output: Option<&mut dyn Write>,
        format: Format,
    ) -> Result<Run, Error> {
        if format.is_container() {
            return Err(Error::Format(format!(
                "{} is read whole, not streamed",
                format.name()
            )));
        }
        if format == Format::Markdown && !self.markdown {
            let mut engine = self.clone();
            engine.markdown = true;
            return engine.run(input, output, format);
        }
        // A table's columns (ADR-0088): the whole table is read once to find
        // its columns with personal data, then again to write it, each such
        // column filled whole. The table is held whole for it.
        if self.columns.is_none()
            && self.policy().tables.whole_column
            && matches!(format, Format::Csv { .. } | Format::Json | Format::Ndjson)
        {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut input, &mut bytes).map_err(Error::Stream)?;
            let found = self
                .scanning_columns()
                .run(&bytes[..], None, format)?
                .report
                .into_all_findings();
            let cells = table_cells(&bytes, format)?;
            let engine =
                self.with_columns(sensitive_columns(&found, &cells, &self.policy().tables));
            return engine.run(&bytes[..], output, format);
        }
        // The candidates the learned decider lifted (#35), counted for the
        // report.
        if self.lifted.is_none() {
            let lifted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let mut engine = self.clone();
            engine.lifted = Some(lifted.clone());
            let mut run = engine.run(input, output, format)?;
            let n = lifted.load(std::sync::atomic::Ordering::Relaxed);
            if n > 0 {
                review(&mut run.report, crate::decider::lifted_reason(n));
            }
            return Ok(run);
        }
        // Streamed, the list of names learns forward only (ADR-0047): what
        // was written is not read again.
        if self.names.is_none() && self.policy().names.everywhere {
            let names = std::sync::Arc::new(self.new_names());
            let mut engine = self.clone();
            engine.names = Some(names.clone());
            let mut run = engine.run(input, output, format)?;
            if names.late() {
                review(
                    &mut run.report,
                    crate::Reason::new("names_late_streamed", NAMES_LATE_STREAMED),
                );
            }
            return Ok(run);
        }
        let mut state = State::default();
        let mut pending = String::new();
        let mut line = Vec::new();
        let mut line_no = 0u64;
        let mut in_quotes = false;
        let mut delimiter = match format {
            Format::Csv { delimiter } => delimiter,
            _ => None,
        };
        loop {
            line.clear();
            let n = input.read_until(b'\n', &mut line).map_err(Error::Stream)?;
            let eof = n == 0;
            if !eof {
                line_no += 1;
                let text =
                    std::str::from_utf8(&line).map_err(|_| Error::NotUtf8 { line: line_no })?;
                if let Format::Csv { .. } = format {
                    if delimiter.is_none() {
                        delimiter = Some(sniff_delimiter(text));
                    }
                    in_quotes ^= text.bytes().filter(|b| *b == b'"').count() % 2 == 1;
                }
                pending.push_str(text);
            }
            let ready = match format {
                Format::Json => eof,
                Format::Csv { .. } => !in_quotes && (eof || pending.len() >= CHUNK),
                _ => eof || pending.len() >= CHUNK,
            };
            if eof && in_quotes {
                return Err(Error::Format(format!(
                    "line {line_no}: a quoted field is not closed"
                )));
            }
            if ready && !pending.is_empty() {
                let consumed = match format {
                    Format::Text | Format::Markdown => {
                        self.text_chunk(&pending, eof, &mut state, &mut output)?
                    }
                    Format::Ndjson => self.ndjson_chunk(&pending, &mut state, &mut output)?,
                    Format::Json => {
                        let segments = json_segments(&pending, "")?;
                        self.emit(&pending, pending.len(), segments, &mut state, &mut output)?;
                        pending.len()
                    }
                    Format::Csv { .. } => {
                        let d = delimiter.unwrap_or(b',');
                        let segments = csv_segments(&pending, d, &mut state.csv)?;
                        self.emit(&pending, pending.len(), segments, &mut state, &mut output)?;
                        pending.len()
                    }
                    _ => unreachable!("refused above"),
                };
                pending.drain(..consumed);
            }
            if eof {
                break;
            }
        }
        if let Some(out) = output {
            out.flush().map_err(Error::Stream)?;
        }
        Ok(Run {
            report: self.report(state.findings, Vec::new()),
            input_spans: state.input_spans,
            output_spans: state.output_spans,
            mapping: state.mapping,
        })
    }

    /// A text chunk: everything up to its last lines, unless the input ends.
    /// Returns how many bytes it consumed.
    fn text_chunk(
        &self,
        chunk: &str,
        eof: bool,
        state: &mut State,
        output: &mut Option<&mut dyn Write>,
    ) -> Result<usize, Error> {
        let mut cut = chunk.len();
        if !eof {
            let starts: Vec<usize> = std::iter::once(0)
                .chain(chunk.match_indices('\n').map(|(i, _)| i + 1))
                .filter(|&i| i < chunk.len())
                .collect();
            if starts.len() > CARRY_LINES {
                cut = starts[starts.len() - CARRY_LINES];
                // A finding across the cut goes whole into the next chunk.
                // This reading only places the cut: a candidate it lifts is
                // counted where it is written, not here too (#117).
                for d in self.decisions(chunk, "", true, Source::Text, Pass::First)? {
                    let f = &d.candidate;
                    if d.verdict == Verdict::Kept && f.start < cut && f.end > cut {
                        cut = chunk[..f.start].rfind('\n').map_or(0, |i| i + 1);
                    }
                }
                if cut == 0 {
                    cut = chunk.len();
                }
            }
        }
        let segment = Segment::plain(&chunk[..cut]);
        self.emit(chunk, cut, vec![segment], state, output)?;
        Ok(cut)
    }

    fn ndjson_chunk(
        &self,
        chunk: &str,
        state: &mut State,
        output: &mut Option<&mut dyn Write>,
    ) -> Result<usize, Error> {
        let mut segments = Vec::new();
        let mut at = 0;
        for (i, line) in chunk.split_inclusive('\n').enumerate() {
            let body = line.trim_end_matches(['\n', '\r']);
            if !body.trim().is_empty() {
                let n = state.line + i as u64 + 1;
                let mut s =
                    json_segments(body, "").map_err(|e| Error::Format(format!("line {n}: {e}")))?;
                for seg in &mut s {
                    seg.shift(at);
                }
                segments.extend(s);
            }
            at += line.len();
        }
        self.emit(chunk, chunk.len(), segments, state, output)?;
        Ok(chunk.len())
    }

    /// Finds, decides, applies and verifies `segments` of `chunk[..upto]`,
    /// writes the result and advances `state` past it.
    fn emit(
        &self,
        chunk: &str,
        upto: usize,
        segments: Vec<Segment>,
        state: &mut State,
        output: &mut Option<&mut dyn Write>,
    ) -> Result<(), Error> {
        let lines = LineIndex::new(&chunk[..upto], state.line);
        let mut out = String::with_capacity(upto);
        let mut at = 0;
        for seg in segments {
            if self.column_scan && matches!(seg.place, Place::Json { key: true, .. }) {
                continue;
            }
            let mut found: Vec<Candidate> = self
                .decided(&seg.text, &seg.context, false, Source::Text, false)?
                .into_iter()
                .filter(|c| seg.raw_of(c.start) < upto)
                .collect();
            if let Some(entity) = seg.column_key().and_then(|k| self.column(&k)) {
                self.fill_column_cell(&seg.text, &mut found, entity);
            }
            if found.is_empty() {
                continue;
            }
            let (raw, ranges, pseudonyms) = match output {
                Some(_) => self.apply(&seg, &mut found, &mut state.mapping)?,
                None => (String::new(), Vec::new(), vec![None; found.len()]),
            };
            out.push_str(&chunk[at..seg.raw.start]);
            let out_base = state.out_offset + out.len();
            for ((c, pseudonym), i) in found.iter().zip(pseudonyms).zip(0..) {
                let (s, e) = (seg.raw_of(c.start), seg.raw_of(c.end));
                state.input_spans.push(state.offset + s..state.offset + e);
                if let Some(r) = ranges.get(i) {
                    state
                        .output_spans
                        .push(out_base + r.start..out_base + r.end);
                }
                state.findings.push(Finding {
                    entity: c.entity.clone(),
                    location: seg.location(c, state.offset, &lines),
                    confidence: c.confidence,
                    detector: c.detector.clone(),
                    pseudonym,
                    likely_false: false,
                    dropped: false,
                });
            }
            if output.is_some() {
                out.push_str(&raw);
            } else {
                out.push_str(&chunk[seg.raw.clone()]);
            }
            at = seg.raw.end;
        }
        out.push_str(&chunk[at..upto]);
        if let Some(w) = output {
            w.write_all(out.as_bytes()).map_err(Error::Stream)?;
        }
        state.offset += upto;
        state.out_offset += out.len();
        state.line += chunk[..upto].bytes().filter(|b| *b == b'\n').count() as u64;
        Ok(())
    }

    /// A new list of the file's names, as the policy has it (ADR-0047,
    /// ADR-0059).
    fn new_names(&self) -> crate::names::Names {
        let n = &self.policy().names;
        crate::names::Names::new(n.values, n.similar)
    }

    /// This engine with a list of names of its own, as inside a run.
    #[cfg(test)]
    pub(crate) fn with_names(&self) -> Self {
        let mut engine = self.clone();
        engine.names = Some(std::sync::Arc::new(self.new_names()));
        engine
    }

    /// Reads images with OCR (ADR-0023).
    #[cfg(feature = "ocr")]
    pub fn with_ocr(mut self, ocr: std::sync::Arc<crate::ocr::Ocr>) -> Self {
        self.ocr = Some(ocr);
        self
    }

    /// Finds faces in pictures (ADR-0038).
    #[cfg(feature = "ocr")]
    pub fn with_faces(mut self, faces: std::sync::Arc<crate::face::Faces>) -> Self {
        self.faces = Some(faces);
        self
    }

    /// Finds handwritten signatures in pictures (ADR-0048).
    #[cfg(feature = "ocr")]
    pub fn with_signatures(
        mut self,
        signatures: std::sync::Arc<crate::signature::Signatures>,
    ) -> Self {
        self.signatures = Some(signatures);
        self
    }

    /// Whether this engine reads `format`: a picture needs OCR and, unless
    /// the policy keeps them, the face and the signature detector; a PDF
    /// also PDFium; everything else is always read.
    pub fn reads(&self, format: Format) -> bool {
        match format {
            Format::Pdf => {
                #[cfg(feature = "pdf")]
                return self.reads_pictures() && self.pdfium.is_some();
                #[cfg(not(feature = "pdf"))]
                false
            }
            f if f.is_picture() => self.reads_pictures(),
            _ => true,
        }
    }

    /// Whether pictures can be read as the policy asks: OCR, the face
    /// detector unless faces are kept, the signature detector unless
    /// signatures are kept.
    fn reads_pictures(&self) -> bool {
        self.has_ocr()
            && (!self.redacts_faces() || self.has_faces())
            && (!self.redacts_signatures() || self.has_signatures())
    }

    /// Whether the policy has faces in pictures filled (ADR-0038).
    pub fn redacts_faces(&self) -> bool {
        self.detector.policy().picture.faces == crate::policy::FacePolicy::Redact
    }

    /// Whether faces can be found.
    pub fn has_faces(&self) -> bool {
        #[cfg(feature = "ocr")]
        return self.faces.is_some();
        #[cfg(not(feature = "ocr"))]
        false
    }

    /// Whether weak face boxes are shown to a verifier (ADR-0065).
    pub fn has_face_verifier(&self) -> bool {
        #[cfg(feature = "ocr")]
        return self.faces.as_ref().is_some_and(|f| f.has_verifier());
        #[cfg(not(feature = "ocr"))]
        false
    }

    /// The face detector, when the policy has faces filled.
    #[cfg(feature = "ocr")]
    pub(crate) fn faces(&self) -> Option<&crate::face::Faces> {
        self.faces.as_deref().filter(|_| self.redacts_faces())
    }

    /// Whether the policy has signatures in pictures filled (ADR-0048).
    pub fn redacts_signatures(&self) -> bool {
        self.detector.policy().picture.signatures == crate::policy::SignaturePolicy::Redact
    }

    /// Whether signatures can be found.
    pub fn has_signatures(&self) -> bool {
        #[cfg(feature = "ocr")]
        return self.signatures.is_some();
        #[cfg(not(feature = "ocr"))]
        false
    }

    /// The signature detector, when the policy has signatures filled.
    #[cfg(feature = "ocr")]
    pub(crate) fn signatures(&self) -> Option<&crate::signature::Signatures> {
        self.signatures
            .as_deref()
            .filter(|_| self.redacts_signatures())
    }

    /// Why pictures cannot be read, with what to install; `None` when
    /// they can.
    fn pictures_missing(&self) -> Option<String> {
        let mut missing = Vec::new();
        if !self.has_ocr() {
            missing.push("OCR (`veilq models fetch ocr`)");
        }
        if self.redacts_faces() && !self.has_faces() {
            missing.push("the face detector (`veilq models fetch face`, or `[picture] faces = \"keep\"` in the policy)");
        }
        if self.redacts_signatures() && !self.has_signatures() {
            missing.push("the signature detector (`veilq models fetch signature`, or `[picture] signatures = \"keep\"` in the policy)");
        }
        (!missing.is_empty()).then(|| {
            format!(
                "pictures need {}, which is not installed",
                missing.join(" and ")
            )
        })
    }

    /// Whether images can be read.
    pub fn has_ocr(&self) -> bool {
        #[cfg(feature = "ocr")]
        return self.ocr.is_some();
        #[cfg(not(feature = "ocr"))]
        false
    }

    /// Whether a line OCR reads badly is read again as handwriting (#59).
    pub fn has_htr(&self) -> bool {
        #[cfg(feature = "ocr")]
        return self.ocr.as_ref().is_some_and(|o| o.has_htr());
        #[cfg(not(feature = "ocr"))]
        false
    }

    /// Whether the NER model runs.
    pub fn has_ner(&self) -> bool {
        self.detector.has_ner()
    }

    /// Whether PDF pages can be rendered.
    pub fn has_pdf(&self) -> bool {
        #[cfg(feature = "pdf")]
        return self.pdfium.is_some();
        #[cfg(not(feature = "pdf"))]
        false
    }

    /// This engine with `action` overriding the policy's actions (`None`:
    /// the policy's), as `--action` does; `pseudonymize` needs a key.
    pub fn with_action(&self, action: Option<Action>) -> Result<Self, Error> {
        if action == Some(Action::Pseudonymize) && self.key.is_none() {
            return Err(Error::KeyMissing);
        }
        let mut engine = self.clone();
        engine.action = action;
        Ok(engine)
    }

    /// This engine holding every type to `min_confidence` for one run, in
    /// place of the policy's default and every type's own threshold, as
    /// `--min-confidence` does (ADR-0046); `None`: the policy's. From 0 to
    /// [`MAX_RUN_CONFIDENCE`], so that a finding at 1.0 (a valid checksum, a
    /// policy's list) always stays. Above a threshold of the policy, the
    /// report asks for a review and says by how much.
    pub fn with_min_confidence(&self, min_confidence: Option<f32>) -> Result<Self, Error> {
        if let Some(c) = min_confidence
            && !(0.0..=MAX_RUN_CONFIDENCE).contains(&c)
        {
            return Err(Error::MinConfidence(c));
        }
        let mut engine = self.clone();
        engine.detector.set_min_confidence(min_confidence);
        Ok(engine)
    }

    /// This engine writing a picture whose verify rounds did not settle,
    /// with the last round's boxes filled too and a review asked for
    /// (`--unverified`, ADR-0026), instead of failing.
    pub fn with_unverified(&self, unverified: bool) -> Self {
        let mut engine = self.clone();
        engine.unverified = unverified;
        engine
    }

    /// This engine writing every text it reads, with each candidate and
    /// the policy's verdict on it, to `explain`: what `scan --explain` shows
    /// (#40). It changes nothing about what is found or replaced. The
    /// readings hold the values in clear.
    pub fn with_explain(&self, explain: Explain) -> Self {
        let mut engine = self.clone();
        engine.explain = Some(explain);
        engine
    }

    /// Whether this engine records an explanation (`scan --explain`).
    pub(crate) fn explaining(&self) -> bool {
        self.explain.is_some()
    }

    /// Measures of a picture's candidate, for `explain` (#175); nothing
    /// without one.
    pub(crate) fn explain_measures(
        &self,
        text: &str,
        span: (usize, usize),
        measures: &crate::decider::Measures,
    ) {
        if let Some(explain) = &self.explain {
            explain.measure(text, span, measures);
        }
    }

    pub(crate) fn unverified(&self) -> bool {
        self.unverified
    }

    /// This engine with the marks a user made on one document (#34): each
    /// `missed` value is found as its type wherever the document holds it
    /// (a deny value, ADR-0044, which wins over `allow`), each `released`
    /// value is left (an allow value). For this run only: the policy is not
    /// changed. Fail closed: a value both missed and released is found.
    pub fn with_marks(
        &self,
        missed: &[(EntityType, String)],
        released: &[String],
    ) -> Result<Self, Error> {
        if missed.is_empty() && released.is_empty() {
            return Ok(self.clone());
        }
        let mut policy = self.detector.policy().clone();
        for (entity, value) in missed {
            policy.deny.push(crate::policy::Deny {
                entity: entity.clone(),
                values: vec![value.clone()],
                files: Vec::new(),
                parts: false,
                read: None,
            });
        }
        for value in released {
            if !policy.allow.values.contains(value) {
                policy.allow.values.push(value.clone());
            }
        }
        self.with_policy(&policy)
    }

    /// This engine with `policy` in place of its own, its models and the
    /// run's threshold kept: a rule tried before it is saved (#34).
    pub fn with_policy(&self, policy: &Policy) -> Result<Self, Error> {
        let mut engine = self.clone();
        engine.detector = self.detector.with_policy(policy)?;
        Ok(engine)
    }

    /// This engine with a learned decider (#35), unless the policy switched
    /// it off (`[decider] enabled = false`): it may lift a candidate below
    /// its threshold into the findings, and never drops one.
    pub fn with_decider(&self, decider: std::sync::Arc<crate::decider::Decider>) -> Self {
        let mut engine = self.clone();
        if engine.detector.policy().decider.enabled {
            engine.detector.set_decider(Some(decider));
        }
        engine
    }

    /// This engine with a head that marks weak findings in pictures as
    /// likely no personal data (#175, [`crate::decider::DEMOTE_HEAD`]). It
    /// marks only while the policy leaves it on (`[decider] enabled` and
    /// `demote`); a marked finding stays filled.
    pub fn with_demoter(&self, head: std::sync::Arc<crate::decider::Decider>) -> Self {
        let mut engine = self.clone();
        engine.demoter = head.marks_findings().then_some(head);
        engine
    }

    /// The head that marks weak findings, when one is loaded and the policy
    /// leaves it on.
    pub(crate) fn demoter(&self) -> Option<&crate::decider::Decider> {
        let policy = &self.detector.policy().decider;
        self.demoter
            .as_deref()
            .filter(|_| policy.enabled && policy.demote)
    }

    /// This engine without its learned decider when `off` (`--no-decider`):
    /// it neither lifts nor marks; with `false` as it was.
    pub fn without_decider(&self, off: bool) -> Self {
        let mut engine = self.clone();
        if off {
            engine.detector.set_decider(None);
            engine.demoter = None;
        }
        engine
    }

    /// Whether a learned decider runs (#35).
    pub fn has_decider(&self) -> bool {
        self.detector.has_decider()
    }

    /// This engine with the areas a user marked on a picture (#34), for this
    /// run: each `missed` area is reported as its type and filled with the
    /// picture's first reading (ADR-0053); what a detector finds inside a
    /// `released` area is left, in every round of the check. A still
    /// image's area has no frame, a PDF page's names its page; an area that
    /// lies on no page or wholly outside its picture is an error.
    pub fn with_picture_marks(&self, missed: Vec<(Area, EntityType)>, released: Vec<Area>) -> Self {
        let mut engine = self.clone();
        engine.picture_marks = std::sync::Arc::new(PictureMarks { missed, released });
        engine
    }

    #[cfg_attr(not(feature = "ocr"), allow(dead_code))]
    pub(crate) fn picture_marks(&self) -> &PictureMarks {
        &self.picture_marks
    }

    /// Whether this run has areas marked on a picture (#34).
    pub fn has_picture_marks(&self) -> bool {
        !self.picture_marks.missed.is_empty() || !self.picture_marks.released.is_empty()
    }

    /// Fail closed: each area marked as missed was reported (detector
    /// `mark`) by the run that made `findings`. One that was not lies on no
    /// page of the input or wholly outside its picture, and would leave
    /// what the user marked.
    fn every_area_marked(&self, findings: &[Finding]) -> Result<(), Error> {
        // Reported where it starts, on its frame (clipped at the far edges
        // only).
        let reported = |a: &Area| {
            findings.iter().any(|f| {
                f.detector == crate::finding::MARK_DETECTOR
                    && matches!(f.location, Location::Region { frame, x, y, .. }
                        if frame == a.frame && x == a.x && y == a.y)
            })
        };
        match self.picture_marks.missed.iter().find(|(a, _)| !reported(a)) {
            Some((area, _)) => Err(Error::Format(format!(
                "an area marked at {},{} ({}x{}){} lies on no page of the input or outside its picture",
                area.x,
                area.y,
                area.width,
                area.height,
                area.frame
                    .map(|p| format!(" on page or frame {p}"))
                    .unwrap_or_default()
            ))),
            None => Ok(()),
        }
    }

    /// This engine writing pictures without the `veilq <version>` mark
    /// (`--no-watermark`, ADR-0050) when `off`; with `false` as it was. A
    /// policy that switched the mark off is not overridden.
    pub fn without_watermark(&self, off: bool) -> Self {
        let mut engine = self.clone();
        engine.no_watermark |= off;
        engine
    }

    /// Whether a table's columns with personal data are still to be found
    /// (ADR-0088): on in the policy, and not yet decided for this input.
    pub(crate) fn wants_columns(&self) -> bool {
        self.columns.is_none() && self.policy().tables.whole_column
    }

    /// This engine for the scan that finds a table's columns: it fills no
    /// column, explains nothing, and counts the candidates it lifts (#129)
    /// apart, so that the run after it counts them once.
    pub(crate) fn scanning_columns(&self) -> Self {
        let mut engine = self.clone();
        engine.columns = Some(std::sync::Arc::default());
        engine.column_scan = true;
        engine.explain = None;
        engine.lifted = Some(std::sync::Arc::default());
        engine
    }

    /// This engine for an input read as it comes (NDJSON from a pipe): no
    /// column is filled whole (ADR-0088), which would need the whole input
    /// before the first line is written. Each cell keeps its own findings.
    pub fn streamed(&self) -> Self {
        self.with_columns(HashMap::new())
    }

    /// This engine with a table's columns to fill whole, by their key.
    pub(crate) fn with_columns(&self, columns: HashMap<String, EntityType>) -> Self {
        let mut engine = self.clone();
        engine.columns = Some(std::sync::Arc::new(columns));
        engine
    }

    /// The type a column, by its key, is filled whole as, if it is.
    pub(crate) fn column(&self, key: &str) -> Option<&EntityType> {
        self.columns.as_ref().and_then(|c| c.get(key))
    }

    /// Whether the policy leaves `value` (`allow`, or a release in the UI,
    /// which joins `allow.values`): a cell holding it is not filled for its
    /// column either.
    pub(crate) fn allows(&self, value: &str) -> bool {
        self.detector.allowed(value.trim())
    }

    /// [`fill_cell`] for the cell `text` of a column filled as `column`,
    /// unless the policy allows its value (ADR-0088).
    pub(crate) fn fill_column_cell(
        &self,
        text: &str,
        found: &mut Vec<Candidate>,
        column: &EntityType,
    ) {
        if !self.allows(text) {
            fill_cell(text, found, column);
        }
    }

    /// Whether a picture this engine writes carries the mark (ADR-0050).
    pub fn watermarks(&self) -> bool {
        !self.no_watermark && self.detector.policy().picture.watermark
    }

    /// Whether a pseudonym key is set: `pseudonymize` works.
    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }

    /// Renders PDFs with PDFium (ADR-0023).
    #[cfg(feature = "pdf")]
    pub fn with_pdfium(mut self, pdfium: &'static pdfium_render::prelude::Pdfium) -> Self {
        self.pdfium = Some(pdfium);
        self
    }

    /// A PDF, redacted (ADR-0023); without OCR and PDFium an error.
    pub(crate) fn pdf(&self, input: &[u8], apply: bool) -> Result<crate::office::Outcome, Error> {
        if let Some(missing) = self.pictures_missing() {
            return Err(Error::Format(format!(
                "a PDF is read as pictures: {missing}"
            )));
        }
        #[cfg(feature = "pdf")]
        if let (Some(ocr), Some(pdfium)) = (&self.ocr, self.pdfium) {
            return crate::pdf::redact(self, ocr, pdfium, input, apply);
        }
        let _ = (input, apply);
        Err(Error::Format(
            "PDFs need PDFium, which is not installed: `veilq models fetch pdf`".into(),
        ))
    }

    /// What OCR reads inside `area` of `picture` (an image, a GIF's frame or
    /// a PDF's page as PNG): its line and the range read inside the area
    /// (#114); `None` when nothing is; without OCR an error.
    pub fn read_area(
        &self,
        picture: &[u8],
        area: &Area,
    ) -> Result<Option<(String, Range<usize>)>, Error> {
        #[cfg(feature = "ocr")]
        if let Some(ocr) = &self.ocr {
            return crate::visual::read_area(ocr, picture, area);
        }
        let _ = (picture, area);
        Err(Error::Format(
            "reading an area needs OCR, which is not installed: `veilq models fetch ocr`".into(),
        ))
    }

    /// The first `max` pages of a PDF as PNG, as redaction reads them, and
    /// the number of pages; without PDFium an error.
    pub fn pdf_pages(&self, input: &[u8], max: usize) -> Result<(Vec<Vec<u8>>, usize), Error> {
        #[cfg(feature = "pdf")]
        if let Some(pdfium) = self.pdfium {
            return crate::pdf::pages(pdfium, input, max);
        }
        let _ = (input, max);
        Err(Error::Format(
            "PDFs need PDFium, which is not installed: `veilq models fetch pdf`".into(),
        ))
    }

    /// An image, redacted (ADR-0023); without OCR an error (ADR-0003).
    pub(crate) fn image(&self, input: &[u8], apply: bool) -> Result<crate::office::Outcome, Error> {
        if let Some(missing) = self.pictures_missing() {
            return Err(Error::Format(missing));
        }
        #[cfg(feature = "ocr")]
        if let Some(ocr) = &self.ocr {
            return crate::visual::image(self, ocr, input, apply);
        }
        let _ = (input, apply);
        Err(Error::Format("this build reads no images".into()))
    }

    /// Runs the NER model beside the patterns (ADR-0022).
    #[cfg(feature = "ner")]
    pub fn with_ner(mut self, ner: std::sync::Arc<crate::ner::Ner>) -> Self {
        self.detector.set_ner(ner);
        self
    }

    /// The report of a run: without NER it asks for a review, since names
    /// that no word marks may be left (ADR-0022).
    fn report(&self, findings: Vec<Finding>, mut reasons: Vec<crate::Reason>) -> Report {
        if !self.detector.has_ner() {
            reasons.insert(
                0,
                crate::Reason::new(
                    "ner_missing",
                    "NER did not run: names without a word that marks them (`Frau`, `Hallo`, a column `name`) may be left; `veilq models fetch ner`",
                ),
            );
        }
        // A threshold raised for this run lets through what the policy
        // would have found (ADR-0046).
        reasons.extend(self.detector.raised_thresholds());
        // The findings the learned decider marked (#175): still filled, or
        // left unfilled by the policy's `[decider] drop`. A part's reasons
        // (a picture in a document) give way to the count over the whole.
        let marked = findings
            .iter()
            .filter(|f| f.likely_false && !f.dropped)
            .count();
        let dropped = findings.iter().filter(|f| f.dropped).count();
        reasons.retain(|r| !crate::decider::is_doubt_reason(r));
        if marked > 0 {
            reasons.push(crate::decider::marked_reason(marked));
        }
        if dropped > 0 {
            reasons.push(crate::decider::dropped_reason(dropped));
        }
        let mut report = Report::new(findings);
        report.set_reasons(reasons);
        report.purposes = self.detector.policy().effective_purposes();
        report
    }

    /// A file's or folder's name with what a detector finds in it replaced,
    /// in characters every file system takes, its extension kept
    /// (ADR-0063); `None` when nothing was found.
    pub fn redact_name(&self, name: &str) -> Result<Option<String>, Error> {
        let mut scratch = crate::office::Outcome::default();
        crate::mail::redact_file_name(self, name, "", (0, 0), true, &mut scratch)
    }

    /// The findings in `text`, decided (for formats beside this module).
    pub(crate) fn findings(&self, text: &str, context: &str) -> Result<Vec<Candidate>, Error> {
        self.decided(text, context, true, Source::Text, false)
    }

    /// [`findings`](Self::findings) in text OCR read off a picture: a
    /// failed checksum costs less (ADR-0037).
    pub(crate) fn ocr_findings(&self, text: &str, context: &str) -> Result<Vec<Candidate>, Error> {
        self.decided(text, context, true, Source::Ocr, false)
    }

    /// [`ocr_findings`](Self::ocr_findings) in a picture read again after
    /// its boxes were filled (ADR-0026): the explanation marks it a check.
    pub(crate) fn ocr_findings_again(
        &self,
        text: &str,
        context: &str,
    ) -> Result<Vec<Candidate>, Error> {
        self.decided(text, context, true, Source::Ocr, true)
    }

    /// [`ocr_findings`](Self::ocr_findings) in another reading of a line
    /// OCR read badly (ADR-0067), named `how` in the explanation: it finds
    /// the file's names but learns none, as a misreading would teach a
    /// misread word.
    pub(crate) fn ocr_findings_read_again(
        &self,
        text: &str,
        context: &str,
        how: &'static str,
    ) -> Result<Vec<Candidate>, Error> {
        self.decided_as(text, context, true, Source::Ocr, Pass::Again(how))
    }

    /// The detector's findings in `text`, written to the explanation when
    /// there is one; with `placeholders`, what lies inside one of veilq's
    /// own placeholders (`<PERSON>`, `[PERSON:0a1b2c3d]`, ADR-0001) is
    /// dropped, so a model that reads `<PERSON>` as a name changes nothing.
    /// A `verify` reading finds the file's names but learns none: it reads
    /// veilq's own output, its stand-ins and placeholders (#112).
    fn decided(
        &self,
        text: &str,
        context: &str,
        placeholders: bool,
        source: Source,
        verify: bool,
    ) -> Result<Vec<Candidate>, Error> {
        let pass = if verify { Pass::Check } else { Pass::First };
        self.decided_as(text, context, placeholders, source, pass)
    }

    /// [`decided`](Self::decided) in a reading of the kind `pass`.
    fn decided_as(
        &self,
        text: &str,
        context: &str,
        placeholders: bool,
        source: Source,
        pass: Pass,
    ) -> Result<Vec<Candidate>, Error> {
        let decisions = self.decisions(text, context, placeholders, source, pass)?;
        // A check's reading finds again what a reading before it lifted.
        if pass != Pass::Check {
            self.count_lifted(
                decisions
                    .iter()
                    .filter(|d| d.lifted && d.verdict == Verdict::Kept)
                    .count(),
            );
        }
        Ok(decisions
            .into_iter()
            .filter(|d| d.verdict == Verdict::Kept)
            .map(|d| d.candidate)
            .collect())
    }

    /// [`findings`](Self::findings) with whether the learned decider lifted
    /// each, not yet counted: for a text read under several contexts, whose
    /// written findings are counted once by the caller (#129).
    pub(crate) fn findings_uncounted(
        &self,
        text: &str,
        context: &str,
    ) -> Result<Vec<(Candidate, bool)>, Error> {
        Ok(self
            .decisions(text, context, true, Source::Text, Pass::First)?
            .into_iter()
            .filter(|d| d.verdict == Verdict::Kept)
            .map(|d| (d.candidate, d.lifted))
            .collect())
    }

    /// Adds `n` lifted candidates to the run's count.
    pub(crate) fn count_lifted(&self, n: usize) {
        if let Some(lifted) = &self.lifted {
            lifted.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// [`decided`](Self::decided)'s decisions on every candidate, its
    /// lifted ones not yet counted.
    fn decisions(
        &self,
        text: &str,
        context: &str,
        placeholders: bool,
        source: Source,
        pass: Pass,
    ) -> Result<Vec<crate::detect::Decision>, Error> {
        static PLACEHOLDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"\\?<[A-Z][A-Z0-9_]*\\?>|\[[A-Z][A-Z0-9_]*:[0-9a-f]{8}\]")
                .expect("a valid regex")
        });
        let mut found = self.detector.candidates(text, context, source)?;
        // In a picture's page, a name across the cells of a row is two
        // values, not one (ADR-0083): a row of labels read as one name. It
        // is decided nowhere and learns no name of the file; each cell is
        // read as a line of its own. Other types stay: a street and its town
        // stand in two cells of one row.
        let across: Vec<Candidate> = if source == Source::Ocr {
            let (across, within) = found.into_iter().partition(|c| {
                c.entity.as_str() == "PERSON"
                    && text[c.start..c.end].contains(crate::detect::CELL_GAP)
            });
            found = within;
            across
        } else {
            Vec::new()
        };
        let decide = |names: Option<&crate::names::Names>| {
            let mut all = found.clone();
            if let Some(n) = names {
                // One that repeats a candidate as strong on its span adds
                // nothing but a line to the explanation.
                let repeats = |c: &Candidate| {
                    found.iter().any(|f| {
                        (f.start, f.end) == (c.start, c.end)
                            && f.entity == c.entity
                            && f.confidence >= c.confidence
                    })
                };
                all.extend(
                    n.candidates(text, source)?
                        .into_iter()
                        .filter(|c| !repeats(c)),
                );
            }
            let mut decisions = self.detector.resolve(text, all, self.explain.is_some());
            if placeholders && crate::patch::on("placeholder-drop") && text.contains(['<', '[']) {
                let spans: Vec<Range<usize>> =
                    PLACEHOLDER.find_iter(text).map(|m| m.range()).collect();
                for d in &mut decisions {
                    let c = &d.candidate;
                    if d.verdict == Verdict::Kept
                        && spans.iter().any(|s| s.start <= c.start && c.end <= s.end)
                    {
                        d.verdict = Verdict::Placeholder;
                    }
                }
            }
            Ok::<_, Error>(decisions)
        };
        let mut decisions = decide(self.names.as_deref())?;
        // The file's names (ADR-0047): a person found in the input goes on
        // the list, and a name new to it is looked for in this text too.
        if let Some(names) = self
            .names
            .as_ref()
            .filter(|_| pass == Pass::First || !crate::patch::on("verify-learns-no-names"))
        {
            let kept = |d: &&crate::detect::Decision| d.verdict == Verdict::Kept;
            let own = |d: &&crate::detect::Decision| {
                d.candidate.detector != crate::names::DETECTOR
                    && d.candidate.detector != crate::names::VALUES_DETECTOR
            };
            let persons: Vec<(usize, usize, f32)> = decisions
                .iter()
                .filter(kept)
                .filter(own)
                .filter(|d| d.candidate.entity.as_str() == "PERSON")
                .filter(|d| !lone_guess(text, d, &decisions))
                .map(|d| (d.candidate.start, d.candidate.end, d.candidate.confidence))
                .collect();
            // The file's values (ADR-0059): every other type found here but
            // an IPv4 address, which has a version number's shape and is
            // told from one only by a word before it.
            let values: Vec<(usize, usize, &EntityType, f32)> = decisions
                .iter()
                .filter(kept)
                .filter(own)
                .filter(|d| match d.candidate.entity.as_str() {
                    "PERSON" => false,
                    "IP_ADDRESS" => !crate::patch::on("values-skip-ip"),
                    _ => true,
                })
                .map(|d| {
                    let c = &d.candidate;
                    (c.start, c.end, &c.entity, c.confidence)
                })
                .collect();
            let spans = |ds: &[crate::detect::Decision]| -> Vec<(usize, usize)> {
                ds.iter()
                    .filter(kept)
                    .map(|d| (d.candidate.start, d.candidate.end))
                    .collect()
            };
            if names.read(text, source, &persons, &values, &spans(&decisions)) {
                decisions = decide(Some(names))?;
            }
        }
        if let Some(explain) = &self.explain {
            // The candidates across cells, said so, in the explanation only.
            let mut all = decisions.clone();
            all.extend(across.into_iter().map(|c| crate::detect::Decision {
                threshold: self.threshold(&c.entity),
                candidate: c,
                verdict: Verdict::Cells,
                raised: false,
                features: Vec::new(),
                lifted: false,
            }));
            explain.record(text, context, &all, pass);
        }
        Ok(decisions)
    }

    /// `text` cut into pieces: what stays (`false`) and each finding's
    /// replacement (`true`), in order; the pseudonym of each finding. What a
    /// `pseudonymize` or `fake` replacement stood for goes to `mapping`.
    ///
    /// **verify**: the new text is read again. A model reads context, and a
    /// name it scored just below its threshold may cross it once the text
    /// around it changed: what verify finds outside the replacements is added
    /// to `found` and replaced too, for up to three rounds. What is left then
    /// stops the run (ADR-0003).
    #[allow(clippy::type_complexity)]
    pub(crate) fn replace(
        &self,
        text: &str,
        context: &str,
        found: &mut Vec<Candidate>,
        mapping: &mut Vec<Entry>,
    ) -> Result<(Vec<(String, bool)>, Vec<Option<String>>), Error> {
        const ROUNDS: usize = 3;
        for round in 1..=ROUNDS {
            let mut entries = Vec::new();
            let (pieces, pseudonyms) = self.replace_once(text, found, &mut entries)?;
            let left = self.leftovers(text, context, found, &pieces)?;
            if left.is_empty() {
                mapping.extend(entries);
                return Ok((pieces, pseudonyms));
            }
            if round == ROUNDS {
                return Err(Error::Leftover {
                    entity: left[0].entity.as_str().to_owned(),
                    detector: left[0].detector.clone(),
                });
            }
            found.extend(left);
            found.sort_by_key(|c| c.start);
        }
        unreachable!("the last round returns")
    }

    fn replace_once(
        &self,
        text: &str,
        found: &[Candidate],
        mapping: &mut Vec<Entry>,
    ) -> Result<Replaced, Error> {
        let mut pieces: Vec<(String, bool)> = Vec::new();
        let mut pseudonyms = Vec::new();
        let mut at = 0;
        for c in found {
            pieces.push((text[at..c.start].to_owned(), false));
            let value = &text[c.start..c.end];
            let action = self.action_for(c);
            let mut replacement =
                action.replacement(&c.entity, value, self.key.as_ref(), &self.faker)?;
            if self.markdown && action == Action::Mask {
                replacement = format!("\\<{}\\>", c.entity.as_str());
            }
            pseudonyms.push((action == Action::Pseudonymize).then(|| replacement.clone()));
            if matches!(action, Action::Pseudonymize | Action::Fake) {
                mapping.push(Entry {
                    replacement: replacement.clone(),
                    entity: c.entity.as_str().to_owned(),
                    value: value.to_owned(),
                });
            }
            pieces.push((replacement, true));
            at = c.end;
        }
        pieces.push((text[at..].to_owned(), false));
        Ok((pieces, pseudonyms))
    }

    /// What the detector finds in the new text outside the replacements, at
    /// its place in the old text.
    fn leftovers(
        &self,
        text: &str,
        context: &str,
        found: &[Candidate],
        pieces: &[(String, bool)],
    ) -> Result<Vec<Candidate>, Error> {
        let new: String = pieces.iter().map(|(p, _)| p.as_str()).collect();
        // Each kept piece: its range in the new text and where it starts in
        // the old one.
        let mut kept: Vec<(Range<usize>, usize)> = Vec::new();
        let (mut new_at, mut old_at, mut k) = (0, 0, 0);
        for (p, replaced) in pieces {
            if *replaced {
                old_at = found[k].end;
                k += 1;
            } else {
                kept.push((new_at..new_at + p.len(), old_at));
                old_at += p.len();
            }
            new_at += p.len();
        }
        let mut out = Vec::new();
        for f in self.decided(&new, context, false, Source::Text, true)? {
            let Some((range, old)) = kept
                .iter()
                .find(|(r, _)| r.start <= f.start && f.end <= r.end)
            else {
                // Overlapping a replacement: the replacement's own text.
                continue;
            };
            let start = old + (f.start - range.start);
            let end = old + (f.end - range.start);
            debug_assert!(text.is_char_boundary(start) && text.is_char_boundary(end));
            out.push(Candidate { start, end, ..f });
        }
        Ok(out)
    }

    /// The policy this engine decides by.
    pub fn policy(&self) -> &Policy {
        self.detector.policy()
    }

    /// The segment with `found` replaced, encoded as it was; the
    /// replacements' ranges in it; the pseudonym of each finding. What a
    /// `pseudonymize` or `fake` replacement stood for goes to `mapping`.
    #[allow(clippy::type_complexity)]
    fn apply(
        &self,
        seg: &Segment,
        found: &mut Vec<Candidate>,
        mapping: &mut Vec<Entry>,
    ) -> Result<(String, Vec<Range<usize>>, Vec<Option<String>>), Error> {
        let (pieces, pseudonyms) = self.replace(&seg.text, &seg.context, found, mapping)?;
        let new: String = pieces.iter().map(|(p, _)| p.as_str()).collect();
        let quote = seg.enc.needs_quotes(&new);
        let mut raw = String::new();
        let mut ranges = Vec::new();
        if quote {
            raw.push('"');
        }
        for (p, r) in &pieces {
            let start = raw.len();
            seg.enc.encode_into(p, quote, &mut raw);
            if *r {
                ranges.push(start..raw.len());
            }
        }
        if quote {
            raw.push('"');
        }
        Ok((raw, ranges, pseudonyms))
    }
}

/// A text cut into kept pieces and replacements (`true`), and the pseudonym
/// of each finding.
type Replaced = (Vec<(String, bool)>, Vec<Option<String>>);

/// What a streamed run found.
pub struct Run {
    pub report: Report,
    pub input_spans: Vec<Range<usize>>,
    pub output_spans: Vec<Range<usize>>,
    /// What each `pseudonymize` and `fake` replacement stood for: for a
    /// mapping file only (ADR-0018), never for a report.
    pub mapping: Vec<Entry>,
}

#[derive(Default)]
struct State {
    /// Input bytes and lines before the current chunk.
    offset: usize,
    line: u64,
    out_offset: usize,
    findings: Vec<Finding>,
    input_spans: Vec<Range<usize>>,
    output_spans: Vec<Range<usize>>,
    mapping: Vec<Entry>,
    csv: CsvState,
}

#[derive(Default)]
struct CsvState {
    /// Rows read so far.
    row: u64,
    header: Vec<String>,
}

/// Lines of a chunk: the line and column of a byte offset.
struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
    first: u64,
}

impl<'a> LineIndex<'a> {
    fn new(text: &'a str, lines_before: u64) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self {
            text,
            starts,
            first: lines_before + 1,
        }
    }

    fn at(&self, offset: usize) -> (u64, u64) {
        let i = self.starts.partition_point(|&s| s <= offset) - 1;
        let column = self.text[self.starts[i]..offset.min(self.text.len())]
            .chars()
            .count()
            + 1;
        (self.first + i as u64, column as u64)
    }
}

// ------------------------------------------------------------------ segments

#[derive(Debug, Clone, Copy, PartialEq)]
enum Enc {
    Plain,
    Json,
    /// A JSON number; with a finding it becomes a string.
    JsonNumber,
    CsvQuoted,
    CsvUnquoted(u8),
}

impl Enc {
    fn needs_quotes(self, new: &str) -> bool {
        match self {
            Self::JsonNumber => true,
            Self::CsvUnquoted(d) => new
                .bytes()
                .any(|b| b == d || b == b'"' || b == b'\n' || b == b'\r'),
            _ => false,
        }
    }

    fn encode_into(self, s: &str, quoted: bool, out: &mut String) {
        match self {
            Self::Plain => out.push_str(s),
            Self::Json | Self::JsonNumber => {
                let json = serde_json::to_string(s).expect("a string serialises");
                out.push_str(&json[1..json.len() - 1]);
            }
            Self::CsvQuoted => out.push_str(&s.replace('"', "\"\"")),
            Self::CsvUnquoted(_) if quoted => out.push_str(&s.replace('"', "\"\"")),
            Self::CsvUnquoted(_) => out.push_str(s),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Place {
    Text,
    /// A JSON string; `key` when it is an object's key, not a value.
    Json {
        pointer: String,
        key: bool,
    },
    Csv {
        row: u64,
        column: u64,
    },
}

#[derive(Debug, Clone)]
struct Segment {
    /// The raw bytes in the chunk.
    raw: Range<usize>,
    text: String,
    /// (decoded offset, raw offset) where an escape ends: between two marks
    /// the bytes are the same.
    marks: Vec<(usize, usize)>,
    context: String,
    enc: Enc,
    place: Place,
}

impl Segment {
    fn plain(text: &str) -> Self {
        Self {
            raw: 0..text.len(),
            text: text.to_owned(),
            marks: vec![(0, 0)],
            context: String::new(),
            enc: Enc::Plain,
            place: Place::Text,
        }
    }

    fn raw_of(&self, decoded: usize) -> usize {
        let i = self.marks.partition_point(|(d, _)| *d <= decoded) - 1;
        let (d, r) = self.marks[i];
        r + (decoded - d)
    }

    fn shift(&mut self, by: usize) {
        self.raw = self.raw.start + by..self.raw.end + by;
        for m in &mut self.marks {
            m.1 += by;
        }
    }

    /// The key of the table's column this segment is a cell of (ADR-0088):
    /// a CSV's column below its head, or a JSON value's pointer with each
    /// array index as `*`. `None` for a head and for text.
    fn column_key(&self) -> Option<String> {
        match &self.place {
            Place::Csv { row, column } => (*row > 1).then(|| format!("csv:{column}")),
            Place::Json { pointer, key } => (!key).then(|| json_column(pointer)),
            Place::Text => None,
        }
    }

    fn location(&self, c: &Candidate, offset: usize, lines: &LineIndex) -> Location {
        match &self.place {
            Place::Text => {
                let (line, column) = lines.at(self.raw_of(c.start));
                Location::Span {
                    part: None,
                    start: (offset + self.raw_of(c.start)) as u64,
                    end: (offset + self.raw_of(c.end)) as u64,
                    line,
                    column,
                }
            }
            Place::Json { pointer, .. } => {
                let (line, column) = lines.at(self.raw_of(c.start));
                Location::Span {
                    part: Some(pointer.clone()),
                    start: c.start as u64,
                    end: c.end as u64,
                    line,
                    column,
                }
            }
            Place::Csv { row, column } => Location::Cell {
                sheet: None,
                row: *row,
                column: *column,
                start: c.start as u64,
                end: c.end as u64,
            },
        }
    }
}

/// Whether a person is one word NER alone took for a name: no other
/// detector proposed a person on its span. It is a finding where it stands,
/// but the file's names do not learn it (ADR-0093): a capitalised word of
/// the text (`Ihnen`, `Sonstige`) the model misread once would be filled
/// wherever the file holds it.
fn lone_guess(text: &str, d: &crate::detect::Decision, all: &[crate::detect::Decision]) -> bool {
    let c = &d.candidate;
    if c.detector != "ner" || crate::detect::name_words(&text[c.start..c.end]).count() != 1 {
        return false;
    }
    !all.iter().any(|o| {
        let o = &o.candidate;
        o.entity.as_str() == "PERSON"
            && o.detector != "ner"
            && o.detector != crate::names::DETECTOR
            && o.start < c.end
            && c.start < o.end
    })
}

// ------------------------------------------------------------------ JSON

/// The strings and numbers of one JSON document, keys included. A key is a
/// segment without context; a value's context is its key (an array's
/// elements: the array's).
fn json_segments(src: &str, context: &str) -> Result<Vec<Segment>, Error> {
    serde_json::from_str::<serde::de::IgnoredAny>(src).map_err(|e| Error::Format(e.to_string()))?;
    let mut scan = JsonScan {
        s: src,
        b: src.as_bytes(),
        i: 0,
        path: Vec::new(),
        out: Vec::new(),
    };
    scan.value(context);
    Ok(scan.out)
}

struct JsonScan<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    path: Vec<String>,
    out: Vec<Segment>,
}

impl JsonScan<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn pointer(&self) -> String {
        self.path
            .iter()
            .map(|p| format!("/{}", p.replace('~', "~0").replace('/', "~1")))
            .collect()
    }

    fn value(&mut self, context: &str) {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return;
                }
                loop {
                    self.ws();
                    let mut key = self.string();
                    let name = key.text.clone();
                    self.path.push(name.clone());
                    key.place = Place::Json {
                        pointer: self.pointer(),
                        key: true,
                    };
                    self.out.push(key);
                    self.ws();
                    self.i += 1; // ':'
                    self.value(&name);
                    self.path.pop();
                    self.ws();
                    let c = self.b[self.i];
                    self.i += 1;
                    if c == b'}' {
                        break;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return;
                }
                let mut n = 0;
                loop {
                    self.path.push(n.to_string());
                    self.value(context);
                    self.path.pop();
                    n += 1;
                    self.ws();
                    let c = self.b[self.i];
                    self.i += 1;
                    if c == b']' {
                        break;
                    }
                }
            }
            b'"' => {
                let mut seg = self.string();
                seg.context = context.to_owned();
                seg.place = Place::Json {
                    pointer: self.pointer(),
                    key: false,
                };
                self.out.push(seg);
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                while self.i < self.b.len() && b"+-0123456789.eE".contains(&self.b[self.i]) {
                    self.i += 1;
                }
                self.out.push(Segment {
                    raw: start..self.i,
                    text: self.s[start..self.i].to_owned(),
                    marks: vec![(0, start)],
                    context: context.to_owned(),
                    enc: Enc::JsonNumber,
                    place: Place::Json {
                        pointer: self.pointer(),
                        key: false,
                    },
                });
            }
            _ => {
                while self.i < self.b.len() && self.b[self.i].is_ascii_alphabetic() {
                    self.i += 1;
                }
            }
        }
    }

    /// The string at `self.i` (its opening quote), decoded.
    fn string(&mut self) -> Segment {
        self.i += 1;
        let start = self.i;
        let mut text = String::new();
        let mut marks = vec![(0, start)];
        loop {
            match self.b[self.i] {
                b'"' => break,
                b'\\' => {
                    let (c, len) = self.escape();
                    text.push(c);
                    self.i += len;
                    marks.push((text.len(), self.i));
                }
                _ => {
                    let run_end = self.b[self.i..]
                        .iter()
                        .position(|b| *b == b'"' || *b == b'\\')
                        .map_or(self.b.len(), |p| self.i + p);
                    text.push_str(&self.s[self.i..run_end]);
                    self.i = run_end;
                }
            }
        }
        let end = self.i;
        self.i += 1;
        Segment {
            raw: start..end,
            text,
            marks,
            context: String::new(),
            enc: Enc::Json,
            place: Place::Text,
        }
    }

    /// The escape at `self.i` and its length in bytes.
    fn escape(&self) -> (char, usize) {
        let hex = |at: usize| u32::from_str_radix(&self.s[at..at + 4], 16).unwrap_or(0xFFFD);
        match self.b[self.i + 1] {
            b'n' => ('\n', 2),
            b't' => ('\t', 2),
            b'r' => ('\r', 2),
            b'b' => ('\u{8}', 2),
            b'f' => ('\u{c}', 2),
            b'u' => {
                let hi = hex(self.i + 2);
                if (0xD800..0xDC00).contains(&hi) && self.b.get(self.i + 6) == Some(&b'\\') {
                    let lo = hex(self.i + 8);
                    let c = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                    (char::from_u32(c).unwrap_or('\u{FFFD}'), 12)
                } else {
                    (char::from_u32(hi).unwrap_or('\u{FFFD}'), 6)
                }
            }
            other => (char::from(other), 2),
        }
    }
}

// ------------------------------------------------------------------ CSV

/// `,`, `;` or tab: whichever the first line has most of outside quotes.
fn sniff_delimiter(line: &str) -> u8 {
    let mut counts = [0usize; 3];
    let mut quoted = false;
    for b in line.bytes() {
        match b {
            b'"' => quoted = !quoted,
            b',' if !quoted => counts[0] += 1,
            b';' if !quoted => counts[1] += 1,
            b'\t' if !quoted => counts[2] += 1,
            _ => {}
        }
    }
    let max = counts.iter().copied().max().unwrap_or(0);
    b",;\t"[counts
        .iter()
        .position(|&c| c == max && max > 0)
        .unwrap_or(0)]
}

/// The cells of whole records (RFC 4180). The first row is the header: its
/// names are the context of their columns.
/// The detector of a cell filled because its column holds personal data
/// (ADR-0088).
pub const COLUMN_DETECTOR: &str = "column";

/// A cell of a column with personal data is filled whole (ADR-0088): as the
/// type of its own longest finding of personal data, else as the column's
/// type. A finding that covers the cell already stays as it is, of any type
/// (a card number in a column of e-mail addresses stays a card number).
pub(crate) fn fill_cell(text: &str, found: &mut Vec<Candidate>, column: &EntityType) {
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    let whole = found.iter().any(|c| c.start <= start && c.end >= end);
    let own = found
        .iter()
        .filter(|c| COLUMN_TYPES.contains(&c.entity.as_str()))
        .max_by_key(|c| c.end - c.start)
        .map(|c| c.entity.clone());
    if start < end && !whole {
        *found = vec![Candidate {
            start,
            end,
            entity: own.unwrap_or_else(|| column.clone()),
            confidence: 1.0,
            detector: COLUMN_DETECTOR.to_owned(),
        }];
    }
}

/// The types whose findings make a column one with personal data
/// (ADR-0088): a person, how to reach or find them, and their numbers.
pub(crate) const COLUMN_TYPES: &[&str] = &[
    "PERSON",
    "ADDRESS",
    "EMAIL_ADDRESS",
    "PHONE_NUMBER",
    "IBAN_CODE",
    "DATE_OF_BIRTH",
    "CUSTOMER_NUMBER",
    "COURT_FILE_NUMBER",
];

/// A JSON value's column: its pointer with each array index as `*`
/// (`/3/kontakt` and `/7/kontakt` are one column).
fn json_column(pointer: &str) -> String {
    let parts: Vec<&str> = pointer
        .split('/')
        .map(|p| {
            if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
                "*"
            } else {
                p
            }
        })
        .collect();
    format!("json:{}", parts.join("/"))
}

/// Per column of a table, its non-empty cells below the head.
fn table_cells(bytes: &[u8], format: Format) -> Result<HashMap<String, usize>, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::NotUtf8 { line: 0 })?;
    let segments = match format {
        Format::Csv { delimiter } => {
            let d = delimiter.unwrap_or_else(|| sniff_delimiter(text.lines().next().unwrap_or("")));
            csv_segments(text, d, &mut CsvState::default())?
        }
        Format::Json => json_segments(text, "")?,
        Format::Ndjson => {
            let mut all = Vec::new();
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                all.extend(json_segments(line, "")?);
            }
            all
        }
        _ => Vec::new(),
    };
    let mut cells: HashMap<String, usize> = HashMap::new();
    for seg in segments.iter().filter(|s| !s.text.trim().is_empty()) {
        if let Some(k) = seg.column_key() {
            *cells.entry(k).or_default() += 1;
        }
    }
    Ok(cells)
}

/// The columns of a table to fill whole (ADR-0088): those at least
/// `min_cells` and `min_share` of whose non-empty cells hold a finding of
/// [`COLUMN_TYPES`], each with the type most of those cells hold.
fn sensitive_columns(
    found: &[Finding],
    cells: &HashMap<String, usize>,
    tables: &crate::policy::Tables,
) -> HashMap<String, EntityType> {
    sensitive_columns_by(found, cells, tables, |location| match location {
        Location::Cell {
            sheet: None,
            row,
            column,
            ..
        } if *row > 1 => Some((format!("csv:{column}"), format!("{row}"))),
        Location::Span {
            part: Some(pointer),
            line,
            ..
        } => Some((json_column(pointer), format!("{line}:{pointer}"))),
        _ => None,
    })
}

/// [`sensitive_columns`] with the column and the cell of a finding's place
/// given by `place`: `None` for a place in no table's body.
pub(crate) fn sensitive_columns_by(
    found: &[Finding],
    cells: &HashMap<String, usize>,
    tables: &crate::policy::Tables,
    place: impl Fn(&Location) -> Option<(String, String)>,
) -> HashMap<String, EntityType> {
    // Per column, its cells with personal data, and per type how many.
    let mut hit: HashMap<String, std::collections::BTreeSet<String>> = HashMap::new();
    let mut types: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for f in found {
        // A finding the policy drops or the decider holds for likely no
        // personal data does not make a column one with personal data.
        if !COLUMN_TYPES.contains(&f.entity.as_str()) || f.dropped || f.likely_false {
            continue;
        }
        let Some((key, cell)) = place(&f.location) else {
            continue;
        };
        if hit.entry(key.clone()).or_default().insert(cell) {
            *types
                .entry(key)
                .or_default()
                .entry(f.entity.as_str().to_owned())
                .or_default() += 1;
        }
    }
    hit.into_iter()
        .filter_map(|(key, rows)| {
            let n = cells.get(&key).copied().unwrap_or(0);
            let enough =
                rows.len() >= tables.min_cells && rows.len() as f32 >= tables.min_share * n as f32;
            let entity = types
                .get(&key)?
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                .and_then(|(e, _)| EntityType::new(e).ok())?;
            enough.then_some((key, entity))
        })
        .collect()
}

fn csv_segments(src: &str, d: u8, state: &mut CsvState) -> Result<Vec<Segment>, Error> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut column = 1u64;
    let mut row = state.row + 1;
    while i < b.len() {
        let mut seg = if b[i] == b'"' {
            i += 1;
            let start = i;
            let mut text = String::new();
            let mut marks = vec![(0, start)];
            loop {
                if i >= b.len() {
                    return Err(Error::Format(format!(
                        "row {row}: a quoted field is not closed"
                    )));
                }
                if b[i] == b'"' {
                    if b.get(i + 1) == Some(&b'"') {
                        text.push('"');
                        i += 2;
                        marks.push((text.len(), i));
                        continue;
                    }
                    break;
                }
                let run_end = b[i..]
                    .iter()
                    .position(|c| *c == b'"')
                    .map_or(b.len(), |p| i + p);
                text.push_str(&src[i..run_end]);
                i = run_end;
            }
            let end = i;
            i += 1;
            if i < b.len() && b[i] != d && b[i] != b'\n' && b[i] != b'\r' {
                return Err(Error::Format(format!(
                    "row {row}: text after a closing quote"
                )));
            }
            Segment {
                raw: start..end,
                text,
                marks,
                context: String::new(),
                enc: Enc::CsvQuoted,
                place: Place::Text,
            }
        } else {
            let start = i;
            while i < b.len() && b[i] != d && b[i] != b'\n' && b[i] != b'\r' {
                i += 1;
            }
            Segment {
                raw: start..i,
                text: src[start..i].to_owned(),
                marks: vec![(0, start)],
                context: String::new(),
                enc: Enc::CsvUnquoted(d),
                place: Place::Text,
            }
        };
        if row == 1 {
            state.header.push(seg.text.clone());
        } else if let Some(name) = state.header.get(column as usize - 1) {
            seg.context = name.clone();
        }
        seg.place = Place::Csv { row, column };
        if !seg.text.is_empty() {
            out.push(seg);
        }
        if i < b.len() && b[i] == d {
            i += 1;
            column += 1;
            continue;
        }
        if i < b.len() && b[i] == b'\r' {
            i += 1;
        }
        if i < b.len() && b[i] == b'\n' {
            i += 1;
        }
        state.row = row;
        row += 1;
        column = 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        Engine::new(&Policy::default(), None, b"seed", None).unwrap()
    }

    #[test]
    fn a_candidate_comes_with_the_shape_of_its_text_and_its_place() {
        // #175: named measures for a learned head.
        let m = text_measures("Lena Brandt 42");
        assert_eq!(m["text.len"], 14.0);
        assert_eq!(m["text.words"], 3.0);
        assert_eq!(m["text.title"], 0.0, "42 starts with no capital");
        assert!((m["text.caps"] - 2.0 / 14.0).abs() < 1e-6);
        assert!((m["text.digits"] - 2.0 / 14.0).abs() < 1e-6);
        assert_eq!(text_measures("Lena Brandt")["text.title"], 1.0);

        let explain = Explain::new();
        let e = engine().with_explain(explain.clone());
        let text = "Ansprechpartnerin: Frau Lena Brandt";
        e.scan_str(text, Format::Text).unwrap();
        // A picture's caller places a candidate it found in a reading.
        let (start, end) = {
            let readings = explain.0.lock().unwrap();
            let c = readings
                .iter()
                .flat_map(|r| r.candidates.iter())
                .find(|c| c.entity == "PERSON")
                .expect("the name is a candidate");
            (c.start, c.end)
        };
        e.explain_measures(
            text,
            (start, end),
            &box_measures((100, 40, 300, 60), (1000, 200)),
        );
        let readings = explain.take();
        let c = readings
            .iter()
            .flat_map(|r| r.candidates.iter())
            .find(|c| c.start == start && c.end == end && c.measures.contains_key("box.x"))
            .expect("placed");
        assert_eq!(c.measures["box.x"], 0.1);
        assert_eq!(c.measures["box.y"], 0.2);
        assert_eq!(c.measures["box.w"], 0.2);
        assert_eq!(c.measures["box.h"], 0.1);
        assert_eq!(c.measures["box.below"], 0.7);
        assert!(c.measures.contains_key("text.len"));

        // The same line in two places: each reading keeps its own place.
        let line = "Frau Lena Brandt";
        e.scan_str(line, Format::Text).unwrap();
        e.scan_str(line, Format::Text).unwrap();
        let (start, end) = {
            let readings = explain.0.lock().unwrap();
            let c = readings
                .iter()
                .flat_map(|r| r.candidates.iter())
                .find(|c| c.entity == "PERSON")
                .expect("the name is a candidate");
            (c.start, c.end)
        };
        for y in [20, 120] {
            e.explain_measures(
                line,
                (start, end),
                &box_measures((100, y, 300, y + 20), (1000, 200)),
            );
        }
        let ys: Vec<f32> = explain
            .take()
            .iter()
            .flat_map(|r| r.candidates.iter())
            .filter(|c| c.start == start && c.end == end)
            .filter_map(|c| c.measures.get("box.y").copied())
            .collect();
        assert_eq!(ys, vec![0.1, 0.6]);
    }

    /// The values of `report`'s findings in `input` (by the input's spans).
    fn values(input: &str, r: &Redacted) -> Vec<String> {
        r.input_spans
            .iter()
            .map(|s| input[s.clone()].to_owned())
            .collect()
    }

    #[test]
    fn a_name_found_once_is_found_wherever_the_file_names_it() {
        // The surname stands in a note before the row whose column names
        // it a person: read whole, the input is read a second time. Two of
        // three notes name a person, so the whole column would be filled
        // (ADR-0088); switched off here to see the names of the file.
        let csv = "name,notiz\nMira Albers,Albers ruft zurück\nKai Jost,Rückruf an Jonas Brandt\nJonas Brandt,\n";
        let cells = Policy::parse("version = 1\n[tables]\nwhole_column = false\n").unwrap();
        let engine = || Engine::new(&cells, None, b"seed", None).unwrap();
        let r = engine()
            .scan_str(csv, Format::Csv { delimiter: None })
            .unwrap();
        let found = values(csv, &r);
        assert!(found.iter().any(|v| v == "Albers"), "{found:?}");
        assert!(
            r.report
                .findings
                .iter()
                .any(|f| f.detector == crate::names::DETECTOR),
            "{:?}",
            r.report.findings
        );
        assert!(
            !r.report.review_reasons.iter().any(|r| r == NAMES_LATE),
            "{:?}",
            r.report.review_reasons
        );
        let redacted = engine()
            .redact_str(csv, Format::Csv { delimiter: None })
            .unwrap();
        assert!(!redacted.text.contains("Albers"), "{}", redacted.text);

        // Within one text, before the finding the name came from.
        let text = "Brandt ruft an.\nIhr Herr Jonas Brandt\n";
        let found = values(text, &engine().scan_str(text, Format::Text).unwrap());
        assert!(found.iter().any(|v| v == "Brandt"), "{found:?}");

        // Off in the policy: each text to its own detectors.
        let off = Policy::parse("version = 1\n[names]\neverywhere = false\n").unwrap();
        let e = Engine::new(&off, None, b"seed", None).unwrap();
        let found = values(text, &e.scan_str(text, Format::Text).unwrap());
        assert!(!found.iter().any(|v| v == "Brandt"), "{found:?}");
    }

    #[test]
    fn one_word_ner_alone_took_for_a_name_is_not_learned() {
        let text = "Wir danken Ihnen. Herr Brandt und Mira Albers";
        let at = |w: &str| text.find(w).unwrap();
        let decision = |w: &str, detector: &str, verdict: Verdict| crate::detect::Decision {
            candidate: Candidate {
                start: at(w),
                end: at(w) + w.len(),
                entity: EntityType::new("PERSON").unwrap(),
                confidence: 0.8,
                detector: detector.into(),
            },
            verdict,
            threshold: 0.6,
            raised: false,
            features: Vec::new(),
            lifted: false,
        };
        let all = vec![
            decision("Ihnen", "ner", Verdict::Kept),
            decision("Brandt", "ner", Verdict::Kept),
            // A pattern of a salutation proposed `Herr Brandt` too: the
            // longer NER finding claimed the span, the cue stays.
            decision("Herr Brandt", "pattern:de.salutation", Verdict::Overlap),
            decision("Mira Albers", "ner", Verdict::Kept),
            // The file's names are no cue: they learned from NER.
            decision("Ihnen", crate::names::DETECTOR, Verdict::Overlap),
        ];
        let lone: Vec<&str> = all
            .iter()
            .filter(|d| super::lone_guess(text, d, &all))
            .map(|d| &text[d.candidate.start..d.candidate.end])
            .collect();
        assert_eq!(lone, ["Ihnen"]);
    }

    #[test]
    fn a_name_read_in_lower_case_one_letter_off_asks_for_a_review() {
        // A picture's OCR text that holds a learned name without its
        // capital and one letter off (#138).
        let run = |ocr: &'static str| {
            engine()
                .whole(
                    |e| {
                        e.findings("Mandant: Corvin Albrecht", "")?;
                        e.ocr_findings(ocr, "")?;
                        e.scan_str("", Format::Text)
                    },
                    |r| &mut r.report,
                )
                .unwrap()
                .report
        };
        let doubtful = run("Kopie an aibrecht");
        assert!(doubtful.review_required);
        assert!(
            doubtful.review_reasons.iter().any(|r| r == NAMES_DOUBTFUL),
            "{:?}",
            doubtful.review_reasons
        );
        let clean = run("Kopie an Aibrecht");
        assert!(
            !clean.review_reasons.iter().any(|r| r == NAMES_DOUBTFUL),
            "{:?}",
            clean.review_reasons
        );
    }

    #[test]
    fn an_area_marked_where_nothing_is_is_an_error() {
        let area = |frame, x| Area {
            frame,
            x,
            y: 5,
            width: 20,
            height: 10,
        };
        let person = EntityType::new("PERSON").unwrap();
        let e = engine().with_picture_marks(
            vec![
                (area(Some(1), 10), person.clone()),
                (area(Some(3), 10), person),
            ],
            Vec::new(),
        );
        let mark = |frame| Finding {
            entity: EntityType::new("PERSON").unwrap(),
            location: Location::Region {
                part: None,
                frame,
                x: 10,
                y: 5,
                width: 20,
                height: 10,
            },
            confidence: 1.0,
            detector: crate::finding::MARK_DETECTOR.into(),
            pseudonym: None,
            likely_false: false,
            dropped: false,
        };
        // A PDF of two pages: the area on page 3 lies on none (#34).
        let err = e.every_area_marked(&[mark(Some(1))]).unwrap_err();
        assert!(err.to_string().contains("on page or frame 3"), "{err}");
        assert!(e.every_area_marked(&[mark(Some(1)), mark(Some(3))]).is_ok());
        assert!(engine().every_area_marked(&[]).is_ok(), "no marks");
    }

    #[test]
    fn a_verify_round_learns_no_names() {
        // A verify round reads veilq's own output: a stand-in name (`fake`),
        // or a label a model takes for a name beside a placeholder
        // (`Kundennummer <ACCOUNT_ID>`, #112). What it finds is filled there;
        // learned, every such word of the file would be filled too.
        let text = "Herr Jonas Brandt";
        let later = "Brandt kommt";
        let found = |e: &Engine, t: &str, verify: bool| -> Vec<String> {
            e.decided(t, "", false, Source::Text, verify)
                .unwrap()
                .into_iter()
                .map(|c| t[c.start..c.end].to_owned())
                .collect()
        };
        let e = engine().with_names();
        assert!(!found(&e, text, true).is_empty(), "found in the round");
        assert!(found(&e, later, false).is_empty(), "not learned");
        // Read from the input, the name is learned as before.
        let e = engine().with_names();
        found(&e, text, false);
        assert_eq!(found(&e, later, false), ["Brandt"]);
    }

    #[test]
    fn another_reading_of_a_line_learns_no_names() {
        // Another reading of a line read badly (ADR-0067) may misread a
        // word into a name; learned, that word would be filled everywhere.
        let e = engine().with_names();
        let found = e
            .ocr_findings_read_again("Herr Jonas Brandt", "", "contrast")
            .unwrap();
        assert!(!found.is_empty(), "found in that reading");
        let later = e.ocr_findings("Brandt kommt", "").unwrap();
        assert!(later.is_empty(), "not learned: {later:?}");
    }

    #[test]
    fn a_streamed_run_learns_names_forward_and_asks_for_a_review_behind() {
        let csv = "name,notiz\nKai Jost,Albers ruft zurück\nMira Albers,\nKai Jost,Albers erneut\n";
        let run = engine()
            .run(csv.as_bytes(), None, Format::Csv { delimiter: None })
            .unwrap();
        // The later note is found, the earlier one is left and reported.
        assert_eq!(
            run.input_spans
                .iter()
                .filter(|s| &csv[(*s).clone()] == "Albers")
                .count(),
            1,
            "{:?}",
            run.report.findings
        );
        assert!(
            run.report
                .review_reasons
                .iter()
                .any(|r| r == NAMES_LATE_STREAMED)
        );
    }

    #[test]
    fn an_explanation_changes_nothing_and_says_why() {
        let text = "Sehr geehrte Frau Mira Albers, geb. 14.03.1987.\n\
                    Wir bestätigen Ihnen hiermit gerne den Termin am 02.05.2026.\n\
                    Ihr Zeichen: C:\\Users\\Public\\Dokumente\n";
        let plain = engine().scan_str(text, Format::Text).unwrap();
        let explain = Explain::new();
        let explaining = engine().with_explain(explain.clone());
        assert_eq!(explaining.scan_str(text, Format::Text).unwrap(), plain);
        assert_eq!(
            engine()
                .with_explain(Explain::new())
                .redact_str(text, Format::Text)
                .unwrap(),
            engine().redact_str(text, Format::Text).unwrap()
        );
        let readings = explain.take();
        assert!(explain.take().is_empty(), "take empties the list");
        assert!(readings.iter().all(|r| !r.verify), "a scan reads once");

        // A redaction reads its new text again: that reading is a check,
        // and it finds the date below the threshold a second time.
        let redacting = Explain::new();
        engine()
            .with_explain(redacting.clone())
            .redact_str(text, Format::Text)
            .unwrap();
        let checks: Vec<Reading> = redacting.take().into_iter().filter(|r| r.verify).collect();
        assert!(!checks.is_empty());
        assert!(
            checks
                .iter()
                .flat_map(|r| &r.candidates)
                .any(|c| c.value == "02.05.2026"),
            "{checks:?}"
        );
        let verdict = |value: &str| {
            readings
                .iter()
                .flat_map(|r| &r.candidates)
                .find(|c| c.value == value)
                .map(|c| c.verdict)
        };
        assert_eq!(verdict("14.03.1987"), Some(Verdict::Kept));
        assert_eq!(verdict("02.05.2026"), Some(Verdict::BelowThreshold));
        assert_eq!(verdict("Public"), Some(Verdict::Account));
        let kept = readings
            .iter()
            .flat_map(|r| &r.candidates)
            .filter(|c| c.verdict == Verdict::Kept)
            .count();
        assert_eq!(kept, plain.report.findings.len());
    }

    #[test]
    fn a_threshold_for_one_run_replaces_the_policys_and_a_raised_one_asks_for_a_review() {
        let text = "Sehr geehrte Frau Mira Albers, geb. 14.03.1987.\n\
                    Wir bestätigen Ihnen hiermit gerne den Termin am 02.05.2026.\n\
                    IBAN DE89 3704 0044 0532 0130 00\n";
        let raised = |r: &Report| {
            r.review_reasons
                .iter()
                .filter(|s| s.contains("raised"))
                .cloned()
                .collect::<Vec<_>>()
        };
        let plain = engine().scan_str(text, Format::Text).unwrap().report;
        assert!(raised(&plain).is_empty(), "{:?}", plain.review_reasons);
        // The policy's own threshold, given for the run: nothing changes.
        let same = engine()
            .with_min_confidence(Some(0.7))
            .unwrap()
            .scan_str(text, Format::Text)
            .unwrap()
            .report;
        assert_eq!(same, plain);
        // Lower: more is found, and no review is asked for because of it.
        let lower = engine()
            .with_min_confidence(Some(0.1))
            .unwrap()
            .scan_str(text, Format::Text)
            .unwrap()
            .report;
        assert!(lower.findings.len() > plain.findings.len());
        assert!(raised(&lower).is_empty(), "{:?}", lower.review_reasons);
        // Higher: less, the review says by how much, and a finding at 1.0
        // (a valid IBAN) stays at the top of the range.
        let higher = engine()
            .with_min_confidence(Some(MAX_RUN_CONFIDENCE))
            .unwrap()
            .scan_str(text, Format::Text)
            .unwrap()
            .report;
        assert!(higher.findings.len() < plain.findings.len());
        assert!(higher.findings.iter().all(|f| f.confidence >= 0.95));
        assert!(
            higher
                .findings
                .iter()
                .any(|f| f.entity.as_str() == "IBAN_CODE"),
            "{:?}",
            higher.findings
        );
        assert!(higher.review_required);
        assert_eq!(
            raised(&higher),
            ["threshold raised from 70 % to 95 % for this run"]
        );
        for bad in [0.96, -0.1, f32::NAN] {
            assert!(matches!(
                engine().with_min_confidence(Some(bad)),
                Err(Error::MinConfidence(_))
            ));
        }
    }

    #[test]
    fn a_run_threshold_below_the_default_still_raises_a_lower_type() {
        // `legal` holds names and addresses to 0.6 and court file numbers to
        // 0.5: 0.65 lets through what it would have found.
        let policy = Policy::parse("version = 1\npurposes = [\"legal\"]\n").unwrap();
        let e = Engine::new(&policy, None, b"s", None)
            .unwrap()
            .with_min_confidence(Some(0.65))
            .unwrap();
        let report = e.scan_str("Hallo", Format::Text).unwrap().report;
        let raised: Vec<_> = report
            .review_reasons
            .iter()
            .filter(|s| s.contains("raised"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            raised,
            [
                "threshold for ADDRESS raised from 60 % to 65 % for this run",
                "threshold for COURT_FILE_NUMBER raised from 50 % to 65 % for this run",
                "threshold for PERSON raised from 60 % to 65 % for this run",
            ]
        );
    }

    #[test]
    fn a_placeholder_is_never_a_finding() {
        // A model reads `<PERSON>` as a name; redacting a redacted text again
        // turned `<DATE_OF_BIRTH>` into `<PERSON>`. Placeholders are veilq's
        // own output (ADR-0001), not personal data.
        let policy = Policy::parse(
            "version = 1\n[[patterns]]\nname = \"caps\"\nentity = \"PERSON\"\nregex = '[A-Z]{3,}(?:_[A-Z]+)?'\n",
        )
        .unwrap();
        let e = Engine::new(&policy, None, b"s", None).unwrap();
        let text = "geb. <DATE_OF_BIRTH>, Kunde [PERSON:0a1b2c3d], <PERSON>";
        assert!(e.findings(text, "").unwrap().is_empty());
        let found = e.findings("Kunde MEIER", "").unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_find_across_the_cells_of_a_pictures_row_is_none_and_learns_no_name() {
        // A picture's page joins the cells of a row with two spaces: a row
        // of shortcut labels under their icons. A name never spans two
        // cells (ADR-0083); each cell is read as a line of its own.
        let policy = Policy::parse(
            "version = 1\n[[patterns]]\nname = \"two\"\nentity = \"PERSON\"\nregex = '\\p{Lu}\\p{Ll}+\\s+\\p{Lu}\\p{Ll}+'\nconfidence = 0.9\n[[patterns]]\nname = \"town\"\nentity = \"ADDRESS\"\nregex = 'Ahornweg 4\\s+\\d{5} Lindhagen'\nconfidence = 0.9\n",
        )
        .unwrap();
        let e = Engine::new(&policy, None, b"s", None).unwrap();
        let page = "Planwerk  Tavon  Kartei";
        assert!(e.ocr_findings(page, "").unwrap().is_empty());
        // A street and its town in two cells of a row stay one address.
        let address = e.ocr_findings("Ahornweg 4  31456 Lindhagen", "").unwrap();
        assert_eq!(address.len(), 1);
        assert_eq!(address[0].entity.as_str(), "ADDRESS");
        // Nothing learned: the labels are not names of the file.
        assert!(e.ocr_findings("Tavon", "").unwrap().is_empty());
        // Within one cell, and in text that is no picture's, it stands.
        assert_eq!(
            e.ocr_findings("Lena Hoffmann  Kartei", "").unwrap().len(),
            1
        );
        assert_eq!(e.findings("Planwerk  Tavon", "").unwrap().len(), 1);
    }

    #[test]
    fn pictures_without_their_readers_are_an_error() {
        // An engine without OCR (and PDFium) reads no image and no PDF,
        // rather than passing them through (ADR-0003).
        for name in ["png", "jpeg", "webp", "gif", "pdf"] {
            let format = Format::from_name(name).unwrap();
            assert!(format.is_container());
            assert!(matches!(
                engine().run_bytes(b"not read", format, true),
                Err(Error::Format(_))
            ));
        }
    }

    #[test]
    fn text_is_redacted_in_place() {
        let input = "Hallo Jonas Brandt,\nRückruf unter 0421 5550173.\n";
        let r = engine().redact_str(input, Format::Text).unwrap();
        assert_eq!(r.text, "Hallo <PERSON>,\nRückruf unter <PHONE_NUMBER>.\n");
        assert_eq!(&input[r.input_spans[1].clone()], "0421 5550173");
        assert_eq!(&r.text[r.output_spans[1].clone()], "<PHONE_NUMBER>");
        assert_eq!(
            r.report.findings[1].location,
            Location::Span {
                part: None,
                start: 35,
                end: 47,
                line: 2,
                column: 15
            }
        );
    }

    #[test]
    fn json_keeps_its_layout_and_escapes() {
        let input = "{\n  \"name\": \"Mira Albers\",\n  \"note\": \"Tel.\\u0020 0421 5550173\",\n  \"n\": 4711\n}\n";
        let r = engine().redact_str(input, Format::Json).unwrap();
        assert_eq!(
            r.text,
            "{\n  \"name\": \"<PERSON>\",\n  \"note\": \"Tel.  <PHONE_NUMBER>\",\n  \"n\": 4711\n}\n"
        );
        serde_json::from_str::<serde_json::Value>(&r.text).unwrap();
        let Location::Span { part, line, .. } = &r.report.findings[1].location else {
            panic!()
        };
        assert_eq!((part.as_deref(), *line), (Some("/note"), 3));
        assert_eq!(&input[r.input_spans[1].clone()], "0421 5550173");
    }

    #[test]
    fn a_number_that_is_personal_data_becomes_a_string() {
        let r = engine().redact_str("{\"telefon\": 04215550173}", Format::Json);
        // A JSON number cannot start with 0: serde refuses it, veilq too.
        assert!(matches!(r, Err(Error::Format(_))));
        let r = engine()
            .redact_str("{\"steuer_id\": 57381942656}", Format::Json)
            .unwrap();
        assert_eq!(r.text, "{\"steuer_id\": \"<TAX_ID>\"}");
    }

    #[test]
    fn ndjson_lines_are_documents() {
        let input = "{\"user\":\"lena.vogt@example.org\"}\n\n{\"by\":\"Jonas Brandt\"}\n";
        let r = engine().redact_str(input, Format::Ndjson).unwrap();
        assert_eq!(
            r.text,
            "{\"user\":\"<EMAIL_ADDRESS>\"}\n\n{\"by\":\"<PERSON>\"}\n"
        );
        let Location::Span { line, .. } = r.report.findings[1].location else {
            panic!()
        };
        assert_eq!(line, 3);
        assert!(matches!(
            engine().redact_str("{\"a\":1}\n{oops}\n", Format::Ndjson),
            Err(Error::Format(m)) if m.starts_with("line 2")
        ));
    }

    #[test]
    fn a_column_with_personal_data_is_filled_whole() {
        // ADR-0088: two of three cells of `kontakt` hold an e-mail address,
        // the third a word no detector reads as one; the column is filled
        // whole, its head stays. `notiz` has one finding of three cells:
        // below the share, each cell keeps its own findings.
        let input = "kontakt;notiz;betrag\n\
            mira.albers@example.org;ruft an;12,00\n\
            folgt;jonas.brandt@example.org;8,50\n\
            lena.sommer@example.org;ok;3,10\n";
        let r = engine()
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        assert_eq!(
            r.text,
            "kontakt;notiz;betrag\n\
            <EMAIL_ADDRESS>;ruft an;12,00\n\
            <EMAIL_ADDRESS>;<EMAIL_ADDRESS>;8,50\n\
            <EMAIL_ADDRESS>;ok;3,10\n"
        );
        assert!(
            r.report.findings.iter().any(|f| f.detector == "column"
                && f.location
                    == Location::Cell {
                        sheet: None,
                        row: 3,
                        column: 1,
                        start: 0,
                        end: 5,
                    }),
            "{:?}",
            r.report.findings
        );
        // A JSON list of objects: the same, by its key.
        let input = r#"[{"mail":"mira.albers@example.org"},{"mail":"folgt"},{"mail":"lena.sommer@example.org"}]"#;
        let r = engine().redact_str(input, Format::Json).unwrap();
        assert!(!r.text.contains("folgt"), "{}", r.text);
        // Switched off, each cell keeps its own findings.
        let policy = Policy::parse("version = 1\n[tables]\nwhole_column = false\n").unwrap();
        let e = Engine::new(&policy, None, b"s", None).unwrap();
        let r = e.redact_str(input, Format::Json).unwrap();
        assert!(r.text.contains("folgt"), "{}", r.text);
    }

    #[test]
    fn a_column_below_the_share_keeps_its_cells() {
        // ADR-0088: two findings in seven cells are below a third; the
        // other cells stay. NDJSON lines count as rows of one table.
        let mut input = String::from("notiz\n");
        input.push_str("mira.albers@example.org\njonas.brandt@example.org\n");
        for w in ["offen", "erledigt", "folgt", "ok", "neu"] {
            input.push_str(w);
            input.push('\n');
        }
        let r = engine()
            .redact_str(&input, Format::Csv { delimiter: None })
            .unwrap();
        assert!(r.text.contains("erledigt\nfolgt\nok\nneu"), "{}", r.text);
        assert!(r.report.findings.iter().all(|f| f.detector != "column"));
        let input = "{\"mail\":\"mira.albers@example.org\"}\n{\"mail\":\"folgt\"}\n{\"mail\":\"lena.sommer@example.org\"}\n";
        let r = engine().redact_str(input, Format::Ndjson).unwrap();
        assert!(!r.text.contains("folgt"), "{}", r.text);
        assert!(r.text.contains("\"mail\""), "{}", r.text);
    }

    #[test]
    fn a_column_fill_leaves_an_allowed_value_and_a_cell_a_finding_covers() {
        // An allowed value (the policy, or a release in the UI, which joins
        // `allow.values`) stays in a column filled whole.
        let input = "kontakt\nmira.albers@example.org\nZentrale\nlena.sommer@example.org\nfolgt\n";
        let policy = Policy::parse("version = 1\n[allow]\nvalues = [\"Zentrale\"]\n").unwrap();
        let e = Engine::new(&policy, None, b"s", None).unwrap();
        let r = e
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        assert!(r.text.contains("\nZentrale\n"), "{}", r.text);
        assert!(!r.text.contains("folgt"), "{}", r.text);
        let released = engine().with_marks(&[], &["Zentrale".into()]).unwrap();
        let r = released
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        assert!(r.text.contains("\nZentrale\n"), "{}", r.text);
        // A card number in a column of e-mail addresses stays a card number.
        // (Its head names a card: without that word a number stays below
        // the threshold.)
        let input = "kontakt oder karte\nmira.albers@example.org\n4111 1111 1111 1111\nlena.sommer@example.org\n";
        let r = engine()
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        assert!(r.text.contains("\n<CREDIT_CARD>\n"), "{}", r.text);
    }

    #[test]
    fn an_objects_keys_make_no_column() {
        // ADR-0088: keys are no cells. Addresses as keys do not fill the
        // numbers below them.
        let input = r#"[{"mira.albers@example.org": "3"}, {"mira.albers@example.org": "5"}, {"mira.albers@example.org": "7"}]"#;
        let r = engine().redact_str(input, Format::Json).unwrap();
        assert!(
            r.report.findings.iter().all(|f| f.detector != "column"),
            "{}",
            r.text
        );
    }

    #[test]
    fn findings_dropped_or_likely_false_make_no_column() {
        let tables = crate::policy::Tables::default();
        let cells: HashMap<String, usize> = [("csv:1".to_owned(), 3)].into();
        let finding = |row: u64, dropped: bool, likely_false: bool| Finding {
            entity: EntityType::new("PERSON").unwrap(),
            location: Location::Cell {
                sheet: None,
                row,
                column: 1,
                start: 0,
                end: 4,
            },
            confidence: 0.6,
            detector: "ner".into(),
            pseudonym: None,
            likely_false,
            dropped,
        };
        let kept = [finding(2, false, false), finding(3, false, false)];
        assert!(sensitive_columns(&kept, &cells, &tables).contains_key("csv:1"));
        let doubted = [finding(2, true, false), finding(3, false, true)];
        assert!(sensitive_columns(&doubted, &cells, &tables).is_empty());
    }

    #[test]
    fn a_streamed_table_is_written_as_it_comes() {
        // NDJSON from a pipe (ADR-0088): not held whole to find its columns
        // first, so no column is filled whole; each cell keeps its findings.
        let input = "{\"mail\":\"mira.albers@example.org\"}\n{\"mail\":\"folgt\"}\n{\"mail\":\"lena.sommer@example.org\"}\n";
        let r = engine()
            .streamed()
            .redact_str(input, Format::Ndjson)
            .unwrap();
        assert!(r.text.contains("\"folgt\""), "{}", r.text);
        assert!(!r.text.contains("example.org"), "{}", r.text);
    }

    #[test]
    fn csv_cells_know_their_column() {
        let input =
            "name;geburtsdatum;notiz\nMira Albers;14.03.1987;\"Hinweis; Bruder Tobias Kern\"\n";
        let r = engine()
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        assert_eq!(
            r.text,
            "name;geburtsdatum;notiz\n<PERSON>;<DATE_OF_BIRTH>;\"Hinweis; Bruder <PERSON>\"\n"
        );
        assert_eq!(
            r.report.findings[1].location,
            Location::Cell {
                sheet: None,
                row: 2,
                column: 2,
                start: 0,
                end: 10
            }
        );
    }

    #[test]
    fn a_csv_stand_in_with_a_delimiter_is_quoted() {
        let policy = Policy::parse("version = 1\n[defaults]\naction = \"fake\"\n").unwrap();
        let e = Engine::new(&policy, None, b"seed", None).unwrap();
        let input = "id,anschrift\n1,\"Lindenweg 12, 28195 Bremen\"\n2,Wohnhaft Lindenweg 12\n3,Lindenweg 12 28195 Bremen\n";
        let r = e
            .redact_str(input, Format::Csv { delimiter: None })
            .unwrap();
        let lines: Vec<&str> = r.text.lines().collect();
        assert!(
            lines[1].starts_with("1,\"") && lines[1].contains(", "),
            "{}",
            r.text
        );
        assert!(
            lines[3].starts_with("3,\"") && lines[3].ends_with('"'),
            "{}",
            r.text
        );
        assert!(!r.text.contains("Lindenweg"), "{}", r.text);
    }

    #[test]
    fn a_value_across_a_chunk_boundary_is_found() {
        let filler = "Zeile ohne Daten.\n".repeat(CHUNK / 18 + 10);
        let input =
            format!("{filler}Frau Mira\nAlbers, Anschrift Lindenweg 12,\n28195 Bremen\n{filler}");
        let r = engine().redact_str(&input, Format::Text).unwrap();
        assert!(!r.text.contains("Lindenweg"), "address across the cut");
        assert!(r.text.len() > 2 * filler.len());
        // The address over two lines is one finding: its line break goes with it.
        assert!(
            r.text.contains("Anschrift <ADDRESS>\n"),
            "{}",
            &r.text[filler.len()..filler.len() + 80]
        );
        assert_eq!(
            r.text.matches('\n').count(),
            input.matches('\n').count() - 1
        );
    }

    #[test]
    fn what_is_not_text_is_an_error() {
        assert!(matches!(
            engine().run(&[0x48, 0xff, 0x0a][..], None, Format::Text),
            Err(Error::NotUtf8 { line: 1 })
        ));
        assert!(Format::from_path(Path::new("a.odt")).is_err());
        assert_eq!(
            Format::from_path(Path::new("a.DOCX")).unwrap(),
            Format::Docx
        );
        assert!(Format::from_path(Path::new("Makefile")).is_err());
        assert_eq!(Format::from_path(Path::new("x.LOG")).unwrap(), Format::Text);
    }

    #[test]
    fn what_verify_finds_is_replaced_too() {
        // A rule that only matches once the e-mail is replaced: as a model
        // that reads context differently in the new text.
        let policy = Policy::parse(
            "version = 1\n[[patterns]]\nname = \"after-mask\"\nentity = \"SECRET\"\nregex = '<EMAIL_ADDRESS> (?P<pii>[A-Z][a-z]+)'\n",
        )
        .unwrap();
        let e = Engine::new(&policy, None, b"s", None).unwrap();
        let r = e
            .redact_str("Mail a.b@example.org Geheim und mehr", Format::Text)
            .unwrap();
        assert_eq!(r.text, "Mail <EMAIL_ADDRESS> <SECRET> und mehr");
        assert_eq!(r.report.findings.len(), 2);
        assert_eq!(
            &"Mail a.b@example.org Geheim und mehr"[r.input_spans[1].clone()],
            "Geheim"
        );
        // A rule that finds something in every new text never settles.
        let endless = Policy::parse(
            "version = 1\n[[patterns]]\nname = \"chain\"\nentity = \"SECRET\"\nregex = '>\\s?(?P<pii>\\w)'\n",
        )
        .unwrap();
        let e = Engine::new(&endless, None, b"s", None).unwrap();
        assert!(matches!(
            e.redact_str("Mail a.b@example.org a b c d e f", Format::Text),
            Err(Error::Leftover { .. })
        ));
    }

    #[test]
    fn pseudonyms_are_reported() {
        let policy = Policy::parse(
            "version = 1\n[defaults]\naction = \"pseudonymize\"\n[pseudonymize]\nkey_env = \"K\"\n",
        )
        .unwrap();
        assert!(matches!(
            Engine::new(&policy, None, b"s", None),
            Err(Error::KeyMissing)
        ));
        let key = PseudonymKey::new(b"0123456789abcdef".to_vec()).unwrap();
        let e = Engine::new(&policy, Some(key), b"s", None).unwrap();
        let r = e
            .redact_str("mail an a.b@example.org und a.b@example.org", Format::Text)
            .unwrap();
        let p = r.report.findings[0].pseudonym.clone().unwrap();
        assert!(p.starts_with("[EMAIL_ADDRESS:"));
        assert_eq!(r.text, format!("mail an {p} und {p}"));
    }

    #[test]
    fn a_mark_acts_on_this_run_and_a_value_both_missed_and_released_is_found() {
        let text = "Projekt Falkenstein, Kontakt Lena Brandt.\n";
        let entities = |e: &Engine| -> Vec<String> {
            e.scan_str(text, Format::Text)
                .unwrap()
                .report
                .findings
                .iter()
                .map(|f| f.entity.as_str().to_owned())
                .collect()
        };
        let plain = engine();
        assert!(!entities(&plain).contains(&"LOCATION".to_owned()));
        let location = EntityType::new("LOCATION").unwrap();
        let marked = plain
            .with_marks(&[(location.clone(), "Falkenstein".into())], &[])
            .unwrap();
        assert!(entities(&marked).contains(&"LOCATION".to_owned()));
        // The engine it came from is as it was.
        assert!(!entities(&plain).contains(&"LOCATION".to_owned()));
        // A name released is left; released and missed at once, it is found.
        let released = plain.with_marks(&[], &["Lena Brandt".into()]).unwrap();
        assert!(
            !entities(&released).contains(&"PERSON".to_owned()),
            "{:?}",
            entities(&released)
        );
        let both = plain
            .with_marks(
                &[(EntityType::new("PERSON").unwrap(), "Lena Brandt".into())],
                &["Lena Brandt".into()],
            )
            .unwrap();
        assert!(entities(&both).contains(&"PERSON".to_owned()));
    }

    fn decider(json: &str) -> std::sync::Arc<crate::decider::Decider> {
        std::sync::Arc::new(crate::decider::Decider::from_json(json).unwrap())
    }

    /// A head that lifts every candidate it is asked about.
    const LIFTS_ALL: &str = r#"{"version": 1, "manifest": {"name": "all", "trained_on": "a test"},
        "features": [], "base": 8.0, "lift_at": 0.5, "trees": [{"nodes": [{"value": 0.0}]}]}"#;

    #[test]
    fn a_report_lists_dropped_findings_apart_and_counts_doubts_once() {
        let finding = |x: u32, likely_false: bool, dropped: bool| Finding {
            entity: EntityType::new("PERSON").unwrap(),
            location: Location::Region {
                part: Some("word/media/image1.png".into()),
                frame: None,
                x,
                y: 0,
                width: 10,
                height: 10,
            },
            confidence: 0.8,
            detector: "names:file".into(),
            pseudonym: None,
            likely_false,
            dropped,
        };
        // A document with a picture whose own report said so already.
        let reasons = vec![
            crate::decider::marked_reason(1),
            crate::decider::dropped_reason(1),
        ];
        let report = engine().report(
            vec![
                finding(0, false, false),
                finding(20, true, false),
                finding(40, true, false),
                finding(60, true, true),
            ],
            reasons,
        );
        assert_eq!(report.findings.len(), 3);
        assert_eq!(report.dropped.len(), 1);
        let doubts: Vec<crate::ReviewNote> = report
            .reasons()
            .into_iter()
            .filter(crate::decider::is_doubt_reason)
            .map(|r| r.note)
            .collect();
        assert_eq!(
            doubts,
            vec![
                crate::decider::marked_reason(2).note,
                crate::decider::dropped_reason(1).note
            ]
        );
        assert_eq!(report.review_reasons.len(), report.review_notes.len());
        // A container takes a part's report whole, the dropped ones marked.
        let all = report.into_all_findings();
        assert_eq!(all.iter().filter(|f| f.dropped).count(), 1);
        let json = serde_json::to_string(&Report::new(all)).unwrap();
        assert!(json.contains("\"dropped\":[") && !json.contains("\"dropped\":true"));
    }

    #[test]
    fn the_decider_lifts_below_the_threshold_and_says_so() {
        let text = "Termin mit Frau Lena Brandt am 03.12.2026 bestätigt.\n";
        let values = |e: &Engine| -> Vec<String> {
            e.scan_str(text, Format::Text)
                .unwrap()
                .report
                .findings
                .iter()
                .map(|f| f.entity.as_str().to_owned())
                .collect()
        };
        let plain = engine();
        assert!(!values(&plain).contains(&"DATE_OF_BIRTH".to_owned()));
        let lifting = engine().with_decider(decider(crate::decider::tests::BESIDE_NAME));
        assert!(lifting.has_decider());
        let run = lifting.scan_str(text, Format::Text).unwrap();
        assert!(values(&lifting).contains(&"DATE_OF_BIRTH".to_owned()));
        // What the rules found is still found: the decider only adds.
        for e in values(&plain) {
            assert!(values(&lifting).contains(&e), "{e} dropped");
        }
        assert!(
            run.report
                .review_reasons
                .contains(&crate::decider::lifted_reason(1).text),
            "{:?}",
            run.report.review_reasons
        );
        assert!(run.report.review_required);
        // Switched off for the run, or by the policy.
        assert_eq!(values(&lifting.without_decider(true)), values(&plain));
        assert!(lifting.without_decider(false).has_decider());
        let off = Policy::parse("version = 1\n[decider]\nenabled = false\n").unwrap();
        let off = Engine::new(&off, None, b"seed", None)
            .unwrap()
            .with_decider(decider(crate::decider::tests::BESIDE_NAME));
        assert!(!off.has_decider());
        assert_eq!(values(&off), values(&plain));
    }

    #[test]
    fn a_streamed_run_counts_each_lifted_candidate_once() {
        // Longer than a chunk: one date in the chunk's first part, one in
        // the lines it carries into the next (#117).
        let line = "Termin mit Frau Lena Brandt am 03.12.2026 bestätigt.\n";
        let filler = "Eine Zeile ohne Angaben.\n";
        let mut text = String::from(line);
        while text.len() + filler.len() < CHUNK {
            text.push_str(filler);
        }
        text.push_str(line);
        for _ in 0..10 {
            text.push_str(filler);
        }
        let run = engine()
            .with_decider(decider(crate::decider::tests::BESIDE_NAME))
            .scan_str(&text, Format::Text)
            .unwrap();
        let dates = run
            .report
            .findings
            .iter()
            .filter(|f| f.entity.as_str() == "DATE_OF_BIRTH")
            .count();
        assert_eq!(dates, 2);
        assert!(
            run.report
                .review_reasons
                .contains(&crate::decider::lifted_reason(2).text),
            "{:?}",
            run.report.review_reasons
        );
    }

    #[test]
    fn the_decider_never_lifts_a_failed_check_or_an_allowed_value() {
        // An IBAN whose checksum fails, below its threshold without a word
        // like `Konto`, and a date the allow lists name.
        let text = "Referenz DE89370400440532013001, Termin mit Frau Lena Brandt am 03.12.2026.\n";
        let policy = Policy::parse("version = 1\n[allow]\nvalues = [\"03.12.2026\"]\n").unwrap();
        let engine = Engine::new(&policy, None, b"seed", None)
            .unwrap()
            .with_decider(decider(LIFTS_ALL));
        let found: Vec<String> = engine
            .scan_str(text, Format::Text)
            .unwrap()
            .report
            .findings
            .iter()
            .map(|f| f.entity.as_str().to_owned())
            .collect();
        assert!(!found.contains(&"IBAN_CODE".to_owned()), "{found:?}");
        assert!(!found.contains(&"DATE_OF_BIRTH".to_owned()), "{found:?}");
        // Both were candidates below their threshold, and the head lifts
        // whatever it may: without the allow list the date is lifted, the
        // IBAN still is not.
        let explain = Explain::new();
        Engine::new(&Policy::default(), None, b"seed", None)
            .unwrap()
            .with_decider(decider(LIFTS_ALL))
            .with_explain(explain.clone())
            .scan_str(text, Format::Text)
            .unwrap();
        let candidates: Vec<Explained> = explain
            .take()
            .into_iter()
            .flat_map(|r| r.candidates)
            .collect();
        let of = |v: &str| candidates.iter().find(|c| c.value == v).unwrap();
        let iban = of("DE89370400440532013001");
        assert!(
            iban.features.contains(&"check_failed") && !iban.lifted,
            "{iban:?}"
        );
        assert_eq!(iban.verdict, Verdict::BelowThreshold);
        let date = of("03.12.2026");
        assert!(date.lifted && date.verdict == Verdict::Kept, "{date:?}");
    }

    #[test]
    fn the_watermark_is_on_unless_the_policy_or_the_run_switches_it_off() {
        assert!(engine().watermarks());
        assert!(!engine().without_watermark(true).watermarks());
        assert!(engine().without_watermark(false).watermarks());
        let off = Policy::parse("version = 1\n[picture]\nwatermark = false\n").unwrap();
        let off = Engine::new(&off, None, b"seed", None).unwrap();
        assert!(!off.watermarks());
        // `--no-watermark` absent does not turn the policy's `false` back on.
        assert!(!off.without_watermark(false).watermarks());
    }
}
