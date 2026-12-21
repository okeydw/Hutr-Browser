use std::{
    fs,
    path::{Path, PathBuf},
};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if matches!(name.as_ref(), "target" | ".git" | "node_modules" | "dist") {
            continue;
        }
        if path.is_dir() {
            walk(&path, out);
        } else if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
            if matches!(ext, "rs" | "js" | "css" | "html") {
                out.push(path);
            }
        }
    }
}

fn find_rust_comment(source: &str) -> Option<(usize, &'static str)> {
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'r' {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < bytes.len() && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                i = j + 1;
                while i < bytes.len() {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    if bytes[i] == b'"' {
                        let mut k = i + 1;
                        let mut matched = 0usize;
                        while matched < hashes && k < bytes.len() && bytes[k] == b'#' {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            i = k;
                            break;
                        }
                    }
                    i += 1;
                }
                continue;
            }
        }
        if b == b'\'' {
            let next_esc = i + 1 < bytes.len() && bytes[i + 1] == b'\\';
            if next_esc && i + 3 < bytes.len() {
                let mut end = i + 2;
                while end < bytes.len() && bytes[end] != b'\'' && bytes[end] != b'\n' {
                    if bytes[end] == b'\\' {
                        end += 2;
                    } else {
                        end += 1;
                    }
                }
                if end < bytes.len() && bytes[end] == b'\'' {
                    i = end + 1;
                    continue;
                }
            } else if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
                i += 3;
                continue;
            } else if i + 1 < bytes.len() && bytes[i + 1] != b'\n' {
                let ch = source[i + 1..].chars().next().unwrap_or('\0');
                let after = i + 1 + ch.len_utf8();
                if after < bytes.len() && bytes[after] == b'\'' {
                    i = after + 1;
                    continue;
                }
            }
        }
        if b == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                return Some((line, "//"));
            }
            if bytes[i + 1] == b'*' {
                return Some((line, "/*"));
            }
        }
        i += 1;
    }
    None
}

fn find_html_comment(source: &str) -> Option<usize> {
    let idx = source.find("<!--")?;
    let line = source[..idx].bytes().filter(|&b| b == b'\n').count() + 1;
    Some(line)
}

#[test]
fn zero_comments_in_new_and_edited_crates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let targets = [root.join("crates"), root.join("apps")];
    let mut files = Vec::new();
    for target in targets {
        if target.is_file() {
            files.push(target);
        } else if target.is_dir() {
            walk(&target, &mut files);
        }
    }
    assert!(!files.is_empty());
    let mut violations = Vec::new();
    for file in files {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "html" {
            if let Some(line) = find_html_comment(&content) {
                violations.push(format!("{}:{line} (<!--)", file.display()));
            }
        } else if ext == "rs" {
            if let Some((line, tok)) = find_rust_comment(&content) {
                violations.push(format!("{}:{line} ({tok})", file.display()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Found code comments:\n{}",
        violations.join("\n")
    );
}
