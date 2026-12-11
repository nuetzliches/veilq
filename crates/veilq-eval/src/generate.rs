//! The generator of the synthetic corpus (ADR-0013): documents per locale and
//! format, each with a `.truth.json` that names every piece of personal data
//! in it as a finding would (type and location, no detector, no confidence).
//!
//! Every value is made up: names from short lists of common first and last
//! names, mail under `example.org/.com/.net`, IP addresses from the
//! documentation ranges, identifiers with valid check digits. Each document
//! also holds look-alikes that are not personal data (invoice numbers,
//! versions, dates without a birth context, court names): they are not in the
//! truth, so a finding there is a false positive.

use std::path::Path;

use serde::{Deserialize, Serialize};
use veilq_core::detect::validate;
use veilq_core::{EntityType, Location};

mod visual;

/// One piece of personal data a document holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Truth {
    pub entity: EntityType,
    pub location: Location,
    /// The value as drawn, for a picture's region (#175): the text can be
    /// read back from a span or a cell, not from pixels, and `candidates`
    /// labels a picture's candidates by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthFile {
    pub version: u32,
    /// The generator's seed, so the document can be made again.
    pub seed: u64,
    pub findings: Vec<Truth>,
}

/// splitmix64: small, fast, the same on every platform.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a, T: ?Sized>(&mut self, list: &[&'a T]) -> &'a T {
        list[self.below(list.len() as u64) as usize]
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn digits(&mut self, n: usize) -> String {
        (0..n)
            .map(|_| char::from(b'0' + self.below(10) as u8))
            .collect()
    }
}

// ------------------------------------------------------------------ values

/// The forms filled in by hand per corpus (#59).
const HANDWRITTEN_FORMS: usize = 4;
/// The screenshots of app windows per corpus (#169).
const UI_SCREENSHOTS: u64 = 8;

