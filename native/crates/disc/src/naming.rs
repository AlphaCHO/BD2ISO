//! Windows leaf names and UDF labels are separate. Only leaf names pass through here.

fn forbidden(c: char) -> bool {
    c <= '\u{1f}' || "<>:\"/\\|?*".contains(c)
}

fn reserved(name: &str) -> bool {
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        device.as_str(),
        "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
    ) || device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn strip_iso(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    extension.eq_ignore_ascii_case("iso").then_some(stem)
}

/// Validate a complete output leaf. A manually edited name is never rewritten here.
pub fn validate_filename(name: &str) -> Result<(), String> {
    if name.chars().any(forbidden) {
        return Err(
            "Enter a file name without a path, control characters or < > : \" / \\ | ? *.".into(),
        );
    }
    if name.encode_utf16().count() > 255 {
        return Err("The file name exceeds 255 UTF-16 units including .iso.".into());
    }
    let base = strip_iso(name).ok_or("The file name must end in .iso.")?;
    if base.trim_matches([' ', '.']).is_empty() {
        return Err("Enter a file name before .iso.".into());
    }
    if strip_iso(base).is_some() {
        return Err("Use only one .iso extension.".into());
    }
    if reserved(name) {
        return Err("The file name is a reserved Windows device name.".into());
    }
    Ok(())
}

/// Produce an editable suggestion. An empty result signals that a name is needed.
pub fn suggest_filename(title: &str) -> String {
    let mut text = String::new();
    let mut separated = false;
    for c in title.chars() {
        if forbidden(c) && !c.is_whitespace() {
            if !separated {
                text.push_str(" - ");
            }
            separated = true;
        } else {
            text.push(c);
            if !c.is_whitespace() {
                separated = false;
            }
        }
    }
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut stem = compact.trim_end_matches(['.', ' ']);
    let mut units = 0usize;
    for (i, c) in stem.char_indices() {
        units += c.len_utf16();
        if units > 251 {
            stem = &stem[..i];
            break;
        }
    }
    loop {
        stem = stem.trim_end_matches(['.', ' ']);
        match strip_iso(stem) {
            Some(shorter) => stem = shorter,
            None => break,
        }
    }
    if stem.is_empty() {
        return String::new();
    }
    if reserved(stem) {
        // A leading underscore also protects a device name with another extension.
        let mut escaped = format!("_{stem}");
        while escaped.encode_utf16().count() > 251 {
            escaped.pop();
        }
        return suggest_filename(&escaped);
    }
    format!("{stem}.iso")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_leaf_does_not_change_the_title() {
        assert_eq!(
            suggest_filename("North-Star: Open Horizons - 4K Ultra HD"),
            "North-Star - Open Horizons - 4K Ultra HD.iso"
        );
        assert_eq!(
            suggest_filename("  测试?*中文.iso.ISO.  "),
            "测试 - 中文.iso"
        );
        assert_eq!(suggest_filename(""), "");
        assert_eq!(suggest_filename("CON.txt"), "_CON.txt.iso");
        let long = "🎞".repeat(150);
        let suggested = suggest_filename(&long);
        assert_eq!(suggested.encode_utf16().count(), 254);
        validate_filename(&suggested).unwrap();
    }

    #[test]
    fn manual_leaves_are_not_paths() {
        for name in [
            "",
            " .iso",
            "...iso",
            "x.iso.ISO",
            "clip",
            "foo.iso ",
            "a\0.iso",
            "x:y.iso",
            "x*/y.iso",
            "a\\b.iso",
            "aux.iso",
            "Com².iso",
            "LPT1.test.iso",
            "nul .iso",
            "conin$.iso",
        ] {
            assert!(validate_filename(name).is_err(), "{name}");
        }
        for name in [
            "蓝光 [1].iso",
            "NULa.iso",
            "COM10.iso",
            "x.ISO",
            "Why & How.iso",
        ] {
            validate_filename(name).unwrap();
        }
    }
}
