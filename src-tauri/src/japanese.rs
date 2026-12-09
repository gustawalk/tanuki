use crate::remote::{self, Provider};
use rand::seq::SliceRandom;
use serde::Deserialize;
use std::time::{Duration, Instant};

const WORDS: &[(&str, &str, &str)] = &[
    ("天", "てん", "heaven"),
    ("水", "みず", "water"),
    ("猫", "ねこ", "cat"),
    ("山", "やま", "mountain"),
    ("本", "ほん", "book"),
    ("朝", "あさ", "morning"),
    ("花", "はな", "flower"),
    ("雪", "ゆき", "snow"),
];

#[derive(Default)]
pub struct Quiz {
    next: usize,
    active: Option<(usize, usize)>,
}

impl Quiz {
    pub fn practice(&mut self, term: &str) -> Option<Result<String, String>> {
        let mut parts = term.splitn(2, char::is_whitespace);
        match parts.next()? {
            "quiz" if parts.next().is_none() => {
                let index = self.next;
                self.next = (index + 1) % WORDS.len();
                let (word, reading, meaning) = WORDS[index];
                let mut choices = [
                    meaning,
                    WORDS[(index + 1) % WORDS.len()].2,
                    WORDS[(index + 2) % WORDS.len()].2,
                ];
                choices.shuffle(&mut rand::thread_rng());
                let [first, second, third] = choices;
                let correct = choices
                    .iter()
                    .position(|choice| *choice == meaning)
                    .unwrap()
                    + 1;
                self.active = Some((index, correct));
                Some(Ok(format!(
                    "What does {word} ({reading}) mean?\n1. {first}\n2. {second}\n3. {third}\nEnter jp answer 1, 2, or 3."
                )))
            }
            "answer" => {
                let choice = parts
                    .next()
                    .and_then(|arg| arg.trim().parse::<usize>().ok());
                let Some(choice @ 1..=3) = choice else {
                    return Some(Err("Usage: /jp answer <1|2|3>".into()));
                };
                let Some((index, correct)) = self.active.take() else {
                    return Some(Err("Start a quiz with /jp quiz.".into()));
                };
                let (word, reading, meaning) = WORDS[index];
                let feedback = if choice == correct {
                    "Correct!"
                } else {
                    "Good try!"
                };
                Some(Ok(format!(
                    "{feedback} {word} ({reading}) means {meaning}."
                )))
            }
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Search {
    data: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    japanese: Vec<Spelling>,
    senses: Vec<Sense>,
}

#[derive(Deserialize)]
struct Spelling {
    word: Option<String>,
    reading: Option<String>,
}

#[derive(Deserialize)]
struct Sense {
    english_definitions: Vec<String>,
}

pub async fn lookup(term: String) -> Result<String, String> {
    if term.chars().count() > 80 || term.chars().any(char::is_control) {
        return Err("Enter a Japanese lookup of 1–80 characters.".into());
    }
    if let Some(&(word, reading, meaning)) = WORDS
        .iter()
        .find(|&&(word, reading, _)| term == word || term == reading)
    {
        return Ok(format!("{word}（{reading}）\n{meaning}"));
    }
    remote::lookup(move || {
        let result: Search = remote::get_json(
            Provider::Jisho,
            &[&format!("keyword={term}")],
            Instant::now() + Duration::from_secs(5),
        )?;
        let entries = result
            .data
            .into_iter()
            .filter_map(|entry| {
                let spelling = entry
                    .japanese
                    .iter()
                    .find(|form| {
                        form.word.as_deref() == Some(&term)
                            || form.reading.as_deref() == Some(&term)
                    })
                    .or_else(|| entry.japanese.first())?;
                let reading = remote::plain_text(spelling.reading.as_deref().unwrap_or_default());
                let word = remote::plain_text(spelling.word.as_deref().unwrap_or(&reading));
                let meaning = entry
                    .senses
                    .iter()
                    .take(2)
                    .flat_map(|sense| sense.english_definitions.iter().take(3))
                    .map(|definition| remote::plain_text(definition))
                    .collect::<Vec<_>>()
                    .join("; ");
                if word.is_empty() || meaning.is_empty() {
                    return None;
                }
                let title = if reading.is_empty() || reading == word {
                    word
                } else {
                    format!("{word}（{reading}）")
                };
                Some(format!("{title}\n{meaning}"))
            })
            .take(3)
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return Err("No dictionary matches. Try a shorter word or phrase.".into());
        }
        Ok(format!("Jisho\n{}", entries.join("\n\n")))
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn looks_up_ten_offline() {
        assert_eq!(
            tauri::async_runtime::block_on(super::lookup("天".into())).unwrap(),
            "天（てん）\nheaven"
        );
    }

    use super::*;

    #[test]
    fn quiz_can_be_answered_once_and_invalid_input_preserves_it() {
        let mut quiz = Quiz::default();
        assert!(quiz.practice("answer 1").unwrap().is_err());
        assert!(quiz.practice("quiz").unwrap().unwrap().contains("天"));
        assert!(quiz.practice("answer 4").unwrap().is_err());
        let (_, correct) = quiz.active.unwrap();
        assert!(
            quiz.practice(&format!("answer {correct}"))
                .unwrap()
                .unwrap()
                .starts_with("Correct!")
        );
        assert!(quiz.practice("answer 1").unwrap().is_err());
        assert!(quiz.practice("天").is_none());
    }
}
