// SPDX-License-Identifier: AGPL-3.0-or-later
//! The notices of an export (story E4-24): what a file could not keep as its
//! document asks, which the export returns beside the file instead of
//! failing, for the editor to tell the maker after the export.
//!
//! A notice crosses the WebAssembly boundary in the shape of the wire error
//! of section 8.2 of the architecture review plan: a plain object of
//! `version` 1, a dotted lower-case `code`, the code's fixed English
//! `message` and `details`, so that mb-studio's `ExportResult.notices`, typed
//! `EngineError[]`, holds it as it is. Unlike an error's, a notice's details
//! hold a value from the document: `font`, the family of the document's font
//! the notice is about, as the document names it, at most 128 code points
//! (the schema's bound on a family), which the host puts in place of
//! `{font}` in the message. The maker chose the family and sees it in the
//! editor, and the notice goes to the maker, never to a log.
//!
//! [`NoticeCode::ALL`] lists the codes; `fixtures/engine-errors.json` lists
//! them with their messages under `noticeCodes`, apart from the error codes,
//! which every one has a request that rejects with it.

use serde::Serialize;

/// Every code an export's notices have. [`NoticeCode::ALL`] lists them in
/// the order of `noticeCodes` in `fixtures/engine-errors.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoticeCode {
    /// `export.font_outlined`: text in the font family of `details.font` is
    /// drawn as outlines, because the font's licence (its OS/2 `fsType`)
    /// does not let the file embed it.
    ExportFontOutlined,
    /// `export.font_unembeddable`: text in the font family of
    /// `details.font` is drawn as outlines, because the file cannot embed
    /// the font, though its licence lets it, such as a font with malformed
    /// tables.
    ExportFontUnembeddable,
}

impl NoticeCode {
    /// Every code, in the order of `fixtures/engine-errors.json`.
    pub const ALL: [Self; 2] = [Self::ExportFontOutlined, Self::ExportFontUnembeddable];

    /// The code as the wire notice writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExportFontOutlined => "export.font_outlined",
            Self::ExportFontUnembeddable => "export.font_unembeddable",
        }
    }

    /// The code's fixed English message (the story's English copy for
    /// `export.font_outlined`). Each message holds `{font}`, for the host
    /// to replace with the family of its `details`.
    pub const fn message(self) -> &'static str {
        match self {
            Self::ExportFontOutlined => {
                "Text in {font} was turned into shapes, because the font does not allow embedding."
            }
            Self::ExportFontUnembeddable => {
                "Text in {font} was turned into shapes, because the font could not be embedded."
            }
        }
    }
}

/// The most code points (Unicode scalar values, as a JavaScript host counts
/// them with `[...font].length`) of `NoticeDetails::font`: the schema's
/// bound on a font's family.
pub const MAX_NOTICE_FONT_CHARS: usize = 128;

/// What a notice is about. Every field is optional, for codes to come;
/// every notice today has `font`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NoticeDetails {
    /// The family of the document's font, as the document names it, for
    /// `export.font_outlined` and `export.font_unembeddable`: at most
    /// [`MAX_NOTICE_FONT_CHARS`] code points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// A notice of an export: its code and its details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    code: NoticeCode,
    details: NoticeDetails,
}

/// The wire notice, as the bindings build it.
#[derive(Serialize)]
struct WireNotice<'a> {
    version: u8,
    code: &'static str,
    message: &'static str,
    details: &'a NoticeDetails,
}

impl Notice {
    /// `export.font_outlined` for the family `family`, its first
    /// [`MAX_NOTICE_FONT_CHARS`] code points.
    pub fn font_outlined(family: &str) -> Self {
        Self::about_font(NoticeCode::ExportFontOutlined, family)
    }

    /// `export.font_unembeddable` for the family `family`, its first
    /// [`MAX_NOTICE_FONT_CHARS`] code points.
    pub fn font_unembeddable(family: &str) -> Self {
        Self::about_font(NoticeCode::ExportFontUnembeddable, family)
    }

    /// The notice `code` about the family `family`, its first
    /// [`MAX_NOTICE_FONT_CHARS`] code points.
    fn about_font(code: NoticeCode, family: &str) -> Self {
        Self {
            code,
            details: NoticeDetails {
                font: Some(family.chars().take(MAX_NOTICE_FONT_CHARS).collect()),
            },
        }
    }

