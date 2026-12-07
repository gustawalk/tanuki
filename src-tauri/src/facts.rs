use crate::remote::{self, Provider, get_json, plain_text};
use dom_query::Document;
use rand::{rngs::OsRng, seq::SliceRandom};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const BUDGET: Duration = Duration::from_secs(12);

#[derive(Clone, Serialize)]
pub struct Fact {
    #[serde(skip)]
    page_id: u64,
    pub topic: String,
    pub title: String,
    pub text: String,
    pub url: String,
}

impl Fact {
    pub fn balloon(&self) -> String {
        format!("Wikipedia · {}\n{}", self.title, self.text)
    }
}

pub type RecentFacts = VecDeque<(u64, String)>;

#[derive(Default)]
pub struct History {
    next_topic: usize,
    recent: RecentFacts,
}

impl History {
    pub fn topic(&mut self, topics: &[String]) -> Option<String> {
        if topics.is_empty() {
            return None;
        }
        let position = self.next_topic % topics.len();
        self.next_topic = position + 1;
        Some(topics[position].clone())
    }

    pub fn recent(&self) -> RecentFacts {
        self.recent.clone()
    }

    pub fn record(&mut self, fact: &Fact) -> bool {
        if self
            .recent
            .iter()
            .any(|(id, text)| *id == fact.page_id && *text == fact.text)
        {
            return false;
        }
        if self.recent.len() >= 48 {
            self.recent.pop_front();
        }
        self.recent.push_back((fact.page_id, fact.text.clone()));
        true
    }
}

pub fn valid_topic(topic: &str) -> bool {
    !topic.trim().is_empty() && topic.chars().count() <= 80 && !topic.chars().any(char::is_control)
}

pub async fn fetch(topic: String, recent: RecentFacts) -> Result<Fact, String> {
    if !valid_topic(&topic) {
        return Err("Enter a topic of 1–80 characters.".into());
    }
    remote::lookup(move || fetch_detail(topic, &recent)).await
}

pub async fn fetch_say(topic: &'static str, recent: RecentFacts) -> Result<Fact, String> {
    // One batch keeps broad topics on subject and avoids a request per article section.
    let titles = match topic {
        "code" => {
            "Compiler|Version control|Debugging|Software testing|History of programming languages|Git|Pair programming|Literate programming"
        }
        "focus" => {
            "Task switching (psychology)|Attention|Attentional control|Working memory|Flow (psychology)|Selective attention|Cognitive load|Inattentional blindness|Stroop effect"
        }
        "breaks" => {
            "Pomodoro Technique|Break (work)|Microbreak|Siesta|Nap|Walking meeting|Power nap"
        }
        "nature" => {
            "Raccoon dog|Bumblebee|Octopus|Leafcutter ant|Monarch butterfly|Mycorrhiza|Mangrove|Giant sequoia"
        }
        _ => return Err("Unknown topic.".into()),
    };
    remote::lookup(move || {
        let deadline = Instant::now() + BUDGET;
        let search: Search = get_json(
            Provider::Wikipedia,
            &[
                "action=query",
                "format=json",
                "formatversion=2",
                "prop=extracts|pageprops|info",
                "ppprop=disambiguation",
                "exintro=1",
                "explaintext=1",
                "exchars=1200",
                "exlimit=max",
                "redirects=1",
                &format!("titles={titles}"),
            ],
            deadline,
        )?;
        let mut pages = search.pages();
        pages.shuffle(&mut OsRng);
        sort_by_recent(&mut pages, &recent);
        pages
            .into_iter()
            .find_map(|page| {
                let extract = page.extract.as_deref()?;
                let paragraphs = extract.lines().map(plain_text);
                let text = choose_detail(paragraphs, &page.title, page.pageid, &recent, true)?;
                let path = page.lastrevid.map_or_else(
                    || format!("curid={}", page.pageid),
                    |id| format!("oldid={id}"),
                );
                Some(Fact {
                    page_id: page.pageid,
                    topic: topic.to_owned(),
                    title: plain_text(&page.title),
                    text,
                    url: format!("https://en.wikipedia.org/?{path}"),
                })
            })
            .ok_or_else(|| {
                format!("Wikipedia returned no new short fact about {topic}. Try again.")
            })
    })
    .await
}

