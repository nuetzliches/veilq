//! OCR (ADR-0023): PaddleOCR's text detector and its Latin recogniser in
//! ONNX find the lines of text in an image and every character's place.
//!
//! **Detection** (DB): the image, scaled so that its longer side is at most
//! [`MAX_SIDE`] (a small one enlarged up to [`MAX_UPSCALE`] times, a PDF's
//! page read up to [`PAGE_SIDE`]) and both sides are multiples of 32,
//! normalised with the
//! ImageNet mean and deviation, gives a map of text probability; regions above
//! [`PIXEL`] that score at least [`BOX`] become boxes, widened as DB widens
//! them (`unclip`). **Recognition** (CTC): each box, scaled to a height of 48,
//! gives per time step a distribution over blank, the dictionary and a space;
//! the greedy path collapses repeats and drops blanks. The time steps a
//! character holds give its horizontal extent, so a finding inside a line is
//! blacked out alone, not the whole line. Its probability on that path is its
//! score; a character below [`WEAK`] was read badly (#52).

use std::path::Path;
use std::sync::Mutex;

use image::{RgbImage, imageops};
use ort::session::Session;
use ort::value::Tensor;

use crate::Error;

/// The longer side of the image the detector reads.
pub const MAX_SIDE: u32 = 1600;
/// The longer side the detector reads a PDF's page at, when the page is
/// larger than [`MAX_SIDE`] (ADR-0066): an A4 page at 200 dpi whole. Scaled
/// down to 1600, the small print of a scanned letter's side column was read
/// at lines seven pixels high, and a name there stood unfound.
pub const PAGE_SIDE: u32 = 2400;
/// How far the detector enlarges a small image towards [`MAX_SIDE`]. A
/// screenshot passed on scaled down has lines eight pixels high: read at that
/// size, DB split a line of an address and lost most of the IBAN below it;
/// twice as large, it found both whole.
const MAX_UPSCALE: f32 = 2.0;
/// Text probability a pixel needs.
const PIXEL: f32 = 0.3;
/// Mean probability a box needs.
const BOX: f32 = 0.5;
/// How far DB widens a box: area x ratio / perimeter.
const UNCLIP: f32 = 1.6;
const REC_HEIGHT: u32 = 48;
/// The score below which a letter or digit counts as read badly. Measured
/// (#52): printed text kept every letter and digit at 0.73 and above (an
/// `ä` in a screen recording's 13-pixel sidebar the lowest); handwriting-style
/// fonts and small text in a scaled screenshot gave lines with letters and
/// digits from 0.16 to 0.63, misread ones among them. A line's mean does not
/// tell: misread lines averaged 0.95. Punctuation is left out, as printed
/// separators (`·`) scored down to 0.53 and hold no personal data.
pub const WEAK: f32 = 0.7;
/// The share of a line's letters and digits read badly from which its
/// reading is no measure of a second one ([`Line::agrees`], ADR-0072).
const UNREAD: f32 = 0.25;
/// How far apart a second reading as handwriting may be from the first
/// ([`Line::agrees`], ADR-0072).
const APART: f32 = 0.5;
/// How near a second reading must come to the first, in letters and digits
/// with case aside, for the line to count as read (ADR-0091). Measured on a
/// screenshot of an application: lines read well but for one letter came
/// back from the second reading 0 to 1/8 apart (a highlighted row, a column
/// of initials); a row of icons read as letters came back 1/5 apart and
/// more, small print read badly much further.
const NEAR: f32 = 0.15;
/// The letters and digits a line needs to be read badly at all: fewer hold
/// no personal data, and an icon is mostly read as one or two (ADR-0091).
const LETTERS: usize = 3;
/// The rows at a picture's top and bottom edge read again for a line the
/// edge cuts (ADR-0059).
const EDGE_STRIP: u32 = 48;
/// The rows of background added beyond the edge for that reading: with
/// them, the detector sees a line cut in half that it misses at the edge.
const EDGE_MARGIN: u32 = 48;
/// How close to the edge a line's box comes to reach it.
const EDGE_TOUCH: u32 = 2;

/// How far apart two readings of a line are: the characters to change, add
/// or remove to turn one into the other, per character of the longer one.
fn apart(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

/// How far a pixel's channels lie from the background's for it to be ink.
const INK: u8 = 60;

/// Whether `p` is ink on `background`: a channel more than [`INK`] off. A
/// surface in another shade of the background is none (ADR-0072; the lower
/// threshold of ADR-0074 is withdrawn: a real screenshot's panels lay 30 to
/// 37 off).
pub(crate) fn is_ink(p: image::Rgb<u8>, background: image::Rgb<u8>) -> bool {
    p.0.iter()
        .zip(background.0)
        .any(|(p, b)| p.abs_diff(b) > INK)
}

/// `r` widened to the left and right over the ink in its rows, across gaps
/// as wide as it is high: the detector boxes the rest of a cut line short,
/// and the tops of its last letters stood beside the box.
fn over_ink(img: &RgbImage, r: Rect, background: image::Rgb<u8>) -> Rect {
    let w = img.width();
    let gap = r.h.max(8);
    let rows = r.y..r.bottom().min(img.height());
    let ink = |x: u32| {
        rows.clone()
            .any(|y| is_ink(*img.get_pixel(x, y), background))
    };
    let mut right = r.right().min(w);
    let mut x = right;
    while x < w && x < right + gap {
        if ink(x) {
            right = x + 1;
        }
        x += 1;
    }
    let mut left = r.x;
    let mut x = left;
    while x > 0 && x + gap > left {
        x -= 1;
        if ink(x) {
            left = x;
        }
    }
    Rect {
        x: left,
        w: right - left,
        ..r
    }
}

/// Whether `a` holds `b`: they meet across, and at least half of `b`'s rows
/// are `a`'s.
fn holds(a: &Rect, b: &Rect) -> bool {
    let rows = a.bottom().min(b.bottom()).saturating_sub(a.y.max(b.y));
    a.intersects(b) && rows * 2 >= b.h
}

/// The colour most pixels of row `y` of `img` have: the background beside
/// a line the edge cuts.
fn background(img: &RgbImage, y: u32) -> image::Rgb<u8> {
    let mut counts: std::collections::HashMap<[u8; 3], usize> = std::collections::HashMap::new();
    for x in 0..img.width() {
        *counts.entry(img.get_pixel(x, y).0).or_default() += 1;
    }
    let best = counts
        .into_iter()
        .max_by_key(|(c, n)| (*n, *c))
        .map_or([255, 255, 255], |(c, _)| c);
    image::Rgb(best)
}

fn error(message: impl std::fmt::Display) -> Error {
    Error::Format(format!("OCR: {message}"))
}

/// A rectangle in pixels of the original image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn right(&self) -> u32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }

    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect {
            x,
            y,
            w: self.right().max(o.right()) - x,
            h: self.bottom().max(o.bottom()) - y,
        }
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    /// Grown by `p` pixels on every side, within `width` x `height`.
    pub fn pad(&self, p: u32, width: u32, height: u32) -> Rect {
        self.pad_xy(p, p, width, height)
    }

    /// Grown by `px` pixels to the sides and `py` up and down, within
    /// `width` x `height`.
    pub fn pad_xy(&self, px: u32, py: u32, width: u32, height: u32) -> Rect {
        let (x, y) = (self.x.saturating_sub(px), self.y.saturating_sub(py));
        Rect {
            x,
            y,
            w: (self.right() + px).min(width) - x,
            h: (self.bottom() + py).min(height) - y,
        }
    }
}

