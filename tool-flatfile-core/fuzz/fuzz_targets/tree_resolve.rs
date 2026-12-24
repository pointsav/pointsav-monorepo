#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;
use tool_flatfile_core::tree::Root;

// One temp tree per process: <base>/root/{a/b/file, link_in -> a, link_out -> ../outside, dangling -> ../nowhere}
// and <base>/outside/secret. The root is <base>/root.
fn setup() -> &'static (Root, std::path::PathBuf) {
    static S: OnceLock<(Root, std::path::PathBuf)> = OnceLock::new();
    S.get_or_init(|| {
        let base = std::env::temp_dir().join(format!("flatfile-fuzz-resolve-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(root.join("a/b/file"), "x").unwrap();
        std::fs::write(outside.join("secret"), "s").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("a"), root.join("link_in")).unwrap();
            symlink(&outside, root.join("link_out")).unwrap();
            symlink(base.join("nowhere"), root.join("dangling")).unwrap();
        }
        (Root::new(&root).unwrap(), outside)
    })
}

fuzz_target!(|data: &[u8]| {
    let (root, _outside) = setup();
    // Bias toward interesting pieces: build a path from the bytes, plus the raw string.
    let pieces = ["a", "b", "file", "link_in", "link_out", "dangling", "..", ".", "", "new", "secret", "/"];
    let built: String = data.iter().take(12).map(|b| pieces[usize::from(*b) % pieces.len()]).collect::<Vec<_>>().join("/");
    let raw = String::from_utf8_lossy(data).into_owned();
    for rel in [built, raw] {
        if rel.contains('\0') {
            continue;
        }
        if let Ok(p) = root.resolve(&rel) {
            // The deepest existing ancestor must really be inside the root.
            let mut e = p.as_path();
            while std::fs::symlink_metadata(e).is_err() {
                e = e.parent().expect("has parent");
            }
            let c = std::fs::canonicalize(e).expect("existing ancestor resolves");
            assert!(c.starts_with(root.base()), "escaped: {rel:?} -> {p:?} -> {c:?}");
            assert!(p.starts_with(root.base()));
        }
    }
});
