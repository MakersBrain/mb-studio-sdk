// SPDX-License-Identifier: AGPL-3.0-or-later
//! Templates on v6 documents (story E3-03): the Rust side of what mb-studio's
//! TypeScript does for the v4 model, which E3 deletes. Each function names
//! the one it ports:
//!
//! - [`resolve_record`]: `resolveRecord` (`core/template/derived.ts`), the
//!   record with its derived columns computed in order, and
//!   [`resolve_record_lenient`] its lenient mode (story E3-04);
//! - [`materialize`]: `materializeRecord` (`core/template/materialize.ts`),
//!   with `mergeText` and the `mergeRuns` and `normalizeRuns` of
//!   `core/text/text-runs.ts`, and the copy count of `reviewQuantities`
//!   (`output/print/quantities.ts`), which [`quantity`] ports;
//! - [`fields`]: `documentFields` and `documentInputs`, and
//!   [`placeholder_fields`]: `placeholderFields`
//!   (`core/template/placeholders.ts`).
//!
//! Where the v4 model has an element's `text` and `value`, v6 has the story a
//! text frame shows and a barcode's or QR code's `data`; elements are read
//! page by page in array order, hidden ones and group children included, as
//! the TypeScript reads `document.elements` (the Sheets template contract,
//! C3). `fixtures/template/v6-documents.json` holds the cases that show the
//! two sides agree.
//!
//! These functions take a document that [`validate`](crate::model::validate)
//! accepted. On another one they still return a document or an error and
//! never panic: a frame whose story is missing is skipped, and a story whose
//! runs do not join to its text is evaluated without its runs, as
//! `mergeText` ignores such runs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use super::{Context, TemplateError, evaluate_with_context, expressions};
use crate::model::expression::js_trim;
use crate::model::{Element, Story, StudioDocument};

/// The bytes one materialization may write in all, derived values, story
/// texts, paragraph settings (at the length of their JSON) and data
/// together: 128 MiB, the `max_output_bytes` of the v5 materialization
/// (`v5::limits::ProcessingLimits`). Each expression is bounded by the
/// evaluator; this bounds a document of many.
pub(super) const MAX_OUTPUT_BYTES: usize = 128 * 1024 * 1024;

/// The locale and date a document is filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options<'a> {
    /// The locale of `number:` and `decimals:`.
    pub locale: &'a str,
    /// The value of `{{@date}}`, `YYYY-MM-DD`.
    pub current_date: &'a str,
}

impl Default for Options<'static> {
    /// `en` and `1970-01-01`, the TypeScript evaluator's defaults.
    fn default() -> Self {
        Self {
            locale: "en",
            current_date: "1970-01-01",
        }
    }
}

/// Where a document does not evaluate, and why.
#[derive(Debug, PartialEq)]
pub enum MaterializeError {
    /// The derived column at `index` of `data.derived`.
    Derived {
        /// The column's index in `data.derived`.
        index: usize,
        /// Why it does not evaluate.
        source: TemplateError,
    },
    /// The element at `element` of page `page`: a text frame's story, or a
    /// barcode's or QR code's `data`.
    Element {
        /// The page's index in `pages`.
        page: usize,
        /// The element's index in the page's `elements`.
        element: usize,
        /// Why it does not evaluate.
        source: TemplateError,
    },
}

impl MaterializeError {
    /// Why the column or element does not evaluate.
    pub fn template_error(&self) -> &TemplateError {
        match self {
            Self::Derived { source, .. } | Self::Element { source, .. } => source,
        }
    }

    /// The engine's `template.*` code for the error, which is
    /// [`TemplateError::code`].
    pub fn code(&self) -> &'static str {
        self.template_error().code()
    }
}

impl fmt::Display for MaterializeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Derived { index, source } => {
                write!(formatter, "derived column {index}: {source}")
            }
            Self::Element {
                page,
                element,
                source,
            } => write!(formatter, "element {element} of page {page}: {source}"),
        }
    }
}

impl std::error::Error for MaterializeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.template_error())
    }
}

/// The copies of one record, read from the document's `quantityField` as
/// `reviewQuantities` reads each record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    /// A whole number from 0 to 100; 0 skips the record.
    Copies(u8),
    /// Anything else: the batch asks for "a whole number from 0 to 100".
    Invalid,
}

/// A document filled with one record.
#[derive(Debug, Clone, PartialEq)]
pub struct Materialized {
    /// The copy: every expression of its stories' texts and runs and of its
    /// barcodes' and QR codes' `data` replaced by its value, and no `data`,
    /// as `materializeRecord` deletes the template. Everything else is the
    /// document's.
    pub document: StudioDocument,
    /// The record with its derived columns, as [`resolve_record`] gives it.
    pub record: BTreeMap<String, String>,
    /// The record's copies when the document has a `quantityField`.
    pub quantity: Option<Quantity>,
}

/// A derived column the document needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedColumn {
    /// Its name.
    pub name: String,
    /// Its expression.
    pub expression: String,
}

/// The fields a document's expressions read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    /// Every field the stories' texts and the barcodes' and QR codes' `data`
    /// name, in first-seen order, derived columns included and the `@`
    /// built-ins left out: `documentFields`.
    pub placeholders: Vec<String>,
    /// The record fields the document needs, directly or through the derived
    /// columns it needs: `documentInputs(document).fields`, in its order.
    pub inputs: Vec<String>,
    /// The derived columns the document needs, in `data.derived` order:
    /// `documentInputs(document).derived`.
    pub derived: Vec<DerivedColumn>,
}

