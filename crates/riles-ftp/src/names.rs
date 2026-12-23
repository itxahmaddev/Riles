//! Names: what a server sends becomes a local name only through here.

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether the text names exactly one item of a folder.
pub(crate) fn is_single_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\r', '\n', '\0'])
}

/// The local file name for a remote one, made valid for Windows; `None` when it could lead
/// outside the folder it is written to.
pub(crate) fn local_name(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if !is_single_name(name) || drive {
        return None;
    }
    let mut clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows drops trailing dots and spaces, which would turn ".. " into "..".
    clean.truncate(clean.trim_end_matches(['.', ' ']).len());
    let base = clean.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| base.eq_ignore_ascii_case(r)) {
        clean.insert(0, '_');
    }
    (!clean.is_empty()).then_some(clean)
}

/// `name`, then "stem (2).ext" and so on. Folders keep their dots.
pub(crate) fn numbered(name: &str, is_folder: bool, index: u32) -> String {
    if index < 2 {
        return name.to_owned();
    }
    let split = name
        .rfind('.')
        .filter(|&dot| !is_folder && dot > 0)
        .unwrap_or(name.len());
    let (stem, extension) = name.split_at(split);
    format!("{stem} ({index}){extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_names_have_no_local_name() {
        for name in [
            "", ".", "..", ".. ", "...", "a/b", "a\\b", "/etc", "C:x", "c:", "a\0",
        ] {
            assert_eq!(local_name(name), None, "{name:?}");
        }
        assert_eq!(local_name("nul.txt").as_deref(), Some("_nul.txt"));
        assert_eq!(local_name("ab:c?. ").as_deref(), Some("ab_c_"));
    }

    #[test]
    fn numbering() {
        assert_eq!(numbered("a.tar.gz", false, 2), "a.tar (2).gz");
        assert_eq!(numbered(".env", false, 3), ".env (3)");
        assert_eq!(numbered("v1.0", true, 2), "v1.0 (2)");
    }
}
