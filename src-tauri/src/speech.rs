use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tanuki_command::ScheduleKind;
use tanuki_event::Kind;

use crate::{markdown, model::SpeechInterval};

#[derive(Default)]
pub struct Cadence(Option<(SpeechInterval, Instant)>);

impl Cadence {
    pub fn ready(&mut self, interval: Option<SpeechInterval>, now: Instant) -> bool {
        let Some(interval) = interval else {
            self.0 = None;
            return false;
        };
        if self.0.is_none_or(|(previous, _)| previous != interval) {
            self.postpone(interval, now);
        }
        self.0.is_some_and(|(_, due)| now >= due)
    }

    pub fn postpone(&mut self, interval: SpeechInterval, now: Instant) {
        self.0 = Some((interval, now + interval.delay()));
    }
}

#[derive(Clone, Copy, PartialEq)]
#[repr(i32)]
pub enum BalloonStyle {
    Standard,
    AgentContext,
    AgentReply,
    MarkdownAgentContext,
    MarkdownAgentReply,
    Approval,
    AssistantReply,
}

pub struct Balloon {
    pub text: String,
    pub style: BalloonStyle,
    markup: Option<String>,
    /// Unpaused display time left, used while the pointer reads the balloon.
    remaining: Duration,
    /// Wall-clock time until a queued message may replace this one.
    replace_after: Duration,
    updated_at: Instant,
}

impl Balloon {
    pub fn new(text: String, now: Instant) -> Self {
        let characters = text.chars().count().min(350) as u64;
        let remaining = Duration::from_millis((2500 + characters * 45).max(3500));
        Self {
            text,
            style: BalloonStyle::Standard,
            markup: None,
            remaining,
            replace_after: remaining,
            updated_at: now,
        }
    }

    pub fn display_text(&self) -> &str {
        self.markup.as_deref().unwrap_or(&self.text)
    }

    pub fn assistant_reply(text: String, now: Instant) -> Self {
        let mut balloon = Self::new(text, now);
        balloon.style = BalloonStyle::AssistantReply;
        #[cfg(target_os = "linux")]
        {
            balloon.markup = Some(markdown::pango_markup(&balloon.text));
        }
        balloon
    }

    pub fn cap_duration(&mut self, limit: Duration) {
        self.remaining = self.remaining.min(limit);
        self.replace_after = self.replace_after.min(limit);
    }

    /// Advances the balloon timers.
    ///
    /// Hovering pauses normal expiry, but a queued message may replace this one
    /// after its full display duration has elapsed.
    pub fn pause(&mut self, now: Instant) {
        self.updated_at = now;
    }

    pub fn advance(&mut self, now: Instant, hovered: bool, replace: bool) -> bool {
        let elapsed = now.saturating_duration_since(self.updated_at);
        self.updated_at = now;
        self.replace_after = self.replace_after.saturating_sub(elapsed);
        if replace && self.replace_after.is_zero() {
            self.remaining = Duration::ZERO;
        } else if !hovered {
            self.remaining = self.remaining.saturating_sub(elapsed);
        }
        !self.remaining.is_zero()
    }
}

const LINES: [&[&str]; 10] = [
    &[
        "{agent} just checked in.",
        "{agent} is here.",
        "Good to see you, {agent}.",
    ],
    &[
        "{agent} is on it.",
        "{agent} got to work.",
        "{agent} picked up the request.",
    ],
    &[
        "{agent} wrapped up its turn.",
        "{agent} has finished this round.",
        "{agent} is done for now.",
        "{agent} left a reply for you.",
        "{agent} is ready for your next message.",
        "{agent} just handed the turn back to you.",
    ],
    &[
        "{agent} finished the task.",
        "{agent} got the job done.",
        "Good news. {agent} completed the task.",
    ],
    &[
        "Time’s up!",
        "Your timer just went off.",
        "Ding! The timer’s done.",
    ],
    &[
        "A little reminder for you.",
        "You asked me to remind you.",
        "It's time for your reminder.",
    ],
    &[
        "Still working. One step at a time.",
        "I'm keeping an eye on this.",
        "A little progress is still progress.",
    ],
    &[
        "Hello! I’m right here.",
        "You got my attention.",
        "Hey! What are we working on?",
    ],
    &[
        "A quiet moment suits me.",
        "Taking a little pause.",
        "I like it here beside you.",
    ],
    &["Thinking…"],
];

#[derive(Default)]
pub struct Speech {
    last: [Option<usize>; LINES.len() + 2],
    pending: VecDeque<Balloon>,
}

impl Speech {
    fn line(&mut self, kind: usize, agent: &str, detail: &str) -> String {
        self.choose_line(kind, agent, detail, LINES[kind])
    }

