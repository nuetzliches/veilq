//! Findings and reports: what CLI output and MCP tools return (ADR-0002).
//!
//! A finding names where personal data is and what kind, never what it is:
//! there is no field for the value, nor for an unkeyed hash of it (a hash of
//! a birth date or a postcode is reversed by trying all of them). The only
//! value-derived field is the keyed pseudonym, and only when the action is
//! `pseudonymize`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The report format's version. A change that breaks a reader is a new
/// version.
pub const REPORT_VERSION: u32 = 1;

/// An entity type: upper case ASCII letters, digits and `_`, starting with a
/// letter (`PERSON`, `IBAN_CODE`, a policy's own `FILE_NUMBER`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntityType(String);

impl EntityType {
    pub fn new(name: &str) -> Result<Self, String> {
        let mut chars = name.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_uppercase())
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(format!(
                "`{name}` is not an entity type (upper case letters, digits and `_`, starting with a letter)"
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for EntityType {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "EntityType".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[A-Z][A-Z0-9_]*$"
        })
    }
}

impl TryFrom<String> for EntityType {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::new(&s)
    }
}

impl From<EntityType> for String {
    fn from(e: EntityType) -> String {
        e.0
    }
}

/// Where a finding is. Offsets are byte offsets into the segment's UTF-8
/// text; lines and columns count from 1, columns in characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Location {
    /// A span of text: a plain file, a stream, a text node of a document.
    Span {
        /// The part of a container (`word/document.xml`, an attachment's
        /// name); absent for plain text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        start: u64,
        end: u64,
        line: u64,
        column: u64,
    },
    /// A cell of a table (CSV, a spreadsheet), with the span inside it.
    Cell {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sheet: Option<String>,
        /// Row from 1, the header row included.
        row: u64,
        /// Column from 1.
        column: u64,
        start: u64,
        end: u64,
    },
    /// A region of an image, a page or a frame, in pixels from the top left.
    Region {
        /// The part of a container the image is (`word/media/image1.png`,
        /// an attachment's name); absent for an image file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        /// Page or frame, from 1; absent for a single image.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<u64>,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
}

/// The detector of an area a user marked on a picture (#34).
pub const MARK_DETECTOR: &str = "mark";

/// One piece of personal data found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub entity: EntityType,
    pub location: Location,
    /// From 0 to 1.
    pub confidence: f32,
    /// The detector that found it: `pattern:<locale>.<rule>` for a built-in
    /// pattern, `policy:<name>` for one of the policy, later `ner`, `ocr`;
    /// `names:file` for a name found elsewhere in the same file (ADR-0047).
    pub detector: String,
    /// The keyed pseudonym (ADR-0001), only when the action is `pseudonymize`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pseudonym: Option<String>,
    /// The learned decider marked it as likely no personal data (#175,
    /// ADR-0077); it is filled all the same. Absent when not marked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub likely_false: bool,
    /// Left unfilled by the policy's `[decider] drop` (#175 step 5). Never
    /// written: it travels with the finding through a container's parts,
    /// and the report lists such a finding under `dropped`.
    #[serde(skip)]
    #[schemars(skip)]
    pub dropped: bool,
}

/// The codes of review reasons (ADR-0081). A new kind of reason adds its
/// code here, to the schema (`schema/report.schema.json`) and to the UI's
/// messages; tests check all three.
pub const REVIEW_CODES: &[&str] = &[
    "boxes_only",
    "decider_dropped",
    "decider_lifted",
    "decider_marked",
    "faces_found",
    "faces_left",
    "handwriting",
    "image_blanked",
    "images_blanked",
    "images_removed",
    "mail_headers_removed",
    "names_doubtful",
    "names_late",
    "names_late_streamed",
    "ner_missing",
    "pdf_as_images",
    "printer_settings_kept",
    "signatures_found",
    "threshold_raised",
    "threshold_raised_for",
    "unverified",
    "weak_lines",
];

/// A review reason as a code and its values (ADR-0081). The values are
/// counts, percentages, an entity type, a part's name and a place in a
/// picture; never a value read from the input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewNote {
    /// What kind of reason, stable across versions: one of
    /// [`REVIEW_CODES`]. A reader that does not know a code shows the
    /// sentence of `review_reasons`.
    #[schemars(extend("enum" = REVIEW_CODES))]
    pub code: String,
    /// What the sentence names, by key: `n`, `from`, `to`, `entity`,
    /// `part`, `rounds`, and `x`, `y`, `width`, `height`, `frame` for a
    /// place in a picture.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
}

/// A review reason while a run collects them: the English sentence the
/// report's `review_reasons` holds, and its note. Two reasons are the same
/// when their sentences are.
#[derive(Debug, Clone)]
pub struct Reason {
    pub text: String,
    pub note: ReviewNote,
}

