//! The languages films and shows are in: what a release's name says its audio is, and how each is
//! named.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::name;

/// An ISO 639 code, two letters where a language has them, such as `en` or `ml`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Language([u8; 3]);

struct Known {
    code: &'static str,
    name: &'static str,
    /// The words that mark it anywhere in a release's name.
    words: &'static [&'static str],
    /// Its short codes, which are also words of titles, so they count only after a name's first
    /// year or quality tag.
    short: &'static [&'static str],
}

const fn known(
    code: &'static str,
    name: &'static str,
    words: &'static [&'static str],
    short: &'static [&'static str],
) -> Known {
    Known { code, name, words, short }
}

const KNOWN: [Known; 39] = [
    known("en", "English", &["english", "eng"], &[]),
    known(
        "es",
        "Spanish",
        &["spanish", "español", "espanol", "castellano", "latino", "doblada", "doblado"],
        &["spa", "esp"],
    ),
    known("fr", "French", &["french", "truefrench", "vostfr", "vff", "vfq"], &["fre", "fra"]),
    known("de", "German", &["german", "deutsch", "ger"], &[]),
    known("it", "Italian", &["italian", "ita"], &[]),
    known("pt", "Portuguese", &["portuguese", "português", "dublado"], &["por"]),
    known("ru", "Russian", &["russian", "rus"], &[]),
    known("hi", "Hindi", &["hindi"], &["hin"]),
    known("sv", "Swedish", &["swedish", "swesub"], &["swe"]),
    known("ml", "Malayalam", &["malayalam", "malyalam"], &["mal"]),
    known("ta", "Tamil", &["tamil"], &["tam"]),
    known("te", "Telugu", &["telugu"], &["tel"]),
    known("kn", "Kannada", &["kannada"], &["kan"]),
    known("bn", "Bengali", &["bengali", "bangla"], &[]),
    known("mr", "Marathi", &["marathi"], &[]),
    known("pa", "Punjabi", &["punjabi"], &[]),
    known("gu", "Gujarati", &["gujarati"], &[]),
    known("ur", "Urdu", &["urdu"], &[]),
    known("ko", "Korean", &["korean"], &["kor"]),
    known("ja", "Japanese", &["japanese"], &["jpn", "jap"]),
    known("zh", "Chinese", &["chinese", "mandarin", "cantonese"], &["chi"]),
    known("th", "Thai", &["thai"], &["tha"]),
    known("vi", "Vietnamese", &["vietnamese"], &["vie"]),
    known("id", "Indonesian", &["indonesian"], &[]),
    known("tl", "Filipino", &["filipino", "tagalog"], &[]),
    known("tr", "Turkish", &["turkish"], &["tur"]),
    known("ar", "Arabic", &["arabic"], &["ara"]),
    known("fa", "Persian", &["persian", "farsi"], &[]),
    known("he", "Hebrew", &["hebrew"], &["heb"]),
    known("pl", "Polish", &["polish"], &["pol"]),
    known("uk", "Ukrainian", &["ukrainian"], &["ukr"]),
    known("nl", "Dutch", &["dutch"], &[]),
    known("da", "Danish", &["danish"], &[]),
    known("no", "Norwegian", &["norwegian"], &[]),
    known("fi", "Finnish", &["finnish"], &[]),
    known("el", "Greek", &["greek"], &[]),
    known("cs", "Czech", &["czech"], &[]),
    known("hu", "Hungarian", &["hungarian"], &["hun"]),
    known("ro", "Romanian", &["romanian"], &[]),
];