/// A recognised line: its text, its box, and per character its byte range
/// in the text and its box.
#[derive(Debug, Clone)]
pub struct Line {
    pub text: String,
    pub rect: Rect,
    pub chars: Vec<(usize, usize, Rect)>,
    pub score: f32,
    /// Per character, as `chars`, its score.
    pub scores: Vec<f32>,
    /// Cut by the picture's top or bottom edge, found only with a margin
    /// added there (ADR-0059); its text may be empty: none could be read.
    pub cut: bool,
    /// Read as handwriting ([`Htr`]): a second reading of a line read
    /// badly, beside it.
    pub handwriting: bool,
    /// Read again in black and white ([`Ocr::contrast`], ADR-0067): a second
    /// reading of a line read badly, beside it.
    pub contrast: bool,
    /// A second reading of this line came near it ([`Line::near`],
    /// ADR-0091): two readings agree, and the line counts as read.
    pub confirmed: bool,
}

impl Line {
    /// The boxes of the letters and digits read badly (below [`WEAK`]); none
    /// in a line of fewer than [`LETTERS`] letters and digits, which is
    /// mostly an icon or a cursor (ADR-0091).
    pub fn weak(&self) -> impl Iterator<Item = &Rect> {
        let many = self.letters() >= LETTERS;
        self.read_badly().filter(move |_| many)
    }

    /// The boxes of the letters and digits read badly, in a line of more
    /// than one character: what is left of a line the picture's edge cuts
    /// may be a few letters of a longer one (ADR-0059).
    pub fn read_badly(&self) -> impl Iterator<Item = &Rect> {
        let many = self.chars.len() > 1;
        self.chars
            .iter()
            .zip(&self.scores)
            .filter(move |((start, end, _), s)| {
                many && **s < WEAK && self.text[*start..*end].chars().all(char::is_alphanumeric)
            })
            .map(|((_, _, r), _)| r)
    }

    /// Whether `second`, this line read again as handwriting, counts
    /// (ADR-0072): when it comes near this reading, at most [`APART`] of
    /// its characters other, or when this one read at least [`UNREAD`] of
    /// its letters and digits badly and is no measure. The corpus's
    /// handwriting was read by both at most a third apart, mostly spaces;
    /// a printed line OCR read well but for a letter came back from the
    /// recogniser of handwriting as a row of digits.
    pub fn agrees(&self, second: &str) -> bool {
        let unread = self.weak().count() as f32 >= UNREAD * self.letters() as f32;
        let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        unread || apart(&bare(&self.text), &bare(second)) <= APART
    }

    /// Whether this line is read badly and no second reading confirmed it:
    /// the lines the policy's `[picture] low_confidence` speaks of.
    pub fn unread(&self) -> bool {
        !self.confirmed && self.weak().next().is_some()
    }

    /// Whether `second`, this line read again, comes near this reading
    /// (ADR-0091): their letters and digits, case aside, at most [`NEAR`]
    /// apart.
    pub fn near(&self, second: &str) -> bool {
        let bare = |s: &str| {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        let (a, b) = (bare(&self.text), bare(second));
        !a.is_empty() && apart(&a, &b) <= NEAR
    }

    /// The characters of this line that are letters or digits.
    fn letters(&self) -> usize {
        self.chars
            .iter()
            .filter(|(start, end, _)| self.text[*start..*end].chars().all(char::is_alphanumeric))
            .count()
    }
}

pub struct Ocr {
    det: Mutex<Session>,
    rec: Mutex<Session>,
    /// Index 0 is the blank; the last, a space.
    alphabet: Vec<String>,
    /// Reads a line read badly again, as handwriting (#59).
    htr: Option<Htr>,
}

/// The files of an installed OCR.
pub struct ModelFiles<'a> {
    pub det: &'a Path,
    pub rec: &'a Path,
    pub dict: &'a Path,
    pub runtime: &'a Path,
}

impl Ocr {
    pub fn load(files: &ModelFiles) -> Result<Self, Error> {
        let env = crate::runtime::env(files.runtime)?;
        let session = |p: &Path| {
            crate::runtime::builder(env)
                .map_err(error)?
                .commit_from_file(p)
                .map_err(|e| error(format!("{}: {e}", p.display())))
        };
        let dict = std::fs::read_to_string(files.dict)
            .map_err(|e| error(format!("{}: {e}", files.dict.display())))?;
        let mut alphabet = vec![String::new()];
        alphabet.extend(dict.lines().map(str::to_owned));
        alphabet.push(" ".into());
        Ok(Self {
            det: Mutex::new(session(files.det)?),
            rec: Mutex::new(session(files.rec)?),
            alphabet,
            htr: None,
        })
    }

    /// This OCR with a handwriting recogniser: a line read badly is read
    /// again by it (#59).
    pub fn with_htr(mut self, htr: Htr) -> Self {
        self.htr = Some(htr);
        self
    }

