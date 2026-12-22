//! The languages a title was made in, from Wikidata, which knows Malayalam from Tamil where
//! Cinemeta says only India. Its API needs no key. It finds a title's item by the title's IMDb ID,
//! and then says the languages of that item. Nothing else sees its JSON.

use serde::Deserialize;
use torrential_core::{Language, TitleId};

/// Wikidata's item of each language films are most often made in, and its code. A dialect counts
/// as its language, and Mandarin and Cantonese as Chinese, as releases and audio tracks have them.
const LANGUAGES: [(u32, &str); 88] = [
    (1860, "en"),
    (7976, "en"),
    (7979, "en"),
    (5287, "ja"),
    (188, "de"),
    (387066, "de"),
    (1321, "es"),
    (150, "fr"),
    (979914, "fr"),
    (9176, "ko"),
    (652, "it"),
    (7737, "ru"),
    (9288, "he"),
    (1568, "hi"),
    (8097, "te"),
    (5885, "ta"),
    (9027, "sv"),
    (5146, "pt"),
    (750553, "pt"),
    (7411, "nl"),
    (9240, "id"),
    (9168, "fa"),
    (36236, "ml"),
    (13955, "ar"),
    (29919, "ar"),
    (56426, "ar"),
    (256, "tr"),
    (809, "pl"),
    (9043, "no"),
    (9610, "bn"),
    (9056, "cs"),
    (33673, "kn"),
    (1412, "fi"),
    (9067, "hu"),
    (9035, "da"),
    (7850, "zh"),
    (9192, "zh"),
    (9186, "zh"),
    (7033959, "zh"),
    (727694, "zh"),
    (24841726, "zh"),
    (262828, "zh"),
    (36778, "zh"),
    (2391532, "zh"),
    (7913, "ro"),
    (7026, "ca"),
    (9301, "sh"),
    (33810, "or"),
    (8798, "uk"),
    (9217, "th"),
    (9237, "ms"),
    (9292, "az"),
    (1571, "mr"),
    (36510, "el"),
    (9129, "el"),
    (33298, "tl"),
    (34057, "tl"),
    (9299, "sr"),
    (1617, "ur"),
    (9072, "et"),
    (58635, "pa"),
    (7918, "bg"),
    (6654, "hr"),
    (9078, "lv"),
    (34311, "yo"),
    (9199, "vi"),
    (9246, "mn"),
    (8748, "sq"),
    (9063, "sl"),
    (13267, "si"),
    (8108, "ka"),
    (9058, "sk"),
    (8785, "hy"),
    (294, "is"),
    (14196, "af"),
    (8752, "eu"),
    (9307, "gl"),
    (33823, "ne"),
    (29401, "as"),
    (9309, "cy"),
    (9091, "be"),
    (5137, "gu"),
    (9296, "mk"),
    (9083, "lt"),
    (9142, "ga"),
    (8641, "yi"),
    (36368, "ku"),
    (9205, "km"),
];

