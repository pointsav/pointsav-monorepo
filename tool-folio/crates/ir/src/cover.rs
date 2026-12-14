// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A cover page, as the blocks that every writer already knows: a spacer that places the first
//! line, centred paragraphs with the cover roles, and a page break when more follows. There is no
//! cover block of its own, so PDF, DOCX and HTML agree by construction.

use crate::model::{Align, Block, BreakKind, Inline, PageSetup, Pagination, Para, Section};
use tool_folio_core::Emu;

/// Role of the title line of a cover.
pub const COVER_TITLE_ROLE: &str = "cover-title";
/// Role of the subtitle line of a cover.
pub const COVER_SUBTITLE_ROLE: &str = "cover-subtitle";
/// Role of the date line of a cover.
pub const COVER_DATE_ROLE: &str = "cover-date";
/// Role of each line naming a party on a cover.
pub const COVER_PARTY_ROLE: &str = "cover-party";

/// The text of a cover page and where it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    /// Distance from the top of the content area to the top of the first line: a spacer, so it
    /// is at most [`MAX_SPACER_POINTS`](crate::MAX_SPACER_POINTS) points.
    pub offset: Emu,
    /// The title.
    pub title: String,
    /// The subtitle; empty for none.
    pub subtitle: String,
    /// The date as it is to be shown; empty for none.
    pub date: String,
    /// One line for each party (entity, author, addressee), in order.
    pub parties: Vec<String>,
}

fn line(role: &str, text: &str) -> Block {
    Block::Para(Para {
        role: role.to_string(),
        inlines: vec![Inline::Text(text.to_string())],
        pagination: Pagination::default(),
        align: Some(Align::Center),
    })
}

impl Cover {
    /// The blocks of the cover: a spacer of `offset` (none when zero), then the title, the
    /// subtitle and the date when they are not empty, then one line for each party, every line
    /// centred and set in its cover role (`cover-title`, `cover-subtitle`, `cover-date`,
    /// `cover-party`; `Theme::standard` in the layout crate defines them). No page break follows;
    /// [`Section::with_cover`] adds one when more content comes after.
    #[must_use]
    pub fn blocks(&self) -> Vec<Block> {
        let mut out = Vec::new();
        if self.offset > Emu::ZERO {
            out.push(Block::Spacer(self.offset));
        }
        out.push(line(COVER_TITLE_ROLE, &self.title));
        for (role, text) in [
            (COVER_SUBTITLE_ROLE, &self.subtitle),
            (COVER_DATE_ROLE, &self.date),
        ] {
            if !text.is_empty() {
                out.push(line(role, text));
            }
        }
        out.extend(self.parties.iter().map(|p| line(COVER_PARTY_ROLE, p)));
        out
    }
}

impl Section {
    /// A section that opens with `cover` on a page of its own with no header and no footer, then
    /// a page break and `blocks` (with the section's header and footer, which the caller sets
    /// afterwards, from the second page on). With no `blocks` the section is the cover alone and
    /// no page break is written, so no blank page follows it. The cover counts as the section's
    /// first page; give the next section `restart_page_numbers` to number the body from 1.
    #[must_use]
    pub fn with_cover(page: PageSetup, cover: &Cover, blocks: Vec<Block>) -> Self {
        let mut all = cover.blocks();
        if !blocks.is_empty() {
            all.push(Block::Break(BreakKind::Page));
            all.extend(blocks);
        }
        let mut s = Self::new(page, all);
        s.different_first_page = true;
        s.first_footer = Some(Vec::new());
        s
    }
}
