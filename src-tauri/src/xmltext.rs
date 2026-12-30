//! Turn the bytes of a package's XML file into text (FR-ING-03, FR-VAL-01).
//!
//! XML 1.0 §4.3.3 requires every XML processor to read UTF-8 and UTF-16, so
//! Conformica reads both. The encoding is told by the byte order mark, or, for
//! UTF-16 without one, by the zero byte next to the first `<` (XML 1.0
//! Appendix F). Everything else is read as UTF-8, the default §4.3.3 gives an
//! entity with neither a byte order mark nor an encoding declaration.
//!
//! Decoding is lenient on purpose: a file is read whenever its bytes tell the
//! encoding. Whether the encoding declaration agrees is a separate question,
//! answered by [`declaration_mismatch`], so the caller can report it and still
//! check the rest of the manifest.

/// The encoding a file's bytes were read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16 (little-endian)",
            Encoding::Utf16Be => "UTF-16 (big-endian)",
        }
    }
}

/// A decoded XML file: its text without the byte order mark, the encoding it was
/// read in, and whether it began with a byte order mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlText {
    pub text: String,
    pub encoding: Encoding,
    pub bom: bool,
}

/// Decode `bytes` as XML text. `complete` is false when `bytes` is only the
/// start of the file (a capped read): a character cut off at the end is then
/// dropped instead of failing the read. The error says why the bytes are not
/// text in the encoding they were read in.
pub fn decode(bytes: &[u8], complete: bool) -> Result<XmlText, String> {
    // UTF-32 first: its little-endian byte order mark begins like UTF-16's.
    // Appendix F lists these four-byte patterns; XML doesn't require UTF-32.
    if let [0xFF, 0xFE, 0x00, 0x00, ..]
    | [0x00, 0x00, 0xFE, 0xFF, ..]
    | [0x3C, 0x00, 0x00, 0x00, ..]
    | [0x00, 0x00, 0x00, 0x3C, ..] = bytes
    {
        return Err("it looks like UTF-32, which XML doesn't require parsers to read".to_string());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return utf8(rest, complete, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, Encoding::Utf16Le, complete, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, Encoding::Utf16Be, complete, true);
    }
    // No byte order mark. XML allows no zero character, so a zero byte next to
    // the first `<` can only be UTF-16 (Appendix F lists `3C 00 3F 00` and
    // `00 3C 00 3F` for a declaration; any element start looks the same).
    match bytes {
        [0x3C, 0x00, ..] => utf16(bytes, Encoding::Utf16Le, complete, false),
        [0x00, 0x3C, ..] => utf16(bytes, Encoding::Utf16Be, complete, false),
        _ => utf8(bytes, complete, false),
    }
}

fn utf8(bytes: &[u8], complete: bool, bom: bool) -> Result<XmlText, String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        // `error_len() == None` means the bytes end in the middle of a character.
        Err(err) if !complete && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).expect("valid up to here")
        }
        Err(err) => {
            return Err(format!(
                "it is not valid UTF-8 (invalid byte at offset {})",
                err.valid_up_to() + usize::from(bom) * 3
            ))
        }
    };
    Ok(XmlText {
        text: text.to_string(),
        encoding: Encoding::Utf8,
        bom,
    })
}

fn utf16(bytes: &[u8], encoding: Encoding, complete: bool, bom: bool) -> Result<XmlText, String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() && complete {
        return Err(format!(
            "it looks like {} but has an odd number of bytes",
            encoding.label()
        ));
    }
    let mut units: Vec<u16> = pairs
        .iter()
        .map(|p| match encoding {
            Encoding::Utf16Be => u16::from_be_bytes(*p),
            _ => u16::from_le_bytes(*p),
        })
        .collect();
    // A capped read can stop between the two halves of a surrogate pair.
    if !complete && units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        units.pop();
    }
    match String::from_utf16(&units) {
        Ok(text) => Ok(XmlText {
            text,
            encoding,
            bom,
        }),
        Err(_) => Err(format!(
            "it looks like {} but contains a broken surrogate pair",
            encoding.label()
        )),
    }
}