/// What to ask for the item of the title `id`.
pub fn item_question(id: &TitleId) -> [(&'static str, String); 6] {
    [
        ("action", "query".into()),
        ("format", "json".into()),
        ("list", "search".into()),
        ("srsearch", format!("haswbstatement:P345={id}")),
        ("srlimit", "1".into()),
        ("srprop", String::new()),
    ]
}

/// What to ask for the original languages of `item`.
pub fn languages_question(item: &str) -> [(&'static str, String); 4] {
    [
        ("action", "wbgetclaims".into()),
        ("format", "json".into()),
        ("property", "P364".into()),
        ("entity", item.to_string()),
    ]
}

#[derive(Deserialize)]
struct Items {
    query: Query,
}

#[derive(Deserialize)]
struct Query {
    search: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    title: String,
}

/// The item an answer names, or `None` for a title Wikidata does not have.
pub fn item(body: &[u8]) -> Result<Option<String>, serde_json::Error> {
    let Items { query } = serde_json::from_slice(body)?;
    Ok(query.search.into_iter().next().map(|item| item.title))
}

#[derive(Deserialize)]
struct Claims {
    claims: Statements,
}

#[derive(Deserialize)]
struct Statements {
    #[serde(rename = "P364", default)]
    languages: Vec<Statement>,
}

#[derive(Deserialize)]
struct Statement {
    #[serde(rename = "mainsnak")]
    says: Says,
    rank: Rank,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Rank {
    Preferred,
    Normal,
    Deprecated,
}

#[derive(Deserialize)]
struct Says {
    datavalue: Option<Datavalue>,
}

#[derive(Deserialize)]
struct Datavalue {
    value: Entity,
}

#[derive(Deserialize)]
struct Entity {
    #[serde(rename = "numeric-id")]
    number: u32,
}

/// The languages in an answer, each once, in its order: those it prefers when it prefers any, which
/// leaves out the dubs some items list too. Empty for a title without one, such as a silent film.
pub fn languages(body: &[u8]) -> Result<Vec<Language>, serde_json::Error> {
    let Claims { claims } = serde_json::from_slice(body)?;
    let preferred = claims.languages.iter().any(|statement| statement.rank == Rank::Preferred);
    let rank = if preferred { Rank::Preferred } else { Rank::Normal };
    let mut languages = Vec::new();
    for statement in claims.languages.into_iter().filter(|statement| statement.rank == rank) {
        let Some(Datavalue { value: Entity { number } }) = statement.says.datavalue else { continue };
        let code = LANGUAGES.iter().find(|(item, _)| *item == number).map(|(_, code)| *code);
        let language = code.and_then(Language::from_locale);
        languages.extend(language.filter(|language| !languages.contains(language)));
    }
    Ok(languages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(statements: &[(u32, &str)]) -> Vec<String> {
        let statement = |(item, rank): &(u32, &str)| {
            format!(
                r#"{{"mainsnak":{{"datavalue":{{"value":{{"numeric-id":{item},"id":"Q{item}"}}}}}},"rank":"{rank}"}}"#
            )
        };
        let statements: Vec<String> = statements.iter().map(statement).collect();
        let body = format!(r#"{{"claims":{{"P364":[{}]}}}}"#, statements.join(","));
        languages(body.as_bytes()).unwrap().iter().map(|l| l.code().to_string()).collect()
    }

    #[test]
    fn an_answer_reads_as_each_language_once() {
        assert_eq!(read(&[(36236, "normal")]), ["ml"]);
        assert_eq!(read(&[(7976, "normal"), (1860, "normal")]), ["en"], "a dialect is its language");
        assert_eq!(read(&[(9192, "normal"), (9186, "normal")]), ["zh"]);
        assert_eq!(read(&[(8097, "normal"), (36236, "preferred"), (5885, "deprecated")]), ["ml"], "not the dubs");
        assert_eq!(read(&[(22282939, "normal")]), [""; 0], "a silent film is in none");
        assert_eq!(languages(br#"{"claims":{}}"#).unwrap(), []);
        assert_eq!(
            languages(br#"{"claims":{"P364":[{"mainsnak":{"snaktype":"somevalue"},"rank":"normal"}]}}"#).unwrap(),
            []
        );
        assert!(languages(br#"{"error":{"code":"ratelimited"}}"#).is_err(), "an error is no answer");
    }

    #[test]
    fn an_answer_names_the_item_of_a_title_or_none() {
        assert_eq!(
            item(br#"{"query":{"search":[{"ns":0,"title":"Q124636001"}]}}"#).unwrap().as_deref(),
            Some("Q124636001")
        );
        assert_eq!(item(br#"{"query":{"search":[]}}"#).unwrap(), None);
        assert!(item(br#"{"error":{"code":"ratelimited"}}"#).is_err());
    }

    #[test]
    fn every_language_reads() {
        assert!(LANGUAGES.iter().all(|(_, code)| Language::from_locale(code).is_some_and(|l| l.code() == *code)));
    }
}