/// The bytes written so far, within [`MAX_OUTPUT_BYTES`].
struct Budget(usize);

impl Budget {
    fn spend(&mut self, bytes: usize) -> Result<(), TemplateError> {
        self.0 = self
            .0
            .checked_add(bytes)
            .filter(|total| *total <= MAX_OUTPUT_BYTES)
            .ok_or(TemplateError::Limit)?;
        Ok(())
    }
}

fn context<'a>(record: &'a BTreeMap<String, String>, options: Options<'a>) -> Context<'a> {
    Context {
        fields: record,
        locale: options.locale,
        current_date: options.current_date,
    }
}

/// `record` with the document's derived columns (`data.derived`) computed in
/// order, so that a column may read an earlier one, and written over any
/// field of the same name: `resolveRecord`.
///
/// # Errors
///
/// [`MaterializeError::Derived`] for the first column that does not
/// evaluate.
pub fn resolve_record(
    document: &StudioDocument,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
) -> Result<BTreeMap<String, String>, MaterializeError> {
    resolve(document, record, options, &mut Budget(0))
}

/// `record` with the document's derived columns computed as
/// [`resolve_record`] computes them, but a column that does not evaluate
/// takes the text of its error after a warning sign, `\u{26a0} ` (for example
/// `\u{26a0} unknown field: price`), and the columns after it are still
/// computed: `resolveRecord` in its lenient mode, which the editor's canvas
/// and data panels read so that a broken formula never stops them
/// (`currentResolvedRecord`, story E3-04). The text quotes the field,
/// transform or value at fault, as the TypeScript's does; it is a value of
/// the record, not an error.
///
/// A column whose value would take the record over the 128 MiB that
/// [`materialize`] writes at most takes the text of
/// [`TemplateError::Limit`] instead.
pub fn resolve_record_lenient(
    document: &StudioDocument,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
) -> BTreeMap<String, String> {
    let mut resolved = record.clone();
    let Some(data) = &document.data else {
        return resolved;
    };
    let mut budget = Budget(0);
    for column in &data.derived {
        let value = evaluate_with_context(column.expression.as_str(), context(&resolved, options))
            .and_then(|value| budget.spend(value.len()).map(|()| value))
            .unwrap_or_else(|error| format!("\u{26a0} {error}"));
        resolved.insert(column.name.as_str().to_owned(), value);
    }
    resolved
}

fn resolve(
    document: &StudioDocument,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
    budget: &mut Budget,
) -> Result<BTreeMap<String, String>, MaterializeError> {
    let columns = document.data.iter().flat_map(|data| &data.derived);
    resolve_columns(
        columns.map(|column| (column.name.as_str(), column.expression.as_str())),
        record,
        options,
        budget,
    )
}

/// `record` with `columns`, each a name and an expression, computed in
/// order and written over any field of the same name, as [`resolve`]
/// computes a document's.
fn resolve_columns<'c>(
    columns: impl Iterator<Item = (&'c str, &'c str)>,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
    budget: &mut Budget,
) -> Result<BTreeMap<String, String>, MaterializeError> {
    let mut resolved = record.clone();
    for (index, (name, expression)) in columns.enumerate() {
        let at = |source| MaterializeError::Derived { index, source };
        let value = evaluate_with_context(expression, context(&resolved, options)).map_err(at)?;
        budget.spend(value.len()).map_err(at)?;
        resolved.insert(name.to_owned(), value);
    }
    Ok(resolved)
}

/// `record` with the derived columns `derived` computed in order, as
/// [`resolve_record`] computes a document's `data.derived`: for a caller
/// that holds the columns without their document, such as the engine's
/// `measureText`, which lays out one text frame's story (story E4-14).
///
/// # Errors
///
/// [`MaterializeError::Derived`], with the column's index in `derived`, for
/// the first column that does not evaluate.
pub fn resolve_derived(
    derived: &[DerivedColumn],
    record: &BTreeMap<String, String>,
    options: Options<'_>,
) -> Result<BTreeMap<String, String>, MaterializeError> {
    resolve_columns(
        derived
            .iter()
            .map(|column| (column.name.as_str(), column.expression.as_str())),
        record,
        options,
        &mut Budget(0),
    )
}

/// `story` filled with `record`, as [`materialize`] fills the story of a
/// text frame: every expression of its text replaced by its value, its runs
/// merged and normalised, its paragraph settings following their
/// paragraphs. `record` is the one [`resolve_derived`] or [`resolve_record`]
/// gives, its derived columns computed. The engine's `measureText` lays out
/// one story filled so (story E4-14).
///
/// # Errors
///
/// The story's [`TemplateError`], as [`materialize`] gives it in
/// [`MaterializeError::Element`].
pub fn fill_story(
    story: &Story,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
) -> Result<Story, TemplateError> {
    fill(story, record, options, &mut Budget(0))
}

