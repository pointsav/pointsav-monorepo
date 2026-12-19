// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The facade error type.

use core::fmt;
use tool_folio_core::FolioError;
use tool_folio_ir::Target;

/// The body a target needs. New kinds may be added: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// `Body::Flow`: paged, flowing content.
    Flow,
    /// `Body::Workbook`: named sheets of cells.
    Workbook,
}

/// Why [`render`](crate::render) failed. New variants may be added: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The target cannot write this kind of body (PDF, DOCX and HTML need a flow body; XLSX
    /// and CSV need a workbook). Nothing was rendered.
    WrongBody {
        /// The requested target.
        target: Target,
        /// The body kind the target needs.
        expected: BodyKind,
        /// The body kind the document has.
        found: BodyKind,
    },
    /// The bundled fonts could not be loaded.
    Fonts(FolioError),
    /// The backend for `target` refused the document or failed.
    Backend {
        /// The target whose backend reported the error.
        target: Target,
        /// The backend's own error, unchanged.
        source: FolioError,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongBody {
                target,
                expected,
                found,
            } => write!(
                f,
                "{target:?} needs a {expected:?} body, the document has a {found:?} body"
            ),
            Self::Fonts(e) => write!(f, "fonts: {e}"),
            Self::Backend { target, source } => write!(f, "{target:?}: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::WrongBody { .. } => None,
            Self::Fonts(e) | Self::Backend { source: e, .. } => Some(e),
        }
    }
}

/// Result alias for the facade.
pub type Result<T> = core::result::Result<T, Error>;