    /// The notice of what the PDF backend could not keep
    /// (`mb_studio_render::backend::pdf`): `export.font_outlined` or
    /// `export.font_unembeddable` for each family whose text it drew as
    /// outlines. Story E4-28's export returns these.
    #[cfg(feature = "studio")]
    pub fn from_pdf(notice: &mb_studio_render::backend::pdf::PdfNotice) -> Self {
        use mb_studio_render::backend::pdf::PdfNotice;
        // Exhaustive: a new kind of the backend's notice fails to compile
        // here until the engine has a code for it.
        match notice {
            PdfNotice::FontOutlined { font } => Self::font_outlined(font),
            PdfNotice::FontUnembeddable { font } => Self::font_unembeddable(font),
        }
    }

    /// The notice's code.
    pub fn code(&self) -> NoticeCode {
        self.code
    }

    /// The code's fixed message.
    pub fn message(&self) -> &'static str {
        self.code.message()
    }

    /// What the notice is about.
    pub fn details(&self) -> &NoticeDetails {
        &self.details
    }

    /// The wire notice as JSON: `version`, `code`, `message` and `details`.
    pub fn wire_json(&self) -> String {
        let wire = WireNotice {
            version: 1,
            code: self.code().as_str(),
            message: self.message(),
            details: self.details(),
        };
        // A struct of numbers and strings always serialises.
        serde_json::to_string(&wire).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorCode;

    /// Every notice code is listed once, is dotted lower case, is no error
    /// code, and its message is plain sentences.
    #[test]
    fn notice_codes_are_unique_dotted_and_apart_from_the_errors() {
        let mut seen = std::collections::BTreeSet::new();
        for code in NoticeCode::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "{text} listed twice");
            assert!(text.len() <= 64, "{text}");
            let (area, name) = text.split_once('.').unwrap();
            assert!(!area.is_empty() && !name.is_empty() && !name.contains('.'));
            assert!(
                text.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'.' || byte == b'_'),
                "{text}"
            );
            assert!(ErrorCode::ALL.iter().all(|error| error.as_str() != text));
            let message = code.message();
            assert!(message.ends_with('.') && message.len() <= 1_024, "{text}");
        }
    }

    #[test]
    fn the_wire_notice_names_the_family_within_its_bound() {
        assert_eq!(
            Notice::font_outlined("Display Serif").wire_json(),
            r#"{"version":1,"code":"export.font_outlined","message":"Text in {font} was turned into shapes, because the font does not allow embedding.","details":{"font":"Display Serif"}}"#
        );
        let long = "é".repeat(200);
        let notice = Notice::font_outlined(&long);
        assert_eq!(
            notice
                .details()
                .font
                .as_deref()
                .map(|font| font.chars().count()),
            Some(MAX_NOTICE_FONT_CHARS)
        );
        assert_eq!(notice.code(), NoticeCode::ExportFontOutlined);
        assert_eq!(
            Notice::font_unembeddable("Display Serif").wire_json(),
            r#"{"version":1,"code":"export.font_unembeddable","message":"Text in {font} was turned into shapes, because the font could not be embedded.","details":{"font":"Display Serif"}}"#
        );
        let notice = Notice::font_unembeddable(&long);
        assert_eq!(
            notice
                .details()
                .font
                .as_deref()
                .map(|font| font.chars().count()),
            Some(MAX_NOTICE_FONT_CHARS)
        );
        assert_eq!(notice.code(), NoticeCode::ExportFontUnembeddable);
    }

    #[cfg(feature = "studio")]
    #[test]
    fn a_pdf_notice_is_the_export_s() {
        use mb_studio_render::backend::pdf::PdfNotice;
        let notice = PdfNotice::FontOutlined {
            font: "Display Serif".to_owned(),
        };
        assert_eq!(
            Notice::from_pdf(&notice),
            Notice::font_outlined("Display Serif")
        );
        assert_eq!(notice.code(), NoticeCode::ExportFontOutlined.as_str());
        let notice = PdfNotice::FontUnembeddable {
            font: "Display Serif".to_owned(),
        };
        assert_eq!(
            Notice::from_pdf(&notice),
            Notice::font_unembeddable("Display Serif")
        );
        assert_eq!(notice.code(), NoticeCode::ExportFontUnembeddable.as_str());
    }
}