const FIRST_DE: &[&str] = &[
    "Lena", "Jonas", "Mira", "Tobias", "Ida", "Felix", "Hanna", "Lukas", "Sophie", "Paul",
    "Emilia", "Moritz", "Clara", "Jan", "Greta", "Niklas", "Frieda", "Malte", "Wiebke", "Hauke",
];
const LAST_DE: &[&str] = &[
    "Vogt",
    "Brandt",
    "Albers",
    "Kern",
    "Sommer",
    "Meyer",
    "Hoffmann",
    "Schröder",
    "Wagner",
    "Becker",
    "Krüger",
    "Lange",
    "Peters",
    "Haas",
    "Kühn",
    "Friedrich",
    "Lorenz",
    "Bergmann",
    "Engel",
    "Seidel",
];
const STREETS_DE: &[&str] = &[
    "Lindenweg",
    "Ahornstraße",
    "Bahnhofstraße",
    "Schillerplatz",
    "Rosengasse",
    "Birkenallee",
    "Mühlenring",
    "Deichstraße",
    "Kirchsteig",
    "Wiesenweg",
    "Goethestraße",
    "Hauptstr.",
];
const CITIES_DE: &[&str] = &[
    "28195 Bremen",
    "20095 Hamburg",
    "10115 Berlin",
    "50667 Köln",
    "80331 München",
    "01067 Dresden",
    "04109 Leipzig",
    "30159 Hannover",
    "60311 Frankfurt am Main",
];
const AREAS_DE: &[&str] = &[
    "0421", "040", "030", "0221", "089", "0351", "0341", "0511", "069",
];
const PLATE_CODES: &[&str] = &["HB", "HH", "B", "K", "M", "DD", "L", "H", "F", "OL", "OS"];
const COURTS: &[&str] = &[
    "Landgericht Bremen",
    "Amtsgericht Hamburg",
    "Landgericht Köln",
    "Amtsgericht München",
];
const MONTHS_DE: &[&str] = &[
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];
const FIRST_EN: &[&str] = &[
    "Emily", "James", "Olivia", "Noah", "Ava", "Liam", "Grace", "Henry", "Chloe", "Oscar",
];
const LAST_EN: &[&str] = &[
    "Carter", "Brooks", "Hayes", "Morgan", "Reed", "Foster", "Bennett", "Hughes", "Porter", "Wells",
];
const MONTHS_EN: &[&str] = &[
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DOMAINS: &[&str] = &["example.org", "example.com", "example.net"];

/// A made-up person and everything a document may say about them.
struct Person {
    first: String,
    last: String,
    email: String,
    phone: String,
    iban: String,
    day: u64,
    month: u64,
    year: u64,
    street: String,
    city: String,
    tax_id: String,
    plate: String,
    ip: String,
    ssn_us: String,
}

impl Person {
    fn de(r: &mut Rng) -> Self {
        let first = r.pick(FIRST_DE).to_owned();
        let last = r.pick(LAST_DE).to_owned();
        Self::with(r, first, last, true)
    }

    fn en(r: &mut Rng) -> Self {
        let first = r.pick(FIRST_EN).to_owned();
        let last = r.pick(LAST_EN).to_owned();
        Self::with(r, first, last, false)
    }

    fn with(r: &mut Rng, first: String, last: String, de: bool) -> Self {
        let ascii = |s: &str| {
            s.to_lowercase()
                .replace('ä', "ae")
                .replace('ö', "oe")
                .replace('ü', "ue")
                .replace('ß', "ss")
        };
        let email = match r.below(3) {
            0 => format!("{}.{}@{}", ascii(&first), ascii(&last), r.pick(DOMAINS)),
            1 => format!(
                "{}{}@{}",
                &ascii(&first)[..1],
                ascii(&last),
                r.pick(DOMAINS)
            ),
            _ => format!(
                "{}.{}{}@{}",
                ascii(&first),
                ascii(&last),
                r.below(90) + 10,
                r.pick(DOMAINS)
            ),
        };
        let phone = if de {
            match r.below(5) {
                0 => format!("{} 555{}", r.pick(AREAS_DE), r.digits(4)),
                1 => format!("+49 {} 555{}", &r.pick(AREAS_DE)[1..], r.digits(4)),
                2 => format!("+49 (0){} 555 {}", &r.pick(AREAS_DE)[1..], r.digits(4)),
                3 => format!("{}-555{}", r.pick(AREAS_DE), r.digits(4)),
                _ => format!("{}/555{}", r.pick(AREAS_DE), r.digits(4)),
            }
        } else {
            format!(
                "({}) 555-01{}",
                r.pick(&["212", "415", "617", "312"]),
                r.digits(2)
            )
        };
        let tax_id = {
            let mut d: Vec<u32> = vec![1 + r.below(9) as u32];
            d.extend((0..9).map(|_| r.below(10) as u32));
            d.push(validate::tax_id_check_digit(&d));
            d.iter().map(u32::to_string).collect::<String>()
        };
        let ssn_us = format!(
            "{}-{:02}-{:04}",
            100 + r.below(565),
            1 + r.below(98),
            1 + r.below(9998)
        );
        Self {
            email,
            phone,
            iban: iban(r),
            day: 1 + r.below(28),
            month: 1 + r.below(12),
            year: 1950 + r.below(56),
            street: format!(
                "{} {}{}",
                r.pick(STREETS_DE),
                1 + r.below(120),
                if r.chance(20) { "a" } else { "" }
            ),
            city: r.pick(CITIES_DE).to_owned(),
            tax_id,
            plate: format!(
                "{}-{}{} {}",
                r.pick(PLATE_CODES),
                char::from(b'A' + r.below(26) as u8),
                if r.chance(50) {
                    char::from(b'A' + r.below(26) as u8).to_string()
                } else {
                    String::new()
                },
                1 + r.below(999)
            ),
            ip: format!(
                "{}.{}",
                r.pick(&["203.0.113", "198.51.100", "192.0.2"]),
                1 + r.below(254)
            ),
            ssn_us,
            first,
            last,
        }
    }

    fn name(&self) -> String {
        format!("{} {}", self.first, self.last)
    }

    fn dob_de(&self, r: &mut Rng) -> String {
        match r.below(3) {
            0 => format!("{:02}.{:02}.{}", self.day, self.month, self.year),
            1 => format!("{}.{}.{}", self.day, self.month, self.year),
            _ => format!(
                "{}. {} {}",
                self.day,
                MONTHS_DE[self.month as usize - 1],
                self.year
            ),
        }
    }

    fn dob_iso(&self) -> String {
        format!("{}-{:02}-{:02}", self.year, self.month, self.day)
    }

    fn dob_en(&self, r: &mut Rng) -> String {
        if r.chance(50) {
            format!("{:02}/{:02}/{}", self.month, self.day, self.year)
        } else {
            format!(
                "{} {}, {}",
                MONTHS_EN[self.month as usize - 1],
                self.day,
                self.year
            )
        }
    }

    fn tax_id_spaced(&self) -> String {
        let t = &self.tax_id;
        format!("{} {} {} {}", &t[..2], &t[2..5], &t[5..8], &t[8..])
    }

    fn iban_spaced(&self) -> String {
        self.iban
            .as_bytes()
            .chunks(4)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A German IBAN with valid check digits.
fn iban(r: &mut Rng) -> String {
    iban_of(&r.digits(18))
}

/// A German IBAN of a bank code and an account number with leading zeros,
/// unspaced, as a payment form shows it: a run of zeros OCR may read one
/// short (ADR-0037).
fn iban_with_zeros(r: &mut Rng) -> String {
    iban_of(&format!("{}000000{}", r.digits(8), r.digits(4)))
}

/// The IBAN of the German `bban` (18 digits), with its check digits.
fn iban_of(bban: &str) -> String {
    let mut rem = 0u64;
    for c in format!("{bban}131400").chars() {
        rem = (rem * 10 + u64::from(c.to_digit(10).unwrap())) % 97;
    }
    format!("DE{:02}{bban}", 98 - rem)
}

/// Things that look like personal data and are not.
struct Lookalikes {
    invoice: String,
    version: String,
    date: String,
    amount: String,
    court_city: String,
    bad_iban: String,
}

impl Lookalikes {
    fn new(r: &mut Rng) -> Self {
        let mut bad = iban(r).into_bytes();
        let last = bad.len() - 1;
        bad[last] = b'0' + (bad[last] - b'0' + 1) % 10;
        Self {
            invoice: format!("2026-{}-{}", r.digits(4), r.digits(4)),
            version: format!(
                "{}.{}.{}.{}",
                1 + r.below(20),
                r.below(10),
                r.below(30),
                r.below(10)
            ),
            date: format!("{:02}.{:02}.2026", 1 + r.below(28), 1 + r.below(12)),
            amount: format!("{},{:02}", 10 + r.below(990), r.below(100)),
            court_city: r.pick(COURTS).to_owned(),
            bad_iban: String::from_utf8(bad).unwrap(),
        }
    }
}

// ------------------------------------------------------------------ builders

/// A text with its truth: literal pieces and pieces of personal data.
#[derive(Default)]
struct Text {
    s: String,
    truth: Vec<(String, std::ops::Range<usize>)>,
}

impl Text {
    fn lit(&mut self, s: &str) -> &mut Self {
        self.s.push_str(s);
        self
    }

    fn pii(&mut self, entity: &str, value: &str) -> &mut Self {
        let start = self.s.len();
        self.s.push_str(value);
        self.truth.push((entity.to_owned(), start..self.s.len()));
        self
    }

    /// Text truth: byte offsets in the file, line and column.
    fn finish(self) -> (String, Vec<Truth>) {
        let truth = self
            .truth
            .iter()
            .map(|(e, r)| {
                let before = &self.s[..r.start];
                let line = before.matches('\n').count() as u64 + 1;
                let column = before.rsplit('\n').next().unwrap_or("").chars().count() as u64 + 1;
                Truth {
                    entity: EntityType::new(e).unwrap(),
                    location: Location::Span {
                        part: None,
                        start: r.start as u64,
                        end: r.end as u64,
                        line,
                        column,
                    },
                    value: None,
                }
            })
            .collect();
        (self.s, truth)
    }

    /// The truth of a value inside a JSON string or a CSV cell: offsets
    /// relative to the value.
    fn relative(&self) -> Vec<(String, std::ops::Range<usize>)> {
        self.truth.clone()
    }
}

/// A free-text note about `p` (for a CSV cell or a JSON value), German.
fn note_de(r: &mut Rng, p: &Person, other: &Person) -> Text {
    let mut t = Text::default();
    match r.below(5) {
        0 => {
            t.lit("Bruder ")
                .pii("PERSON", &other.name())
                .lit(" als Ansprechpartner");
        }
        // A name without a word that marks it: for NER (M3), until then a miss.
        4 => {
            t.pii("PERSON", &other.name())
                .lit(" ruft zurück unter ")
                .pii("PHONE_NUMBER", &other.phone);
        }
        1 => {
            t.lit("Rückruf erbeten unter ")
                .pii("PHONE_NUMBER", &p.phone);
        }
        2 => {
            t.lit("Kfz ")
                .pii("LICENSE_PLATE", &p.plate)
                .lit(", Kennzeichen geprüft");
        }
        _ => {
            t.lit("keine Besonderheiten");
        }
    }
    t
}

// ------------------------------------------------------------------ documents

/// A document of the corpus.
pub struct Doc {
    /// Relative to the corpus root: `de/text/letter-1.txt`.
    pub path: String,
    pub content: Vec<u8>,
    pub truth: Vec<Truth>,
}

fn letter_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let p = Person::de(r);
    let q = Person::de(r);
    let x = Lookalikes::new(r);
    let mut t = Text::default();
    t.lit(&format!(
        "Betreff: Vorgang {} vom {}\n\n",
        x.invoice, x.date
    ));
    if r.chance(50) {
        t.lit("Sehr geehrte Frau ")
            .pii("PERSON", &p.last)
            .lit(",\n\n");
    } else {
        t.lit("Hallo ").pii("PERSON", &p.name()).lit(",\n\n");
    }
    t.lit(if r.chance(50) { "Herr " } else { "Frau " })
        .pii("PERSON", &q.name())
        .lit(" (geb. ")
        .pii("DATE_OF_BIRTH", &q.dob_de(r))
        .lit(") hat angerufen und bittet um Rückruf unter ")
        .pii("PHONE_NUMBER", &q.phone)
        .lit(" oder per Mail an ")
        .pii("EMAIL_ADDRESS", &q.email)
        .lit(".\n");
    if r.chance(70) {
        t.lit("Anschrift: ")
            .pii("ADDRESS", &format!("{}, {}", q.street, q.city))
            .lit(".\n");
    }
    if r.chance(70) {
        t.lit("Bitte überweisen Sie ")
            .lit(&x.amount)
            .lit(" EUR auf IBAN ")
            .pii("IBAN_CODE", &q.iban_spaced())
            .lit(", Kontoinhaber ")
            .pii("PERSON", &q.name())
            .lit(".\n");
    }
    if r.chance(60) {
        t.lit("Steuer-ID: ")
            .pii("TAX_ID", &q.tax_id_spaced())
            .lit(".\n");
    }
    if r.chance(50) {
        t.lit("Das Fahrzeug mit dem Kennzeichen ")
            .pii("LICENSE_PLATE", &q.plate)
            .lit(" ist zugelassen.\n");
    }
    if r.chance(50) {
        let az = format!(
            "{} {} {}/{}",
            1 + r.below(30),
            r.pick(&["O", "C", "S", "T"]),
            1 + r.below(999),
            20 + r.below(7)
        );
        t.lit("Aktenzeichen ")
            .pii("COURT_FILE_NUMBER", &az)
            .lit(&format!(" beim {}.\n", x.court_city));
    }
    if r.chance(50) {
        // Without a word that marks the name: for NER (M3).
        t.lit("Beim Termin war auch ")
            .pii("PERSON", &p.name())
            .lit(" anwesend.\n");
    }
    t.lit(&format!(
        "\nNicht personenbezogen: Rechnung {}, Version {}, Referenz {} (Prüfsumme falsch).\n",
        x.invoice, x.version, x.bad_iban
    ));
    t.lit("\nMit freundlichen Grüßen\n")
        .pii("PERSON", &p.name())
        .lit("\n");
    t.finish()
}

/// Messages as people write them: first person, informal, a given name on
/// its own after a greeting, a kinship word or a self-introduction, and
/// spelling mistakes (#50). Greetings without a name stay as look-alikes.
fn chat_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, q, s) = (Person::de(r), Person::de(r), Person::de(r));
    let mut t = Text::default();
    t.lit(r.pick(&["Hallo ", "Hi ", "Liebe ", "Hey "]))
        .pii("PERSON", &p.first)
        .lit(r.pick(&[",\n", "!\n", ",\n\n"]));
    match r.below(3) {
        0 => t.lit("ich heiße ").pii("PERSON", &q.first),
        1 => t.lit("ich heisse ").pii("PERSON", &q.first.to_lowercase()),
        _ => t.lit("Mein Name ist ").pii("PERSON", &q.first),
    };
    t.lit(" und schreibe wegen dem Termin.\n");
    t.lit(r.pick(&[
        "Mein Bruder ",
        "Meine Schwester ",
        "mein Sohn ",
        "meine Tochter ",
    ]))
    .pii("PERSON", &s.first)
    .lit(" kommt auch mit.\n");
    if r.chance(50) {
        t.lit("Ich bin ")
            .pii("PERSON", &q.first)
            .lit(" und erreichbar unter ")
            .pii("PHONE_NUMBER", &q.phone)
            .lit(".\n");
    }
    t.lit(r.pick(&["Hallo zusammen,\n", "Liebe Kollegen,\n", "Hallo Team!\n"]))
        .lit("bitte kurz bestätigen.\n");
    t.lit(r.pick(&["\nLiebe Grüße\n", "\nViele Grüße\n"]))
        .pii("PERSON", &q.name())
        .lit("\n");
    t.finish()
}

