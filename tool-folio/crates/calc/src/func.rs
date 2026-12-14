// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The functions this crate evaluates. The names are checked against the validator's whitelist
//! (`tool_folio_ir::FORMULA_FUNCTIONS`) by a test in both directions; this is not a second
//! authority, it is the dispatch table that test compares.

/// One whitelisted function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Func {
    Sum,
    Average,
    Min,
    Max,
    Count,
    Round,
    Abs,
    If,
    And,
    Or,
    SumIf,
    SumIfs,
    CountIf,
    CountA,
    RoundDown,
    Upper,
    IfError,
    Not,
}

impl Func {
    /// Every function, for the whitelist cross-check.
    pub(crate) const ALL: [Func; 18] = [
        Func::Sum,
        Func::Average,
        Func::Min,
        Func::Max,
        Func::Count,
        Func::Round,
        Func::Abs,
        Func::If,
        Func::And,
        Func::Or,
        Func::SumIf,
        Func::SumIfs,
        Func::CountIf,
        Func::CountA,
        Func::RoundDown,
        Func::Upper,
        Func::IfError,
        Func::Not,
    ];

    /// Upper-case Excel name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Func::Sum => "SUM",
            Func::Average => "AVERAGE",
            Func::Min => "MIN",
            Func::Max => "MAX",
            Func::Count => "COUNT",
            Func::Round => "ROUND",
            Func::Abs => "ABS",
            Func::If => "IF",
            Func::And => "AND",
            Func::Or => "OR",
            Func::SumIf => "SUMIF",
            Func::SumIfs => "SUMIFS",
            Func::CountIf => "COUNTIF",
            Func::CountA => "COUNTA",
            Func::RoundDown => "ROUNDDOWN",
            Func::Upper => "UPPER",
            Func::IfError => "IFERROR",
            Func::Not => "NOT",
        }
    }

    /// Look a function up by name, any case.
    pub(crate) fn lookup(name: &str) -> Option<Func> {
        let up = name.to_ascii_uppercase();
        Func::ALL.into_iter().find(|f| f.name() == up)
    }

    /// Fewest and most arguments Excel accepts.
    pub(crate) fn arity(self) -> (usize, usize) {
        match self {
            Func::Sum
            | Func::Average
            | Func::Min
            | Func::Max
            | Func::Count
            | Func::CountA
            | Func::And
            | Func::Or => (1, 255),
            Func::Round | Func::RoundDown | Func::CountIf | Func::IfError => (2, 2),
            Func::Abs | Func::Upper | Func::Not => (1, 1),
            Func::If | Func::SumIf => (2, 3),
            Func::SumIfs => (3, 255),
        }
    }
}

/// Names of every function this crate evaluates (upper case, whitelist order not promised).
#[must_use]
pub fn implemented_functions() -> Vec<&'static str> {
    Func::ALL.iter().map(|f| f.name()).collect()
}
