// SPDX-License-Identifier: AGPL-3.0-or-later
//! The seven string patterns of `schema/studio-v6.schema.json`, matched as
//! ECMAScript regular expressions with the `u` flag match them, without a
//! regular expression engine (story E2-40).
//!
//! The types that typify generates from the schema call
//! `::regress::Regex::with_flags(pattern, "u")` and `find`. The crate root
//! names itself `regress` (`extern crate self as regress`) and holds this
//! [`Regex`], so they call it with `src/model/generated.rs` unchanged; the
//! schema check calls [`Regex::new`] and `find`. The
//! regress crate compiles a pattern at run time and carries the Unicode tables
//! the `u` flag may need, about 67 KB of the Studio WebAssembly module after
//! brotli. The schema's patterns need none of that: each is anchored and made of
//! ASCII classes, so here each one is a check written by hand. This is a module
//! and not a crate of its own because the release archive of this crate cannot
//! depend on a crate that is never published.
//!
//! Any other pattern, or a flag other than `u`, is refused with an [`Error`],
//! which both callers unwrap: if the schema gains a pattern, its first
//! validation panics, and so does every test, until the pattern is added here.
//! The tests hold each pattern to the regress crate on a corpus of mutations.

use std::fmt;
use std::ops::Range;

/// The patterns this module knows, as the schema writes them, in the order
/// of [`Pattern`].
const PATTERNS: [&str; 7] = [
    "^#[0-9A-Fa-f]{6}$",
    "^#[0-9A-Fa-f]{6}([0-9A-Fa-f]{2})?$",
    "^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$",
    "^[a-z0-9.+-]+/[a-z0-9.+-]+$",
    "^[0-9a-f]{64}$",
    "^[A-Za-z0-9._-]+:[A-Za-z0-9._-]+$",
    "^makersbrain[.:]",
];

const ALL: [Pattern; 7] = [
    Pattern::Hex6,
    Pattern::Hex6Or8,
    Pattern::Id,
    Pattern::MediaType,
    Pattern::Sha256,
    Pattern::ExtensionKey,
    Pattern::Reserved,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pattern {
    Hex6,
    Hex6Or8,
    Id,
    MediaType,
    Sha256,
    ExtensionKey,
    Reserved,
}

/// A pattern this module does not know, or a flag it does not take.
pub(crate) struct Error(String);

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "src/model/pattern.rs does not know {}: add it there",
            self.0
        )
    }
}

/// One of the schema's patterns, ready to match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Regex {
    pattern: Pattern,
}

impl Regex {
    /// The pattern without flags, as the schema check compiles it.
    pub(crate) fn new(pattern: &str) -> Result<Self, Error> {
        Self::with_flags(pattern, "")
    }

    /// The pattern with `flags`, empty or `u`, as the generated types compile
    /// it. The `u` flag changes nothing for these patterns: they are ASCII
    /// and hold no escape, class or quantifier that it reads differently.
    pub(crate) fn with_flags(pattern: &str, flags: &str) -> Result<Self, Error> {
        if !matches!(flags, "" | "u") {
            return Err(Error(format!("the flags {flags:?}")));
        }
        PATTERNS
            .iter()
            .position(|known| *known == pattern)
            .map(|index| Self {
                pattern: ALL[index],
            })
            .ok_or_else(|| Error(format!("the pattern {pattern:?}")))
    }