#[derive(Deserialize)]
struct Search {
    query: Option<Query>,
}

impl Search {
    fn pages(self) -> Vec<Page> {
        let mut pages = self.query.map(|query| query.pages).unwrap_or_default();
        pages.retain(|page| {
            page.pageid != 0
                && !page
                    .pageprops
                    .as_ref()
                    .is_some_and(|props| props.get("disambiguation").is_some())
        });
        pages
    }
}

#[derive(Deserialize)]
struct Query {
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    pageid: u64,
    title: String,
    #[serde(default)]
    index: u32,
    pageprops: Option<serde_json::Value>,
    extract: Option<String>,
    lastrevid: Option<u64>,
}

#[derive(Deserialize)]
struct Parsed {
    parse: SectionData,
}

#[derive(Deserialize)]
struct SectionData {
    #[serde(default)]
    sections: Vec<Section>,
    text: Option<String>,
    revid: Option<u64>,
}

#[derive(Deserialize)]
struct Section {
    index: String,
    line: String,
    anchor: String,
    #[serde(default)]
    toclevel: u8,
}

fn section_order(section: &Section) -> Option<(usize, std::cmp::Reverse<u8>)> {
    let name = section.line.to_lowercase();
    if !section.index.bytes().all(|byte| byte.is_ascii_digit())
        || section.index.is_empty()
        || [
            "etymology",
            "terminology",
            "definitions",
            "overview",
            "background",
            "references",
            "external links",
            "further reading",
            "see also",
            "bibliography",
            "notes",
            "citations",
            "sources",
            "footnotes",
            "pronunciation",
            "naming",
            "classification",
        ]
        .iter()
        .any(|excluded| name.contains(excluded))
    {
        return None;
    }
    let priority = [
        "pioneer",
        "innovation",
        "precursor",
        "history",
        "development",
        "technique",
        "production",
        "record",
        "discover",
        "technology",
        "origin",
        "industry",
    ]
    .iter()
    .position(|word| name.contains(word))
    .unwrap_or(12);
    Some((priority, std::cmp::Reverse(section.toclevel)))
}

fn fetch_detail(topic: String, recent: &RecentFacts) -> Result<Fact, String> {
    let deadline = Instant::now() + BUDGET;
    let search: Search = get_json(
        Provider::Wikipedia,
        &[
            "action=query",
            "format=json",
            "formatversion=2",
            "generator=search",
            "gsrlimit=6",
            "gsrnamespace=0",
            "prop=pageprops",
            "ppprop=disambiguation",
            &format!("gsrsearch={topic}"),
        ],
        deadline,
    )
    .map_err(|error| format!("Wikipedia lookup failed. {error}"))?;
    let mut pages = search.pages();
    pages.sort_by_key(|page| page.index);
    page_fact(&topic, pages, recent, deadline)
        .ok_or_else(|| format!("No short, specific fact found for {topic}. Try a narrower topic."))
}

fn page_fact(
    topic: &str,
    mut pages: Vec<Page>,
    recent: &RecentFacts,
    deadline: Instant,
) -> Option<Fact> {
    sort_by_recent(&mut pages, recent);
    for page in pages.into_iter().take(3) {
        if Instant::now() >= deadline {
            break;
        }
        let page_id = format!("pageid={}", page.pageid);
        let Ok(outline) = get_json::<Parsed>(
            Provider::Wikipedia,
            &[
                "action=parse",
                "format=json",
                "formatversion=2",
                "prop=sections|revid",
                &page_id,
            ],
            deadline,
        ) else {
            continue;
        };
        let article = outline
            .parse
            .revid
            .map_or(page_id, |id| format!("oldid={id}"));
        let mut sections: Vec<_> = outline
            .parse
            .sections
            .into_iter()
            .filter_map(|section| section_order(&section).map(|order| (order, section)))
            .collect();
        sections.sort_by_key(|(order, _)| *order);
        for (_, section) in sections.into_iter().take(4) {
            let Ok(detail) = get_json::<Parsed>(
                Provider::Wikipedia,
                &[
                    "action=parse",
                    "format=json",
                    "formatversion=2",
                    "prop=text",
                    "disablelimitreport=1",
                    "disableeditsection=1",
                    &article,
                    &format!("section={}", section.index),
                ],
                deadline,
            ) else {
                continue;
            };
            let Some(text) = detail
                .parse
                .text
                .as_deref()
                .and_then(|html| extract_detail(html, &page.title, page.pageid, recent))
            else {
                continue;
            };
            let anchor: String = section
                .anchor
                .bytes()
                .map(|byte| {
                    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                        (byte as char).to_string()
                    } else {
                        format!("%{byte:02X}")
                    }
                })
                .collect();
            let path = outline.parse.revid.map_or_else(
                || format!("curid={}", page.pageid),
                |id| format!("oldid={id}"),
            );
            return Some(Fact {
                page_id: page.pageid,
                topic: topic.to_owned(),
                title: plain_text(&page.title),
                text,
                url: format!("https://en.wikipedia.org/?{path}#{anchor}"),
            });
        }
    }
    None
}

