//! Text of a PDF, as one line per text operation: `page<TAB>x<TAB>y<TAB>text`,
//! in the order of the content stream.

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::HashSet;

/// One line of [`text`]. `y` grows upwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Word<'a> {
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub text: &'a str,
}

/// The words in the output of [`text`]; nothing for any other content.
pub fn words(content: &str) -> Vec<Word<'_>> {
    content
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t');
            Some(Word {
                page: fields.next()?.parse().ok()?,
                x: fields.next()?.parse().ok()?,
                y: fields.next()?.parse().ok()?,
                text: fields.next()?,
            })
        })
        .collect()
}

/// Release builds abort on a panic, so nothing here may index or unwrap.
pub fn text(bytes: &[u8]) -> Result<String, String> {
    let document = Document::load_mem(bytes).map_err(|e| format!("unreadable PDF: {e}"))?;
    if document.is_encrypted() && document.encryption_state.is_none() {
        return Err("the PDF is encrypted".into());
    }
    let pages = document
        .get_pages()
        .into_iter()
        .map(|(number, id)| page_text(&document, number, id))
        .collect::<Result<Vec<_>, _>>()?;
    let text = pages.concat();
    if text.is_empty() {
        return Err("the PDF has no text (is it a scan?)".into());
    }
    Ok(text)
}

fn page_text(document: &Document, page: u32, id: ObjectId) -> Result<String, String> {
    let broken = |e: lopdf::Error| format!("unreadable PDF page {page}: {e}");
    let content = document.get_page_content(id).map_err(broken)?;
    let (own, inherited) = document.get_page_resources(id).map_err(broken)?;
    let inherited = inherited
        .into_iter()
        .filter_map(|id| document.get_dictionary(id).ok());
    let resources: Vec<&Dictionary> = own.into_iter().chain(inherited).collect();
    let mut out = String::new();
    content_text(
        document,
        page,
        &resources,
        &content,
        &mut HashSet::new(),
        &mut out,
    )
    .map_err(|e| format!("unreadable PDF page {page}: {e}"))?;
    Ok(out)
}

/// The resource `name` of a `kind` such as `Font`, in the first dictionary that has it.
fn resource<'a>(
    document: &'a Document,
    resources: &[&'a Dictionary],
    kind: &[u8],
    name: &[u8],
) -> Option<&'a Object> {
    resources.iter().find_map(|r| {
        let all = document.get_dict_in_dict(r, kind).ok()?;
        Some(document.dereference(all.get(name).ok()?).ok()?.1)
    })
}