    /// Whether lines read badly are read again as handwriting.
    pub fn has_htr(&self) -> bool {
        self.htr.is_some()
    }

    /// The lines of text in `img`, top to bottom, left to right; with them
    /// the lines its top and bottom edge cut ([`Line::cut`]), and beside a
    /// line read badly its reading as handwriting ([`Line::handwriting`]).
    pub fn read(&self, img: &RgbImage) -> Result<Vec<Line>, Error> {
        self.read_edges(img, true, true, MAX_SIDE, false)
    }

    /// [`read`](Self::read), the lines cut looked for at the `top` and the
    /// `bottom` edge only: those that are the picture's, not a band's open
    /// edge (#129). A picture larger than [`MAX_SIDE`] is detected at a
    /// longer side of `side` at most ([`PAGE_SIDE`] for a PDF's page). With
    /// `contrast`, a line read badly is read again in black and white beside
    /// it ([`Line::contrast`]).
    pub fn read_edges(
        &self,
        img: &RgbImage,
        top: bool,
        bottom: bool,
        side: u32,
        contrast: bool,
    ) -> Result<Vec<Line>, Error> {
        let mut lines = Vec::new();
        for rect in self.detect(img, side)? {
            if let Some(line) = self.recognise(img, rect)?
                && !line.text.trim().is_empty()
            {
                lines.push(line);
            }
        }
        // A line read already is not read again: one that holds half of a
        // cut line's height. The line above may touch it, and the boxes of
        // one cut line each other.
        let mut cut = Vec::new();
        let read: Vec<Rect> = lines.iter().map(|l| l.rect).collect();
        let edges = [(false, top), (true, bottom)];
        for bottom in edges.into_iter().filter(|e| e.1).map(|e| e.0) {
            for l in self.cut_lines(img, bottom, &read, side)? {
                if !lines.iter().any(|o| holds(&o.rect, &l.rect)) {
                    cut.push(l);
                }
            }
        }
        // A line read badly is read again from its box in black and white,
        // and both readings are kept (ADR-0067); as many as for handwriting.
        // A second reading that comes near the first confirms it (ADR-0091).
        let weak: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].weak().next().is_some())
            .take(HTR_LINES)
            .collect();
        let mut again = Vec::new();
        if contrast {
            for &i in &weak {
                let l = &lines[i];
                if let Some(c) = self.contrast(img, l.rect)?
                    && !c.text.trim().is_empty()
                {
                    let near = l.near(&c.text);
                    if c.text != l.text {
                        again.push(c);
                    }
                    lines[i].confirmed |= near;
                }
            }
        }
        // A line read badly is read again as handwriting, from the same box,
        // and both readings are kept: a finding in either is filled (#59).
        // The scores of the two models are not alike; neither replaces the
        // other.
        if let Some(htr) = &self.htr {
            let mut second = Vec::new();
            // At most so many per reading: a picture of thin, wide noise
            // made thousands of calls (security review before 0.7.0). The
            // lines past them stay read badly, as the policy says.
            for &i in &weak {
                let l = &lines[i];
                // A reading far from one OCR made well is no handwriting
                // (ADR-0072).
                if let Some(h) = htr.recognise(img, l.rect)?
                    && !h.text.trim().is_empty()
                    && l.agrees(&h.text)
                {
                    let near = l.near(&h.text);
                    if h.text != l.text {
                        second.push(h);
                    }
                    lines[i].confirmed |= near;
                }
            }
            lines.extend(second);
        }
        lines.extend(again);
        lines.extend(cut);
        lines.sort_by_key(|l| (l.rect.y + l.rect.h / 2, l.rect.x));
        Ok(lines)
    }

    /// The lines the top (or `bottom`) edge of `img` cuts. The detector does
    /// not see a line cut in half there (ADR-0059): the rows at the edge are
    /// read again with [`EDGE_MARGIN`] rows of the edge's background beyond
    /// them and the lines `read` already painted over with it (the rest of
    /// a cut line otherwise joins the box of the line above), and a line
    /// that reaches the edge is kept, read or not.
    fn cut_lines(
        &self,
        img: &RgbImage,
        bottom: bool,
        read: &[Rect],
        side: u32,
    ) -> Result<Vec<Line>, Error> {
        let (w, h) = img.dimensions();
        let strip = h.min(EDGE_STRIP);
        let edge_row = if bottom { h - 1 } else { 0 };
        let background = background(img, edge_row);
        let mut padded = RgbImage::from_pixel(w, strip + EDGE_MARGIN, background);
        let (from, to) = if bottom {
            (h - strip, 0)
        } else {
            (0, EDGE_MARGIN)
        };
        imageops::replace(
            &mut padded,
            &imageops::crop_imm(img, 0, from, w, strip).to_image(),
            0,
            i64::from(to),
        );
        for r in read {
            // In the strip's rows, without the edge's own: a line read there
            // is not cut.
            let (top, end) = (r.y.max(from), r.bottom().min(from + strip));
            if top >= end || (if bottom { end >= h } else { top == 0 }) {
                continue;
            }
            for y in top..end {
                for x in r.x..r.right().min(w) {
                    padded.put_pixel(x, y - from + to, background);
                }
            }
        }
        let mut out = Vec::new();
        for rect in self.detect(&padded, side)? {
            let reaches = if bottom {
                rect.bottom() + EDGE_TOUCH >= strip
            } else {
                rect.y <= EDGE_MARGIN + EDGE_TOUCH
            };
            // Wholly in the margin, or not at the edge.
            let inside = if bottom {
                rect.y < strip
            } else {
                rect.bottom() > EDGE_MARGIN
            };
            if !reaches || !inside {
                continue;
            }
            let rect = over_ink(&padded, rect, background);
            let line = self.recognise(&padded, rect)?;
            // Back to the picture: rows of the margin are none of its.
            let place = |r: Rect| {
                let (top, end) = if bottom {
                    (from + r.y, (from + r.bottom()).min(h))
                } else {
                    (
                        r.y.saturating_sub(EDGE_MARGIN),
                        r.bottom().saturating_sub(EDGE_MARGIN).min(h),
                    )
                };
                Rect {
                    y: top,
                    h: end.saturating_sub(top).max(1),
                    ..r
                }
            };
            out.push(match line {
                Some(l) if !l.text.trim().is_empty() => Line {
                    rect: place(l.rect),
                    chars: l
                        .chars
                        .into_iter()
                        .map(|(s, e, r)| (s, e, place(r)))
                        .collect(),
                    cut: true,
                    handwriting: false,
                    ..l
                },
                _ => Line {
                    text: String::new(),
                    rect: place(rect),
                    chars: Vec::new(),
                    score: 0.0,
                    scores: Vec::new(),
                    cut: true,
                    handwriting: false,
                    contrast: false,
                    confirmed: false,
                },
            });
        }
        Ok(out)
    }

    fn detect(&self, img: &RgbImage, side: u32) -> Result<Vec<Rect>, Error> {
        let (w, h) = img.dimensions();
        let (sw, sh) = detect_size(w, h, side);
        let floor = noise_floor(sw as f32 / w as f32);
        let small = imageops::resize(img, sw, sh, imageops::FilterType::Triangle);
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let plane = (sw * sh) as usize;
        let mut data = vec![0f32; 3 * plane];
        for (i, p) in small.pixels().enumerate() {
            for c in 0..3 {
                data[c * plane + i] = (f32::from(p[c]) / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let mut det = self.det.lock().map_err(|_| error("a poisoned session"))?;
        let input =
            Tensor::from_array(([1usize, 3, sh as usize, sw as usize], data)).map_err(error)?;
        let outputs = det.run(ort::inputs![input]).map_err(error)?;
        let (shape, prob) = outputs[0].try_extract_tensor::<f32>().map_err(error)?;
        let (mh, mw) = (shape[2] as usize, shape[3] as usize);
        let (fx, fy) = (w as f32 / mw as f32, h as f32 / mh as f32);
        Ok(components(prob, mw, mh)
            .into_iter()
            .filter(|c| c.score >= BOX && c.w >= floor && c.h >= floor)
            .map(|c| {
                // DB's unclip on an axis-aligned box: widen by area x r / perimeter.
                let (bw, bh) = (c.w as f32, c.h as f32);
                let d = bw * bh * UNCLIP / (2.0 * (bw + bh));
                let x0 = ((c.x as f32 - d) * fx).max(0.0);
                let y0 = ((c.y as f32 - d) * fy).max(0.0);
                let x1 = (((c.x + c.w) as f32 + d) * fx).min(w as f32);
                let y1 = (((c.y + c.h) as f32 + d) * fy).min(h as f32);
                Rect {
                    x: x0 as u32,
                    y: y0 as u32,
                    w: (x1 - x0).max(1.0) as u32,
                    h: (y1 - y0).max(1.0) as u32,
                }
            })
            .collect())
    }

    fn recognise(&self, img: &RgbImage, rect: Rect) -> Result<Option<Line>, Error> {
        let (probs, steps) = self.probabilities(img, rect)?;
        Ok(decode(
            &probs,
            steps,
            self.alphabet.len(),
            &self.alphabet,
            rect,
        ))
    }

    /// `rect` of `img` read again in black and white (ADR-0067): its grey
    /// binarised by Sauvola's threshold over a window as high as the line,
    /// so that a coarse scan's grey strokes and its background's grain stand
    /// apart as a printed page's do.
    fn contrast(&self, img: &RgbImage, rect: Rect) -> Result<Option<Line>, Error> {
        let crop = imageops::crop_imm(img, rect.x, rect.y, rect.w, rect.h).to_image();
        let bw = sauvola(&crop, (rect.h as usize).max(15));
        let (probs, steps) = self.probabilities(&bw, Rect { x: 0, y: 0, ..rect })?;
        Ok(
            decode(&probs, steps, self.alphabet.len(), &self.alphabet, rect).map(|l| Line {
                contrast: true,
                ..l
            }),
        )
    }

    /// The recogniser's probabilities for `rect` of `img`: `steps` rows of
    /// one per class of the alphabet.
    fn probabilities(&self, img: &RgbImage, rect: Rect) -> Result<(Vec<f32>, usize), Error> {
        let crop = imageops::crop_imm(img, rect.x, rect.y, rect.w, rect.h).to_image();
        let width =
            ((REC_HEIGHT as f32 * rect.w as f32 / rect.h as f32).ceil() as u32).clamp(8, 4000);
        let resized = imageops::resize(&crop, width, REC_HEIGHT, imageops::FilterType::Triangle);
        let plane = (width * REC_HEIGHT) as usize;
        let mut data = vec![0f32; 3 * plane];
        for (i, p) in resized.pixels().enumerate() {
            for c in 0..3 {
                data[c * plane + i] = (f32::from(p[c]) / 255.0 - 0.5) / 0.5;
            }
        }
        let mut rec = self.rec.lock().map_err(|_| error("a poisoned session"))?;
        let input = Tensor::from_array(([1usize, 3, REC_HEIGHT as usize, width as usize], data))
            .map_err(error)?;
        let outputs = rec.run(ort::inputs![input]).map_err(error)?;
        let (shape, probs) = outputs[0].try_extract_tensor::<f32>().map_err(error)?;
        let (steps, classes) = (shape[1] as usize, shape[2] as usize);
        if steps == 0 || classes != self.alphabet.len() {
            return Err(error(format!(
                "the recogniser gives {classes} classes, the dictionary {}",
                self.alphabet.len()
            )));
        }
        Ok((probs.to_vec(), steps))
    }
}

/// `img` in black and white by Sauvola's threshold over a `window`-wide
/// square: a pixel is ink where its grey lies below the window's mean times
/// `1 + K (deviation / R - 1)`. Integral images make it linear in the
/// pixels.
fn sauvola(img: &RgbImage, window: usize) -> RgbImage {
    const K: f64 = 0.2;
    const R: f64 = 128.0;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let grey: Vec<f64> = img
        .pixels()
        .map(|p| (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0)
        .collect();
    // Sums and sums of squares over [0, x) x [0, y).
    let mut sum = vec![0f64; (w + 1) * (h + 1)];
    let mut sq = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let (mut row, mut row_sq) = (0f64, 0f64);
        for x in 0..w {
            let g = grey[y * w + x];
            row += g;
            row_sq += g * g;
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
            sq[(y + 1) * (w + 1) + x + 1] = sq[y * (w + 1) + x + 1] + row_sq;
        }
    }
    let half = window / 2;
    let mut out = RgbImage::new(w as u32, h as u32);
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(half), (y + half + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(half), (x + half + 1).min(w));
            let at = |t: &[f64], x: usize, y: usize| t[y * (w + 1) + x];
            let n = ((x1 - x0) * (y1 - y0)) as f64;
            let s = at(&sum, x1, y1) - at(&sum, x0, y1) - at(&sum, x1, y0) + at(&sum, x0, y0);
            let s2 = at(&sq, x1, y1) - at(&sq, x0, y1) - at(&sq, x1, y0) + at(&sq, x0, y0);
            let mean = s / n;
            let dev = (s2 / n - mean * mean).max(0.0).sqrt();
            let ink = grey[y * w + x] < mean * (1.0 + K * (dev / R - 1.0));
            let v = if ink { 0 } else { 255 };
            out.put_pixel(x as u32, y as u32, image::Rgb([v, v, v]));
        }
    }
    out
}

