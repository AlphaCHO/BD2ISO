//! Bounded XML reader for the four-element BDMT disc-title path. DTDs,
//! custom entities and all file or network references are deliberately unsupported.
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_TITLE: usize = 4096;
const LIB: &str = "urn:BDA:bdmv;disclib";
const INFO: &str = "urn:BDA:bdmv;discinfo";
const TITLE_PATH: [(&str, &str); 4] = [
    (LIB, "disclib"),
    (INFO, "discinfo"),
    (INFO, "title"),
    (INFO, "name"),
];
type XmlResult<T> = Result<T, &'static str>;

pub(super) fn read_title(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Do not follow a link swapped in between enumeration and reading XML.
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || crate::scan::linked(&metadata) {
        return Err("Expected an ordinary metadata file.".into());
    }
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Metadata exceeds 2 MiB.".into());
    }
    let xml = decode(&bytes)?;
    parse(&xml).map_err(String::from)
}

fn decode(bytes: &[u8]) -> XmlResult<String> {
    let (payload, little) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, true),
        [0xfe, 0xff, rest @ ..] => (rest, false),
        [b'<', 0, ..] => (bytes, true),
        [0, b'<', ..] => (bytes, false),
        _ => {
            let text = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            return std::str::from_utf8(text)
                .map(str::to_owned)
                .map_err(|_| "Invalid UTF-8.");
        }
    };
    let (pairs, trailing) = payload.as_chunks::<2>();
    if !trailing.is_empty() {
        return Err("Truncated UTF-16.");
    }
    let units: Vec<_> = pairs
        .iter()
        .map(|&unit| {
            if little {
                u16::from_le_bytes(unit)
            } else {
                u16::from_be_bytes(unit)
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|_| "Invalid UTF-16.")
}

fn legal(c: char) -> bool {
    matches!(c, '\t'|'\r'|'\n'|'\u{20}'..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..='\u{10ffff}')
}

fn unescape(mut text: &str) -> XmlResult<String> {
    let mut result = String::with_capacity(text.len());
    while let Some((plain, rest)) = text.split_once('&') {
        result.push_str(plain);
        let (code, tail) = rest.split_once(';').ok_or("Missing entity terminator.")?;
        let c = match code {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let digits = code.strip_prefix('#').ok_or("Unsupported XML entity.")?;
                let (digits, radix) = digits
                    .strip_prefix('x')
                    .map_or((digits, 10), |hex| (hex, 16));
                if digits.starts_with('+') {
                    return Err("Invalid XML character reference.");
                }
                u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                    .filter(|c| legal(*c))
                    .ok_or("Invalid XML character reference.")?
            }
        };
        result.push(c);
        text = tail;
    }
    result.push_str(text);
    Ok(result)
}

fn take_until<'a>(input: &mut &'a str, delim: &str) -> XmlResult<&'a str> {
    let (value, rest) = input
        .split_once(delim)
        .ok_or("Unterminated XML construct.")?;
    *input = rest;
    Ok(value)
}

fn name<'a>(input: &mut &'a str) -> XmlResult<&'a str> {
    let end = input
        .find(|c: char| c.is_whitespace() || matches!(c, '=' | '/' | '>'))
        .unwrap_or(input.len());
    let (name, rest) = input.split_at(end);
    let valid = name.split(':').all(|part| {
        let mut chars = part.chars();
        chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
            && chars.all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    });
    if !valid || name.matches(':').count() > 1 {
        return Err("Invalid XML name.");
    }
    *input = rest;
    Ok(name)
}

struct Frame<'a> {
    name: &'a str,
    namespaces: Vec<(&'a str, String)>,
    on_path: bool,
}

fn start<'a>(input: &mut &'a str, stack: &[Frame<'a>]) -> XmlResult<(Frame<'a>, bool)> {
    let tag = name(input)?;
    let mut fields = std::collections::HashSet::new();
    let mut namespaces = Vec::new();
    let empty = loop {
        let trimmed = input.trim_start();
        if let Some(next) = trimmed.strip_prefix("/>") {
            *input = next;
            break true;
        }
        if let Some(next) = trimmed.strip_prefix('>') {
            *input = next;
            break false;
        }
        if trimmed.len() == input.len() || fields.len() >= 128 {
            return Err("Invalid or excessive XML attributes.");
        }
        *input = trimmed;
        let key = name(input)?;
        if !fields.insert(key) {
            return Err("Duplicate XML attribute.");
        }
        *input = input
            .trim_start()
            .strip_prefix('=')
            .ok_or("Missing attribute value.")?
            .trim_start();
        let quote = match input.as_bytes().first() {
            Some(b'\'') => "'",
            Some(b'"') => "\"",
            _ => return Err("Unquoted XML attribute."),
        };
        *input = &input[1..];
        let raw = take_until(input, quote)?;
        if raw.contains('<') {
            return Err("Invalid XML attribute.");
        }
        let value = unescape(raw)?;
        if key == "xmlns" {
            namespaces.push(("", value));
        } else if let Some(prefix) = key.strip_prefix("xmlns:") {
            if value.is_empty() {
                return Err("Empty XML namespace.");
            }
            namespaces.push((prefix, value));
        }
    };
    let (prefix, local) = tag.split_once(':').unwrap_or(("", tag));
    let uri = namespaces
        .iter()
        .chain(stack.iter().rev().flat_map(|frame| frame.namespaces.iter()))
        .find(|(p, _)| *p == prefix)
        .map(|(_, uri)| uri.as_str())
        .unwrap_or_default();
    if !prefix.is_empty() && uri.is_empty() {
        return Err("Undeclared XML namespace.");
    }
    let on_path = stack.last().is_none_or(|frame| frame.on_path)
        && TITLE_PATH.get(stack.len()) == Some(&(uri, local));
    Ok((
        Frame {
            name: tag,
            namespaces,
            on_path,
        },
        empty,
    ))
}