/// The ISO 639-2 codes audio tracks carry for each language, some of which have two.
const TRACKS: [(&str, &[&str]); 39] = [
    ("en", &["eng"]),
    ("es", &["spa"]),
    ("fr", &["fra", "fre"]),
    ("de", &["deu", "ger"]),
    ("it", &["ita"]),
    ("pt", &["por"]),
    ("ru", &["rus"]),
    ("hi", &["hin"]),
    ("sv", &["swe"]),
    ("ml", &["mal"]),
    ("ta", &["tam"]),
    ("te", &["tel"]),
    ("kn", &["kan"]),
    ("bn", &["ben"]),
    ("mr", &["mar"]),
    ("pa", &["pan"]),
    ("gu", &["guj"]),
    ("ur", &["urd"]),
    ("ko", &["kor"]),
    ("ja", &["jpn"]),
    ("zh", &["zho", "chi"]),
    ("th", &["tha"]),
    ("vi", &["vie"]),
    ("id", &["ind"]),
    ("tl", &["tgl", "fil"]),
    ("tr", &["tur"]),
    ("ar", &["ara"]),
    ("fa", &["fas", "per"]),
    ("he", &["heb"]),
    ("pl", &["pol"]),
    ("uk", &["ukr"]),
    ("nl", &["nld", "dut"]),
    ("da", &["dan"]),
    ("no", &["nor"]),
    ("fi", &["fin"]),
    ("el", &["ell", "gre"]),
    ("cs", &["ces", "cze"]),
    ("hu", &["hun"]),
    ("ro", &["ron", "rum"]),
];

/// Codes that name a form of a language release names and audio tracks do not tell apart.
const FORMS: [(&str, &str); 6] =
    [("cmn", "zh"), ("yue", "zh"), ("nan", "zh"), ("nb", "no"), ("nn", "no"), ("fil", "tl")];

impl Language {
    /// From a locale or a language tag such as `en-IN`, `en_US.UTF-8`, or `zh-Hans-CN`. `None` for
    /// `C`, `POSIX`, the codes that say there is no one language, and anything else without a
    /// language code.
    pub fn from_locale(locale: &str) -> Option<Language> {
        const NONE: [&str; 5] = ["c", "und", "mul", "zxx", "mis"];
        let code = locale.split(['-', '_', '.', '@']).next()?.to_ascii_lowercase();
        let code = FORMS.iter().find(|(form, _)| *form == code).map_or(code.as_str(), |(_, whole)| whole);
        let letters = (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase());
        if !letters || NONE.contains(&code) {
            return None;
        }
        let mut bytes = [0; 3];
        bytes[..code.len()].copy_from_slice(code.as_bytes());
        Some(Language(bytes))
    }

    /// The language a person names by its code or its English name, in any case: `ml` or `Malayalam`.
    pub fn of(text: &str) -> Option<Language> {
        let text = text.trim().to_lowercase();
        KNOWN
            .iter()
            .find(|known| known.code == text || known.name.to_lowercase() == text)
            .and_then(|known| Language::from_locale(known.code))
    }

    pub fn is_english(&self) -> bool {
        self.code() == "en"
    }

    pub fn code(&self) -> &str {
        let len = self.0.iter().position(|b| *b == 0).unwrap_or(self.0.len());
        std::str::from_utf8(&self.0[..len]).expect("a code is ASCII letters")
    }

    /// `English`, or the code for a language release names have no marker for.
    pub fn name(&self) -> &str {
        KNOWN.iter().find(|known| known.code == self.code()).map_or(self.code(), |known| known.name)
    }

    /// Every code an audio track in this language may carry, its own first.
    pub fn track_codes(&self) -> impl Iterator<Item = &str> {
        let longer = TRACKS.iter().find(|(code, _)| *code == self.code()).map_or(&[][..], |(_, longer)| longer);
        std::iter::once(self.code()).chain(longer.iter().copied())
    }

    /// The languages a release name marks, as `Doblada Al Español` marks Spanish. Words
    /// of the query do not count, so a search for The French Connection finds no French, and
    /// neither do subtitles, as in `with spanish subtitles`.
    pub fn named_in(name: &str, query_words: &[String]) -> Vec<Language> {
        Spoken::named_in(name, query_words).languages
    }
}

impl fmt::Debug for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Language({:?})", self.code())
    }
}

impl Serialize for Language {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let code = String::deserialize(d)?;
        Language::from_locale(&code).ok_or_else(|| serde::de::Error::custom(format!("{code:?} is not a language code")))
    }
}

