//! Lyrics in the listener's language, the way Riff's `/api/translate` does it: DeepL
//! when the listener has given a key, Google Translate's free endpoint otherwise, and
//! Google again when DeepL refuses.
//!
//! Lines go in batches of about 1800 characters joined by line breaks, so a song
//! costs two or three requests rather than one per line. A batch that comes back
//! with a different number of lines is asked again line by line, because a
//! translation that lands on the wrong line is worse than none.

use super::{answer, failure, refusal};
use crate::work::Ticket;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the Settings page offers, each language named in itself.
pub const LANGUAGES: [(&str, &str); 8] = [
    ("English", "en"),
    ("Español", "es"),
    ("Français", "fr"),
    ("Deutsch", "de"),
    ("Português", "pt"),
    ("Русский", "ru"),
    ("日本語", "ja"),
    ("العربية", "ar"),
];

/// The name a language goes by in itself, or its code when the list does not have it.
pub fn language_name(code: &str) -> &str {
    LANGUAGES
        .iter()
        .find(|(_, c)| *c == code)
        .map_or(code, |(name, _)| *name)
}

/// The lyrics' lines in another language, one for each line of the lyrics.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Translation {
    pub lines: Vec<String>,
    /// The language the service decided the lyrics were in.
    pub from: String,
    /// Who translated them, for the credit line.
    pub by: String,
    /// Something the listener should know, such as DeepL refusing the key.
    pub note: String,
}

impl Translation {
    /// Whether the lyrics were already in the language asked for, which is when
    /// showing a translation under every line would only repeat it.
    pub fn same_language(&self, to: &str) -> bool {
        let primary = |code: &str| code.split(['-', '_']).next().unwrap_or("").to_lowercase();
        !self.from.is_empty() && primary(&self.from) == primary(to)
    }
}

/// DeepL's target code for a language, or `None` when DeepL cannot write it.
pub fn deepl_target(code: &str) -> Option<&'static str> {
    Some(match code.split(['-', '_']).next()?.to_lowercase().as_str() {
        "en" => "EN-US",
        "pt" => "PT-BR",
        "es" => "ES",
        "fr" => "FR",
        "de" => "DE",
        "it" => "IT",
        "nl" => "NL",
        "pl" => "PL",
        "ru" => "RU",
        "uk" => "UK",
        "ja" => "JA",
        "ko" => "KO",
        "zh" => "ZH",
        "tr" => "TR",
        "sv" => "SV",
        "da" => "DA",
        "fi" => "FI",
        "cs" => "CS",
        "ro" => "RO",
        "hu" => "HU",
        "el" => "EL",
        "bg" => "BG",
        "id" => "ID",
        "ar" => "AR",
        _ => return None,
    })
}

/// Google's `translate_a/single` answer: a list of segments whose first element is
/// the translated text, and the detected language third from the top.
pub fn google_lines(v: &Value) -> Option<(Vec<String>, String)> {
    let text: String = v[0]
        .as_array()?
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .collect();
    let from = v[2].as_str().unwrap_or_default().to_owned();
    Some((text.split('\n').map(|l| l.trim().to_owned()).collect(), from))
}

/// DeepL's `/v2/translate` answer: one translation for each text sent.
pub fn deepl_lines(v: &Value) -> Option<(Vec<String>, String)> {
    let list = v["translations"].as_array()?;
    let from = list
        .first()
        .and_then(|t| t["detected_source_language"].as_str())
        .unwrap_or_default()
        .to_lowercase();
    Some((
        list.iter()
            .map(|t| t["text"].as_str().unwrap_or_default().trim().to_owned())
            .collect(),
        from,
    ))
}

/// Groups lines into batches of at most `limit` characters, never splitting a line.
pub fn batches(lines: &[String], limit: usize) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut size = 0;
    for line in lines {
        let length = line.chars().count() + 1;
        match out.last_mut() {
            Some(batch) if size + length <= limit => batch.push(line.clone()),
            _ => {
                out.push(vec![line.clone()]);
                size = 0;
            }
        }
        size += length;
    }
    out
}

fn google(batch: &[String], to: &str, ticket: &Ticket) -> Result<(Vec<String>, String)> {
    let target = match to {
        "zh-CN" | "zh-TW" => to,
        other => other.split(['-', '_']).next().unwrap_or(other),
    };
    let mut url = url::Url::parse("https://translate.googleapis.com/translate_a/single")?;
    url.query_pairs_mut()
        .append_pair("client", "gtx")
        .append_pair("sl", "auto")
        .append_pair("tl", target)
        .append_pair("dt", "t");
    let body: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("q", &batch.join("\n"))
        .finish();
    let request = crate::source::http::client()
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded;charset=UTF-8",
        )
        .body(body);
    answer("Google Translate", request, ticket)?
        .as_ref()
        .and_then(google_lines)
        .ok_or_else(|| anyhow::anyhow!("Google Translate sent an answer Rillune could not read."))
}