fn sort_by_recent(pages: &mut [Page], recent: &RecentFacts) {
    pages.sort_by_key(|page| recent.iter().rposition(|(id, _)| *id == page.pageid));
}

fn extract_detail(html: &str, title: &str, page_id: u64, recent: &RecentFacts) -> Option<String> {
    let document = Document::from(html);
    document.select("sup, table, aside, figure, .hatnote, .infobox, .thumb, .shortdescription, .mw-editsection").remove();
    let paragraphs = document.select("p");
    choose_detail(
        paragraphs
            .iter()
            .map(|paragraph| plain_text(&paragraph.text())),
        title,
        page_id,
        recent,
        false,
    )
}

fn choose_detail(
    paragraphs: impl IntoIterator<Item = String>,
    title: &str,
    page_id: u64,
    recent: &RecentFacts,
    curated: bool,
) -> Option<String> {
    let title = title.to_lowercase();
    let mut best = None;
    for text in paragraphs {
        let mut start = 0;
        for (offset, character) in text.char_indices() {
            if !matches!(character, '.' | '!' | '?') {
                continue;
            }
            let end = offset + 1;
            let rest = &text[end..];
            if !rest.is_empty() && !rest.starts_with(' ') {
                continue;
            }
            let before = text[start..offset]
                .split_whitespace()
                .last()
                .unwrap_or_default();
            if character == '.'
                && (before.contains('.')
                    || before.len() == 1
                    || [
                        "Mr", "Mrs", "Ms", "Dr", "Prof", "St", "Jr", "Sr", "vs", "etc",
                    ]
                    .contains(&before))
            {
                continue;
            }
            let sentence = text[start..end].trim();
            start = end;
            if !(55..=195).contains(&sentence.chars().count())
                || sentence.contains(['(', ')', '[', ']', '…'])
                || sentence.ends_with("..")
                || recent
                    .iter()
                    .any(|(id, fact)| *id == page_id && fact == sentence)
            {
                continue;
            }
            let lower = sentence.to_lowercase();
            if lower.starts_with("it ")
                || lower.starts_with("they ")
                || lower.starts_with("this ")
                || lower.starts_with("these ")
                || lower.starts_with("however, ")
                || lower.starts_with("for example, ")
                || lower.starts_with("in contrast, ")
                || !sentence.starts_with(char::is_uppercase)
                || lower.starts_with("he ")
                || lower.starts_with("she ")
                || [
                    "ipa:",
                    "pronounc",
                    "derived from",
                    "refers to",
                    "etymolog",
                    "is a type of",
                    "is a form of",
                    "is the process of",
                    "is intended to",
                ]
                .iter()
                .any(|phrase| lower.contains(phrase))
                || lower.strip_prefix(&title).is_some_and(|tail| {
                    [" is a ", " is the ", " are a ", " was a "]
                        .iter()
                        .any(|prefix| tail.starts_with(prefix))
                })
            {
                continue;
            }
            let marked = [
                "first",
                "introduced",
                "invented",
                "produced",
                "adapted",
                "developed",
                "established",
                "discovered",
                "created",
                "aired",
                "released",
                "popularized",
                "replaced",
                "largest",
                "smallest",
                "sold",
                "built",
                "opened",
                "recorded",
                "published",
                "experiment",
                "researchers",
                "reported",
                "observed",
                "surviving",
                "formerly",
                "began",
            ];
            let terms = marked
                .iter()
                .filter(|word| {
                    lower
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|term| term == **word)
                })
                .count();
            let has_number = sentence.bytes().any(|byte| byte.is_ascii_digit());
            let score = terms + usize::from(has_number);
            if (score > 0 || curated) && best.as_ref().is_none_or(|(previous, _)| score > *previous)
            {
                best = Some((score, sentence.to_string()));
            }
        }
    }
    best.map(|(_, sentence)| sentence)
}