fn log_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let x = Lookalikes::new(r);
    let mut t = Text::default();
    for i in 0..6 {
        let p = Person::de(r);
        let ts = format!("2026-11-02T08:{:02}:{:02}Z", 10 + i, r.below(60));
        t.lit(&ts);
        match r.below(6) {
            0 => {
                t.lit(" INFO  login ok user=")
                    .pii("EMAIL_ADDRESS", &p.email)
                    .lit(" ip=")
                    .pii("IP_ADDRESS", &p.ip);
            }
            5 => {
                t.lit(" INFO  session started user=")
                    .pii("PERSON", &p.name())
                    .lit(&format!(" client={}", x.version));
            }
            1 => {
                t.lit(" INFO  payment queued iban=")
                    .pii("IBAN_CODE", &p.iban)
                    .lit(&format!(" amount={}", x.amount.replace(',', ".")));
            }
            2 => {
                t.lit(" WARN  callback failed phone=")
                    .pii("PHONE_NUMBER", &p.phone);
            }
            3 => {
                t.lit(&format!(
                    " INFO  record {} opened by ",
                    r.below(9000) + 1000
                ))
                .pii("PERSON", &p.name());
            }
            _ => {
                t.lit(" DEBUG request body={\"name\":\"")
                    .pii("PERSON", &p.name())
                    .lit("\",\"birth\":\"")
                    .pii("DATE_OF_BIRTH", &p.dob_iso())
                    .lit("\"}");
            }
        }
        t.lit("\n");
    }
    t.lit(&format!(
        "2026-11-02T09:00:00Z INFO  healthcheck ok build={} order={}\n",
        x.version, x.invoice
    ));
    t.finish()
}

fn letter_en(r: &mut Rng) -> (String, Vec<Truth>) {
    let p = Person::en(r);
    let q = Person::en(r);
    let x = Lookalikes::new(r);
    let mut t = Text::default();
    t.lit(&format!("Subject: Case {}\n\n", x.invoice));
    t.lit("Dear Mr. ").pii("PERSON", &p.last).lit(",\n\n");
    t.lit("Ms. ")
        .pii("PERSON", &q.name())
        .lit(" (born ")
        .pii("DATE_OF_BIRTH", &q.dob_en(r))
        .lit(") asked for a call back on ")
        .pii("PHONE_NUMBER", &q.phone)
        .lit(" or at ")
        .pii("EMAIL_ADDRESS", &q.email)
        .lit(".\n");
    if r.chance(60) {
        t.lit("Her SSN is ")
            .pii("SOCIAL_SECURITY_NUMBER", &q.ssn_us)
            .lit(".\n");
    }
    t.lit(&format!(
        "Not personal: invoice {}, version {}.\n",
        x.invoice, x.version
    ));
    t.lit("\nBest regards,\n")
        .pii("PERSON", &p.name())
        .lit("\n");
    t.finish()
}

/// A file note of a law office (#161): the words that the patches of the
/// detection were written for, in the sentences they come in. A contact
/// person, a kin word, a saint's feast and a field's label are no names; a
/// name with a particle, a surname that is a kin word or starts like a
/// saint after `Herrn` or `Frau`, and a name in the genitive before a noun
/// are, and the noun is not (it stands again on its own).
fn memo_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, q, s, w) = (Person::de(r), Person::de(r), Person::de(r), Person::de(r));
    let x = Lookalikes::new(r);
    let particle = r.pick(&["von der", "van", "de"]);
    let mut t = Text::default();
    t.lit(&format!(
        "Aktennotiz vom {}, Vorgang {}\n\n",
        x.date, x.invoice
    ));
    t.lit("Telefonat mit Frau ")
        .pii("PERSON", &p.name())
        .lit(", der Kontaktperson der Gegenseite. Die Fahrzeugbesitzer seien informiert, die Kundennummer werde nachgereicht.\n");
    t.lit("Herr ")
        .pii("PERSON", &format!("{} {particle} {}", q.first, q.last))
        .lit(" übernimmt die Vertretung; ")
        .pii("PERSON", &format!("{}s", q.last))
        .lit(" Unterlagen liegen vor.\n");
    t.lit("Der Vater der Mandantin hat angerufen, die Tochter kommt zum Termin mit.\n");
    t.lit("Wir haben Ihre Nachricht erhalten; das Schreiben an Herrn ")
        .pii("PERSON", "Vater")
        .lit(" geht morgen raus.\n");
    t.lit("Rückruf von Frau ")
        .pii("PERSON", &format!("Santa {}", s.last))
        .lit(" erbeten, der Termin vor Sankt Martin entfällt.\n");
    t.lit("Die Unterlagen sind vollständig, das Aktenzeichen bitte angeben.\n");
    t.lit("\nMit freundlichen Grüßen\n")
        .pii("PERSON", &w.name())
        .lit("\n");
    t.finish()
}

/// The subjects of a mail inbox in a case file: numbers a word names as
/// someone's or a case's (`Ihre Nummer für mich`, `Kundennummer`), whose
/// owner the subject does not say, beside dates, amounts and a year that
/// are none. The numbers and the persons are personal data.
fn inbox_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, q) = (Person::de(r), Person::de(r));
    let x = Lookalikes::new(r);
    let mut t = Text::default();
    t.lit(&format!("{} 09:14  AW: Ihre Nummer für mich ", x.date))
        .pii("CUSTOMER_NUMBER", &r.digits(7))
        .lit("\n");
    t.lit(&format!(
        "{} 11:02  Rückruf zur Email vom {}\n",
        x.date, x.date
    ));
    t.lit("12.03.2026 15:40  Kundennummer: ")
        .pii("CUSTOMER_NUMBER", &format!("KD-{}", r.digits(5)))
        .lit(" / Unterlagen von Frau ")
        .pii("PERSON", &p.name())
        .lit("\n");
    t.lit("04.02.2026 08:55  Mandanten-Nr. ")
        .pii("CUSTOMER_NUMBER", &format!("M{}", r.digits(6)))
        .lit(" – Vergleich über 1.250,00 €\n");
    t.lit("21.01.2026 10:30  Unser Angebot für 2026, Raum 4410\n");
    t.lit("19.01.2026 16:12  Vertragsnummer ")
        // Not starting with 0: that would be a phone's area code.
        .pii(
            "CUSTOMER_NUMBER",
            &format!("{}{}-{}", 1 + r.below(9), r.digits(3), r.digits(4)),
        )
        .lit(" bei Herrn ")
        .pii("PERSON", &q.name())
        .lit("\n");
    t.finish()
}

/// A ticket of an IT support desk (#161): product and brand names,
/// a system account's path, package tags after an `@`, a domain, a menu's
/// words, a first person's absence, and the output of an earlier redaction.
/// Only the person who reports it is personal data.
fn ticket_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, x) = (Person::de(r), Lookalikes::new(r));
    let mut t = Text::default();
    t.lit(&format!("Ticket {}: Export bricht ab\n", x.invoice));
    t.lit("Gemeldet von: ")
        .pii("PERSON", &p.name())
        .lit(" <")
        .pii("EMAIL_ADDRESS", &p.email)
        .lit(">\n\n");
    t.lit("Das Skript läuft in PowerShell und schreibt nach C:\\Users\\Public\\Documents\\export.csv.\n");
    t.lit("Abhängigkeiten: lodash@latest, actions/checkout@v4, node@sha256:");
    t.lit(&r.digits(12));
    t.lit(
        "\nDie Hilfe von Lesehaus.de nennt unter Personalisieren > Namespace eine Einstellung.\n",
    );
    t.lit("Ich bin Montag und Dienstag nicht da, bitte solange Copilot fragen.\n");
    t.lit("Der letzte Export war geschwärzt: Kunde <PERSON>, Konto [IBAN_CODE:");
    t.lit(&format!("{:08x}", r.below(u64::from(u32::MAX))));
    t.lit("].\n\nGruß ").pii("PERSON", &p.first).lit("\n");
    t.finish()
}