/// The line read from `rect`: greedy CTC over `probs`, `steps` rows of
/// `classes` probabilities, class 0 the blank and class `i` the
/// `alphabet`'s `i`th. Per step the best class; a run of one class is one
/// character, a blank ends a run. `None` when nothing was read.
fn decode(
    probs: &[f32],
    steps: usize,
    classes: usize,
    alphabet: &[String],
    rect: Rect,
) -> Option<Line> {
    let mut runs: Vec<(usize, usize, usize, f32)> = Vec::new(); // class, first, last, score
    let mut prev = 0;
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let (best, p) =
            row.iter().enumerate().fold(
                (0, f32::MIN),
                |a, (i, v)| if *v > a.1 { (i, *v) } else { a },
            );
        if best != 0 {
            if best == prev
                && let Some(last) = runs.last_mut()
            {
                last.2 = t;
                last.3 = last.3.max(p);
            } else {
                runs.push((best, t, t, p));
            }
        }
        prev = best;
    }
    if runs.is_empty() {
        return None;
    }
    let step = rect.w as f32 / steps as f32;
    let mut text = String::new();
    let mut chars = Vec::new();
    for (k, (class, first, _, _)) in runs.iter().enumerate() {
        // A character reaches from its first step to the next one's.
        let end_step = runs.get(k + 1).map_or(steps, |n| n.1);
        // A step more on each side: CTC places a character's first step
        // after its left edge, and a box must not leave a stroke.
        let x0 = rect.x + ((*first as f32 - 1.0).max(0.0) * step) as u32;
        let x1 = (rect.x + ((end_step as f32 + 1.0) * step).ceil() as u32).min(rect.right());
        let start = text.len();
        text.push_str(&alphabet[*class]);
        chars.push((
            start,
            text.len(),
            Rect {
                x: x0,
                y: rect.y,
                w: (x1 - x0).max(1),
                h: rect.h,
            },
        ));
    }
    let score = runs.iter().map(|r| r.3).sum::<f32>() / runs.len() as f32;
    Some(Line {
        text,
        rect,
        chars,
        score,
        scores: runs.iter().map(|r| r.3).collect(),
        cut: false,
        handwriting: false,
        contrast: false,
        confirmed: false,
    })
}