/// A copy of `document` filled with `record`, after its derived columns are
/// computed, and the record's copies: `materializeRecord`.
///
/// Elements are filled page by page in array order. A text frame's story
/// becomes its text with every expression replaced. When the story has
/// runs, each keeps the text of its own that is outside expressions, and an
/// expression's value takes the style of the run that holds its opening
/// `{{`; runs left empty are dropped, neighbours of one style merged, a
/// style equal to the story's default dropped, and the runs dropped when
/// none sets anything (`mergeRuns`, `normalizeRuns`). Paragraph settings,
/// which the TypeScript's v4 model does not have, follow their paragraphs:
/// the lines a value's line feeds add take the settings of the paragraph
/// that holds the expression, the paragraphs after them keep their own, the
/// settings of a paragraph that an expression's own line feeds join to the
/// one before are dropped, and paragraphs at the end that set nothing get no
/// entry, so the copy keeps rule 4. A barcode's or QR code's `data` becomes
/// its value.
///
/// # Errors
///
/// [`MaterializeError::Derived`] for the first derived column that does not
/// evaluate, then [`MaterializeError::Element`] for the first element. A
/// value the v6 types cannot hold, a barcode's or QR code's `data` over 4,096
/// characters or a story over 1,000,000, fails with
/// [`TemplateError::Limit`], and so does a copy that would write more than
/// 128 MiB.
pub fn materialize(
    document: &StudioDocument,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
) -> Result<Materialized, MaterializeError> {
    let mut budget = Budget(0);
    let record = resolve(document, record, options, &mut budget)?;
    let quantity = document
        .data
        .as_ref()
        .and_then(|data| data.quantity_field.as_deref())
        .map(|field| quantity(&record, field));
    let stories: HashMap<&str, usize> = document
        .stories
        .iter()
        .enumerate()
        .map(|(index, story)| (story.id.as_str(), index))
        .collect();
    let mut copy = document.clone();
    copy.data = None;
    for (page, elements) in copy
        .pages
        .iter_mut()
        .map(|page| &mut page.elements)
        .enumerate()
    {
        for (element, item) in elements.iter_mut().enumerate() {
            let at = |source| MaterializeError::Element {
                page,
                element,
                source,
            };
            match item {
                Element::Text { story, .. } => {
                    // Filled from the document's story, so that a story shown
                    // twice, which `validate` refuses, is still filled once.
                    let Some(&index) = stories.get(story.as_str()) else {
                        continue;
                    };
                    copy.stories[index] =
                        fill(&document.stories[index], &record, options, &mut budget)
                            .map_err(at)?;
                }
                Element::Barcode { data, .. } | Element::QrCode { data, .. } => {
                    let value = evaluate_with_context(data.as_str(), context(&record, options))
                        .map_err(at)?;
                    budget.spend(value.len()).map_err(at)?;
                    *data = value.try_into().map_err(|_| at(TemplateError::Limit))?;
                }
                _ => {}
            }
        }
    }
    Ok(Materialized {
        document: copy,
        record,
        quantity,
    })
}

/// `source` filled with `record`: `mergeText`, then [`fill_paragraphs`].
fn fill(
    source: &Story,
    record: &BTreeMap<String, String>,
    options: Options<'_>,
    budget: &mut Budget,
) -> Result<Story, TemplateError> {
    let mut story = source.clone();
    let text = source.text.as_str();
    let found = expressions(text, context(record, options))?;
    let filled = if runs_join(source) {
        merge_runs(&mut story, source, &found)?;
        story.runs.iter().map(|run| run.text.as_str()).collect()
    } else {
        // `evaluate_with_context`, from the expressions already found.
        story.runs.clear();
        let mut filled = String::new();
        let mut copied = 0;
        for (range, value) in &found {
            filled.push_str(&text[copied..range.start]);
            filled.push_str(value);
            copied = range.end;
        }
        filled.push_str(&text[copied..]);
        filled
    };
    budget.spend(filled.len())?;
    story.text = filled.try_into().map_err(|_| TemplateError::Limit)?;
    normalize_runs(&mut story);
    fill_paragraphs(&mut story, source, &found, budget)?;
    Ok(story)
}

/// Sets `story.paragraphs` to the settings of the filled text's paragraphs,
/// which follow the paragraphs of `source.text` they come from: a paragraph
/// keeps its settings, the lines that the line feeds of an expression's
/// value add take the settings of the paragraph that holds the expression's
/// `{{`, and the settings of a paragraph that an expression's own line feeds
/// join to the one before are dropped. A paragraph without settings gets
/// `{}` when a later one sets something, and the paragraphs at the end that
/// set nothing get no entry, so the copy has no more settings than
/// paragraphs (rule 4). Each entry spends the length of its JSON and a comma
/// from `budget`, so a value of many line feeds cannot write settings past
/// [`MAX_OUTPUT_BYTES`].
fn fill_paragraphs(
    story: &mut Story,
    source: &Story,
    found: &[(std::ops::Range<usize>, String)],
    budget: &mut Budget,
) -> Result<(), TemplateError> {
    story.paragraphs.clear();
    if source.paragraphs.is_empty() {
        return Ok(());
    }
    let text = source.text.as_str();
    let costs: Vec<usize> = source
        .paragraphs
        .iter()
        .map(|settings| serde_json::to_vec(settings).map_or(2, |json| json.len()) + 1)
        .collect();
    let mut paragraphs = Vec::new();
    // The settings of the paragraph of `source.text` at `index`, or none.
    let mut push = |index: usize| -> Result<(), TemplateError> {
        // `{},` for a paragraph without settings.
        budget.spend(costs.get(index).copied().unwrap_or(3))?;
        paragraphs.push(source.paragraphs.get(index).copied());
        Ok(())
    };
    // The paragraph of `source.text` at the position read.
    let mut current = 0;
    push(current)?;
    let mut literal = 0;
    for (range, value) in found {
        for _ in text[literal..range.start].matches('\n') {
            current += 1;
            push(current)?;
        }
        for _ in value.matches('\n') {
            push(current)?;
        }
        current += text[range.clone()].matches('\n').count();
        literal = range.end;
    }
    for _ in text[literal..].matches('\n') {
        current += 1;
        push(current)?;
    }
    while paragraphs.last().is_some_and(sets_nothing) {
        paragraphs.pop();
    }
    story.paragraphs = paragraphs
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect();
    Ok(())
}