impl Reason {
    /// A reason of `code`, one of [`REVIEW_CODES`]; another is a bug, and
    /// panics in a debug build.
    pub fn new(code: &str, text: impl Into<String>) -> Self {
        debug_assert!(REVIEW_CODES.contains(&code), "unknown review code {code}");
        Self {
            text: text.into(),
            note: ReviewNote {
                code: code.to_owned(),
                values: std::collections::BTreeMap::new(),
            },
        }
    }

    /// The reason with `key` set to `value`.
    pub fn with(mut self, key: &str, value: impl Into<serde_json::Value>) -> Self {
        self.note.values.insert(key.to_owned(), value.into());
        self
    }

    /// The reason of a part (a picture in a document, a mail's attachment)
    /// taken into its container's report: its note names the part, unless
    /// a deeper container named one already.
    pub fn in_part(mut self, part: &str) -> Self {
        self.note
            .values
            .entry("part".to_owned())
            .or_insert_with(|| part.into());
        self
    }

    pub fn code(&self) -> &str {
        &self.note.code
    }
}

impl PartialEq for Reason {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl PartialEq<str> for Reason {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for Reason {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// What a run found and how far its result can be trusted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub version: u32,
    pub findings: Vec<Finding>,
    /// True when the run had a known gap: a detector the policy names was
    /// off, a format was handled with a loss (a PDF's text layer), or the
    /// run raised a threshold above the policy's (ADR-0046). A person
    /// should look at the output.
    pub review_required: bool,
    /// Why `review_required` is set, one sentence each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_reasons: Vec<String>,
    /// The same reasons as codes with their values, one per sentence of
    /// `review_reasons` and in its order (ADR-0081): what a user interface
    /// says in its own language.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_notes: Vec<ReviewNote>,
    /// What the run was for (ADR-0040): the purposes of its policy,
    /// `general` first. A coarse label, nothing about who ran it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub purposes: Vec<String>,
    /// Findings the learned decider left unfilled by the policy's
    /// `[decider] drop` (#175 step 5, ADR-0078): likely no personal data,
    /// not under `findings`, which hold what was filled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<Finding>,
}

impl Report {
    /// A report of `findings`; those marked dropped go to `dropped`.
    pub fn new(findings: Vec<Finding>) -> Self {
        let (dropped, findings) = findings.into_iter().partition(|f| f.dropped);
        Self {
            version: REPORT_VERSION,
            findings,
            review_required: false,
            review_reasons: Vec::new(),
            review_notes: Vec::new(),
            purposes: Vec::new(),
            dropped,
        }
    }

    /// The report's review reasons, each with its note.
    pub fn reasons(&self) -> Vec<Reason> {
        self.review_reasons
            .iter()
            .zip(&self.review_notes)
            .map(|(text, note)| Reason {
                text: text.clone(),
                note: note.clone(),
            })
            .collect()
    }

    /// Sets the review reasons, and asks for a review when there are any.
    pub fn set_reasons(&mut self, reasons: Vec<Reason>) {
        self.review_required = !reasons.is_empty();
        (self.review_reasons, self.review_notes) =
            reasons.into_iter().map(|r| (r.text, r.note)).unzip();
    }

    /// Adds `reason` once and asks for a review.
    pub fn add_reason(&mut self, reason: Reason) {
        if !self.review_reasons.contains(&reason.text) {
            self.review_reasons.push(reason.text);
            self.review_notes.push(reason.note);
        }
        self.review_required = true;
    }

    /// Every finding of the report, the dropped ones marked so: for a
    /// container that takes a part's report into its own.
    pub fn into_all_findings(self) -> Vec<Finding> {
        self.findings
            .into_iter()
            .chain(
                self.dropped
                    .into_iter()
                    .map(|f| Finding { dropped: true, ..f }),
            )
            .collect()
    }

    /// The JSON schema of the report, as `schema/report.schema.json` holds it.
    pub fn json_schema() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(Report)).expect("a schema serialises")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_type_names() {
        assert!(EntityType::new("PERSON").is_ok());
        assert!(EntityType::new("FILE_NUMBER_2").is_ok());
        for bad in ["", "person", "2FA", "FILE-NUMBER", "PERSÖN"] {
            assert!(EntityType::new(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<EntityType>("\"person\"").is_err());
    }

    #[test]
    fn a_finding_has_no_place_for_the_value() {
        let json = serde_json::json!({
            "entity": "PERSON",
            "location": {"kind": "span", "start": 0, "end": 16, "line": 1, "column": 1},
            "confidence": 0.9,
            "detector": "ner",
            "value": "Erika Mustermann"
        });
        assert!(serde_json::from_value::<Finding>(json).is_err());
    }

    #[test]
    fn report_round_trips() {
        let report = Report::new(vec![Finding {
            entity: EntityType::new("IBAN_CODE").unwrap(),
            location: Location::Cell {
                sheet: Some("Sheet1".into()),
                row: 2,
                column: 3,
                start: 0,
                end: 27,
            },
            confidence: 1.0,
            detector: "pattern".into(),
            pseudonym: None,
            likely_false: false,
            dropped: false,
        }]);
        let text = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), report);
    }
}
