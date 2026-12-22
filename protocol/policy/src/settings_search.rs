//! How a settings search finds and orders rows, by the words people know as well as by ours.
//!
//! `SettingsSearch.java` and the PC console's `search.ts` hold the same rule. All three answer the
//! questions in `search-questions.json`; the words are each setting's `search` in `settings.toml`.

use crate::settings_catalog_gen::{ANDROID_SEARCH_WORDS, DESKTOP_SEARCH_WORDS, SEARCH_FILLER};

/// How many ranks [`rank`] gives: 0 to `RANKS - 1`.
pub const RANKS: u8 = 4;

/// A search as typed: all of it, and the words a row must have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    whole: String,
    words: Vec<String>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        let mut all: Vec<String> = split(&plain(typed));
        if all.is_empty() {
            // Only marks that `plain` drops: they are what was asked for, and nothing has them.
            all = split(&typed.to_lowercase());
        }
        let whole = all.join(" ");
        let asked: Vec<String> = all
            .iter()
            .filter(|w| !SEARCH_FILLER.contains(&w.as_str()))
            .cloned()
            .collect();
        let mut words = if asked.is_empty() { all } else { asked };
        words.iter_mut().for_each(singular);
        Self { whole, words }
    }

    /// Nothing was typed.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

/// A row the search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit<'a> {
    /// 0: its name, or a phrase people use for it. 1: every word is in its name. 2: in its name or
    /// those phrases. 3: anywhere.
    pub rank: u8,
    /// The phrase that found it where our own texts lack a word: shown, so people learn our name.
    pub also: Option<&'a str>,
}

/// Whether and how well a row answers the search. `texts` are its description and headings,
/// `phrases` what people type for it.
pub fn rank<'a>(
    query: &Query,
    title: &str,
    texts: &[&str],
    phrases: &[&'a str],
) -> Option<Hit<'a>> {
    let title = plain(title);
    let text = texts
        .iter()
        .map(|t| plain(t))
        .collect::<Vec<_>>()
        .join("\n");
    let ours = |w: &String| title.contains(w.as_str()) || text.contains(w.as_str());
    // A phrase answers from the start of a word: "lag" is not in "flag".
    let says = |phrase: &str, w: &str| phrase.split(' ').any(|part| part.starts_with(w));
    let theirs = |w: &String| phrases.iter().any(|p| says(p, w));
    let same = phrases.iter().copied().find(|p| *p == query.whole);
    let rank = if title == query.whole || same.is_some() {
        0
    } else if query.words.iter().all(|w| title.contains(w.as_str())) {
        1
    } else if query
        .words
        .iter()
        .all(|w| title.contains(w.as_str()) || theirs(w))
    {
        2
    } else if query.words.iter().all(|w| ours(w) || theirs(w)) {
        3
    } else {
        return None;
    };
    let also =
        query.words.iter().find(|&w| !ours(w)).and_then(|missing| {
            same.or_else(|| phrases.iter().copied().find(|p| says(p, missing)))
        });
    Some(Hit { rank, also })
}

/// What people type for a desktop row: its own words, or those of the Android setting it is.
pub fn desktop_words(row: &str, android_key: Option<&str>) -> &'static [&'static str] {
    words_of(DESKTOP_SEARCH_WORDS, row)
        .or_else(|| words_of(ANDROID_SEARCH_WORDS, android_key?))
        .unwrap_or_default()
}

fn words_of(
    table: &'static [(&'static str, &'static [&'static str])],
    key: &str,
) -> Option<&'static [&'static str]> {
    table
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, words)| *words)
}

fn split(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// "monitors" also finds "monitor".
fn singular(word: &mut String) {
    if word.chars().count() > 3 && word.ends_with('s') && !word.ends_with("ss") {
        word.pop();
    }
}

/// Lower case without accents, and without the marks people leave out: V-Sync, Wi-Fi, 4:4:4.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '-' | '\u{2010}'..='\u{2013}' | ':' | '\'' | '\u{2019}' | '\u{300}'..='\u{36f}' => {}
            c if c.is_ascii() => out.push(c),
            c => out.push(without_accent(c)),
        }
    }
    out
}