fn deepl(
    batch: &[String],
    target: &str,
    key: &str,
    ticket: &Ticket,
) -> Result<(Vec<String>, String)> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    // A free key ends in ":fx" and is only accepted by the free host.
    let host = if key.ends_with(":fx") {
        "api-free.deepl.com"
    } else {
        "api.deepl.com"
    };
    let response = crate::source::http::client()
        .post(format!("https://{host}/v2/translate"))
        .header(reqwest::header::AUTHORIZATION, format!("DeepL-Auth-Key {key}"))
        .json(&json!({"text": batch, "target_lang": target, "preserve_formatting": true}))
        .send()
        .map_err(|e| anyhow::anyhow!(failure("DeepL", &e)))?;
    match response.status().as_u16() {
        200..=299 => {}
        403 => anyhow::bail!("DeepL did not accept the key in Settings."),
        456 => anyhow::bail!("The DeepL key has used up its characters for this month."),
        code => anyhow::bail!(refusal("DeepL", code)),
    }
    let bytes = crate::source::http::body(response, 4 * 1024 * 1024)
        .map_err(|_| anyhow::anyhow!("DeepL sent an answer Rillune could not read."))?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .as_ref()
        .and_then(deepl_lines)
        .ok_or_else(|| anyhow::anyhow!("DeepL sent an answer Rillune could not read."))
}

/// Translates `lines` into `to`. Repeated lines (a chorus) are sent once, and empty
/// lines stay empty.
pub fn translate(lines: &[String], to: &str, deepl_key: &str, ticket: &Ticket) -> Result<Translation> {
    let mut unique: Vec<String> = Vec::new();
    for line in lines {
        let line = line.trim();
        if !line.is_empty() && !unique.iter().any(|u| u == line) {
            unique.push(line.to_owned());
        }
    }
    let key = deepl_key.trim();
    let mut use_deepl = !key.is_empty() && deepl_target(to).is_some();
    let mut out = Translation {
        by: if use_deepl { "DeepL" } else { "Google Translate" }.into(),
        ..Translation::default()
    };
    let mut translated: Vec<String> = Vec::with_capacity(unique.len());
    for batch in batches(&unique, 1800) {
        anyhow::ensure!(!ticket.canceled(), "Canceled");
        let mut asked = None;
        if use_deepl {
            match deepl(&batch, deepl_target(to).unwrap_or("EN-US"), key, ticket) {
                Ok(found) => asked = Some(found),
                Err(e) if ticket.canceled() => return Err(e),
                Err(e) => {
                    // Riff falls back to Google rather than leave the song untranslated.
                    use_deepl = false;
                    out.by = "Google Translate".into();
                    out.note = format!("{e} Google Translate was used instead.");
                }
            }
        }
        let (mut found, from) = match asked {
            Some(found) => found,
            None => google(&batch, to, ticket)?,
        };
        if out.from.is_empty() {
            out.from = from;
        }
        if found.len() != batch.len() {
            found = Vec::with_capacity(batch.len());
            for line in &batch {
                let one = if use_deepl {
                    deepl(std::slice::from_ref(line), deepl_target(to).unwrap_or("EN-US"), key, ticket)
                } else {
                    google(std::slice::from_ref(line), to, ticket)
                }?;
                found.push(one.0.into_iter().next().unwrap_or_default());
            }
        }
        translated.extend(found);
    }
    out.lines = lines
        .iter()
        .map(|line| {
            unique
                .iter()
                .position(|u| u == line.trim())
                .and_then(|at| translated.get(at).cloned())
                .unwrap_or_default()
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
            .join("tests/fixtures/lyrics")
            .join(name);
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
    }

    #[test]
    fn google_answer_is_split_back_into_lines() {
        let (lines, from) = google_lines(&fixture("google_translate_es.json")).unwrap();
        assert_eq!(from, "en");
        assert_eq!(
            lines,
            vec![
                "He estado intentando llamar",
                "He estado solo por suficiente tiempo",
                "Tal vez puedas mostrarme cómo amar, tal vez",
            ]
        );
        let (lines, _) = google_lines(&fixture("google_translate_ar.json")).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(crate::lyrics::is_rtl(&lines[0]));
    }

    #[test]
    fn deepl_answer_is_read_in_order() {
        // Shaped after DeepL's documented `/v2/translate` answer; a key is needed to
        // record a real one and none is kept in the repository.
        let (lines, from) = deepl_lines(&fixture("deepl_translate.json")).unwrap();
        assert_eq!(from, "en");
        assert_eq!(lines, vec!["He estado intentando llamar", "Tal vez"]);
    }

    #[test]
    fn batches_keep_lines_whole() {
        let lines: Vec<String> = (0..10).map(|i| format!("line {i} {}", "x".repeat(400))).collect();
        let grouped = batches(&lines, 1800);
        assert_eq!(grouped.iter().map(Vec::len).sum::<usize>(), 10);
        assert!(grouped.iter().all(|b| b.iter().map(|l| l.len() + 1).sum::<usize>() <= 1800));
        assert_eq!(grouped.concat(), lines);
    }

    #[test]
    fn languages_map_to_deepl_and_recognise_themselves() {
        assert_eq!(deepl_target("en"), Some("EN-US"));
        assert_eq!(deepl_target("pt-BR"), Some("PT-BR"));
        assert_eq!(deepl_target("xx"), None);
        for (_, code) in LANGUAGES {
            assert!(deepl_target(code).is_some(), "{code}");
        }
        let t = Translation {
            from: "en".into(),
            ..Translation::default()
        };
        assert!(t.same_language("en"));
        assert!(!t.same_language("es"));
        assert_eq!(language_name("ar"), "العربية");
    }

    #[test]
    #[ignore]
    fn live_google_translate() {
        let lines = vec!["I've been tryna call".to_string(), String::new(), "I've been tryna call".into()];
        let t = translate(&lines, "es", "", &Ticket::detached()).unwrap();
        eprintln!("{t:?}");
        assert_eq!(t.lines.len(), 3);
        assert!(t.lines[1].is_empty());
        assert_eq!(t.lines[0], t.lines[2]);
        assert_eq!(t.from, "en");
    }
}