fn parse(mut xml: &str) -> XmlResult<String> {
    if !xml.chars().all(legal) {
        return Err("Illegal XML character.");
    }
    let mut stack: Vec<Frame<'_>> = Vec::new();
    let mut root_seen = false;
    let mut candidate = String::new();
    let mut title = None;
    while !xml.is_empty() {
        let in_title = stack.len() == TITLE_PATH.len() && stack.last().is_some_and(|f| f.on_path);
        let content = if let Some(rest) = xml.strip_prefix("<!--") {
            xml = rest;
            if take_until(&mut xml, "-->")?.contains("--") {
                return Err("Invalid XML comment.");
            }
            continue;
        } else if let Some(rest) = xml.strip_prefix("<?") {
            xml = rest;
            take_until(&mut xml, "?>")?;
            continue;
        } else if let Some(rest) = xml.strip_prefix("<![CDATA[") {
            if stack.is_empty() {
                return Err("CDATA outside the root.");
            }
            xml = rest;
            take_until(&mut xml, "]]>")?.to_string()
        } else if xml.starts_with("<!") {
            return Err("DTDs and XML declarations other than the prolog are not supported.");
        } else if let Some(rest) = xml.strip_prefix("</") {
            xml = rest;
            let end = name(&mut xml)?;
            xml = xml
                .trim_start()
                .strip_prefix('>')
                .ok_or("Malformed closing tag.")?;
            if stack.pop().is_none_or(|frame| frame.name != end) {
                return Err("Mismatched XML closing tag.");
            }
            if in_title {
                if title.is_none() && !candidate.trim().is_empty() {
                    title = Some(candidate.trim().to_string());
                }
                candidate.clear();
            }
            continue;
        } else if let Some(rest) = xml.strip_prefix('<') {
            if stack.is_empty() {
                if root_seen {
                    return Err("Multiple XML roots.");
                }
                root_seen = true;
            }
            if stack.len() >= MAX_DEPTH {
                return Err("XML nesting limit exceeded.");
            }
            if in_title {
                return Err("Expected plain disc title text.");
            }
            xml = rest;
            let (frame, empty) = start(&mut xml, &stack)?;
            if !empty {
                stack.push(frame);
            }
            continue;
        } else {
            let end = xml.find('<').unwrap_or(xml.len());
            let (text, rest) = xml.split_at(end);
            xml = rest;
            if stack.is_empty() && !text.trim().is_empty() {
                return Err("Text outside the XML root.");
            }
            if text.contains("]]>") {
                return Err("Unexpected CDATA terminator.");
            }
            unescape(text)?
        };
        if in_title {
            if candidate.len() + content.len() > MAX_TITLE {
                return Err("Disc title exceeds 4096 bytes.");
            }
            candidate.push_str(&content);
        }
    }
    if !stack.is_empty() {
        return Err("Unclosed XML element.");
    }
    title.ok_or("No disc title in BDMT metadata.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(name: &str) -> String {
        format!(
            "<?xml version='1.0'?><disclib xmlns='{LIB}' xmlns:z='{INFO}'>\
              <z:discinfo><z:title><z:titleName>Episode</z:titleName>\
              <z:name xml:lang='eng'>{name}</z:name></z:title></z:discinfo></disclib>"
        )
    }

    #[test]
    fn resolves_namespace_scopes_and_skips_episode_names() {
        let xml = document("A &amp; B<!-- comment --><![CDATA[ <Disc>]]> &#x34;&#75;");
        assert_eq!(parse(&xml).unwrap(), "A & B <Disc> 4K");
        assert!(parse(&xml.replace(INFO, "urn:not-discinfo")).is_err());
        assert!(parse(&xml.replace("z:name xml:", "z:name xmlns:z='wrong' xml:")).is_err());
        assert!(parse(&document("  ")).is_err());
        let xml = format!(
            "<b:disclib xmlns:b='{LIB}'><discinfo xmlns='{INFO}'><title>\
            <name>\n中文</name></title></discinfo></b:disclib>"
        );
        assert_eq!(parse(&xml).unwrap(), "中文");
    }

    #[test]
    fn utf8_and_utf16_with_and_without_bom() {
        let xml = document("示例");
        for endian in [u16::to_le_bytes, u16::to_be_bytes] {
            let words: Vec<_> = format!("\u{feff}{xml}")
                .encode_utf16()
                .flat_map(endian)
                .collect();
            assert_eq!(decode(&words).unwrap(), xml);
            assert_eq!(decode(&words[2..]).unwrap(), xml);
            assert!(decode(&words[..words.len() - 1]).is_err());
        }
        assert_eq!(decode(format!("\u{feff}{xml}").as_bytes()).unwrap(), xml);
        assert!(decode(&[0xff, 0xfe, 0, 0xd8]).is_err());
        assert!(decode(&[0x80]).is_err());
    }

    #[test]
    fn rejects_unsafe_oversized_and_malformed_input() {
        let valid = document("Example");
        for bad in [
            format!("<!DOCTYPE a [{valid}]>{valid}"),
            document("&external;"),
            document("&#0;"),
            document("&#xDFFF;"),
            document("&#1114112;"),
            document("<bad>"),
            valid.replace("</disclib>", "</wrong>"),
            valid.replace("</disclib>", ""),
            format!("{valid}{valid}"),
            " <unclosed".to_owned(),
            format!("{}{valid}{}", "<n>".repeat(80), "</n>".repeat(80)),
            document(&"x".repeat(MAX_TITLE + 1)),
        ] {
            assert!(parse(&bad).is_err());
        }
    }
}
