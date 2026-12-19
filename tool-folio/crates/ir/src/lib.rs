// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-ir (L1): the document model and its validation.
//!
//! Design: BRIEF-tool-folio-architecture. Task F2.1.

#![forbid(unsafe_code)]

mod capability;
mod columns;
mod cover;
mod dump;
mod image;
mod model;
mod print;
mod validate;
mod validate_sheet;

pub use capability::{check_target, features, support, Feature, Support, Target};
pub use columns::{cell_align, column_edges, MIN_COLUMN_EMU};
pub use cover::{Cover, COVER_DATE_ROLE, COVER_PARTY_ROLE, COVER_SUBTITLE_ROLE, COVER_TITLE_ROLE};
pub use dump::dump;
pub use image::{display_size, image_info, ImageInfo};
pub use model::{
    Align, Block, Body, BreakKind, Cell, CellValue, CmpOp, ColWidth, ColumnSpec, CondFormat,
    DefinedName, Document, EdgeBand, EdgeSide, FieldKind, Formula, Heading, Image, ImageFormat,
    Inline, List, Margins, Meta, PageSetup, Pagination, Para, Range, Row, RowRole, RuleWeight,
    Section, Sheet, Slots, Table, Validation, ValidationKind,
};
pub use print::{
    excel_serial, FitToPages, Orientation, PageMargins, Paper, PrintSetup, RowSpan, MAX_FIT_PAGES,
    MAX_MARGIN_MILLIINCH, MAX_SIDE_MARGINS_MILLIINCH, MAX_VERTICAL_MARGINS_MILLIINCH,
};
pub use validate::{
    valid_date, validate, MAX_BLANK_POINTS, MAX_CELL_INDENT, MAX_SPACER_POINTS, MIN_TEXT_POINTS,
};
pub use validate_sheet::{check_formula_text, FORMULA_FUNCTIONS, MAX_FORMULA_STRING};