#[derive(Deserialize)]
struct JokeBatch {
    #[serde(default)]
    jokes: Vec<ApiJoke>,
}

#[derive(Deserialize)]
struct ApiJoke {
    id: u32,
    #[serde(default)]
    safe: bool,
    joke: Option<String>,
    setup: Option<String>,
    delivery: Option<String>,
}

pub async fn random_joke(recent: VecDeque<u32>) -> Result<(u32, String), String> {
    remote::lookup(move || {
        let response: JokeBatch = get_json(Provider::JokeApi, &[], Instant::now() + BUDGET)?;
        choose_joke(response, &recent)
            .ok_or_else(|| "JokeAPI had no new short joke in this batch. Try again.".into())
    })
    .await
}

fn choose_joke(response: JokeBatch, recent: &VecDeque<u32>) -> Option<(u32, String)> {
    response.jokes.into_iter().find_map(|joke| {
        if !joke.safe || recent.contains(&joke.id) {
            return None;
        }
        let text = match (joke.joke, joke.setup, joke.delivery) {
            (Some(line), _, _) => plain_text(&line),
            (_, Some(setup), Some(delivery)) => {
                format!("{}\n{}", plain_text(&setup), plain_text(&delivery))
            }
            _ => return None,
        };
        (!text.is_empty() && text.chars().count() <= 160).then_some((joke.id, text))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_and_pronunciation_are_not_facts() {
        let html = r#"<p>Anime (Japanese: アニメ; IPA: [aɲime]) is animation originating from Japan.</p>
            <p>A Japanese film studio produced its first colour feature in 1958.<sup class="reference">[1]</sup>
            The studio adapted several stories for theatrical release.</p>"#;
        let fact = extract_detail(html, "Anime", 1, &VecDeque::new()).unwrap();
        assert_eq!(
            fact,
            "A Japanese film studio produced its first colour feature in 1958."
        );
        let recent = VecDeque::from([(1, fact.clone())]);
        assert_ne!(
            extract_detail(html, "Anime", 1, &recent).as_deref(),
            Some(fact.as_str())
        );
        assert!(
            extract_detail(
                "<p>Anime is a form of animation.</p>",
                "Anime",
                1,
                &VecDeque::new()
            )
            .is_none()
        );
    }

    #[test]
    fn curated_topics_accept_standalone_details_without_dates() {
        let line =
            "Switching tasks can interfere with the ability to suppress a familiar response.";
        let paragraphs = || {
            [
                "In engineering, debugging is the process of finding the source of errors.".into(),
                "A power nap is intended to quickly revitalize the sleeper.".into(),
                line.into(),
                "However, the effects are not always the same for everyone.".into(),
            ]
        };
        assert!(
            choose_detail(paragraphs(), "Task switching", 1, &VecDeque::new(), false).is_none()
        );
        assert_eq!(
            choose_detail(paragraphs(), "Task switching", 1, &VecDeque::new(), true).as_deref(),
            Some(line)
        );
        assert!(
            choose_detail(
                paragraphs(),
                "Task switching",
                1,
                &VecDeque::from([(1, line.into())]),
                true
            )
            .is_none()
        );
    }

    #[test]
    fn jokes_skip_unsafe_or_recent_results() {
        let batch = serde_json::from_str(
            r#"{"jokes":[
            {"id":1,"safe":false,"joke":"Excluded."},
            {"id":2,"safe":true,"joke":"Old joke."},
            {"id":3,"safe":true,"setup":"Test setup","delivery":"Test punchline"}
        ]}"#,
        )
        .unwrap();
        assert_eq!(
            choose_joke(batch, &VecDeque::from([2])),
            Some((3, "Test setup\nTest punchline".into()))
        );
    }
}