/// `digits` and its Luhn check digit.
fn with_luhn(digits: &str) -> String {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 0 {
                let x = d * 2;
                x / 10 + x % 10
            } else {
                d
            }
        })
        .sum();
    format!("{digits}{}", (10 - sum % 10) % 10)
}

/// An application form as text (#161): each value after its label, the
/// labels that lift a number whose shape alone says too little (pension
/// insurance, identity card, credit card, a mistyped IBAN, a dunning
/// order's number).
fn application_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, x) = (Person::de(r), Lookalikes::new(r));
    use veilq_core::detect::validate::{id_card_check_digit, ssn_de_check_digit};
    let letter = (b'A' + r.below(26) as u8) as char;
    let first11 = format!(
        "{}{:02}{:02}{:02}{letter}{}",
        r.digits(2),
        p.day,
        p.month,
        p.year % 100,
        r.digits(2)
    );
    let ssn = format!("{first11}{}", ssn_de_check_digit(&first11));
    let alphabet = b"CFGHJKLMNPRTVWXYZ0123456789";
    let first9: String = (0..9)
        .map(|i| {
            let set = if i == 0 {
                &alphabet[..17]
            } else {
                &alphabet[..]
            };
            set[r.below(set.len() as u64) as usize] as char
        })
        .collect();
    let id = format!("{first9}{}", id_card_check_digit(&first9));
    let card = with_luhn(&format!("4{}", r.digits(14)));
    let card = format!(
        "{} {} {} {}",
        &card[..4],
        &card[4..8],
        &card[8..12],
        &card[12..]
    );
    let dunning = format!("{}-{}-{}-0", r.digits(2), r.digits(7), r.below(10));
    let mut t = Text::default();
    t.lit("Antrag auf Ratenzahlung\n\nName: ")
        .pii("PERSON", &p.name())
        .lit("\nwohnt in ")
        .pii("ADDRESS", &p.street)
        .lit("\nTel. ")
        .pii("PHONE_NUMBER", &p.phone)
        .lit("\nVersicherungsnummer der Rentenversicherung: ")
        .pii("SOCIAL_SECURITY_NUMBER", &ssn)
        .lit("\nAusweisnummer: ")
        .pii("ID_CARD_NUMBER", &id)
        .lit("\nKreditkarte: ")
        .pii("CREDIT_CARD", &card)
        .lit("\nIBAN: ")
        .pii("IBAN_CODE", &x.bad_iban)
        .lit("\nKfz-Kennzeichen: ")
        .pii("LICENSE_PLATE", &p.plate)
        .lit("\nMahnbescheid, Geschäftsnummer ")
        .pii("COURT_FILE_NUMBER", &dunning)
        .lit(&format!(
            "\n\nNicht personenbezogen: Antrag {}, Betrag {} EUR.\n",
            x.invoice, x.amount
        ));
    t.finish()
}

/// A letter about a debt with its parties (#161): a creditor that is a
/// firm with its trade and legal form, a debtor who trades as a sole
/// trader, and both named again on their own; another firm without a
/// party's label, and the trade's word without the firm, are no personal
/// data.
fn parties_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, q, x) = (Person::de(r), Person::de(r), Lookalikes::new(r));
    let trade = r.pick(&["Hausverwaltung", "Malerbetrieb", "Gebäudetechnik"]);
    // A sole trader's surname that ends like a trade (`Fernbau`, #138).
    let owner: String = q.last.chars().take(4).collect::<String>() + "bau";
    let mut t = Text::default();
    t.lit(&format!("Forderungssache {}\n\nGläubiger: ", x.invoice))
        .pii("PERSON", &format!("{} {trade} GmbH", p.last))
        .lit("\nSchuldner: ")
        .pii("PERSON", &format!("{} {owner} e.K.", q.first))
        .lit("\n\nDie ")
        .lit(trade)
        .lit(" bittet um Zahlung bis zum ")
        .lit(&x.date)
        .lit(". Die Rechnung an ")
        .pii("PERSON", &owner)
        .lit(" ist zugestellt, Frau ")
        .pii("PERSON", &p.last)
        .lit(" bestätigt den Eingang.\nDie Weststrom Energie GmbH ist nicht beteiligt.\n");
    t.finish()
}

/// Minutes of a meeting (#95): the people in it are personal data, and so is
/// a phone number for a call back; a ticket number written like a phone
/// number, an order number that starts like an international one, a build
/// version read as a date or an address, and a meeting date beside a name
/// are not. Only the words around them tell them apart.
fn minutes_de(r: &mut Rng) -> (String, Vec<Truth>) {
    let (p, q, x) = (Person::de(r), Person::de(r), Lookalikes::new(r));
    let mut t = Text::default();
    t.lit(&format!(
        "Protokoll der Teamrunde vom {}\n\nAnwesend: ",
        x.date
    ))
    .pii("PERSON", &p.name())
    .lit(", ")
    .pii("PERSON", &q.name())
    .lit("\n");
    t.lit(if r.chance(50) {
        "Termin mit Frau "
    } else {
        "Termin mit Herrn "
    })
    .pii("PERSON", &q.last)
    .lit(&format!(
        " am {:02}.{:02}.2027 bestätigt.\n",
        1 + r.below(28),
        1 + r.below(12)
    ));
    t.lit(&format!(
        "Ticketnummer 0{} {} ist geschlossen, Bestellnummer +49-2026-{}.\n",
        r.digits(3),
        r.digits(7),
        r.digits(4)
    ));
    t.lit(&format!(
        "Build {} ist ausgerollt, Vorgang {} über {} EUR.\n",
        x.version, x.invoice, x.amount
    ));
    t.lit("Rückruf an ")
        .pii("PERSON", &p.name())
        .lit(" unter ")
        .pii("PHONE_NUMBER", &p.phone)
        .lit(".\n");
    t.finish()
}

/// The English minutes, as [`minutes_de`].
fn minutes_en(r: &mut Rng) -> (String, Vec<Truth>) {
    const MONTHS: &[&str] = &["January", "March", "May", "July", "October", "December"];
    let (p, q, x) = (Person::en(r), Person::en(r), Lookalikes::new(r));
    let mut t = Text::default();
    t.lit(&format!(
        "Minutes of the team meeting, {} {}, 2026\n\nPresent: ",
        r.pick(MONTHS),
        1 + r.below(28)
    ))
    .pii("PERSON", &p.name())
    .lit(", ")
    .pii("PERSON", &q.name())
    .lit("\n");
    t.lit(if r.chance(50) {
        "Meeting with Ms. "
    } else {
        "Meeting with Mr. "
    })
    .pii("PERSON", &q.last)
    .lit(&format!(
        " on {} {}, 2027 confirmed.\n",
        r.pick(MONTHS),
        1 + r.below(28)
    ));
    t.lit(&format!(
        "Ticket number (800) {}-{} is closed, order no. +1-2026-{}.\n",
        r.digits(3),
        r.digits(4),
        r.digits(4)
    ));
    t.lit(&format!(
        "Build {} rolled out, invoice {}.\n",
        x.version, x.invoice
    ));
    t.lit("Call back ")
        .pii("PERSON", &p.name())
        .lit(" on ")
        .pii("PHONE_NUMBER", &p.phone)
        .lit(".\n");
    t.finish()
}

/// Pieces of personal data in a value: type and byte range.
type Spans = Vec<(String, std::ops::Range<usize>)>;

/// A JSON string value: its pointer and the truth inside it.
type Values = Vec<(String, String, Vec<(String, std::ops::Range<usize>)>)>;

fn json_truth(values: &Values, line: impl Fn(&str) -> u64) -> Vec<Truth> {
    values
        .iter()
        .flat_map(|(pointer, _, truth)| truth.iter().map(move |(e, r)| (pointer, e, r)))
        .map(|(pointer, e, r)| Truth {
            entity: EntityType::new(e).unwrap(),
            location: Location::Span {
                part: Some(pointer.clone()),
                start: r.start as u64,
                end: r.end as u64,
                line: line(pointer),
                column: 1,
            },
            value: None,
        })
        .collect()
}

