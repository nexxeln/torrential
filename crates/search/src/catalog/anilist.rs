//! AniList's names for an anime, read into the other names its releases go by. Fansub groups name
//! a release by the romaji title, as `Sousou no Frieren` for Frieren: Beyond Journey's End, which
//! neither Cinemeta nor IMDb lists. AniList's API needs no key. Nothing else sees its JSON.

use serde::Deserialize;
use serde_json::json;
use torrential_core::title::normalized;
use torrential_core::{Kind, TitleCard};

/// Asks for the anime named like `name`, best match first.
pub fn question(name: &str) -> Vec<u8> {
    const QUERY: &str = "query($search:String){Page(perPage:10){media(search:$search,type:ANIME,sort:SEARCH_MATCH)\
                         {format startDate{year} title{romaji english}}}}";
    json!({ "query": QUERY, "variables": { "search": name } }).to_string().into_bytes()
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
    #[serde(default)]
    errors: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "Page")]
    page: Option<Page>,
}

#[derive(Deserialize)]
struct Page {
    media: Vec<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    format: Option<String>,
    start_date: Option<Date>,
    title: Option<Names>,
}

#[derive(Deserialize)]
struct Date {
    year: Option<u16>,
}

#[derive(Deserialize)]
struct Names {
    romaji: Option<String>,
    english: Option<String>,
}

/// AniList's formats a series can be, and those a film can be.
const SERIES: [&str; 4] = ["TV", "TV_SHORT", "ONA", "OVA"];
const FILMS: [&str; 4] = ["MOVIE", "SPECIAL", "OVA", "ONA"];

/// The other names of `card` in an answer: the romaji and English titles of the first anime that
/// is `card`, less any that compares as `card`'s own name. `None` when no anime in it is `card`. An anime is `card` when one of its
/// titles compares as `card`'s name, it is a series for a series and a film for a film, and it
/// began within a year of `card`'s year.
/// An answer that is not AniList's list of anime, as one that only reports an error is not, is
/// `Err`.
pub fn aliases(body: &[u8], card: &TitleCard) -> Result<Option<Vec<String>>, String> {
    let answer: Answer = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if answer.errors.is_some_and(|errors| !errors.is_empty()) {
        return Err("AniList answered with an error".into());
    }
    let media = answer.data.and_then(|data| data.page).map(|page| page.media).ok_or("AniList answered no list")?;
    let own = normalized(&card.name);
    let formats: &[&str] = match card.kind {
        Kind::Series => &SERIES,
        Kind::Film => &FILMS,
    };
    let names = |media: &Media| -> Vec<String> {
        let names = media.title.as_ref().map(|title| [title.romaji.clone(), title.english.clone()]);
        names.into_iter().flatten().flatten().map(|name| name.trim().to_string()).collect()
    };
    let is_card = |media: &&Media| {
        let began = media.start_date.as_ref().and_then(|date| date.year);
        let year = card.year.is_none_or(|card| began.is_some_and(|began| card.abs_diff(began) <= 1));
        let format = media.format.as_deref().is_some_and(|format| formats.contains(&format));
        year && format && names(media).iter().any(|name| normalized(name) == own)
    };
    let Some(found) = media.iter().find(is_card) else { return Ok(None) };
    let mut aliases: Vec<String> = Vec::new();
    for name in names(found) {
        let compared = normalized(&name);
        if !compared.is_empty() && compared != own && !aliases.iter().any(|kept| normalized(kept) == compared) {
            aliases.push(name);
        }
    }
    Ok(Some(aliases))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: Kind, name: &str, year: Option<u16>) -> TitleCard {
        TitleCard { id: "tt0000001".parse().unwrap(), kind, name: name.into(), year, rating: None }
    }

    fn recorded(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/anilist").join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn names(names: &[&str]) -> Option<Vec<String>> {
        Some(names.iter().map(|name| name.to_string()).collect())
    }

    #[test]
    fn an_anime_goes_by_its_romaji_name_too() {
        let frieren = recorded("frieren-beyond-journey-s-end.json");
        let series = card(Kind::Series, "Frieren: Beyond Journey's End", Some(2023));
        assert_eq!(aliases(&frieren, &series).unwrap(), names(&["Sousou no Frieren"]));
        let mushishi = recorded("mushi-shi.json");
        assert_eq!(aliases(&mushishi, &card(Kind::Series, "Mushi-Shi", Some(2005))).unwrap(), names(&["Mushishi"]));
        assert_eq!(aliases(&mushishi, &card(Kind::Series, "Mushishi", Some(2005))).unwrap(), names(&["MUSHI-SHI"]));
    }

    #[test]
    fn only_the_same_title_of_the_same_kind_and_year_is_the_anime() {
        let frieren = recorded("frieren-beyond-journey-s-end.json");
        let named = |kind, name, year| aliases(&frieren, &card(kind, name, year)).unwrap();
        assert_eq!(named(Kind::Series, "Frieren", Some(2023)), None, "a name that only resembles one");
        assert_eq!(named(Kind::Series, "Frieren: Beyond Journey's End", Some(2019)), None, "another year");
        assert_eq!(named(Kind::Film, "Frieren: Beyond Journey's End", Some(2023)), None, "a film is no series");
        assert_eq!(named(Kind::Series, "Frieren: Beyond Journey's End", None), names(&["Sousou no Frieren"]));
        let dune = card(Kind::Series, "Dune", None);
        assert_eq!(aliases(br#"{"data":{"Page":{"media":[]}}}"#, &dune).unwrap(), None);
        assert!(aliases(br#"{"data":null,"errors":[{"status":429}]}"#, &dune).is_err(), "an error is no answer");
        let partly = br#"{"errors":[{"message":"x"}],"data":{"Page":{"media":[]}}}"#;
        assert!(aliases(partly, &dune).is_err(), "nor is a list that comes with an error");
        let undated = br#"{"data":{"Page":{"media":[
            {"format":"TV","startDate":{"year":null},"title":{"romaji":"Dyuun","english":"Dune"}},
            {"format":"TV","startDate":{"year":2001},"title":{"romaji":"Suna no Wakusei","english":"Dune"}}]}}}"#;
        assert_eq!(aliases(undated, &card(Kind::Series, "Dune", Some(2001))).unwrap(), names(&["Suna no Wakusei"]));
        assert_eq!(aliases(undated, &dune).unwrap(), names(&["Dyuun"]));
        assert!(aliases(b"<html>", &dune).is_err());
    }
}