/// A recogniser of handwritten lines (#59, M5): `naeyn/de-htr-web-v2`, a
/// CTC model for modern German handwriting (ResNet18 and BiLSTM, int8,
/// Apache-2.0). It reads a line PaddleOCR read badly a second time, from
/// the same box: grey, [`HTR_HEIGHT`] high, white padding, at most
/// [`HTR_WIDTH`] wide per piece; each step covers [`HTR_STRIDE`] columns.
pub struct Htr {
    session: Mutex<Session>,
    /// Index 0 is the blank.
    alphabet: Vec<String>,
}

/// The files of an installed handwriting recogniser.
pub struct HtrFiles<'a> {
    pub model: &'a Path,
    /// Its `config.json`, which holds the alphabet.
    pub config: &'a Path,
    pub runtime: &'a Path,
}

const HTR_HEIGHT: u32 = 64;
/// The lines read badly that one reading of a picture reads again as
/// handwriting: a hand-filled form has a few dozen.
const HTR_LINES: usize = 64;
const HTR_WIDTH: u32 = 1024;
const HTR_STRIDE: u32 = 4;

impl Htr {
    pub fn load(files: &HtrFiles) -> Result<Self, Error> {
        let env = crate::runtime::env(files.runtime)?;
        let session = crate::runtime::builder(env)
            .map_err(error)?
            .commit_from_file(files.model)
            .map_err(|e| error(format!("{}: {e}", files.model.display())))?;
        let config = std::fs::read_to_string(files.config)
            .map_err(|e| error(format!("{}: {e}", files.config.display())))?;
        let config: serde_json::Value = serde_json::from_str(&config)
            .map_err(|e| error(format!("{}: {e}", files.config.display())))?;
        let shape = |k: &str| config.get(k).and_then(serde_json::Value::as_u64);
        if (
            shape("image_height"),
            shape("output_stride"),
            shape("blank_index"),
        ) != (
            Some(u64::from(HTR_HEIGHT)),
            Some(u64::from(HTR_STRIDE)),
            Some(0),
        ) {
            return Err(error(format!(
                "{}: not the handwriting recogniser veilq reads",
                files.config.display()
            )));
        }
        let alphabet = config
            .get("alphabet")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| error(format!("{}: no alphabet", files.config.display())))?;
        let mut letters = vec![String::new()];
        letters.extend(alphabet.chars().map(String::from));
        Ok(Self {
            session: Mutex::new(session),
            alphabet: letters,
        })
    }

    /// The line in `rect` of `img` read as handwriting; `None` when nothing
    /// was read. A line wider than [`HTR_WIDTH`] at this height is read in
    /// pieces, put together again.
    pub fn recognise(&self, img: &RgbImage, rect: Rect) -> Result<Option<Line>, Error> {
        let crop = imageops::crop_imm(img, rect.x, rect.y, rect.w, rect.h).to_image();
        let width = ((HTR_HEIGHT as f32 * rect.w as f32 / rect.h.max(1) as f32).ceil() as u32)
            .clamp(HTR_STRIDE, 16 * HTR_WIDTH);
        let grey = imageops::grayscale(&imageops::resize(
            &crop,
            width,
            HTR_HEIGHT,
            imageops::FilterType::Triangle,
        ));
        let mut out: Option<Line> = None;
        let mut x = 0;
        // Whether the piece before ended in a blank column.
        let mut gap = false;
        while x < width {
            let (piece, blank) = cut(&grey, x, width);
            let padded = piece.div_ceil(HTR_STRIDE) * HTR_STRIDE;
            let plane = (padded * HTR_HEIGHT) as usize;
            let mut data = vec![1f32; plane];
            for y in 0..HTR_HEIGHT {
                for i in 0..piece {
                    data[(y * padded + i) as usize] =
                        f32::from(grey.get_pixel(x + i, y)[0]) / 255.0;
                }
            }
            let input =
                Tensor::from_array(([1usize, 1, HTR_HEIGHT as usize, padded as usize], data))
                    .map_err(error)?;
            let mut session = self
                .session
                .lock()
                .map_err(|_| error("a poisoned session"))?;
            let outputs = session.run(ort::inputs![input]).map_err(error)?;
            let (shape, logits) = outputs[0].try_extract_tensor::<f32>().map_err(error)?;
            // [1, steps, classes], or [steps, 1, classes].
            let (steps, classes) = match shape.iter().map(|d| *d as usize).collect::<Vec<_>>()[..] {
                [1, s, c] | [s, 1, c] => (s, c),
                _ => return Err(error(format!("the handwriting recogniser gives {shape:?}"))),
            };
            if steps == 0 || classes != self.alphabet.len() {
                return Err(error(format!(
                    "the handwriting recogniser gives {classes} classes, its alphabet {}",
                    self.alphabet.len()
                )));
            }
            let probs = softmax(logits, classes);
            // The piece's box in the picture: its columns of the line.
            let scale = rect.w as f32 / width as f32;
            let x0 = rect.x + (x as f32 * scale) as u32;
            let x1 = (rect.x + ((x + padded) as f32 * scale).ceil() as u32).min(rect.right());
            let part = Rect {
                x: x0,
                w: (x1 - x0).max(1),
                ..rect
            };
            if let Some(line) = decode(&probs, steps, classes, &self.alphabet, part) {
                out = Some(match out {
                    None => line,
                    Some(mut all) => {
                        // Cut where the line was blank: a gap between words.
                        if gap && !all.text.ends_with(' ') && !line.text.starts_with(' ') {
                            all.text.push(' ');
                        }
                        let base = all.text.len();
                        all.text.push_str(&line.text);
                        all.chars.extend(
                            line.chars
                                .into_iter()
                                .map(|(s, e, r)| (s + base, e + base, r)),
                        );
                        all.scores.extend(line.scores);
                        all.score = all.scores.iter().sum::<f32>() / all.scores.len() as f32;
                        all
                    }
                });
            }
            x += piece;
            gap = blank;
        }
        Ok(out.map(|l| Line {
            rect,
            handwriting: true,
            ..l
        }))
    }
}