/// One value with its truth: the whole value is `entity`.
fn whole(
    pointer: &str,
    entity: &str,
    value: &str,
) -> (String, String, Vec<(String, std::ops::Range<usize>)>) {
    (
        pointer.to_owned(),
        value.to_owned(),
        vec![(entity.to_owned(), 0..value.len())],
    )
}

fn customer_json(r: &mut Rng) -> (String, Vec<Truth>) {
    let p = Person::de(r);
    let q = Person::de(r);
    let note = note_de(r, &p, &q);
    let (plz, ort) = p.city.split_once(' ').unwrap();
    let values: Values = vec![
        whole("/name", "PERSON", &p.name()),
        whole("/geburtsdatum", "DATE_OF_BIRTH", &p.dob_iso()),
        whole("/anschrift/strasse", "ADDRESS", &p.street),
        whole("/kontakt/0/wert", "EMAIL_ADDRESS", &p.email),
        whole("/kontakt/1/wert", "PHONE_NUMBER", &p.phone),
        whole("/bank/iban", "IBAN_CODE", &p.iban_spaced()),
        whole("/steuer_id", "TAX_ID", &p.tax_id),
        ("/notiz".into(), note.s.clone(), note.relative()),
    ];
    let v = |ptr: &str| values.iter().find(|(p, _, _)| p == ptr).unwrap().1.clone();
    let doc = serde_json::json!({
        "id": r.below(9000) + 1000,
        "name": v("/name"),
        "geburtsdatum": v("/geburtsdatum"),
        "anschrift": { "strasse": v("/anschrift/strasse"), "plz": plz, "ort": ort },
        "kontakt": [ { "typ": "mail", "wert": v("/kontakt/0/wert") }, { "typ": "tel", "wert": v("/kontakt/1/wert") } ],
        "bank": { "iban": v("/bank/iban") },
        "steuer_id": v("/steuer_id"),
        "notiz": v("/notiz"),
        "erstellt": "2026-11-02",
        "version": Lookalikes::new(r).version,
    });
    let text = serde_json::to_string_pretty(&doc).unwrap() + "\n";
    // A JSON document's findings are matched by pointer; the line is 1.
    (text, json_truth(&values, |_| 1))
}

fn events_ndjson(r: &mut Rng) -> (String, Vec<Truth>) {
    let mut out = String::new();
    let mut truth = Vec::new();
    for line in 1..=6u64 {
        let p = Person::de(r);
        let q = Person::de(r);
        let (doc, values): (serde_json::Value, Values) = match r.below(4) {
            0 => {
                let values = vec![
                    whole("/user/email", "EMAIL_ADDRESS", &p.email),
                    whole("/user/ip", "IP_ADDRESS", &p.ip),
                ];
                (
                    serde_json::json!({ "event": "login", "user": { "email": p.email, "ip": p.ip } }),
                    values,
                )
            }
            1 => {
                let values = vec![whole("/iban", "IBAN_CODE", &p.iban)];
                (
                    serde_json::json!({ "event": "payment", "iban": p.iban, "amount": 120.5 }),
                    values,
                )
            }
            2 => {
                let values = vec![whole("/by", "PERSON", &p.name())];
                (
                    serde_json::json!({ "event": "open", "record": r.below(9000) + 1000, "by": p.name() }),
                    values,
                )
            }
            _ => {
                let note = note_de(r, &p, &q);
                let values = vec![("/text".into(), note.s.clone(), note.relative())];
                (
                    serde_json::json!({ "event": "note", "text": note.s }),
                    values,
                )
            }
        };
        out.push_str(&serde_json::to_string(&doc).unwrap());
        out.push('\n');
        truth.extend(json_truth(&values, |_| line));
    }
    (out, truth)
}