    /// The byte range of the first match in `text`, as ECMAScript's
    /// `RegExp.prototype.exec` finds it. Every pattern starts with `^` (the
    /// start of the input, without the `m` flag), so a match starts at 0;
    /// `$` is the end of the input only.
    pub(crate) fn find(&self, text: &str) -> Option<Range<usize>> {
        let bytes = text.as_bytes();
        let whole = match self.pattern {
            Pattern::Hex6 => bytes.len() == 7 && hash_hex(bytes),
            Pattern::Hex6Or8 => matches!(bytes.len(), 7 | 9) && hash_hex(bytes),
            Pattern::Id => {
                matches!(bytes.len(), 1..=128)
                    && bytes[0].is_ascii_alphanumeric()
                    && bytes[1..].iter().all(|&b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-')
                    })
            }
            Pattern::MediaType => two_parts(bytes, b'/', |b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-')
            }),
            Pattern::Sha256 => {
                bytes.len() == 64
                    && bytes
                        .iter()
                        .all(|&b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            }
            Pattern::ExtensionKey => two_parts(bytes, b':', |b| {
                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')
            }),
            Pattern::Reserved => {
                return (bytes.len() >= 12
                    && bytes.starts_with(b"makersbrain")
                    && matches!(bytes[11], b'.' | b':'))
                .then_some(0..12);
            }
        };
        whole.then_some(0..bytes.len())
    }
}