/// The value of `encoding` in the XML declaration at the start of `text`, if
/// there is a declaration and it names one.
pub fn declared_encoding(text: &str) -> Option<&str> {
    // A second byte order mark, which parsers skip too.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let rest = text.strip_prefix("<?xml")?;
    if !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    let decl = &rest[..rest.find("?>")?];
    let mut at = 0;
    while let Some(found) = decl[at..].find("encoding") {
        let start = at + found;
        at = start + "encoding".len();
        // Must be a whole name: preceded by white space.
        if !decl[..start].ends_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let value = decl[at..].trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|q| *q == '"' || *q == '\'')?;
        let value = &value[1..];
        return Some(&value[..value.find(quote)?]);
    }
    None
}

/// Why the encoding declaration of `xml` contradicts the encoding its bytes were
/// read in, or `None` when they agree. Each case is a fatal error under XML 1.0
/// §4.3.3: a declaration naming an encoding other than the one used, or UTF-16
/// with neither a byte order mark nor a declaration (an entity with neither must
/// be UTF-8). A UTF-8 file that declares an ASCII-based single-byte encoding is
/// not checked: its bytes can't tell the two apart.
///
/// Missing byte order marks on a file that declares UTF-16 are let through:
/// common parsers read such files, and only a contradiction is reported. Names
/// count as UTF-16 when IANA registers them for it (aliases included, as §4.3.3
/// asks) or common parsers accept them (`UTF16`, `UCS2`).
pub fn declaration_mismatch(xml: &XmlText) -> Option<String> {
    let declared = declared_encoding(&xml.text);
    let name = declared.map(|d| d.trim().to_ascii_uppercase());
    let utf16_family = |n: &str| {
        matches!(
            n,
            "UTF-16"
                | "UTF-16LE"
                | "UTF-16BE"
                | "UTF16"
                | "UCS-2"
                | "UCS2"
                | "ISO-10646-UCS-2"
                | "CSUNICODE"
                | "CSUTF16"
                | "CSUTF16LE"
                | "CSUTF16BE"
        )
    };
    // Encodings whose `<?xml` doesn't look like UTF-8's `3C 3F 78 6D` either.
    let utf32_family = |n: &str| {
        matches!(
            n,
            "UTF-32" | "UTF-32LE" | "UTF-32BE" | "UCS-4" | "ISO-10646-UCS-4" | "CSUCS4" | "CSUTF32"
        )
    };
    match (xml.encoding, name.as_deref()) {
        (Encoding::Utf8, Some(n)) if utf16_family(n) || utf32_family(n) => Some(format!(
            "its XML declaration says encoding=\"{}\", but the file is UTF-8",
            declared.unwrap_or_default()
        )),
        (Encoding::Utf8, _) => None,
        (_, None) if !xml.bom => Some(format!(
            "the file is {} without a byte order mark and has no encoding declaration, \
             so XML parsers must read it as UTF-8",
            xml.encoding.label()
        )),
        (_, None) => None,
        (Encoding::Utf16Le, Some("UTF-16BE" | "CSUTF16BE"))
        | (Encoding::Utf16Be, Some("UTF-16LE" | "CSUTF16LE")) => Some(format!(
            "its XML declaration says encoding=\"{}\", but the file is {}",
            declared.unwrap_or_default(),
            xml.encoding.label()
        )),
        (_, Some(n)) if utf16_family(n) => None,
        (_, Some(_)) => Some(format!(
            "its XML declaration says encoding=\"{}\", but the file is {}",
            declared.unwrap_or_default(),
            xml.encoding.label()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16le(s: &str, bom: bool) -> Vec<u8> {
        let mut out = if bom { vec![0xFF, 0xFE] } else { vec![] };
        for unit in s.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    fn utf16be(s: &str, bom: bool) -> Vec<u8> {
        let mut out = if bom { vec![0xFE, 0xFF] } else { vec![] };
        for unit in s.encode_utf16() {
            out.extend_from_slice(&unit.to_be_bytes());
        }
        out
    }

    const DOC: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<manifest>Ünïcödé 𝄞</manifest>";

    #[test]
    fn reads_utf16_with_either_byte_order_mark() {
        for (bytes, enc) in [
            (utf16le(DOC, true), Encoding::Utf16Le),
            (utf16be(DOC, true), Encoding::Utf16Be),
        ] {
            let xml = decode(&bytes, true).unwrap();
            assert_eq!(xml.text, DOC, "{enc:?}");
            assert_eq!(xml.encoding, enc);
            assert!(xml.bom);
            assert_eq!(declaration_mismatch(&xml), None);
        }
    }

    #[test]
    fn reads_utf8_with_and_without_bom_and_strips_the_bom() {
        let plain = decode(b"<manifest/>", true).unwrap();
        assert_eq!(
            (plain.text.as_str(), plain.encoding, plain.bom),
            ("<manifest/>", Encoding::Utf8, false)
        );
        let bom = decode(b"\xEF\xBB\xBF<manifest/>", true).unwrap();
        assert_eq!(
            (bom.text.as_str(), bom.encoding, bom.bom),
            ("<manifest/>", Encoding::Utf8, true)
        );
    }

    #[test]
    fn reads_utf16_without_bom_from_the_zero_byte() {
        let le = decode(
            &utf16le("<?xml version='1.0' encoding='UTF-16LE'?><a/>", false),
            true,
        )
        .unwrap();
        assert_eq!(le.encoding, Encoding::Utf16Le);
        assert!(!le.bom);
        assert_eq!(declaration_mismatch(&le), None);
        let be = decode(&utf16be("<a/>", false), true).unwrap();
        assert_eq!((be.text.as_str(), be.encoding), ("<a/>", Encoding::Utf16Be));
    }

    #[test]
    fn undecodable_bytes_are_an_error_that_says_why() {
        let err = decode(b"<a>\xFF</a>", true).unwrap_err();
        assert!(err.contains("not valid UTF-8"), "{err}");
        let mut odd = utf16le("<a/>", true);
        odd.push(0x20);
        assert!(decode(&odd, true)
            .unwrap_err()
            .contains("odd number of bytes"));
        let mut lone = vec![0xFF, 0xFE];
        lone.extend_from_slice(&0xD800u16.to_le_bytes());
        lone.extend_from_slice(&u16::from(b'a').to_le_bytes());
        assert!(decode(&lone, true).unwrap_err().contains("surrogate"));
    }

    #[test]
    fn utf32_is_refused_with_its_name_not_misread_as_utf16() {
        let utf32 = |s: &str, bom: &[u8], be: bool| {
            let mut out = bom.to_vec();
            for c in s.chars() {
                let c = c as u32;
                out.extend_from_slice(&if be { c.to_be_bytes() } else { c.to_le_bytes() });
            }
            out
        };
        for bytes in [
            utf32("<a/>", &[0xFF, 0xFE, 0, 0], false),
            utf32("<a/>", &[], false),
            utf32("<a/>", &[0, 0, 0xFE, 0xFF], true),
            utf32("<a/>", &[], true),
        ] {
            let err = decode(&bytes, true).unwrap_err();
            assert!(err.contains("UTF-32"), "{err}");
        }
    }

    #[test]
    fn a_capped_read_drops_a_character_cut_off_at_the_end() {
        // UTF-8: "é" is two bytes; keep only its first.
        let cut = decode(b"<a>\xC3", false).unwrap();
        assert_eq!(cut.text, "<a>");
        assert!(decode(b"<a>\xC3", true).is_err());
        // UTF-16: the high half of a surrogate pair, and an odd last byte.
        let full = utf16le("<a>𝄞", true);
        let cut = decode(&full[..full.len() - 2], false).unwrap();
        assert_eq!(cut.text, "<a>");
        let cut = decode(&full[..full.len() - 1], false).unwrap();
        assert_eq!(cut.text, "<a>");
    }

    #[test]
    fn declared_encoding_reads_the_declaration_only() {
        assert_eq!(
            declared_encoding("<?xml version=\"1.0\" encoding=\"utf-8\"?><a/>"),
            Some("utf-8")
        );
        assert_eq!(
            declared_encoding("<?xml version='1.0' encoding = 'UTF-16' standalone='no'?>"),
            Some("UTF-16")
        );
        assert_eq!(
            declared_encoding("<?xml version=\"1.0\"?><a encoding=\"x\"/>"),
            None
        );
        assert_eq!(declared_encoding("<a/>"), None);
        assert_eq!(declared_encoding("<?xml-stylesheet encoding='x'?>"), None);
        assert_eq!(
            declared_encoding("<?xml version='1.0' myencoding='x' encoding='UTF-8'?>"),
            Some("UTF-8")
        );
    }

    #[test]
    fn a_declaration_that_contradicts_the_bytes_is_a_mismatch() {
        // The common case: saved as "Unicode" in an editor, declaration left as UTF-8.
        let notepad = decode(
            &utf16le("<?xml version=\"1.0\" encoding=\"UTF-8\"?><a/>", true),
            true,
        )
        .unwrap();
        let why = declaration_mismatch(&notepad).unwrap();
        assert!(
            why.contains("encoding=\"UTF-8\"") && why.contains("UTF-16"),
            "{why}"
        );
        // UTF-8 bytes that claim UTF-16.
        let claims = decode(b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><a/>", true).unwrap();
        assert!(declaration_mismatch(&claims)
            .unwrap()
            .contains("the file is UTF-8"));
        // Byte order named wrongly.
        let wrong = decode(
            &utf16le("<?xml version='1.0' encoding='UTF-16BE'?><a/>", true),
            true,
        )
        .unwrap();
        assert!(declaration_mismatch(&wrong).is_some());
        // UTF-16 with neither a byte order mark nor a declaration.
        let bare = decode(&utf16le("<a/>", false), true).unwrap();
        assert!(declaration_mismatch(&bare)
            .unwrap()
            .contains("without a byte order mark"));
        // UTF-8 bytes that claim UTF-32, and a second byte order mark before the declaration.
        for doc in [
            "<?xml version='1.0' encoding='UTF-32'?><a/>",
            "\u{FEFF}<?xml version='1.0' encoding='UTF-16'?><a/>",
        ] {
            assert!(
                declaration_mismatch(&decode(doc.as_bytes(), true).unwrap()).is_some(),
                "{doc}"
            );
        }
        let doubled = utf16le("\u{FEFF}<?xml version='1.0' encoding='UTF-8'?><a/>", true);
        assert!(declaration_mismatch(&decode(&doubled, true).unwrap()).is_some());
    }

    #[test]
    fn agreeing_or_unknowable_declarations_are_not_a_mismatch() {
        for doc in [
            "<a/>",
            "<?xml version=\"1.0\"?><a/>",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a/>",
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><a/>",
            // Single-byte declarations can't be checked from the bytes.
            "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a/>",
        ] {
            assert_eq!(
                declaration_mismatch(&decode(doc.as_bytes(), true).unwrap()),
                None,
                "{doc}"
            );
        }
        for doc in [
            "<a/>",
            "<?xml version=\"1.0\"?><a/>",
            "<?xml version='1.0' encoding='utf-16'?><a/>",
            "<?xml version='1.0' encoding='UTF-16LE'?><a/>",
            "<?xml version='1.0' encoding='csUnicode'?><a/>",
            "<?xml version='1.0' encoding='csUTF16LE'?><a/>",
            "<?xml version='1.0' encoding='UCS2'?><a/>",
        ] {
            let xml = decode(&utf16le(doc, true), true).unwrap();
            assert_eq!(declaration_mismatch(&xml), None, "{doc}");
        }
        // No byte order mark, but the declaration says UTF-16: read without a finding.
        let xml = decode(
            &utf16le("<?xml version='1.0' encoding='UTF-16'?><a/>", false),
            true,
        )
        .unwrap();
        assert_eq!(declaration_mismatch(&xml), None);
    }
}