    fn choose_line(
        &mut self,
        kind: usize,
        agent: &str,
        detail: &str,
        lines: &[impl AsRef<str>],
    ) -> String {
        let mut index = rand::random::<u32>() as usize % lines.len();
        if self.last[kind] == Some(index) {
            index = (index + 1) % lines.len();
        }
        self.last[kind] = Some(index);
        let mut text = lines[index].as_ref().replace("{agent}", agent);
        if !detail.is_empty() {
            text.push_str("\n");
            text.push_str(detail);
        }
        text
    }

    pub fn agent(
        &mut self,
        kind: Kind,
        source: &str,
        project: &str,
        pet_completion: &[String],
    ) -> Option<String> {
        let index = match kind {
            Kind::SessionStart => 0,
            Kind::PromptSubmitted => 1,
            Kind::TurnCompleted => 2,
            Kind::TaskSucceeded => 3,
            _ => return None,
        };
        if matches!(kind, Kind::TurnCompleted | Kind::TaskSucceeded) && !pet_completion.is_empty() {
            return Some(self.choose_line(index, source, project, pet_completion));
        }
        Some(self.line(index, source, project))
    }

    pub fn deadline(&mut self, kind: ScheduleKind, label: &str) {
        let (index, detail) = match kind {
            ScheduleKind::Timer => (4, if label == "Timer" { "" } else { label }),
            ScheduleKind::Reminder => (5, label),
        };
        let text = self.line(index, "", detail);
        self.enqueue(text);
    }

    pub fn thinking(&mut self, phrases: &[String]) -> String {
        self.pet_line(9, phrases).unwrap_or_else(|| self.line(9, "", ""))
    }

    pub fn chat_error(&mut self, phrases: &[String]) -> Option<String> {
        self.pet_line(LINES.len() + 1, phrases)
    }

    pub fn working(&mut self) -> String {
        self.line(6, "", "")
    }

    pub fn pet_line(&mut self, kind: usize, phrases: &[String]) -> Option<String> {
        (!phrases.is_empty()).then(|| self.choose_line(kind, "", "", phrases))
    }

    pub fn idle(&mut self) -> String {
        self.line(8, "", "")
    }

    pub fn interaction(&mut self) -> String {
        self.line(7, "", "")
    }

    pub fn enqueue(&mut self, text: String) {
        self.enqueue_balloon(Balloon::new(text, Instant::now()));
    }

    pub fn enqueue_agent(&mut self, mut text: String, has_context: bool, reply: Option<&str>) {
        let markup = reply.map(|reply| {
            let escaped = crate::markdown::markup_escape_text(&text);
            format!("{escaped}\n{}", markdown::pango_markup(reply))
        });
        if let Some(reply) = reply {
            text.push('\n');
            text.push_str(reply);
        }
        let mut balloon = Balloon::new(text, Instant::now());
        balloon.style = match (markup.is_some(), has_context) {
            (false, true) => BalloonStyle::AgentContext,
            (false, false) => BalloonStyle::AgentReply,
            (true, true) => BalloonStyle::MarkdownAgentContext,
            (true, false) => BalloonStyle::MarkdownAgentReply,
        };
        balloon.markup = markup;
        self.enqueue_balloon(balloon);
    }