/// `#` and then hex digits only.
fn hash_hex(bytes: &[u8]) -> bool {
    bytes.first() == Some(&b'#') && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Two non-empty runs of bytes that `part` accepts, joined by `separator`,
/// which `part` refuses, so the separator is the only one.
fn two_parts(bytes: &[u8], separator: u8, part: impl Fn(u8) -> bool) -> bool {
    let Some(at) = bytes.iter().position(|&b| b == separator) else {
        return false;
    };
    let (left, right) = (&bytes[..at], &bytes[at + 1..]);
    !left.is_empty()
        && !right.is_empty()
        && left.iter().all(|&b| part(b))
        && right.iter().all(|&b| part(b))
}

#[cfg(test)]
mod tests {
    use super::{PATTERNS, Regex};

    #[test]
    fn refuses_other_patterns_and_flags() {
        assert!(Regex::new("^[a-z]+$").is_err());
        assert!(Regex::with_flags(PATTERNS[0], "i").is_err());
        assert!(Regex::with_flags(PATTERNS[0], "gu").is_err());
        let error = format!("{:?}", Regex::new("x").unwrap_err());
        assert!(error.contains("\"x\""), "{error}");
        for pattern in PATTERNS {
            assert!(Regex::new(pattern).is_ok());
            assert!(Regex::with_flags(pattern, "u").is_ok());
        }
    }

    /// The schema's patterns are exactly the ones this module knows, so the
    /// schema check's `expect` and the generated types' `unwrap` never fail.
    #[test]
    fn knows_every_pattern_of_the_schema() {
        let mut found = Vec::new();
        visit(crate::model::schema::schema(), &mut found);
        found.sort();
        found.dedup();
        let mut known = PATTERNS.map(str::to_owned).to_vec();
        known.sort();
        assert_eq!(found, known);

        fn visit(value: &serde_json::Value, found: &mut Vec<String>) {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(serde_json::Value::String(pattern)) = map.get("pattern") {
                        found.push(pattern.clone());
                    }
                    map.values().for_each(|value| visit(value, found));
                }
                serde_json::Value::Array(values) => {
                    values.iter().for_each(|value| visit(value, found))
                }
                _ => {}
            }
        }
    }

    /// Texts the pattern accepts, and some near it, to mutate.
    fn seeds(pattern: &str) -> Vec<String> {
        let long_id = format!("a{}", "b".repeat(127));
        let mut seeds: Vec<String> = match pattern {
            "^#[0-9A-Fa-f]{6}$" => vec!["#00ff00".into(), "#A1b2C3".into()],
            "^#[0-9A-Fa-f]{6}([0-9A-Fa-f]{2})?$" => {
                vec!["#00ff00".into(), "#00ff00cc".into(), "#AbCdEf12".into()]
            }
            "^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$" => vec![
                "a".into(),
                "p1".into(),
                "Page_1.v2:x-y".into(),
                long_id[..127].into(),
                long_id,
            ],
            "^[a-z0-9.+-]+/[a-z0-9.+-]+$" => vec![
                "image/png".into(),
                "image/svg+xml".into(),
                "application/vnd.makersbrain.studio+zip".into(),
                "font/x-ttf.2".into(),
            ],
            "^[0-9a-f]{64}$" => vec![
                "e9d97f0607ac9c11dc93eedaca183e7a4ec1fe76668b551cb3f709f2ac008dec".into(),
                "0".repeat(64),
            ],
            "^[A-Za-z0-9._-]+:[A-Za-z0-9._-]+$" => vec![
                "acme:thing".into(),
                "makersbrain.render:dither".into(),
                "A_b-c.d:E_f-g.h".into(),
            ],
            "^makersbrain[.:]" => vec![
                "makersbrain.render".into(),
                "makersbrain:x".into(),
                "makersbrain.".into(),
                "makersbrainx".into(),
            ],
            other => panic!("no seeds for {other}"),
        };
        seeds.extend(["".into(), " ".into(), "\n".into()]);
        seeds
    }

    /// Characters to insert and replace with: the classes' edges and their
    /// neighbours, the separators, whitespace and line ends, and characters
    /// the `u` flag reads as one code point or folds case for (which no
    /// pattern asks for).
    const CHARACTERS: &[char] = &[
        '0',
        '9',
        'a',
        'f',
        'g',
        'z',
        'A',
        'F',
        'G',
        'Z',
        '#',
        '.',
        '_',
        ':',
        '-',
        '+',
        '/',
        ' ',
        '\n',
        '\r',
        '\t',
        '\u{0}',
        '@',
        '[',
        '`',
        '{',
        '\u{7f}',
        '\u{e9}',
        '\u{17f}',
        '\u{212a}',
        '\u{2028}',
        '\u{1f600}',
    ];

    /// The seed, with every one-character deletion, doubling, replacement and
    /// insertion, every prefix and suffix, and the seed twice, after `x` and
    /// before a line feed.
    fn mutations(seed: &str) -> Vec<String> {
        let chars: Vec<char> = seed.chars().collect();
        let text = |chars: &[char]| chars.iter().collect::<String>();
        let mut out = vec![seed.to_owned()];
        for index in 0..=chars.len() {
            out.push(text(&chars[..index]));
            out.push(text(&chars[index..]));
            for &character in CHARACTERS {
                let mut inserted = chars.clone();
                inserted.insert(index, character);
                out.push(text(&inserted));
            }
            if index < chars.len() {
                let mut deleted = chars.clone();
                deleted.remove(index);
                out.push(text(&deleted));
                let mut doubled = chars.clone();
                doubled.insert(index, chars[index]);
                out.push(text(&doubled));
                for &character in CHARACTERS {
                    let mut replaced = chars.clone();
                    replaced[index] = character;
                    out.push(text(&replaced));
                }
            }
        }
        out.push(format!("{seed}{seed}"));
        out.push(format!("x{seed}"));
        out.push(format!("{seed}\n"));
        out
    }

    /// On the corpus, with the `u` flag and without, each pattern finds the
    /// same match as the regress crate, or no match where it finds none.
    #[test]
    fn every_pattern_matches_as_regress_does() {
        let mut compared = 0;
        for pattern in PATTERNS {
            for flags in ["", "u"] {
                let ours = Regex::with_flags(pattern, flags).unwrap();
                let theirs = regress_engine::Regex::with_flags(pattern, flags).unwrap();
                let (mut matched, mut missed) = (0, 0);
                for seed in seeds(pattern) {
                    for text in mutations(&seed) {
                        let expected = theirs.find(&text).map(|found| found.range());
                        assert_eq!(ours.find(&text), expected, "{pattern} /{flags} on {text:?}");
                        if expected.is_some() {
                            matched += 1;
                        } else {
                            missed += 1;
                        }
                        compared += 1;
                    }
                }
                assert!(
                    matched > 50 && missed > 50,
                    "{pattern}: {matched} matches, {missed} misses"
                );
            }
        }
        assert!(compared > 50_000, "{compared} texts");
    }
}
