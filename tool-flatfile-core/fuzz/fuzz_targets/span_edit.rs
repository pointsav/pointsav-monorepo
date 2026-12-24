#![no_main]
use libfuzzer_sys::fuzz_target;
use tool_flatfile_core::span::{apply_edit, remap_span, Edit, Span};

fn num(b: &[u8]) -> usize {
    usize::from(u16::from_le_bytes([b[0], b[1]]))
}

fuzz_target!(|data: &[u8]| {
    // 8 bytes of numbers, 1 byte for the replacement length, then replacement and source.
    if data.len() < 9 {
        return;
    }
    let (start, end, os, oe) = (num(&data[0..2]), num(&data[2..4]), num(&data[4..6]), num(&data[6..8]));
    let rlen = usize::from(data[8]);
    let rest = &data[9..];
    let (rb, sb) = rest.split_at(rlen.min(rest.len()));
    let (Ok(repl), Ok(src)) = (std::str::from_utf8(rb), std::str::from_utf8(sb)) else {
        return;
    };
    // Also try wild values near usize limits.
    for (s, e) in [(start, end), (usize::MAX - start, usize::MAX - end), (start, usize::MAX)] {
        let edit = Edit::new(Span::new(s, e), repl);
        let _ = edit.delta();
        let _ = edit.range.text(src);
        if let Ok(out) = apply_edit(src, &edit) {
            assert!(s <= e && e <= src.len());
            assert_eq!(out.len(), src.len() - (e - s) + repl.len());
            assert!(out.starts_with(&src[..s]) && out.ends_with(&src[e..]));
        }
        let _ = remap_span(Span::new(os, oe), &edit);
        let _ = remap_span(Span::new(usize::MAX - os, usize::MAX - oe), &edit);
    }
});