/// Lighter than this, a column of the grey line holds no ink.
const BLANK: u8 = 200;

/// How many columns of `grey` from `x` on, up to `width`, are read as one
/// piece: all that is left when it fits [`HTR_WIDTH`], else up to the last
/// blank column in its last quarter, so that no character is cut in two
/// (#137 review); a line without one there is cut at the limit. Whether the
/// cut lies in a blank column.
fn cut(grey: &image::GrayImage, x: u32, width: u32) -> (u32, bool) {
    if width - x <= HTR_WIDTH {
        return (width - x, false);
    }
    let blank = |c: u32| (0..grey.height()).all(|y| grey.get_pixel(x + c, y)[0] >= BLANK);
    match (HTR_WIDTH * 3 / 4..HTR_WIDTH).rev().find(|&c| blank(c)) {
        Some(c) => (c + 1, true),
        None => (HTR_WIDTH, false),
    }
}

/// Each row of `classes` logits as probabilities.
fn softmax(logits: &[f32], classes: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(logits.len());
    for row in logits.chunks(classes) {
        let max = row.iter().copied().fold(f32::MIN, f32::max);
        let exp: Vec<f32> = row.iter().map(|v| (v - max).exp()).collect();
        let sum: f32 = exp.iter().sum();
        out.extend(exp.into_iter().map(|e| e / sum));
    }
    out
}

/// The size the detector reads an image of `w` x `h` at: its longer side
/// towards [`MAX_SIDE`], enlarged at most [`MAX_UPSCALE`] times; one larger
/// than that scaled down to `side` at most, never enlarged; both sides
/// multiples of 32.
fn detect_size(w: u32, h: u32, side: u32) -> (u32, u32) {
    let long = w.max(h) as f32;
    let scale = if long > MAX_SIDE as f32 {
        (side.max(MAX_SIDE) as f32 / long).min(1.0)
    } else {
        (MAX_SIDE as f32 / long).min(MAX_UPSCALE)
    };
    let round32 = |v: f32| ((v / 32.0).round() as u32).max(1) * 32;
    (round32(w as f32 * scale), round32(h as f32 * scale))
}

/// The side, in cells of the probability map, a region needs at `scale`:
/// 3 at the image's size, more where it was enlarged, so that a speck of
/// the image does not grow into a box (#89).
fn noise_floor(scale: f32) -> usize {
    (3.0 * scale.max(1.0)).round() as usize
}

/// A connected region of the probability map above [`PIXEL`].
#[derive(Debug, PartialEq)]
struct Component {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    score: f32,
}

