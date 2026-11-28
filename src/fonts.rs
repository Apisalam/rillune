//! The type Rillune ships with.
//!
//! Riff sets its interface in Google Sans, which is not redistributable, so
//! Rillune carries Inter instead: the closest match to Google Sans's rhythm at
//! the sizes Riff measures, under the SIL Open Font License 1.1 (the licence
//! text sits beside the fonts in `assets/fonts/OFL.txt`). Only the four weights
//! Riff's stylesheet actually asks for are carried — 400 for body copy, 500 for
//! controls, 600 for card titles, 700 for headings.

use gpui::App;
use std::borrow::Cow;

/// The family name every text style in Rillune asks for.
pub const FAMILY: &str = "Inter";

/// The weights Riff's stylesheet uses, in the order they are registered.
pub const WEIGHTS: [u16; 4] = [400, 500, 600, 700];

const REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

/// The four faces, longest weight last so the order matches [`WEIGHTS`].
pub const FACES: [(&str, &[u8]); 4] = [
    ("Inter-Regular", REGULAR),
    ("Inter-Medium", MEDIUM),
    ("Inter-SemiBold", SEMIBOLD),
    ("Inter-Bold", BOLD),
];

/// Hand the four faces to the text system before any window is opened.
pub fn register(app: &mut App) -> anyhow::Result<()> {
    app.text_system().add_fonts(
        FACES
            .iter()
            .map(|(_, bytes)| Cow::Borrowed(*bytes))
            .collect(),
    )
}

/// Read the family and subfamily a font file declares, straight from its name
/// table, so a build can be sure it shipped the faces it thinks it shipped.
pub fn names(bytes: &[u8]) -> anyhow::Result<(String, String)> {
    let number = |at: usize| -> usize { (bytes[at] as usize) << 8 | bytes[at + 1] as usize };
    let dword = |at: usize| -> usize {
        (bytes[at] as usize) << 24
            | (bytes[at + 1] as usize) << 16
            | (bytes[at + 2] as usize) << 8
            | bytes[at + 3] as usize
    };
    anyhow::ensure!(
        bytes.len() > 12
            && (bytes.starts_with(b"\0\x01\0\0")
                || bytes.starts_with(b"true")
                || bytes.starts_with(b"OTTO")),
        "not a font file"
    );
    let tables = number(4);
    let mut table = None;
    for i in 0..tables {
        let at = 12 + i * 16;
        if &bytes[at..at + 4] == b"name" {
            table = Some(dword(at + 8));
        }
    }
    let at = table.ok_or_else(|| anyhow::anyhow!("this font carries no name table"))?;
    let count = number(at + 2);
    let strings = at + number(at + 4);
    // (family, subfamily, typographic family, typographic subfamily)
    let mut found = (String::new(), String::new(), String::new(), String::new());
    for i in 0..count {
        let record = at + 6 + i * 12;
        let wide = bytes[record..record + 2] != [1, 0] && bytes[record..record + 2] != [1, 5];
        let id = number(record + 6);
        if !(1..=2).contains(&id) && id != 16 && id != 17 {
            continue;
        }
        let length = number(record + 8);
        let offset = number(record + 10);
        let raw = &bytes[strings + offset..strings + offset + length];
        let text = if wide {
            String::from_utf16_lossy(
                &raw.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| (pair[0] as u16) << 8 | pair[1] as u16)
                    .collect::<Vec<u16>>(),
            )
        } else {
            String::from_utf8_lossy(raw).into_owned()
        };
        match id {
            1 => found.0 = text,
            2 => found.1 = text,
            16 => found.2 = text,
            _ => found.3 = text,
        }
    }
    // A static weight can rename its compatible family to carry the weight, so
    // the typographic pair wins when the font declares one.
    let family = if found.2.is_empty() { found.0 } else { found.2 };
    let subfamily = if found.3.is_empty() { found.1 } else { found.3 };
    anyhow::ensure!(
        !family.is_empty() && !subfamily.is_empty(),
        "the name table named neither a family nor a subfamily"
    );
    Ok((family, subfamily))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_faces_are_the_weights_riffs_stylesheet_asks_for() {
        // Inter ships its statics under compatible family names, so the medium
        // face calls itself "Inter Medium" / "Regular" and only declares
        // "Inter" / "Medium" in its typographic pair.
        // Rillune always asks for `FAMILY` and sets a weight, which is the way
        // the text system matches all four; the run report under
        // `RILLUNE_FONTS` is what proves that on a real machine.
        let expected = [
            ("Inter-Regular", "Regular"),
            ("Inter-Medium", "Medium"),
            ("Inter-SemiBold", "Semi Bold"),
            ("Inter-Bold", "Bold"),
        ];
        for (file, subfamily) in expected {
            let bytes = FACES
                .iter()
                .find(|(name, _)| *name == file)
                .map(|(_, bytes)| *bytes)
                .unwrap_or_else(|| panic!("{file} is not shipped"));
            let (family, face) =
                names(bytes).unwrap_or_else(|e| panic!("{file} could not be read: {e}"));
            assert_eq!(family, FAMILY, "{file} declares the family {family}");
            assert_eq!(face, subfamily, "{file} declares the subfamily {face}");
        }
        assert_eq!(WEIGHTS, [400, 500, 600, 700]);
    }

    #[test]
    fn a_file_that_is_not_a_font_is_refused() {
        assert!(names(b"not a font at all").is_err());
        assert!(names(b"\0\x01\0\0short").is_err());
    }

    #[test]
    fn each_face_is_a_separate_file_of_its_own() {
        let mut seen: Vec<&[u8]> = Vec::new();
        for (_, bytes) in FACES {
            assert!(!seen.contains(&bytes), "two weights carry the same face");
            seen.push(bytes);
        }
    }
}