/// A CSV cell: its text and truth.
fn csv_quote(s: &str, d: char) -> String {
    if s.contains(d) || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn customers_csv(r: &mut Rng, de: bool) -> (String, Vec<Truth>) {
    let d = if de { ';' } else { ',' };
    let header: Vec<&str> = if de {
        vec![
            "id",
            "name",
            "email",
            "telefon",
            "iban",
            "geburtsdatum",
            "notiz",
        ]
    } else {
        vec!["id", "name", "email", "phone", "date_of_birth", "ssn"]
    };
    let mut out = header.join(&d.to_string()) + "\n";
    let mut truth = Vec::new();
    for row in 2..=6u64 {
        let p = if de { Person::de(r) } else { Person::en(r) };
        let q = Person::de(r);
        let mut cells: Vec<(String, Spans)> = vec![(format!("{}", row - 1), vec![])];
        let whole_cell = |entity: &str, value: String| {
            let len = value.len();
            (value, vec![(entity.to_owned(), 0..len)])
        };
        cells.push(whole_cell("PERSON", p.name()));
        cells.push(whole_cell("EMAIL_ADDRESS", p.email.clone()));
        cells.push(whole_cell("PHONE_NUMBER", p.phone.clone()));
        if de {
            cells.push(if r.chance(80) {
                whole_cell("IBAN_CODE", p.iban_spaced())
            } else {
                (String::new(), vec![])
            });
            cells.push(whole_cell(
                "DATE_OF_BIRTH",
                if r.chance(50) {
                    p.dob_de(r)
                } else {
                    p.dob_iso()
                },
            ));
            let note = note_de(r, &p, &q);
            cells.push((note.s.clone(), note.relative()));
        } else {
            cells.push(whole_cell("DATE_OF_BIRTH", p.dob_en(r)));
            cells.push(whole_cell("SOCIAL_SECURITY_NUMBER", p.ssn_us.clone()));
        }
        let line: Vec<String> = cells.iter().map(|(c, _)| csv_quote(c, d)).collect();
        out.push_str(&line.join(&d.to_string()));
        out.push('\n');
        for (column, (_, t)) in cells.iter().enumerate() {
            for (e, range) in t {
                truth.push(Truth {
                    entity: EntityType::new(e).unwrap(),
                    location: Location::Cell {
                        sheet: None,
                        row,
                        column: column as u64 + 1,
                        start: range.start as u64,
                        end: range.end as u64,
                    },
                    value: None,
                });
            }
        }
    }
    (out, truth)
}

/// The bookings of an account as an export (ADR-0088): a subject that names
/// the other party, often in capitals and after a mandate's number, the
/// party in a column of its own, and bank fees that name no one and leave
/// the party empty. Only the people are personal data; a fee's subject lies
/// in a column that holds personal data, so veilq fills it too.
fn bookings_csv(r: &mut Rng) -> (String, Vec<Truth>) {
    let mut out = String::from("datum;betreff;absender;betrag;art\n");
    let mut truth = Vec::new();
    for row in 2..=9u64 {
        let p = Person::de(r);
        let date = format!("{:02}.{:02}.2026", 1 + r.below(28), 1 + r.below(12));
        let amount = format!("{},{:02}", 5 + r.below(900), r.below(100));
        let mut subject = Text::default();
        let (sender, kind, sign) = match r.below(4) {
            0 => {
                subject
                    .lit(&format!("SEPA-Lastschrift Mandat M{} ", r.digits(6)))
                    .pii(
                        "PERSON",
                        &format!("{} {}", p.last.to_uppercase(), p.first.to_uppercase()),
                    );
                (Some(p.name()), "Lastschrift", "-")
            }
            1 => {
                subject
                    .lit(&format!("Miete {:02}/2026 ", 1 + r.below(12)))
                    .pii("PERSON", &format!("{}, {}", p.last, p.first));
                (Some(p.name()), "Gutschrift", "")
            }
            2 => {
                subject
                    .lit(&format!("Rechnung 2026-{} ", r.digits(4)))
                    .pii("PERSON", &p.name().to_uppercase());
                (Some(p.name().to_uppercase()), "Gutschrift", "")
            }
            _ => {
                subject.lit(&format!("Entgelt Kontoführung {:02}/2026", 1 + r.below(12)));
                (None, "Entgelt", "-")
            }
        };
        let sender_cell = sender.clone().unwrap_or_default();
        let cells = [
            date,
            subject.s.clone(),
            sender_cell.clone(),
            format!("{sign}{amount}"),
            kind.to_owned(),
        ];
        let line: Vec<String> = cells.iter().map(|c| csv_quote(c, ';')).collect();
        out.push_str(&line.join(";"));
        out.push('\n');
        let cell = |column: u64, e: &str, range: std::ops::Range<usize>| Truth {
            entity: EntityType::new(e).unwrap(),
            location: Location::Cell {
                sheet: None,
                row,
                column,
                start: range.start as u64,
                end: range.end as u64,
            },
            value: None,
        };
        for (e, range) in subject.relative() {
            truth.push(cell(2, &e, range));
        }
        if sender.is_some() {
            truth.push(cell(3, "PERSON", 0..sender_cell.len()));
        }
    }
    (out, truth)
}

/// The documents of one seed.
pub fn corpus(seed: u64) -> Vec<Doc> {
    let mut r = Rng::new(seed);
    let mut docs = Vec::new();
    let mut add = |path: String, (content, truth): (String, Vec<Truth>)| {
        docs.push(Doc {
            path,
            content: content.into_bytes(),
            truth,
        })
    };
    for i in 1..=3 {
        add(format!("de/text/letter-{i}.txt"), letter_de(&mut r));
        add(format!("de/text/app-{i}.log"), log_de(&mut r));
        add(
            format!("de/csv/customers-{i}.csv"),
            customers_csv(&mut r, true),
        );
        add(
            format!("de/ndjson/events-{i}.ndjson"),
            events_ndjson(&mut r),
        );
        add(format!("de/json/customer-{i}.json"), customer_json(&mut r));
        add(format!("en/text/letter-{i}.txt"), letter_en(&mut r));
        add(
            format!("en/csv/customers-{i}.csv"),
            customers_csv(&mut r, false),
        );
    }
    // Containers from a stream of their own: the text documents above stay
    // the same when these change.
    let mut r = Rng::new(seed ^ 0x5EED_0FF1_CE00_0000);
    for i in 1..=2 {
        for (path, (content, truth)) in [
            (format!("de/docx/contract-{i}.docx"), contract_docx(&mut r)),
            (
                format!("de/xlsx/customers-{i}.xlsx"),
                customers_xlsx(&mut r),
            ),
            (format!("de/eml/callback-{i}.eml"), callback_eml(&mut r)),
        ] {
            docs.push(Doc {
                path,
                content,
                truth,
            });
        }
    }
    // Pictures from a stream of their own as well (ADR-0023).
    let mut r = Rng::new(seed ^ 0x0C12_FACE_0000_0000);
    for (path, (content, truth)) in [
        ("de/png/screenshot-1.png", visual::screenshot_png(&mut r)),
        ("de/jpeg/form-1.jpg", visual::form_jpeg(&mut r)),
        ("de/gif/recording-1.gif", visual::recording_gif(&mut r)),
        ("de/pdf/scan-1.pdf", visual::scan_pdf(&mut r)),
        ("de/png/transfer-1.png", visual::transfer_png(&mut r)),
    ] {
        docs.push(Doc {
            path: path.to_owned(),
            content,
            truth,
        });
    }
    // A letter with small print as three kinds of scan hand it on
    // (ADR-0066): a stream of its own, so the pictures above stay the same.
    let mut r = Rng::new(seed ^ 0x5CA1_1E77_0000_0000);
    for (name, scan) in [
        ("office", visual::OFFICE),
        ("fax", visual::FAX),
        ("copier", visual::COPIER),
        // ADR-0067: finer than a page is rendered, and coarser.
        ("fine", visual::FINE),
        ("coarse", visual::COARSE),
    ] {
        let (content, truth) = visual::scanned_letter_pdf(&mut r, scan);
        docs.push(Doc {
            path: format!("de/pdf/scan-{name}-1.pdf"),
            content,
            truth,
        });
    }
    // Reported cases (#39), each from a stream of its own, so that the
    // documents above stay the same: messages written informally, and a
    // case list whose columns hold surnames and addresses.
    let mut r = Rng::new(seed ^ 0x0C4A_7000_0000_0000);
    for i in 1..=2 {
        let (content, truth) = chat_de(&mut r);
        docs.push(Doc {
            path: format!("de/text/chat-{i}.txt"),
            content: content.into_bytes(),
            truth,
        });
    }
    let mut r = Rng::new(seed ^ 0x0115_7000_0000_0000);
    let (content, truth) = visual::list_png(&mut r);
    docs.push(Doc {
        path: "de/png/list-1.png".to_owned(),
        content,
        truth,
    });
    // A dunning letter on a screen (ADR-0051), from a stream of its own.
    let mut r = Rng::new(seed ^ 0x0D07_7000_0000_0000);
    let (content, truth) = visual::dunning_png(&mut r);
    docs.push(Doc {
        path: "de/png/dunning-1.png".to_owned(),
        content,
        truth,
    });
    // An inbox whose subjects NER takes for names (ADR-0052), from a stream
    // of its own.
    let mut r = Rng::new(seed ^ 0x1B0C_7000_0000_0000);
    let (content, truth) = visual::inbox_png(&mut r);
    docs.push(Doc {
        path: "de/png/inbox-1.png".to_owned(),
        content,
        truth,
    });
    // A news feed with a name broken after its given name, a kin word and a
    // saint, from a stream of its own.
    let mut r = Rng::new(seed ^ 0x2E75_7000_0000_0000);
    let (content, truth) = visual::news_png(&mut r);
    docs.push(Doc {
        path: "de/png/news-1.png".to_owned(),
        content,
        truth,
    });
    // The record view of an application and headline tiles (#161): the
    // words of the rules where they mean no name, from streams of their own.
    let mut r = Rng::new(seed ^ 0x0D35_7000_0000_0000);
    let (content, truth) = visual::desk_png(&mut r);
    docs.push(Doc {
        path: "de/png/desk-1.png".to_owned(),
        content,
        truth,
    });
    let mut r = Rng::new(seed ^ 0x4EAD_7000_0000_0000);
    let (content, truth) = visual::headlines_png(&mut r);
    docs.push(Doc {
        path: "de/png/headlines-1.png".to_owned(),
        content,
        truth,
    });
    // A news portal's start page (#161, #175): the classes of false names
    // a real one showed, from a stream of its own.
    let mut r = Rng::new(seed ^ 0x9047_7000_0000_0000);
    let (content, truth) = visual::portal_png(&mut r);
    docs.push(Doc {
        path: "de/png/portal-1.png".to_owned(),
        content,
        truth,
    });
    // Settings windows in a dark theme, a line cut by the bottom edge
    // (ADR-0072), from a stream of its own.
    let mut r = Rng::new(seed ^ 0x5E77_7000_0000_0000);
    let (content, truth) = visual::settings_png(&mut r);
    docs.push(Doc {
        path: "de/png/settings-1.png".to_owned(),
        content,
        truth,
    });
    // Screenshots of app windows with spread (#169), each from a stream of
    // its own: one profile, measured over its pictures and the seeds.
    for i in 1..=UI_SCREENSHOTS {
        let mut r = Rng::new(seed ^ 0x0715_7000_0000_0000 ^ (i << 32));
        let (content, truth) = visual::ui_png(&mut r);
        docs.push(Doc {
            path: format!("de/png/ui-{i}.png"),
            content,
            truth,
        });
    }
    // The cases of the patches of the detection (#161), each document from
    // a stream of its own.
    for (path, salt, make) in [
        (
            "de/text/memo-1.txt",
            0x3E30_7000_0000_0000,
            memo_de as fn(&mut Rng) -> (String, Vec<Truth>),
        ),
        ("de/text/ticket-1.txt", 0x71C4_7000_0000_0000, ticket_de),
        (
            "de/text/application-1.txt",
            0xA991_7000_0000_0000,
            application_de,
        ),
        ("de/text/parties-1.txt", 0x9A27_7000_0000_0000, parties_de),
        ("de/text/inbox-1.txt", 0x1B0C_7000_0000_0000, inbox_de),
        ("de/csv/bookings-1.csv", 0xB00C_7000_0000_0000, bookings_csv),
    ] {
        let mut r = Rng::new(seed ^ salt);
        let (content, truth) = make(&mut r);
        docs.push(Doc {
            path: path.to_owned(),
            content: content.into_bytes(),
            truth,
        });
    }
    let mut r = Rng::new(seed ^ 0x3D0C_7000_0000_0000);
    let (content, truth) = visual::workspace_png(&mut r);
    docs.push(Doc {
        path: "de/png/workspace-1.png".to_owned(),
        content,
        truth,
    });
    // An account's bookings in a grid (ADR-0090), from a stream of its own.
    let mut r = Rng::new(seed ^ 0xB00C_9000_0000_0000);
    let (content, truth) = visual::bookings_png(&mut r);
    docs.push(Doc {
        path: "de/png/bookings-1.png".to_owned(),
        content,
        truth,
    });
    // A case file's journal with icons and a highlighted row (ADR-0091),
    // from a stream of its own.
    let mut r = Rng::new(seed ^ 0x10C0_9000_0000_0000);
    let (content, truth) = visual::journal_png(&mut r);
    docs.push(Doc {
        path: "de/png/journal-1.png".to_owned(),
        content,
        truth,
    });
    // A mail's statement of fees with paragraphs below (ADR-0092), from a
    // stream of its own.
    let mut r = Rng::new(seed ^ 0xFEE5_9000_0000_0000);
    let (content, truth) = visual::fees_png(&mut r);
    docs.push(Doc {
        path: "de/png/fees-1.png".to_owned(),
        content,
        truth,
    });
    // Forms filled in by hand (#59), from a stream of their own, in a track
    // of their own: `check` reads them only when asked (`--only
    // handwriting`), against a gate of their own.
    let mut r = Rng::new(seed ^ 0x4A2D_7000_0000_0000);
    for i in 1..=HANDWRITTEN_FORMS {
        let (content, truth) = visual::handwritten_png(&mut r);
        docs.push(Doc {
            path: format!("handwriting/de/png/form-{i}.png"),
            content,
            truth,
        });
    }
    // Hard negatives for a learned decider (#95), from a stream of their
    // own: minutes whose numbers and dates look like personal data beside
    // the real thing.
    let mut r = Rng::new(seed ^ 0x0E6A_7000_0000_0000);
    for i in 1..=2 {
        for (path, (content, truth)) in [
            (format!("de/text/minutes-{i}.txt"), minutes_de(&mut r)),
            (format!("en/text/minutes-{i}.txt"), minutes_en(&mut r)),
        ] {
            docs.push(Doc {
                path,
                content: content.into_bytes(),
                truth,
            });
        }
    }
    docs
}

// ------------------------------------------------------------------ containers

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn zip_of(parts: &[(&str, String)]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in parts {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Truth inside a numbered segment of a part (a paragraph, a header line).
fn segment_truth(part: &str, n: u64, t: &Text) -> Vec<Truth> {
    t.truth
        .iter()
        .map(|(e, r)| Truth {
            entity: EntityType::new(e).unwrap(),
            location: Location::Span {
                part: Some(part.to_owned()),
                start: r.start as u64,
                end: r.end as u64,
                line: n,
                column: t.s[..r.start].chars().count() as u64 + 1,
            },
            value: None,
        })
        .collect()
}

/// A paragraph as runs: the text cut at a few places, so that values run
/// across runs as Word writes them after an edit.
fn runs(r: &mut Rng, text: &str) -> String {
    let mut cuts: Vec<usize> = (0..3)
        .map(|_| r.below(text.len().max(1) as u64) as usize)
        .filter(|c| text.is_char_boundary(*c))
        .collect();
    cuts.sort();
    cuts.dedup();
    let mut out = String::new();
    let mut at = 0;
    for c in cuts.into_iter().chain([text.len()]) {
        if c > at {
            out.push_str(&format!(
                "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                xml_escape(&text[at..c])
            ));
            at = c;
        }
    }
    format!("<w:p>{out}</w:p>")
}

fn contract_docx(r: &mut Rng) -> (Vec<u8>, Vec<Truth>) {
    let p = Person::de(r);
    let q = Person::de(r);
    let mut paragraphs: Vec<Text> = Vec::new();
    let mut t = Text::default();
    t.lit("Vertrag ").lit(&Lookalikes::new(r).invoice);
    paragraphs.push(t);
    let mut t = Text::default();
    t.lit("Zwischen der Beispiel GmbH und Frau ")
        .pii("PERSON", &p.name())
        .lit(", geb. ")
        .pii("DATE_OF_BIRTH", &p.dob_de(r))
        .lit(", wohnhaft ")
        .pii("ADDRESS", &format!("{}, {}", p.street, p.city))
        .lit(", wird folgender Vertrag geschlossen.");
    paragraphs.push(t);
    let mut t = Text::default();
    t.lit("Zahlungen auf IBAN ")
        .pii("IBAN_CODE", &p.iban_spaced())
        .lit(".");
    paragraphs.push(t);
    let mut t = Text::default();
    t.lit("Ansprechpartner ")
        .pii("PERSON", &q.name())
        .lit(", Telefon ")
        .pii("PHONE_NUMBER", &q.phone)
        .lit(".");
    paragraphs.push(t);
    let mut body = String::new();
    let mut truth = Vec::new();
    for (i, para) in paragraphs.iter().enumerate() {
        body.push_str(&runs(r, &para.s));
        truth.extend(segment_truth("word/document.xml", i as u64 + 1, para));
    }
    let doc = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
    );
    // docProps/core.xml: title (1), creator (2), last modified by (3), created (4).
    let author = Person::de(r).name();
    let editor = Person::de(r).name();
    let core = format!(
        "<cp:coreProperties xmlns:cp=\"c\" xmlns:dc=\"d\" xmlns:dcterms=\"t\"><dc:title>Vertrag</dc:title><dc:creator>{author}</dc:creator><cp:lastModifiedBy>{editor}</cp:lastModifiedBy><dcterms:created>2026-11-02T08:00:00Z</dcterms:created></cp:coreProperties>"
    );
    for (n, name) in [(2, &author), (3, &editor)] {
        truth.push(Truth {
            entity: EntityType::new("PERSON").unwrap(),
            location: Location::Span {
                part: Some("docProps/core.xml".into()),
                start: 0,
                end: name.len() as u64,
                line: n,
                column: 1,
            },
            value: None,
        });
    }
    let bytes = zip_of(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"
                .into(),
        ),
        ("word/document.xml", doc),
        ("docProps/core.xml", core),
    ]);
    (bytes, truth)
}