/// What a release's name says of its audio.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Spoken {
    /// The languages it marks. Empty when it marks none, which says nothing of what it is in.
    #[cfg_attr(feature = "ts", ts(as = "Vec<String>"))]
    pub languages: Vec<Language>,
    /// It says it has audio in several languages, as `Dual Audio` and `MULTi` do, which may be more
    /// than it marks.
    pub several: bool,
}

/// How a release's audio stands to the language a title should play in. Lower plays first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Heard {
    /// The name marks that language and no other.
    Alone,
    /// The name marks it among others.
    Among,
    /// The name does not say.
    Unsaid,
    /// The name marks only other languages.
    Elsewhere,
}

impl Spoken {
    pub fn named_in(name: &str, query_words: &[String]) -> Spoken {
        let lower = name.to_lowercase();
        let words = Word::all(&lower);
        let own = |word: &Word| query_words.iter().any(|q| q == word.text);
        let ends = |word: &Word| name::year(word.text).is_some() || !own(word) && crate::title::is_tag(word.text);
        let titled = words.iter().position(ends).unwrap_or(words.len());
        let subtitles = subtitled(&words);
        let mut spoken = Spoken::default();
        for (i, word) in words.iter().enumerate() {
            if own(word) {
                continue;
            }
            if several(&words, i) {
                spoken.several = true;
            }
            if subtitles[i] {
                continue;
            }
            // Without the title's words, any word before the year may be one of them.
            let marked = (i > titled || !query_words.is_empty()).then(|| marked(word.text, i > titled)).flatten();
            if let Some(language) = marked.filter(|language| !spoken.languages.contains(language)) {
                spoken.languages.push(language);
            }
        }
        let order = |language: &Language| KNOWN.iter().position(|known| known.code == language.code());
        spoken.languages.sort_by_key(order);
        spoken.several |= spoken.languages.len() > 1;
        spoken
    }

    /// How a release of a title made in one of `original` stands when it should play in one of
    /// `wanted`. The releases of an English title leave the language out, so an unmarked one is as
    /// good as marked English. An unmarked release of any other title may be a dub.
    pub fn heard(&self, wanted: &[Language], original: &[Language]) -> Heard {
        let holds = self.languages.iter().any(|language| wanted.contains(language));
        let english = [wanted, original].iter().all(|languages| languages.iter().any(Language::is_english));
        match self.languages.len() {
            0 if english && !self.several => Heard::Alone,
            0 => Heard::Unsaid,
            1 if holds && !self.several => Heard::Alone,
            _ if holds => Heard::Among,
            1 if self.several => Heard::Unsaid,
            _ => Heard::Elsewhere,
        }
    }
}

fn marked(word: &str, tagged: bool) -> Option<Language> {
    KNOWN
        .iter()
        .find(|known| known.words.contains(&word) || tagged && known.short.contains(&word))
        .and_then(|known| Language::from_locale(known.code))
}

/// A word of a name, with what stands between it and the word before.
struct Word<'a> {
    text: &'a str,
    before: &'a str,
}

