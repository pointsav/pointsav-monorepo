// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-ir (L1): the document model and its validation.
//!
//! Design: BRIEF-tool-folio-architecture. Task F2.1.

#![forbid(unsafe_code)]

mod capability;
mod columns;
mod dump;
mod image;
mod model;
mod validate;
mod validate_sheet;

pub use capability::{check_target, features, support, Feature, Support, Target};
pub use columns::{cell_align, column_edges, MIN_COLUMN_EMU};
pub use dump::dump;
pub use image::{display_size, image_info, ImageInfo};
pub use model::{
    Align, Block, Body, BreakKind, Cell, CellValue, CmpOp, ColWidth, ColumnSpec, CondFormat,
    DefinedName, Document, FieldKind, Formula, Heading, Image, ImageFormat, Inline, List, Meta,
    PageSetup, Pagination, Para, Range, Row, Section, Sheet, Table, Validation, ValidationKind,
};
pub use validate::{valid_date, validate};
pub use validate_sheet::{check_formula_text, FORMULA_FUNCTIONS};