/// The accented lower-case letters of the languages Nightjar speaks.
fn without_accent(c: char) -> char {
    const LETTERS: [(char, &str); 17] = [
        ('a', "àáâãäåāăąạảấầẩẫậắằẳẵặ"),
        ('c', "çćĉċč"),
        ('d', "ď"),
        ('e', "èéêëēĕėęěẹẻẽếềểễệ"),
        ('g', "ĝğġģ"),
        ('i', "ìíîïĩīĭįỉị"),
        ('l', "ĺļľ"),
        ('n', "ñńņň"),
        ('o', "òóôõöōŏőơọỏốồổỗộớờởỡợ"),
        ('r', "ŕŗř"),
        ('s', "śŝşšș"),
        ('t', "ţťț"),
        ('u', "ùúûüũūŭůűųưụủứừửữự"),
        ('y', "ýÿỳỵỷỹ"),
        ('z', "źżž"),
        ('и', "й"),
        ('і', "ї"),
    ];
    LETTERS
        .iter()
        .find(|(_, accented)| accented.contains(c))
        .map_or(c, |(letter, _)| *letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACING: &[&str] = &["vsync", "input lag", "stutter"];

    fn hit(typed: &str, title: &str, text: &str) -> Option<Hit<'static>> {
        rank(&Query::new(typed), title, &[text], PACING)
    }

    #[test]
    fn every_word_has_to_be_somewhere_in_the_row() {
        let rank =
            |typed| hit(typed, "Frame rate", "Target frames per second. Video").map(|h| h.rank);
        assert_eq!(rank("  Frame   RATE "), Some(0));
        assert_eq!(rank("rate"), Some(1));
        assert_eq!(rank("rate lag"), Some(2));
        assert_eq!(rank("video frames"), Some(3));
        assert_eq!(rank("frame audio"), None);
        assert_eq!(
            rank("ag"),
            None,
            "a phrase answers from the start of a word"
        );
    }

    #[test]
    fn filler_words_count_only_when_nothing_else_is_left() {
        let vsync = hit("how to turn off V-Sync", "Frame pacing", "").unwrap();
        assert_eq!((vsync.rank, vsync.also), (2, Some("vsync")));
        assert_eq!(hit("off", "Frame pacing", ""), None);
        assert_eq!(hit("off", "Switch off", "").unwrap().rank, 1);
    }

    #[test]
    fn a_phrase_is_named_only_where_our_own_texts_lack_the_word() {
        assert_eq!(
            hit("input lag", "Frame pacing", "").unwrap(),
            Hit {
                rank: 0,
                also: Some("input lag")
            }
        );
        assert_eq!(
            hit("stutter", "Frame pacing", "Less stutter.")
                .unwrap()
                .also,
            None
        );
        assert_eq!(
            hit("pacing lag", "Frame pacing", "").unwrap().also,
            Some("input lag")
        );
    }

    #[test]
    fn marks_accents_and_a_plural_make_no_difference() {
        assert!(hit("wifi", "Keep Wi\u{2011}Fi awake", "").is_some());
        assert!(hit("444", "4:4:4 full color", "").is_some());
        assert!(hit("ecran", "Écran", "").is_some());
        assert!(hit("dem\u{301}arrage", "Démarrage", "").is_some());
        assert!(hit("controllers", "Controller test", "").is_some());
        assert!(hit("less", "Lesser", "").is_some());
        assert_eq!(hit(".*", "Everything", ""), None);
        assert_eq!(hit("--", "V-Sync", ""), None);
        assert!(Query::new("   ").is_empty() && !Query::new("--").is_empty());
    }

    #[test]
    fn a_desktop_row_falls_back_to_its_android_words() {
        assert!(desktop_words("vsync", None).contains(&"screen tearing"));
        assert!(desktop_words("sign_in", None).contains(&"autostart"));
        assert!(desktop_words("connection_test", Some("network_tests")).contains(&"speed test"));
        assert!(desktop_words("nothing", Some("nothing")).is_empty());
    }
}