/// The 4-connected regions of `prob` (`w` x `h`) above [`PIXEL`], with their
/// mean probability.
fn components(prob: &[f32], w: usize, h: usize) -> Vec<Component> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] < PIXEL {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let (mut sum, mut n) = (0f32, 0usize);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            sum += prob[i];
            n += 1;
            let mut push = |j: usize| {
                if !seen[j] && prob[j] >= PIXEL {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        out.push(Component {
            x: x0,
            y: y0,
            w: x1 - x0 + 1,
            h: y1 - y0 + 1,
            score: sum / n as f32,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_of_the_probability_map() {
        // Two blobs in a 6 x 3 map.
        #[rustfmt::skip]
        let prob = [
            0.9, 0.9, 0.0, 0.0, 0.0, 0.0,
            0.9, 0.9, 0.0, 0.0, 0.8, 0.8,
            0.0, 0.0, 0.0, 0.0, 0.8, 0.8,
        ];
        let c = components(&prob, 6, 3);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].x, c[0].y, c[0].w, c[0].h), (0, 0, 2, 2));
        assert_eq!((c[1].x, c[1].y, c[1].w, c[1].h), (4, 1, 2, 2));
        assert!((c[1].score - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_small_image_is_read_larger_a_large_one_smaller() {
        // A screenshot passed on at 800 pixels: twice its size.
        assert_eq!(detect_size(800, 545, MAX_SIDE), (1600, 1088));
        // Not more than twice, however small.
        assert_eq!(detect_size(400, 200, MAX_SIDE), (800, 416));
        // Between: up to the longer side the detector reads.
        assert_eq!(detect_size(1200, 600, MAX_SIDE), (1600, 800));
        // Larger: down to it, as before.
        assert_eq!(detect_size(3200, 1600, MAX_SIDE), (1600, 800));
    }

    #[test]
    fn a_pdfs_page_is_read_at_its_size_up_to_the_page_side() {
        // An A4 page at 200 dpi: whole, not scaled down to 1600.
        assert_eq!(detect_size(1654, 2339, PAGE_SIDE), (1664, 2336));
        // A page larger than that: down to the page side.
        assert_eq!(detect_size(2480, 3508, PAGE_SIDE), (1696, 2400));
        // A small page is enlarged as any picture is, not to the page side.
        assert_eq!(detect_size(1240, 900, PAGE_SIDE), (1600, 1152));
    }

    #[test]
    fn the_noise_floor_grows_with_the_scale() {
        // 3 x 3 cells of the map at the image's size; at twice its size the
        // same speck is twice as large (#89).
        assert_eq!(noise_floor(1.0), 3);
        assert_eq!(noise_floor(0.5), 3);
        assert_eq!(noise_floor(2.0), 6);
    }

    #[test]
    fn rects() {
        let a = Rect {
            x: 10,
            y: 10,
            w: 10,
            h: 10,
        };
        let b = Rect {
            x: 15,
            y: 5,
            w: 20,
            h: 10,
        };
        assert!(a.intersects(&b));
        assert_eq!(
            a.union(&b),
            Rect {
                x: 10,
                y: 5,
                w: 25,
                h: 15
            }
        );
        assert_eq!(
            a.pad(15, 100, 25),
            Rect {
                x: 0,
                y: 0,
                w: 35,
                h: 25
            }
        );
    }

    /// The real models, when installed: VEILQ_OCR_DIR (det.onnx, rec.onnx,
    /// dict.txt), VEILQ_ORT_DYLIB, and an image VEILQ_OCR_IMAGE that shows
    /// the text VEILQ_OCR_EXPECT.
    #[test]
    fn the_models_read_an_image() {
        let (Ok(dir), Ok(dylib), Ok(image), Ok(expect)) = (
            std::env::var("VEILQ_OCR_DIR"),
            std::env::var("VEILQ_ORT_DYLIB"),
            std::env::var("VEILQ_OCR_IMAGE"),
            std::env::var("VEILQ_OCR_EXPECT"),
        ) else {
            return;
        };
        let dir = Path::new(&dir);
        let ocr = Ocr::load(&ModelFiles {
            det: &dir.join("det.onnx"),
            rec: &dir.join("rec.onnx"),
            dict: &dir.join("dict.txt"),
            runtime: Path::new(&dylib),
        })
        .unwrap();
        let img = image::open(image).unwrap().to_rgb8();
        let text: Vec<String> = ocr
            .read(&img)
            .unwrap()
            .into_iter()
            .map(|l| l.text)
            .collect();
        let all = text.join("\n");
        for e in expect.split('|') {
            assert!(all.contains(e), "{e:?} not in {all:?}");
        }
    }

    #[test]
    fn a_long_line_is_cut_in_a_blank_column() {
        // Ink everywhere but one blank column in the piece's last quarter.
        let w = HTR_WIDTH + 300;
        let mut grey = image::GrayImage::from_pixel(w, HTR_HEIGHT, image::Luma([20]));
        for y in 0..HTR_HEIGHT {
            grey.put_pixel(900, y, image::Luma([250]));
        }
        assert_eq!(cut(&grey, 0, w), (901, true));
        // None there: at the limit; what fits, whole.
        assert_eq!(cut(&grey, 901, w), (w - 901, false));
        let full = image::GrayImage::from_pixel(w, HTR_HEIGHT, image::Luma([20]));
        assert_eq!(cut(&full, 0, w), (HTR_WIDTH, false));
    }

    #[test]
    fn logits_become_probabilities_per_step() {
        let p = softmax(&[0.0, 0.0, 2.0, 1.0, 1.0, 1.0], 3);
        assert!((p[0] - p[1]).abs() < 1e-6 && p[2] > 0.7);
        assert!((p[3..].iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_ctc_path_gives_characters_with_their_columns() {
        // Steps of three classes (blank, `a`, `b`) over a box 40 wide.
        let alphabet: Vec<String> = ["", "a", "b"].map(String::from).to_vec();
        let steps = [
            [0.1, 0.8, 0.1],
            [0.1, 0.8, 0.1],
            [0.9, 0.05, 0.05],
            [0.1, 0.1, 0.8],
        ];
        let probs: Vec<f32> = steps.iter().flatten().copied().collect();
        let rect = Rect {
            x: 100,
            y: 10,
            w: 40,
            h: 20,
        };
        let line = decode(&probs, 4, 3, &alphabet, rect).unwrap();
        assert_eq!(line.text, "ab");
        assert_eq!(line.chars.len(), 2);
        assert!(line.chars[0].2.x >= 100 && line.chars[1].2.right() <= 140);
        assert!(!line.handwriting);
    }

    #[test]
    fn a_grey_stroke_on_grain_comes_out_black_on_white() {
        // A line's box: a light, grainy background and a grey stroke.
        let mut img = RgbImage::new(40, 20);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let grain = if (x + y) % 3 == 0 { 200 } else { 215 };
            let v = if (18..22).contains(&x) && (4..16).contains(&y) {
                150
            } else {
                grain
            };
            *p = image::Rgb([v, v, v]);
        }
        let bw = sauvola(&img, 15);
        assert_eq!(bw.get_pixel(20, 10).0, [0, 0, 0], "the stroke is ink");
        assert_eq!(bw.get_pixel(5, 10).0, [255, 255, 255], "the grain is not");
        assert!(
            bw.pixels()
                .all(|p| p.0 == [0, 0, 0] || p.0 == [255, 255, 255])
        );
    }

    /// The real recogniser, when installed: VEILQ_HTR_DIR (model.onnx,
    /// config.json), VEILQ_ORT_DYLIB, and a picture of one handwritten line
    /// VEILQ_HTR_IMAGE that reads VEILQ_HTR_EXPECT.
    #[test]
    fn the_handwriting_recogniser_reads_a_line() {
        let (Ok(dir), Ok(dylib), Ok(image), Ok(expect)) = (
            std::env::var("VEILQ_HTR_DIR"),
            std::env::var("VEILQ_ORT_DYLIB"),
            std::env::var("VEILQ_HTR_IMAGE"),
            std::env::var("VEILQ_HTR_EXPECT"),
        ) else {
            return;
        };
        let dir = Path::new(&dir);
        let htr = Htr::load(&HtrFiles {
            model: &dir.join("model.onnx"),
            config: &dir.join("config.json"),
            runtime: Path::new(&dylib),
        })
        .unwrap();
        let img = image::open(image).unwrap().to_rgb8();
        let (w, h) = img.dimensions();
        let line = htr
            .recognise(&img, Rect { x: 0, y: 0, w, h })
            .unwrap()
            .unwrap();
        assert!(line.handwriting);
        assert!(line.text.contains(&expect), "{:?}", line.text);
    }

    #[test]
    fn a_line_holds_a_cut_line_by_half_its_height() {
        let r = |y, h| Rect { x: 0, y, w: 100, h };
        assert!(holds(&r(1022, 18), &r(1030, 10)));
        // The line above touches the cut line by two rows.
        assert!(!holds(&r(1022, 18), &r(1038, 9)));
        assert!(!holds(
            &Rect {
                x: 200,
                ..r(1022, 18)
            },
            &r(1030, 10)
        ));
    }

    #[test]
    fn a_cut_lines_box_grows_over_its_ink() {
        let white = image::Rgb([255, 255, 255]);
        let mut img = RgbImage::from_pixel(100, 10, white);
        // Letters at 10..20, 24..30 and 60..62; the box holds 12..18.
        for x in (10..20).chain(24..30).chain(60..62) {
            img.put_pixel(x, 5, image::Rgb([0, 0, 0]));
        }
        let r = over_ink(
            &img,
            Rect {
                x: 12,
                y: 2,
                w: 6,
                h: 8,
            },
            white,
        );
        assert_eq!((r.x, r.right()), (10, 30), "not across a wide gap");
    }

    #[test]
    fn a_cut_lines_box_does_not_grow_over_a_surface_of_another_shade() {
        // A dark settings window: the button's cut text at 10..30, and from
        // 34 on a panel a few shades lighter, as wide as the picture.
        let background = image::Rgb([32, 32, 36]);
        let mut img = RgbImage::from_pixel(300, 10, background);
        for x in 34..300 {
            for y in 0..10 {
                img.put_pixel(x, y, image::Rgb([44, 46, 50]));
            }
        }
        for x in (10..20).chain(24..30) {
            img.put_pixel(x, 5, image::Rgb([230, 230, 230]));
        }
        let r = over_ink(
            &img,
            Rect {
                x: 12,
                y: 2,
                w: 6,
                h: 8,
            },
            background,
        );
        assert_eq!((r.x, r.right()), (10, 30));
    }

    #[test]
    fn a_cut_lines_box_does_not_grow_over_a_window_beside_it() {
        // Two windows side by side, the second's panels 30 to 41 off the
        // first's background: a threshold of 24 (ADR-0074, withdrawn) made
        // them ink, and the fill ran across the picture.
        let background = image::Rgb([61, 69, 76]);
        let mut img = RgbImage::from_pixel(300, 10, background);
        for x in 34..300 {
            let panel = if x < 150 { [31, 32, 35] } else { [40, 44, 50] };
            for y in 0..10 {
                img.put_pixel(x, y, image::Rgb(panel));
            }
        }
        for x in (10..20).chain(24..30) {
            img.put_pixel(x, 5, image::Rgb([235, 235, 238]));
        }
        let r = over_ink(
            &img,
            Rect {
                x: 12,
                y: 2,
                w: 6,
                h: 8,
            },
            background,
        );
        assert_eq!((r.x, r.right()), (10, 30));
    }

    fn printed(text: &str, weak: usize) -> Line {
        let chars: Vec<_> = text
            .char_indices()
            .map(|(i, c)| {
                (
                    i,
                    i + c.len_utf8(),
                    Rect {
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 1,
                    },
                )
            })
            .collect();
        let scores = (0..chars.len())
            .map(|i| if i < weak { 0.5 } else { 0.95 })
            .collect();
        Line {
            text: text.into(),
            rect: Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 10,
            },
            chars,
            score: 0.9,
            scores,
            cut: false,
            handwriting: false,
            contrast: false,
            confirmed: false,
        }
    }

    #[test]
    fn a_reading_as_handwriting_far_from_a_line_read_well_is_dropped() {
        let line = printed("when enabled the light is on", 1);
        assert!(!line.agrees("0077000000000,"));
        // Near it, spaces lost and a letter other: handwriting read twice.
        assert!(printed("Ahornweg 4o, 5o667 Köln", 1).agrees("Ahornweg 40,50667Köln"));
        // OCR read most of it badly: it is no measure.
        assert!(printed("Ulrike Brandner", 6).agrees("Ulrike Brandmer"));
        assert!(printed("Ulrike Brandner", 6).agrees("0077000"));
    }

    #[test]
    fn readings_apart() {
        assert_eq!(apart("abc", "abc"), 0.0);
        assert_eq!(apart("abcd", "abed"), 0.25);
        assert_eq!(apart("", "ab"), 1.0);
    }
}