impl<'a> Word<'a> {
    fn all(name: &'a str) -> Vec<Word<'a>> {
        let mut at = 0;
        name::words(name)
            .map(|text| {
                let start = text.as_ptr() as usize - name.as_ptr() as usize;
                let word = Word { text, before: &name[at..start] };
                at = start + text.len();
                word
            })
            .collect()
    }

    /// Whether this continues a list the word before is in, as `English` does in `Hindi + English`.
    fn joined(&self) -> bool {
        let before = self.before.trim();
        before.len() == 1 && ["+", "&", ",", "/", "-", "|"].contains(&before)
    }
}

/// `subs`, `subtitles`, and what an index left of it where it cut the name.
fn is_subtitle(word: &str) -> bool {
    matches!(word, "sub" | "subs" | "subbed" | "msub" | "msubs" | "multisub" | "multisubs")
        || word.len() > 4 && "subtitles".starts_with(word)
}

/// For each word, whether it is in the languages of the subtitles: the word before `subs`, and the
/// list it ends, as in `[Hindi + Urdu + English Subs]`, or the brackets after it, as in
/// `Sub(Eng,Fre)`.
fn subtitled(words: &[Word<'_>]) -> Vec<bool> {
    let mut subtitled = vec![false; words.len()];
    for i in (0..words.len()).filter(|i| is_subtitle(words[*i].text)) {
        if i > 0 {
            let mut at = i - 1;
            subtitled[at] = true;
            while at > 0 && words[at].joined() && marked(words[at].text, true).is_some() {
                at -= 1;
                subtitled[at] = true;
            }
        }
        let opens = |word: &Word<'_>| matches!(word.before.trim(), "(" | "[" | ":");
        if words.get(i + 1).is_some_and(opens) {
            let list = words[i + 1..].iter().enumerate().take_while(|(n, word)| {
                (*n == 0 || word.joined() || word.before == " ") && marked(word.text, true).is_some()
            });
            let len = list.count();
            subtitled[i + 1..i + 1 + len].fill(true);
        }
    }
    subtitled
}

/// Whether the word at `i` says the audio is in several languages: `MULTi`, `Dual Audio`, `Tri
/// Audio` or `Multi Auds`, but not `Multi Subs`.
fn several(words: &[Word<'_>], i: usize) -> bool {
    let next = words.get(i + 1).map_or("", |word| word.text);
    match words[i].text {
        "multi" => !is_subtitle(next),
        "dual" | "tri" => {
            matches!(next, "audio" | "audios" | "aud" | "auds") || words[i].text == "dual" && next != "layer"
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, query: &str) -> (Vec<String>, bool) {
        let words: Vec<String> = query.split(' ').map(str::to_string).collect();
        let spoken = Spoken::named_in(name, &words);
        (spoken.languages.iter().map(|l| l.code().to_string()).collect(), spoken.several)
    }

    fn says(name: &str) -> (String, bool) {
        let (languages, several) = read(name, "movie");
        (languages.join(" "), several)
    }

    #[test]
    fn reads_the_languages_of_south_and_east_asian_releases() {
        let cases = [
            ("[ MS] Movie ( 2024) Malayalam HDRip 1080p HEVC", "ml", false),
            ("[ MS] Movie ( 2024) Tamil HDRip 1080p HEVC", "ta", false),
            ("Movie (2022) [TELUGU VERSION] 1080p 10bit DDP Atmos 5.1 HEVC", "te", false),
            ("Movie. 1080p Hin", "hi", false),
            ("Movie 2003 REMASTERED 1080p Korean BluRay HEVC x265 5.1 BONE", "ko", false),
            ("Movie 2003 720p BRRip x264 [Kor - Eng] AAC MultiSub-AGiX", "en ko", true),
            ("Movie (2021) 1080p.AVC (Tam.MAL.HIN.TEL.ENG) 5.1", "en hi ml ta te", true),
            ("[ DSM] Movie ( 2021) Multi Auds[ Tel + Tam + Mal + Hin + Kan] HDRip 1080 P", "hi ml ta te kn", true),
            ("Movie (2022) 720p WEBRip Multi [Hin(Cam Audio) Kan+Tel+Tam+Mal] ESub", "hi ml ta te kn", true),
            ("Movie. 2024.1080p. WEB DL. Hindi. 5.1 Malayalam. 5.1. HEVC.x 265", "hi ml", true),
        ];
        for (name, languages, several) in cases {
            assert_eq!(says(name), (languages.to_string(), several), "{name}");
        }
    }

    #[test]
    fn a_name_may_say_it_has_several_languages_without_naming_them() {
        for name in
            ["Movie (2024) MULTI 1080p WEBRip 5.1", "Movie 2003 1080p WEB-DL DUAL DDP5 1", "Movie [Dual-Audio][BD]"]
        {
            assert_eq!(says(name), (String::new(), true), "{name}");
        }
        assert_eq!(says("Movie (2021) 1080p WEB-HDRip Dual Audio [Hindi ORG DD 5."), ("hi".to_string(), true));
        for name in
            ["Movie 2024 1080p MultiSub", "Movie 2024 1080p Multi-Subs", "Movie (2024) 1080p WEBRip 5.1 x264 -YTS"]
        {
            assert_eq!(says(name), (String::new(), false), "{name}");
        }
    }

    #[test]
    fn the_languages_of_subtitles_are_not_the_films() {
        let film = |name| says(name).0;
        assert_eq!(film("Movie 2 (2021) 1080p Malayalam [Hindi + Urdu + English Subtit"), "ml");
        assert_eq!(film("Movie 2 (2021) 720p Malayalam [Hindi + Urdu + English Subtitl"), "ml");
        assert_eq!(film("[K] Movie [BD 1080p x264 AAC Sub(Chi,Jap,Eng,Fre,Ger,Kor)].mkv"), "");
        assert_eq!(film("Movie 2024 1080p Tamil ESub"), "ta");
        assert_eq!(film("Movie 2024 Hindi 1080p English Subs"), "hi");
    }

    #[test]
    fn a_short_code_counts_only_after_the_title() {
        assert_eq!(read("Mal Tam Tel 2024 1080p", "something else"), (vec![], false));
        assert_eq!(read("Something Else 2024 Mal 1080p", "something else"), (vec!["ml".to_string()], false));
    }

    #[test]
    fn a_release_stands_to_the_wanted_language_by_what_its_name_marks() {
        let wanted = |code: &str| [Language::from_locale(code).unwrap()];
        let heard =
            |name: &str, code: &str| Spoken::named_in(name, &["movie".into()]).heard(&wanted(code), &wanted(code));
        assert_eq!(heard("Movie 2024 Malayalam 1080p", "ml"), Heard::Alone);
        assert_eq!(heard("Movie 2024 Hindi Malayalam 1080p", "ml"), Heard::Among);
        assert_eq!(heard("Movie 2024 1080p", "ml"), Heard::Unsaid, "it may be a dub");
        assert_eq!(heard("Movie 2024 Dual Audio [Hindi ORG", "ml"), Heard::Unsaid, "the other may be the original");
        assert_eq!(heard("Movie 2024 Tamil 1080p", "ml"), Heard::Elsewhere);
        assert_eq!(heard("Movie 2024 Tamil Telugu 1080p", "ml"), Heard::Elsewhere);
        assert_eq!(heard("Movie 2024 1080p", "en"), Heard::Alone, "English goes without saying");
        assert_eq!(heard("Movie 2024 English 1080p", "en"), Heard::Alone);
        assert_eq!(heard("Movie 2024 Hindi 1080p", "en"), Heard::Elsewhere);
        let dubbed = Spoken::named_in("Movie 2024 1080p", &["movie".into()]).heard(&wanted("en"), &wanted("ml"));
        assert_eq!(dubbed, Heard::Unsaid, "an unmarked Malayalam film is not in English");
    }

    #[test]
    fn a_language_goes_by_its_code_or_its_name() {
        let code = |text| Language::of(text).map(|l| l.code().to_string());
        assert_eq!(
            [code("ml"), code("Malayalam"), code(" HINDI "), code("klingon")],
            [Some("ml".into()), Some("ml".into()), Some("hi".into()), None]
        );
        assert_eq!(Language::of("French").unwrap().track_codes().collect::<Vec<_>>(), ["fr", "fra", "fre"]);
        assert!(KNOWN.iter().all(|known| Language::of(known.code).unwrap().track_codes().count() > 1));
        let tag = |text| Language::from_locale(text).map(|l| l.code().to_string());
        assert_eq!([tag("en-US"), tag("cmn"), tag("bgc")], [Some("en".into()), Some("zh".into()), Some("bgc".into())]);
        assert_eq!([tag("zxx"), tag("mul"), tag("und")], [None, None, None]);
        let ml: Language = serde_json::from_str("\"ml\"").unwrap();
        assert_eq!((ml.name(), serde_json::to_string(&ml).unwrap()), ("Malayalam", "\"ml\"".to_string()));
    }
}