/// Appends the text of a page or of a form drawn on it. Each form is read once
/// per page (`seen`), so a form that draws itself doesn't loop.
fn content_text<'a>(
    document: &'a Document,
    page: u32,
    resources: &[&'a Dictionary],
    content: &[u8],
    seen: &mut HashSet<*const Object>,
    out: &mut String,
) -> Result<(), String> {
    let operations = Content::decode_strict(&without_inline_images(content)?)
        .map_err(|e| e.to_string())?
        .operations;
    let mut font: Option<&Dictionary> = None;
    let mut leading = 0.0;
    // The line matrix: a b c d x y.
    let mut line = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let moved = |[a, b, c, d, x, y]: [f32; 6], right: f32, up: f32| {
        [a, b, c, d, x + right * a + up * c, y + right * b + up * d]
    };
    for operation in &operations {
        let numbers: Vec<f32> = operation
            .operands
            .iter()
            .filter_map(|o| o.as_float().ok())
            .collect();
        let name = operation.operands.first().and_then(|o| o.as_name().ok());
        match (operation.operator.as_str(), &numbers[..]) {
            ("BT", _) => line = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            ("Tf", _) => {
                font = name
                    .and_then(|n| resource(document, resources, b"Font", n))
                    .and_then(|f| f.as_dict().ok());
            }
            // shortcut: positions in a form ignore where it is drawn (`cm`); follow it when an importer needs one.
            ("Do", _) => {
                let form = name
                    .and_then(|n| resource(document, resources, b"XObject", n))
                    .filter(|x| seen.insert(*x))
                    .and_then(|x| x.as_stream().ok())
                    .filter(|x| {
                        matches!(
                            x.dict.get(b"Subtype").and_then(Object::as_name),
                            Ok(b"Form")
                        )
                    });
                if let Some(form) = form {
                    let content = form.get_plain_content().map_err(|e| e.to_string())?;
                    let own = document.get_dict_in_dict(&form.dict, b"Resources").ok();
                    let resources: Vec<_> = own.into_iter().chain(resources.to_vec()).collect();
                    content_text(document, page, &resources, &content, seen, out)?;
                }
            }
            ("TL", &[l]) => leading = l,
            ("Tm", &[a, b, c, d, x, y]) => line = [a, b, c, d, x, y],
            ("Td", &[right, up]) => line = moved(line, right, up),
            ("TD", &[right, up]) => {
                leading = -up;
                line = moved(line, right, up);
            }
            ("T*" | "'" | "\"", _) => line = moved(line, 0.0, -leading),
            _ => {}
        }
        if !matches!(operation.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
            continue;
        }
        let shown: String = operation
            .operands
            .iter()
            .flat_map(|o| match o {
                Object::Array(parts) => parts.iter().collect(),
                other => vec![other],
            })
            .filter_map(|o| o.as_str().ok())
            .map(|bytes| decode(document, font, bytes))
            .collect::<String>()
            .chars()
            .filter(|c| !c.is_control())
            .map(|c| match c {
                '\u{2018}' | '\u{2019}' => '\'',
                '\u{a0}' | '\u{202f}' => ' ',
                other => other,
            })
            .collect();
        if !shown.trim().is_empty() {
            let [.., x, y] = line;
            *out += &format!("{page}\t{x:.1}\t{y:.1}\t{shown}\n");
        }
    }
    Ok(())
}

fn decode(document: &Document, font: Option<&Dictionary>, bytes: &[u8]) -> String {
    font.and_then(|f| f.get_font_encoding(document).ok())
        .and_then(|encoding| Document::decode_text(&encoding, bytes).ok())
        .unwrap_or_else(|| bytes.iter().map(|&b| char::from(b)).collect())
}

fn is_regular(byte: &u8) -> bool {
    !byte.is_ascii_whitespace() && *byte != 0 && !b"()<>[]{}/%".contains(byte)
}

/// Splits the first token off: a string, a comment, a name, a word, or a single byte.
fn token(content: &[u8]) -> (&[u8], &[u8]) {
    let word = |from: usize| {
        let rest = content.iter().skip(from);
        from + rest.take_while(|b| is_regular(b)).count()
    };
    let length = match content.first() {
        Some(b'(') => string_length(content),
        Some(b'%') => content
            .iter()
            .take_while(|b| !matches!(b, b'\r' | b'\n'))
            .count(),
        Some(b'/') => word(1),
        _ => word(0).max(1),
    };
    content.split_at(length.min(content.len()))
}

/// Length of the `(string)` at the start: parentheses nest, `\` escapes one byte.
fn string_length(content: &[u8]) -> usize {
    let mut depth = 0;
    let mut escaped = false;
    for (i, byte) in content.iter().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'(' => depth += 1,
            b')' if depth == 1 => return i + 1,
            b')' => depth -= 1,
            _ => {}
        }
    }
    content.len()
}

/// The content without its `BI … ID … EI` images, which lopdf stops or panics at.
fn without_inline_images(content: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(content.len());
    let mut rest = content;
    while !rest.is_empty() {
        let (first, after) = token(rest);
        rest = if first == b"BI" {
            after_inline_image(after)?
        } else {
            out.extend_from_slice(first);
            after
        };
    }
    Ok(out)
}

