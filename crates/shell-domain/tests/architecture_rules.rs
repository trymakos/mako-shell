use std::fs;
use std::path::{Path, PathBuf};

const MAX_LINES: usize = 500;
const PURE_CRATES: &[&str] = &["shell-domain", "shell-ui", "shell-ipc"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("shell-domain lives under <workspace>/crates/shell-domain")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n == "target" || n == ".git")
            {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_rust_file_exceeds_500_lines() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_rs_files(&root, &mut files);
    assert!(!files.is_empty());
    let mut violations = Vec::new();
    for file in files {
        let lines = fs::read_to_string(&file).expect("read rs").lines().count();
        if lines > MAX_LINES {
            violations.push(format!("{} ({lines} > {MAX_LINES})", file.display()));
        }
    }
    assert!(
        violations.is_empty(),
        "Files exceeding {MAX_LINES} lines:\n{}",
        violations.join("\n")
    );
}

#[test]
fn pure_crates_forbid_unsafe_code() {
    let root = workspace_root();
    for crate_name in PURE_CRATES {
        let lib_rs = root
            .join("crates")
            .join(crate_name)
            .join("src")
            .join("lib.rs");
        let text = fs::read_to_string(&lib_rs).expect("read lib.rs");
        assert!(
            text.contains("#![forbid(unsafe_code)]"),
            "{} must declare #![forbid(unsafe_code)]",
            lib_rs.display()
        );
    }
}
