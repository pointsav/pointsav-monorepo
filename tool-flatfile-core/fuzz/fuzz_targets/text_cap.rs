#![no_main]
use libfuzzer_sys::fuzz_target;
use tool_flatfile_core::fuzz;

fuzz_target!(|data: &[u8]| {
    // First two bytes pick the cap; the rest is the input.
    let Some((head, rest)) = data.split_at_checked(2) else {
        return;
    };
    let cap = usize::from(u16::from_le_bytes([head[0], head[1]])) % (rest.len() + 3);
    let r = fuzz::text_capped(rest, cap);
    if rest.len() > cap {
        assert!(r.is_err(), "over the cap must be refused");
    } else {
        assert_eq!(r.is_ok(), std::str::from_utf8(rest).is_ok());
        if let Ok(s) = r {
            assert_eq!(s.as_bytes(), rest);
        }
    }
});