/// What follows the inline image whose dictionary starts `content`. The data
/// can contain `EI`, so its length is computed instead of searching for the end.
fn after_inline_image(content: &[u8]) -> Result<&[u8], String> {
    let mut header = vec![];
    let mut rest = content;
    loop {
        let (first, after) = token(rest);
        rest = after;
        match first {
            b"" => return Err("unfinished inline image".into()),
            b"ID" => break,
            [b] if b.is_ascii_whitespace() => {}
            other => header.push(other),
        }
    }
    let value = |short: &[u8], long: &[u8]| {
        let key = header.iter().position(|t| *t == short || *t == long)?;
        header.get(key + 1).copied()
    };
    let number = |short: &[u8], long: &[u8]| -> Option<usize> {
        std::str::from_utf8(value(short, long)?).ok()?.parse().ok()
    };
    let one_bit = number(b"/BPC", b"/BitsPerComponent") == Some(1)
        || value(b"/IM", b"/ImageMask") == Some(b"true");
    let one_component = matches!(
        value(b"/CS", b"/ColorSpace"),
        None | Some(b"/G" | b"/DeviceGray" | b"[")
    );
    let uncompressed = value(b"/F", b"/Filter").is_none();
    let size = number(b"/W", b"/Width")
        .zip(number(b"/H", b"/Height"))
        .and_then(|(width, height)| width.div_ceil(8).checked_mul(height))
        .filter(|_| one_bit && one_component && uncompressed)
        .ok_or("unsupported inline image")?;
    // One whitespace byte separates `ID` from the data.
    let data_end = size.checked_add(1).ok_or("unsupported inline image")?;
    let end = rest.get(data_end..).ok_or("unfinished inline image")?;
    match token(end.trim_ascii_start()) {
        (b"EI", after) => Ok(after),
        _ => Err("unsupported inline image".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STUB: &str = "tests/fixtures/Pay Date 2026-03-16.pdf";

    #[test]
    fn reads_past_inline_images() {
        // The fixture's image data contains `EI` and an unclosed parenthesis.
        let text = text(&std::fs::read(STUB).unwrap()).unwrap();
        let words = words(&text);
        let find = |text: &str| words.iter().find(|w| w.text == text).unwrap();
        // After the image, from a Latin-1 font.
        let tax = find("Québec");
        assert_eq!((tax.page, tax.y), (1, 461.3));
        // In a form drawn on the page.
        assert_eq!(find("ADP,").x, 542.2);
    }

    #[test]
    fn finds_the_end_of_inline_images() {
        let strip = |content: &[u8]| without_inline_images(content);
        assert_eq!(
            strip(b"(BI \\) ID) Tj BI /W 9/H 2 /BPC 1 ID \nEI EI Q /BI gs").unwrap(),
            b"(BI \\) ID) Tj  Q /BI gs"
        );
        for refused in [
            &b"BI /W 9 /H 2 /BPC 8 ID \nEI EI"[..],
            b"BI /W 9 /H 2 /BPC 1 /CS /RGB ID \nEI EI",
            b"BI /W 9 /H 2 /BPC 1 /F /Fl ID \nEI EI",
            b"BI /W 9 /H 1 /BPC 1 ID \nEI EI",
            b"BI /W 99999999999 /H 99999999999 /BPC 1 ID x EI",
            b"BI /W 9 /H 99 /BPC 1 ID x EI",
            b"BI /W 9",
        ] {
            assert!(strip(refused).is_err());
        }
    }

    #[test]
    fn follows_text_positions() {
        let mut out = String::new();
        let content = b"BT 14 TL 2 0 0 2 10 100 Tm (a) Tj 5 -10 Td [(b\\222) -20 (c)] TJ \
                        0 -3 TD (d) Tj T* (e) Tj (f) ' ET BT (\\240) Tj (g) Tj ET";
        let document = Document::new();
        content_text(&document, 7, &[], content, &mut HashSet::new(), &mut out).unwrap();
        let read: Vec<_> = words(&out)
            .iter()
            .map(|w| (w.x, w.y, w.text))
            .map(|(x, y, text)| format!("{x} {y} {text}"))
            .collect();
        assert_eq!(
            read,
            [
                "10 100 a", "20 80 bc", "20 74 d", "20 68 e", "20 62 f", "0 0 g"
            ]
        );
    }

    #[test]
    fn broken_files_are_errors() {
        let bytes = std::fs::read(STUB).unwrap();
        for length in (0..bytes.len() - 100).step_by(50) {
            assert!(text(&bytes[..length]).is_err(), "{length} bytes");
        }
        assert!(text(b"a,b\n1,2\n").is_err());
        assert!(text(b"%PDF-1.4\n%%EOF").is_err());
    }
}