fn customers_xlsx(r: &mut Rng) -> (Vec<u8>, Vec<Truth>) {
    let header = ["name", "email", "telefon", "geburtsdatum"];
    let mut strings: Vec<String> = header.iter().map(|h| (*h).to_owned()).collect();
    let mut rows = String::new();
    let cell = |col: usize, row: u64| format!("{}{row}", (b'A' + col as u8) as char);
    rows.push_str("<row r=\"1\">");
    for (c, _) in header.iter().enumerate() {
        rows.push_str(&format!("<c r=\"{}\" t=\"s\"><v>{c}</v></c>", cell(c, 1)));
    }
    rows.push_str("</row>");
    let mut truth = Vec::new();
    let whole =
        |sheet: &str, row: u64, col: usize, entity: &str, value: &str, truth: &mut Vec<Truth>| {
            truth.push(Truth {
                entity: EntityType::new(entity).unwrap(),
                location: Location::Cell {
                    sheet: Some(sheet.into()),
                    row,
                    column: col as u64 + 1,
                    start: 0,
                    end: value.len() as u64,
                },
                value: None,
            });
        };
    for row in 2..=5u64 {
        let p = Person::de(r);
        let values = [
            ("PERSON", p.name()),
            ("EMAIL_ADDRESS", p.email.clone()),
            ("PHONE_NUMBER", p.phone.clone()),
            ("DATE_OF_BIRTH", p.dob_de(r)),
        ];
        rows.push_str(&format!("<row r=\"{row}\">"));
        for (c, (entity, v)) in values.iter().enumerate() {
            let i = strings.len();
            strings.push(v.clone());
            rows.push_str(&format!("<c r=\"{}\" t=\"s\"><v>{i}</v></c>", cell(c, row)));
            whole("Kunden", row, c, entity, v, &mut truth);
        }
        rows.push_str("</row>");
    }
    // A hidden sheet with a note.
    let q = Person::de(r);
    let note = format!("Steuer-ID {} von Herrn {}", q.tax_id, q.name());
    let note_i = strings.len();
    strings.push(note.clone());
    let tax_at = note.find(&q.tax_id).unwrap();
    let name_at = note.rfind(&q.name()).unwrap();
    for (entity, at, len) in [
        ("TAX_ID", tax_at, q.tax_id.len()),
        ("PERSON", name_at, q.name().len()),
    ] {
        truth.push(Truth {
            entity: EntityType::new(entity).unwrap(),
            location: Location::Cell {
                sheet: Some("Intern".into()),
                row: 1,
                column: 1,
                start: at as u64,
                end: (at + len) as u64,
            },
            value: None,
        });
    }
    let sst: String = strings
        .iter()
        .map(|s| format!("<si><t>{}</t></si>", xml_escape(s)))
        .collect();
    let bytes = zip_of(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>".into()),
        ("xl/workbook.xml", "<workbook xmlns:r=\"r\"><sheets><sheet name=\"Kunden\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Intern\" sheetId=\"2\" state=\"hidden\" r:id=\"rId2\"/></sheets></workbook>".into()),
        ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Target=\"worksheets/sheet2.xml\"/></Relationships>".into()),
        ("xl/sharedStrings.xml", format!("<sst>{sst}</sst>")),
        ("xl/worksheets/sheet1.xml", format!("<worksheet><sheetData>{rows}</sheetData></worksheet>")),
        ("xl/worksheets/sheet2.xml", format!("<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>{note_i}</v></c></row></sheetData></worksheet>")),
    ]);
    (bytes, truth)
}