    fn enqueue_balloon(&mut self, balloon: Balloon) {
        if self.pending.len() == 8 {
            self.pending.pop_front();
        }
        self.pending.push_back(balloon);
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn pop_balloon(&mut self, now: Instant) -> Option<Balloon> {
        let mut balloon = self.pending.pop_front()?;
        balloon.updated_at = now;
        Some(balloon)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn thinking_uses_pack_phrases_with_a_default() {
        let mut speech = Speech::default();
        assert_eq!(speech.thinking(&[]), "Thinking…");
        let phrases = ["Looking into it.".into(), "One moment.".into()];
        let first = speech.thinking(&phrases);
        let second = speech.thinking(&phrases);
        assert!(phrases.contains(&first) && phrases.contains(&second));
        assert_ne!(first, second);
    }

    use super::*;

    #[test]
    fn speech_cadence_waits_for_the_interval_and_can_defer_when_busy() {
        let mut cadence = Cadence::default();
        let interval = SpeechInterval {
            min_seconds: 300,
            max_seconds: 300,
        };
        let now = Instant::now();
        assert!(!cadence.ready(Some(interval), now));
        assert!(!cadence.ready(Some(interval), now + Duration::from_secs(299)));
        assert!(cadence.ready(Some(interval), now + Duration::from_secs(300)));
        let later = now + Duration::from_secs(600);
        assert!(cadence.ready(Some(interval), later));
        cadence.postpone(interval, later);
        assert!(!cadence.ready(Some(interval), later));
    }

    #[test]
    fn balloon_duration_tracks_characters_and_pauses_when_hovered() {
        let now = Instant::now();
        let mut short = Balloon::new("Hi!".into(), now);
        let mut long = Balloon::new("é".repeat(100), now);
        assert_eq!(long.remaining, Balloon::new("a".repeat(100), now).remaining);

        let after_four_seconds = now + Duration::from_secs(4);
        assert!(!short.advance(after_four_seconds, false, false));
        assert!(long.advance(after_four_seconds, false, false));

        let hovered = after_four_seconds + Duration::from_secs(2);
        assert!(long.advance(hovered, true, false));
        assert!(long.advance(hovered + Duration::from_secs(2), false, false));
        assert!(!long.advance(hovered + Duration::from_secs(3), false, false));
    }

    #[test]
    fn queued_message_replaces_a_balloon_after_its_display_time_even_while_hovered() {
        let now = Instant::now();
        let mut balloon = Balloon::new("Timer set for 10 seconds.".into(), now);
        let duration = balloon.replace_after;
        assert!(balloon.advance(now + duration - Duration::from_millis(1), true, true));
        assert!(!balloon.advance(now + duration, true, true));
    }

    #[test]
    fn hovering_keeps_a_balloon_visible_until_pointer_leaves() {
        let now = Instant::now();
        let mut balloon = Balloon::new("Hi!".into(), now);
        let duration = balloon.replace_after;
        assert!(balloon.advance(now + duration + Duration::from_secs(60), true, false));
        assert!(!balloon.advance(now + duration * 2 + Duration::from_secs(60), false, false));
    }

    #[test]
    fn completion_uses_pet_phrases_with_a_default() {
        let mut speech = Speech::default();
        let pet = vec!["Tail up for {agent}!".to_owned()];
        for kind in [Kind::TurnCompleted, Kind::TaskSucceeded] {
            assert_eq!(
                speech.agent(kind, "Codex", "project", &pet).as_deref(),
                Some("Tail up for Codex!\nproject")
            );
            assert!(speech.agent(kind, "Codex", "project", &[]).unwrap().contains("Codex"));
        }
    }

    #[test]
    fn assistant_balloon_formats_the_whole_reply() {
        let balloon = Balloon::assistant_reply("**hi**\n*there* <b>raw</b>".into(), Instant::now());
        assert!(matches!(balloon.style, BalloonStyle::AssistantReply));
        #[cfg(target_os = "linux")]
        assert_eq!(
            balloon.display_text(),
            "<b>hi</b>\n<i>there</i> &lt;b&gt;raw&lt;/b&gt;"
        );
        #[cfg(windows)]
        assert_eq!(balloon.display_text(), "**hi**\n*there* <b>raw</b>");
    }

    #[test]
    fn agent_balloon_formats_only_the_reply() {
        let mut speech = Speech::default();
        let pet = vec!["Finished, {agent}!".to_owned()];
        let text = speech.agent(Kind::TurnCompleted, "Codex", "<project> **name**", &pet).unwrap();
        speech.enqueue_agent(text, true, Some("**word**"));
        let balloon = speech.pop_balloon(Instant::now()).unwrap();
        assert!(matches!(balloon.style, BalloonStyle::MarkdownAgentContext));
        assert_eq!(
            balloon.display_text(),
            "Finished, Codex!\n&lt;project&gt; **name**\n<b>word</b>"
        );

        speech.enqueue("Reminder\n**word**".into());
        assert_eq!(
            speech.pop_balloon(Instant::now()).unwrap().display_text(),
            "Reminder\n**word**"
        );
    }

    #[test]
    fn wording_varies_without_losing_the_agent_or_reminder() {
        let mut speech = Speech::default();
        let first = speech
            .agent(Kind::TurnCompleted, "Codex", "Tanuki", &[])
            .unwrap();
        let second = speech
            .agent(Kind::TurnCompleted, "Codex", "Tanuki", &[])
            .unwrap();
        assert_ne!(first, second);
        assert!(
            [first, second]
                .iter()
                .all(|line| line.starts_with("Codex") && line.ends_with("Tanuki"))
        );
        speech.deadline(ScheduleKind::Timer, "Tea");
        speech.deadline(ScheduleKind::Reminder, "Review");
        assert!(
            speech
                .pop_balloon(Instant::now())
                .unwrap()
                .text
                .ends_with("Tea")
        );
        assert!(
            speech
                .pop_balloon(Instant::now())
                .unwrap()
                .text
                .ends_with("Review")
        );
    }
}
