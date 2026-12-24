#![no_main]
use libfuzzer_sys::fuzz_target;
use tool_flatfile_core::fuzz;

fuzz_target!(|data: &[u8]| {
    // Any bytes: an Ok count or an Err, never a panic.
    let _ = fuzz::csv(data);
});