fn callback_eml(r: &mut Rng) -> (Vec<u8>, Vec<Truth>) {
    use base64::Engine as _;
    let from = Person::de(r);
    let to = Person::de(r);
    let p = Person::de(r);
    let mut truth = Vec::new();
    // Headers: each one a numbered line `Name: value`.
    let mut h1 = Text::default();
    h1.lit("From: ")
        .pii("PERSON", &from.name())
        .lit(" <")
        .pii("EMAIL_ADDRESS", &from.email)
        .lit(">");
    let mut h2 = Text::default();
    h2.lit("To: ")
        .pii("PERSON", &to.name())
        .lit(" <")
        .pii("EMAIL_ADDRESS", &to.email)
        .lit(">");
    let mut h3 = Text::default();
    h3.lit("Subject: Rückruf Frau ").pii("PERSON", &p.name());
    for (n, h) in [(1, &h1), (2, &h2), (3, &h3)] {
        truth.extend(segment_truth("headers", n, h));
    }
    let subject_b64 = base64::engine::general_purpose::STANDARD.encode(&h3.s["Subject: ".len()..]);
    // The body: plain text with a mail's CRLF, quoted-printable; its truth
    // in the decoded text, by line.
    let mut body = Text::default();
    body.lit("Hallo,\r\n\r\nFrau ")
        .pii("PERSON", &p.name())
        .lit(" bittet um Rückruf unter ")
        .pii("PHONE_NUMBER", &p.phone)
        .lit(".\r\nIhre IBAN: ")
        .pii("IBAN_CODE", &p.iban_spaced())
        .lit("\r\n\r\nViele Grüße\r\n")
        .pii("PERSON", &from.name())
        .lit("\r\n");
    let (text, body_truth) = body.finish();
    for t in body_truth {
        if let Location::Span {
            start,
            end,
            line,
            column,
            ..
        } = t.location
        {
            truth.push(Truth {
                entity: t.entity,
                location: Location::Span {
                    part: Some("part 1 text/plain".into()),
                    start,
                    end,
                    line,
                    column,
                },
                value: None,
            });
        }
    }
    let qp: String = text
        .bytes()
        .map(|b| match b {
            b'\r' | b'\n' => (b as char).to_string(),
            b'=' => "=3D".to_owned(),
            32..=126 => (b as char).to_string(),
            _ => format!("={b:02X}"),
        })
        .collect();
    // A CSV attachment, base64.
    let mut csv = String::from("name,telefon\n");
    let q = Person::de(r);
    csv.push_str(&format!("{},{}\n", q.name(), q.phone));
    for (col, entity, len) in [
        (1, "PERSON", q.name().len()),
        (2, "PHONE_NUMBER", q.phone.len()),
    ] {
        truth.push(Truth {
            entity: EntityType::new(entity).unwrap(),
            location: Location::Cell {
                sheet: Some("part 2 kunden.csv".into()),
                row: 2,
                column: col,
                start: 0,
                end: len as u64,
            },
            value: None,
        });
    }
    let csv_b64 = base64::engine::general_purpose::STANDARD.encode(csv);
    let mail = format!(
        "From: {} <{}>\r\nTo: {} <{}>\r\nSubject: =?utf-8?B?{subject_b64}?=\r\nDate: Mon, 02 Nov 2026 09:12:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{qp}\r\n--b1\r\nContent-Type: text/csv; name=\"kunden.csv\"\r\nContent-Disposition: attachment; filename=\"kunden.csv\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{csv_b64}\r\n--b1--\r\n",
        from.name(),
        from.email,
        to.name(),
        to.email
    );
    (mail.into_bytes(), truth)
}

/// Writes the corpus of `seed` under `dir`.
pub fn write(dir: &Path, seed: u64) -> anyhow::Result<usize> {
    let docs = corpus(seed);
    for d in &docs {
        let path = dir.join(&d.path);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, &d.content)?;
        let truth = TruthFile {
            version: 1,
            seed,
            findings: d.truth.clone(),
        };
        std::fs::write(
            truth_path(&path),
            serde_json::to_string_pretty(&truth)? + "\n",
        )?;
    }
    Ok(docs.len())
}

/// Writes the long screen recording of `seed` under `dir`
/// (`de/gif/long-recording-1.gif`): not part of the corpus, too slow for
/// every check, but what reading only what changed is measured on (#12).
pub fn write_recording(dir: &Path, seed: u64) -> anyhow::Result<()> {
    let mut r = Rng::new(seed ^ 0x0C12_FACE_1000_0000);
    let (content, findings) = visual::long_recording_gif(&mut r);
    let path = dir.join("de/gif/long-recording-1.gif");
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, content)?;
    let truth = TruthFile {
        version: 1,
        seed,
        findings,
    };
    std::fs::write(
        truth_path(&path),
        serde_json::to_string_pretty(&truth)? + "\n",
    )?;
    Ok(())
}

/// `letter-1.txt` -> `letter-1.txt.truth.json`.
pub fn truth_path(doc: &Path) -> std::path::PathBuf {
    let mut name = doc.file_name().unwrap().to_os_string();
    name.push(".truth.json");
    doc.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_truth_points_at_what_it_names() {
        for d in corpus(7) {
            let Ok(content) = String::from_utf8(d.content.clone()) else {
                continue;
            };
            for t in &d.truth {
                if let Location::Span {
                    part: None,
                    start,
                    end,
                    ..
                } = t.location
                {
                    let v = &content[start as usize..end as usize];
                    assert!(
                        !v.is_empty() && !v.contains('\n') || t.entity.as_str() == "ADDRESS",
                        "{} {v:?}",
                        d.path
                    );
                }
            }
            assert!(!d.truth.is_empty(), "{}", d.path);
        }
    }

    #[test]
    fn a_pictures_truth_is_ink_inside_it() {
        for d in corpus(7) {
            let Some(format) = [("png", 0), ("jpg", 1), ("gif", 2)]
                .iter()
                .find(|(e, _)| d.path.ends_with(e))
            else {
                continue;
            };
            let img = image::load_from_memory(&d.content).unwrap().to_rgb8();
            for t in &d.truth {
                let Location::Region {
                    x,
                    y,
                    width,
                    height,
                    ..
                } = t.location
                else {
                    panic!("{}: {t:?}", d.path);
                };
                assert!(
                    x + width <= img.width() && y + height <= img.height(),
                    "{}",
                    d.path
                );
                if t.entity.as_str() == "METADATA" || format.1 == 2 {
                    continue;
                }
                // Dark pixels in the box: the value was drawn there (in a
                // pen's blue too, whose blue channel is light).
                let ink = (y..y + height)
                    .flat_map(|yy| (x..x + width).map(move |xx| (xx, yy)))
                    .filter(|&(xx, yy)| {
                        img.get_pixel(xx, yy)
                            .0
                            .iter()
                            .map(|c| u32::from(*c))
                            .sum::<u32>()
                            < 360
                    })
                    .count();
                assert!(ink > 0, "{} {t:?}", d.path);
            }
        }
    }

    #[test]
    fn a_seed_gives_the_same_corpus() {
        let a: Vec<Vec<u8>> = corpus(3).into_iter().map(|d| d.content).collect();
        let b: Vec<Vec<u8>> = corpus(3).into_iter().map(|d| d.content).collect();
        assert_eq!(a, b);
        assert_ne!(
            a,
            corpus(4).into_iter().map(|d| d.content).collect::<Vec<_>>()
        );
    }

    #[test]
    fn generated_identifiers_pass_their_checks() {
        let mut r = Rng::new(1);
        for _ in 0..50 {
            let p = Person::de(&mut r);
            assert!(validate::iban(&p.iban), "{}", p.iban);
            assert!(validate::tax_id_de(&p.tax_id), "{}", p.tax_id);
            assert!(validate::kfz_de(&p.plate), "{}", p.plate);
            assert!(validate::ssn_us(&p.ssn_us), "{}", p.ssn_us);
        }
    }
}