/// Whether paragraph settings are absent or set nothing, as `{}`.
fn sets_nothing<T: Default + PartialEq>(settings: &Option<T>) -> bool {
    settings
        .as_ref()
        .is_none_or(|settings| *settings == T::default())
}

/// Whether the story has runs and they join to its text, which `elementRuns`
/// requires before it reads runs.
fn runs_join(story: &Story) -> bool {
    if story.runs.is_empty() {
        return false;
    }
    let mut rest = story.text.as_str();
    for run in &story.runs {
        match rest.strip_prefix(run.text.as_str()) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    rest.is_empty()
}

/// Sets `story.runs` to `source`'s runs filled with the values `found` in
/// `source.text`: `mergeRuns`. Text outside expressions keeps its run, an
/// expression's value goes to the run that holds its opening `{{`, and runs
/// left empty are dropped. Both lists are in text order, so each run reads
/// only the expressions that overlap it, in time linear in their number.
fn merge_runs(
    story: &mut Story,
    source: &Story,
    found: &[(std::ops::Range<usize>, String)],
) -> Result<(), TemplateError> {
    let text = source.text.as_str();
    story.runs.clear();
    let mut first = 0;
    let mut start = 0;
    for run in &source.runs {
        let end = start + run.text.len();
        // An expression that ends before the run gives it nothing.
        while found
            .get(first)
            .is_some_and(|(range, _)| range.end <= start)
        {
            first += 1;
        }
        let mut value = String::new();
        let mut literal = start;
        for (range, result) in found[first..]
            .iter()
            .take_while(|(range, _)| range.start < end)
        {
            // The literal text before this expression, clipped to the run.
            let from = literal.max(start);
            if from < range.start {
                value.push_str(&text[from..range.start]);
            }
            if range.start >= start {
                value.push_str(result);
            }
            literal = range.end;
        }
        let from = literal.max(start);
        if from < end {
            value.push_str(&text[from..end]);
        }
        if !value.is_empty() {
            let mut piece = run.clone();
            piece.text = value.try_into().map_err(|_| TemplateError::Limit)?;
            story.runs.push(piece);
        }
        start = end;
    }
    Ok(())
}

/// Puts `story.runs` in the canonical form of `normalizeRuns`: each run sets
/// only what differs from the story's defaults, neighbours of one style are
/// merged, and there are no runs when none sets anything. A run's settings
/// are the schema's `charStyle`; the unit test
/// `run_settings_are_the_schema_char_style` fails when the schema adds one.
fn normalize_runs(story: &mut Story) {
    let defaults = &story.defaults;
    let spacing = defaults
        .letter_spacing
        .as_ref()
        .map_or(0, |spacing| spacing.0);
    for run in &mut story.runs {
        if run.font.as_ref() == Some(&defaults.font) {
            run.font = None;
        }
        if run.size.as_ref() == Some(&defaults.size) {
            run.size = None;
        }
        if run.color.is_some() && run.color == defaults.color {
            run.color = None;
        }
        if run.italic == Some(defaults.italic.unwrap_or(false)) {
            run.italic = None;
        }
        if run.underline == Some(defaults.underline.unwrap_or(false)) {
            run.underline = None;
        }
        if run.letter_spacing.as_ref().map(|spacing| spacing.0) == Some(spacing) {
            run.letter_spacing = None;
        }
    }
    // `dedup_by` hands each run with the one kept before it.
    story.runs.dedup_by(|run, last| {
        let same = last.font == run.font
            && last.size == run.size
            && last.color == run.color
            && last.italic == run.italic
            && last.underline == run.underline
            && last.letter_spacing == run.letter_spacing;
        if same {
            let joined = [last.text.as_str(), run.text.as_str()].concat();
            // Two texts of at least one character: never empty.
            if let Ok(text) = joined.try_into() {
                last.text = text;
            }
        }
        same
    });
    let styled = story.runs.iter().any(|run| {
        run.font.is_some()
            || run.size.is_some()
            || run.color.is_some()
            || run.italic.is_some()
            || run.underline.is_some()
            || run.letter_spacing.is_some()
    });
    if !styled {
        story.runs.clear();
    }
}

/// The record's copies, read from `field` as `reviewQuantities` reads each
/// record: absent or blank is 0, and a whole number from 0 to 100, written in
/// ASCII digits with leading zeros allowed and at most a `.` or `,` followed
/// by zeros, is that number. Anything else is [`Quantity::Invalid`].
/// [`materialize`] reads the record with its derived columns, so the field
/// may be a derived column, which `quantityField` may name (rule 8).
pub fn quantity(record: &BTreeMap<String, String>, field: &str) -> Quantity {
    let text = record.get(field).map_or("", |value| js_trim(value));
    if text.is_empty() {
        return Quantity::Copies(0);
    }
    let (whole, zeros) = match text.find(['.', ',']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || zeros.is_some_and(|zeros| zeros.is_empty() || zeros.bytes().any(|byte| byte != b'0'))
    {
        return Quantity::Invalid;
    }
    let digits = whole.trim_start_matches('0');
    if digits.len() > 3 {
        return Quantity::Invalid;
    }
    match digits.parse::<u8>() {
        Ok(count) if count <= 100 => Quantity::Copies(count),
        Err(_) if digits.is_empty() => Quantity::Copies(0),
        _ => Quantity::Invalid,
    }
}

/// The fields `sources` name in their `{{...}}` expressions, in first-seen
/// order without repeats: `placeholderFields`, which reads them with the
/// regular expression `/\{\{([^}]*)\}\}/g`. An expression is `{{`, then text
/// without `}`, then `}}`; its field is what comes before the first `|`,
/// trimmed as JavaScript trims, and is left out when empty or when it starts
/// with `@`, a built-in such as `@date`. Where that reading and the
/// evaluator's differ, as for `{{a}b}}`, which the evaluator reads as the
/// field `a}b`, this follows `placeholderFields`.
pub fn placeholder_fields<'a>(sources: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut fields = Vec::new();
    let mut seen = HashSet::new();
    for source in sources {
        let bytes = source.as_bytes();
        // The first `}` at or after a position, found once for all the
        // expressions that start before it, so the scan stays linear.
        let mut next_close: Option<Option<usize>> = None;
        let mut at = 0;
        while let Some(found) = source[at..].find("{{") {
            let start = at + found;
            let inner = start + 2;
            let close = match next_close {
                Some(Some(close)) if close >= inner => Some(close),
                Some(None) => None,
                _ => {
                    let close = source[inner..].find('}').map(|offset| inner + offset);
                    next_close = Some(close);
                    close
                }
            };
            match close {
                Some(close) if bytes.get(close + 1) == Some(&b'}') => {
                    let name = source[inner..close].split('|').next().unwrap_or_default();
                    let name = js_trim(name);
                    if !name.is_empty() && !name.starts_with('@') && seen.insert(name) {
                        fields.push(name.to_owned());
                    }
                    at = close + 2;
                }
                // No match here: the regular expression tries the next position.
                _ => at = start + 1,
            }
        }
    }
    fields
}

/// The fields `document`'s expressions read: `documentFields` and
/// `documentInputs`. The inputs start as the placeholders; the derived
/// columns are then read from last to first, and one that is an input is
/// replaced by the fields its expression names, which go to the end of the
/// inputs when they are not inputs already, as a JavaScript `Set` keeps them.
pub fn fields(document: &StudioDocument) -> Fields {
    let stories: HashMap<&str, &Story> = document
        .stories
        .iter()
        .map(|story| (story.id.as_str(), story))
        .collect();
    let sources = document
        .pages
        .iter()
        .flat_map(|page| &page.elements)
        .filter_map(|element| match element {
            Element::Text { story, .. } => {
                stories.get(story.as_str()).map(|story| story.text.as_str())
            }
            Element::Barcode { data, .. } | Element::QrCode { data, .. } => Some(data.as_str()),
            _ => None,
        });
    let placeholders = placeholder_fields(sources);
    let mut inputs = OrderedSet::default();
    for name in &placeholders {
        inputs.insert(name);
    }
    let mut derived = Vec::new();
    if let Some(data) = &document.data {
        for column in data.derived.iter().rev() {
            if !inputs.remove(column.name.as_str()) {
                continue;
            }
            for input in placeholder_fields([column.expression.as_str()]) {
                inputs.insert(&input);
            }
            derived.push(DerivedColumn {
                name: column.name.as_str().to_owned(),
                expression: column.expression.as_str().to_owned(),
            });
        }
    }
    derived.reverse();
    Fields {
        placeholders,
        inputs: inputs.into_vec(),
        derived,
    }
}

/// Names in insertion order, as a JavaScript `Set` keeps them: a name added
/// again stays where it is, and one removed and added again goes to the end.
#[derive(Default)]
struct OrderedSet {
    names: Vec<Option<String>>,
    index: HashMap<String, usize>,
}

impl OrderedSet {
    fn insert(&mut self, name: &str) {
        if !self.index.contains_key(name) {
            self.index.insert(name.to_owned(), self.names.len());
            self.names.push(Some(name.to_owned()));
        }
    }

    fn remove(&mut self, name: &str) -> bool {
        self.index
            .remove(name)
            .map(|at| self.names[at] = None)
            .is_some()
    }

    fn into_vec(self) -> Vec<String> {
        self.names.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Container, DocumentLimits, validate};
    use serde_json::{Value, json};

    fn document(value: Value) -> StudioDocument {
        validate(
            serde_json::to_vec(&value).unwrap(),
            Container::Flat,
            &DocumentLimits::default(),
        )
        .unwrap_or_else(|errors| panic!("{errors:?}"))
    }

    /// A one-page document with these elements, stories and data.
    fn with(elements: Value, stories: Value, data: Option<Value>) -> Value {
        let mut value = json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "unit",
            "title": "Unit",
            "createdAt": "2026-12-27T12:00:00Z",
            "modifiedAt": "2026-12-27T12:00:00Z",
            "pages": [{ "id": "p", "size": { "width": 50000, "height": 30000 }, "elements": elements }],
            "stories": stories,
            "fonts": [{ "id": "f", "family": "Built-in 8x8", "weight": 400, "style": "normal",
                        "source": { "builtin": "bitmap-8x8" } }],
            "outputs": [{ "id": "o", "name": "Thermal", "kind": "thermal", "colour": { "space": "mono" }, "dpi": 203 }],
        });
        if let Some(data) = data {
            value["data"] = data;
        }
        value
    }

    fn frame(id: &str) -> Value {
        json!({ "id": id, "type": "text", "story": id, "overflow": "word-wrap",
                "transform": { "x": 0, "y": 0, "width": 10000, "height": 5000 } })
    }

    fn story(id: &str, text: &str) -> Value {
        json!({ "id": id, "defaults": { "font": "f", "size": 4000 }, "text": text })
    }

    fn record(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// A story filled with `fill_story` after `resolve_derived` is the one
    /// `materialize` fills in its document, and a column that does not
    /// evaluate gives its index.
    #[test]
    fn a_story_fills_without_its_document() {
        let mut source = story("s", "{{name}}: {{total}}\n{{@date}}");
        source["runs"] =
            json!([{ "text": "{{name}}: " }, { "text": "{{total}}\n{{@date}}", "size": 3000 }]);
        let data = json!({
            "fields": [{ "key": "name" }, { "key": "price" }],
            "derived": [
                { "name": "net", "expression": "{{price | number:2}}" },
                { "name": "total", "expression": "{{net}} EUR" },
            ],
            "records": [{ "name": "Mug", "price": "12.5" }],
        });
        let document = document(with(json!([frame("s")]), json!([source]), Some(data)));
        let fields = record(&[("name", "Mug"), ("price", "12.5")]);
        let options = Options {
            locale: "fr",
            current_date: "2026-12-29",
        };
        let filled = materialize(&document, &fields, options).unwrap().document;
        let columns: Vec<DerivedColumn> = document
            .data
            .as_ref()
            .unwrap()
            .derived
            .iter()
            .map(|column| DerivedColumn {
                name: column.name.as_str().to_owned(),
                expression: column.expression.as_str().to_owned(),
            })
            .collect();
        let resolved = resolve_derived(&columns, &fields, options).unwrap();
        assert_eq!(
            resolved,
            resolve_record(&document, &fields, options).unwrap()
        );
        let story = fill_story(&document.stories[0], &resolved, options).unwrap();
        assert_eq!(story, filled.stories[0]);
        let broken = [DerivedColumn {
            name: "x".to_owned(),
            expression: "{{missing}}".to_owned(),
        }];
        assert!(matches!(
            resolve_derived(&broken, &fields, options),
            Err(MaterializeError::Derived { index: 0, .. })
        ));
    }

    #[test]
    fn run_settings_are_the_schema_char_style() {
        // `normalize_runs` compares and clears these six settings; a seventh
        // in the schema needs a line there.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/studio-v6.schema.json");
        let schema: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut names: Vec<&str> = schema["$defs"]["charStyle"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "color",
                "font",
                "italic",
                "letterSpacing",
                "size",
                "underline"
            ]
        );
    }

    /// `mergeRuns` as the TypeScript writes it: every expression for every
    /// run, then the end of the text.
    fn merge_reference(
        text: &str,
        runs: &[&str],
        found: &[(std::ops::Range<usize>, String)],
    ) -> Vec<(usize, String)> {
        let mut merged = Vec::new();
        let mut start = 0;
        let end_of_text = (text.len()..text.len(), String::new());
        for (index, run) in runs.iter().enumerate() {
            let end = start + run.len();
            let mut value = String::new();
            let mut literal = start;
            for (range, result) in found.iter().chain([&end_of_text]) {
                let (from, to) = (literal.max(start), range.start.min(end));
                if from < to {
                    value.push_str(&text[from..to]);
                }
                if (start..end).contains(&range.start) {
                    value.push_str(result);
                }
                literal = range.end;
            }
            if !value.is_empty() {
                merged.push((index, value));
            }
            start = end;
        }
        merged
    }

    #[test]
    fn merge_runs_reads_only_the_overlapping_expressions_with_the_typescript_result() {
        // Every way to cut the text into runs, with each value empty or not:
        // the linear merge gives what the TypeScript's loop over every
        // expression gives. Runs are told apart by their size.
        let text = "{{x}}a{{y}}{{x}}b";
        let cuts = text.len() - 1;
        let pool: Story = serde_json::from_value(json!({
            "id": "s", "defaults": { "font": "f", "size": 4000 }, "text": "x".repeat(text.len()),
            "runs": (0..text.len()).map(|index| json!({ "text": "x", "size": 1000 + index })).collect::<Vec<_>>(),
        }))
        .unwrap();
        for values in [("", ""), ("V", ""), ("", "WW"), ("V", "WW")] {
            let fields = record(&[("x", values.0), ("y", values.1)]);
            let context = Context {
                fields: &fields,
                locale: "en",
                current_date: "1970-01-01",
            };
            let found = expressions(text, context).unwrap();
            for mask in 0u32..(1 << cuts) {
                let mut pieces = Vec::new();
                let mut from = 0;
                for at in 1..text.len() {
                    if mask & (1 << (at - 1)) != 0 {
                        pieces.push(&text[from..at]);
                        from = at;
                    }
                }
                pieces.push(&text[from..]);
                let mut source = pool.clone();
                source.text = text.try_into().unwrap();
                source.runs.truncate(pieces.len());
                for (run, piece) in source.runs.iter_mut().zip(&pieces) {
                    run.text = (*piece).try_into().unwrap();
                }
                let mut story = source.clone();
                merge_runs(&mut story, &source, &found).unwrap();
                let merged: Vec<(usize, String)> = story
                    .runs
                    .iter()
                    .map(|run| {
                        let size = run.size.as_ref().unwrap().0.get();
                        (
                            usize::try_from(size).unwrap() - 1000,
                            run.text.as_str().to_owned(),
                        )
                    })
                    .collect();
                assert_eq!(
                    merged,
                    merge_reference(text, &pieces, &found),
                    "{pieces:?} {values:?}"
                );
            }
        }
    }

    /// The text and paragraph settings of the copy, as JSON.
    fn filled_paragraphs(
        text: &str,
        paragraphs: Value,
        fields: &[(&str, &str)],
    ) -> (String, Value) {
        let mut stories = json!([story("s", text)]);
        stories[0]["paragraphs"] = paragraphs;
        let source = document(with(json!([frame("s")]), stories, None));
        let copy = materialize(&source, &record(fields), Options::default())
            .unwrap()
            .document;
        let story = &copy.stories[0];
        (
            story.text.as_str().to_owned(),
            serde_json::to_value(&story.paragraphs).unwrap(),
        )
    }

    #[test]
    fn paragraph_settings_follow_their_paragraphs() {
        let three = json!([{ "align": "left" }, { "align": "right" }, { "align": "center" }]);
        // A value's lines take the settings of the paragraph that holds it,
        // and the paragraphs after it keep their own.
        assert_eq!(
            filled_paragraphs("{{a}}\nb\nc", three.clone(), &[("a", "1\n2")]),
            (
                "1\n2\nb\nc".to_owned(),
                json!([{ "align": "left" }, { "align": "left" }, { "align": "right" }, { "align": "center" }])
            )
        );
        assert_eq!(
            filled_paragraphs("a\nx{{a}}y\nc", three.clone(), &[("a", "1\n\n2")]),
            (
                "a\nx1\n\n2y\nc".to_owned(),
                json!([
                    { "align": "left" }, { "align": "right" }, { "align": "right" },
                    { "align": "right" }, { "align": "center" }
                ])
            )
        );
        // An expression's own line feed joins its paragraph to the one
        // before, whose settings are dropped.
        assert_eq!(
            filled_paragraphs("x{{ a\n}}y\nz", three.clone(), &[("a", "1")]),
            (
                "x1y\nz".to_owned(),
                json!([{ "align": "left" }, { "align": "center" }])
            )
        );
        // Paragraphs without settings get `{}` before one that sets
        // something, and no entry at the end, nor do trailing `{}`.
        let first = json!([{ "align": "right" }]);
        assert_eq!(
            filled_paragraphs("a\n{{a}}", first.clone(), &[("a", "1\n2")]),
            ("a\n1\n2".to_owned(), json!([{ "align": "right" }]))
        );
        assert_eq!(
            filled_paragraphs(
                "{{a}}\nb",
                json!([{}, { "align": "center" }]),
                &[("a", "1\n2")]
            ),
            ("1\n2\nb".to_owned(), json!([{}, {}, { "align": "center" }]))
        );
        assert_eq!(
            filled_paragraphs("{{a}}", json!([{}]), &[("a", "1\n2\n3")]),
            ("1\n2\n3".to_owned(), json!([]))
        );
        assert_eq!(
            filled_paragraphs(
                "{{a}}\nb",
                json!([{ "align": "left" }, {}]),
                &[("a", "1\n2")]
            ),
            (
                "1\n2\nb".to_owned(),
                json!([{ "align": "left" }, { "align": "left" }])
            )
        );
        // Without settings there are none to fill.
        assert_eq!(
            filled_paragraphs("{{a}}\nb", json!([]), &[("a", "1\n2")]),
            ("1\n2\nb".to_owned(), json!([]))
        );
    }

    #[test]
    fn paragraph_settings_spend_the_output_budget() {
        // 9 line feeds: 9 bytes of text and 10 paragraphs, each with the
        // settings of the one that holds the expression.
        let mut stories = json!([story("s", "{{a}}")]);
        stories[0]["paragraphs"] = json!([{ "align": "left", "lineHeight": 1200 }]);
        let source = document(with(json!([frame("s")]), stories, None));
        let fields = record(&[("a", &"\n".repeat(9))]);
        let entry = r#"{"align":"left","lineHeight":1200},"#.len();
        let spent = 9 + 10 * entry;
        let story = &source.stories[0];
        let mut budget = Budget(MAX_OUTPUT_BYTES - spent);
        let filled = fill(story, &fields, Options::default(), &mut budget).unwrap();
        assert_eq!(filled.paragraphs.len(), 10);
        assert_eq!(budget.0, MAX_OUTPUT_BYTES);
        let mut budget = Budget(MAX_OUTPUT_BYTES - spent + 1);
        assert_eq!(
            fill(story, &fields, Options::default(), &mut budget),
            Err(TemplateError::Limit)
        );
        // The text alone fits: the settings are what goes past the limit.
        let mut budget = Budget(MAX_OUTPUT_BYTES - 9);
        let mut bare = story.clone();
        bare.paragraphs.clear();
        assert!(fill(&bare, &fields, Options::default(), &mut budget).is_ok());
    }

    #[test]
    fn data_the_types_cannot_hold_is_too_large() {
        let elements = json!([frame("s"), {
            "id": "code", "type": "qr-code", "data": "{{a}}{{a}}", "errorCorrection": "M",
            "transform": { "x": 0, "y": 0, "width": 10000, "height": 10000 }
        }]);
        let source = document(with(elements, json!([story("s", "{{a}}")]), None));
        let long = "x".repeat(2049);
        assert_eq!(
            materialize(&source, &record(&[("a", &long)]), Options::default()),
            Err(MaterializeError::Element {
                page: 0,
                element: 1,
                source: TemplateError::Limit
            })
        );
        let fits = "x".repeat(2048);
        let copy = materialize(&source, &record(&[("a", &fits)]), Options::default()).unwrap();
        assert_eq!(copy.document.stories[0].text.as_str(), fits);
    }

    #[test]
    fn the_copy_count_may_come_from_a_derived_column() {
        let data = json!({
            "fields": [{ "key": "n" }],
            "derived": [{ "name": "copies", "expression": "{{n | number:0}}" }],
            "quantityField": "copies",
        });
        let source = document(with(
            json!([frame("s")]),
            json!([story("s", "{{n}}")]),
            Some(data),
        ));
        let filled =
            |n: &str| materialize(&source, &record(&[("n", n)]), Options::default()).unwrap();
        assert_eq!(filled("2.6").quantity, Some(Quantity::Copies(3)));
        assert_eq!(filled("150").quantity, Some(Quantity::Invalid));
        assert_eq!(filled("2.6").record["copies"], "3");
    }

    #[test]
    fn quantity_reads_counts_as_review_quantities() {
        for (text, expected) in [
            ("4", Quantity::Copies(4)),
            ("\u{3000}5\u{FEFF}", Quantity::Copies(5)),
            ("0", Quantity::Copies(0)),
            ("000", Quantity::Copies(0)),
            ("0,000", Quantity::Copies(0)),
            ("0100", Quantity::Copies(100)),
            ("255", Quantity::Invalid),
            ("99999999999999999999", Quantity::Invalid),
            ("\u{85}5", Quantity::Invalid),
            ("\u{0665}", Quantity::Invalid),
            ("+1", Quantity::Invalid),
            ("1e1", Quantity::Invalid),
        ] {
            assert_eq!(quantity(&record(&[("q", text)]), "q"), expected, "{text:?}");
        }
        assert_eq!(quantity(&record(&[]), "q"), Quantity::Copies(0));
    }

    #[test]
    fn a_materialization_writes_at_most_128_mib() {
        let data = json!({
            "fields": [{ "key": "a" }],
            "derived": [{ "name": "b", "expression": "{{a}}" }, { "name": "c", "expression": "{{b}}" }],
        });
        let source = document(with(
            json!([frame("s")]),
            json!([story("s", "{{c}}")]),
            Some(data),
        ));
        let fields = record(&[("a", "0123456789")]);
        let mut budget = Budget(MAX_OUTPUT_BYTES - 15);
        assert_eq!(
            resolve(&source, &fields, Options::default(), &mut budget),
            Err(MaterializeError::Derived {
                index: 1,
                source: TemplateError::Limit
            })
        );
        let mut budget = Budget(MAX_OUTPUT_BYTES - 20);
        assert!(resolve(&source, &fields, Options::default(), &mut budget).is_ok());
        assert_eq!(budget.0, MAX_OUTPUT_BYTES);
        assert_eq!(budget.spend(1), Err(TemplateError::Limit));
    }

    #[test]
    fn fields_read_hidden_elements_and_group_children() {
        let mut hidden = frame("hidden");
        hidden["visible"] = json!(false);
        let elements = json!([
            { "id": "group", "type": "group", "children": ["hidden", "code"], "visible": false,
              "transform": { "x": 0, "y": 0, "width": 10000, "height": 10000 } },
            hidden,
            { "id": "code", "type": "barcode", "data": "{{sku}}", "symbology": "code128",
              "transform": { "x": 0, "y": 0, "width": 10000, "height": 5000 } },
        ]);
        let source = document(with(elements, json!([story("hidden", "{{name}}")]), None));
        let fields = fields(&source);
        assert_eq!(fields.placeholders, ["name", "sku"]);
        assert_eq!(fields.inputs, ["name", "sku"]);
        let copy = materialize(
            &source,
            &record(&[("name", "Ada"), ("sku", "A-1")]),
            Options::default(),
        )
        .unwrap()
        .document;
        assert_eq!(copy.stories[0].text.as_str(), "Ada");
    }

    #[test]
    fn a_document_validate_refuses_still_gives_a_copy_or_an_error() {
        // Runs that do not join to the text are left out, as `elementRuns`
        // leaves them; a frame without its story, and a story shown twice,
        // are filled once from the document.
        let mut stories = json!([story("s", "{{a}}!")]);
        stories[0]["runs"] = json!([{ "text": "{{a}}", "underline": true }]);
        let elements = json!([frame("s"), frame("s"), frame("missing")]);
        let source: StudioDocument = serde_json::from_value(with(elements, stories, None)).unwrap();
        let copy = materialize(&source, &record(&[("a", "1")]), Options::default())
            .unwrap()
            .document;
        assert_eq!(copy.stories[0].text.as_str(), "1!");
        assert!(copy.stories[0].runs.is_empty());
        assert_eq!(fields(&source).placeholders, ["a"]);
    }
}
