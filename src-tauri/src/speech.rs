use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tanuki_command::ScheduleKind;
use tanuki_event::Kind;

use crate::model::SpeechInterval;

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

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum BalloonStyle {
    Standard,
    AgentContext,
    AgentReply,
}

/// Extra time a hovered balloon may stay up before it expires anyway.
const HOVER_GRACE: Duration = Duration::from_secs(5);

pub struct Balloon {
    pub text: String,
    pub style: BalloonStyle,
    /// Unpaused display time left, used while the pointer reads the balloon.
    remaining: Duration,
    /// Display time left regardless of hover, used to decide replacement.
    base_remaining: Duration,
    /// Hover time already spent pausing the display.
    hover_paused: Duration,
    updated_at: Instant,
}

impl Balloon {
    pub fn new(text: String, now: Instant) -> Self {
        let characters = text.chars().count().min(350) as u64;
        let remaining = Duration::from_millis((2500 + characters * 45).max(3500));
        Self {
            text,
            style: BalloonStyle::Standard,
            remaining,
            base_remaining: remaining,
            hover_paused: Duration::ZERO,
            updated_at: now,
        }
    }

    pub fn cap_duration(&mut self, limit: Duration) {
        self.remaining = self.remaining.min(limit);
        self.base_remaining = self.base_remaining.min(limit);
    }

    /// Advances the balloon timers.
    ///
    /// Hovering pauses the countdown for a short grace period so the message can
    /// be read, but it never keeps the balloon up forever. When `replace` is set
    /// and the base display time has already elapsed, a queued message wins and
    /// the balloon expires even while the pointer is still over it.
    pub fn advance(&mut self, now: Instant, hovered: bool, replace: bool) -> bool {
        let elapsed = now.saturating_duration_since(self.updated_at);
        self.updated_at = now;
        self.base_remaining = self.base_remaining.saturating_sub(elapsed);
        if replace && self.base_remaining.is_zero() {
            self.remaining = Duration::ZERO;
        } else if hovered {
            let pause = elapsed.min(HOVER_GRACE.saturating_sub(self.hover_paused));
            self.hover_paused += pause;
            self.remaining = self.remaining.saturating_sub(elapsed - pause);
        } else {
            self.remaining = self.remaining.saturating_sub(elapsed);
        }
        !self.remaining.is_zero()
    }
}

const LINES: [&[&str]; 9] = [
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
        "I wonder where all the good leaves went.",
        "Quiet day. Good for a little stretch.",
        "If you hear a rustle, it’s probably my tail.",
        "I’m making the most of this patch of desktop.",
    ],
];

#[derive(Default)]
pub struct Speech {
    last: [Option<usize>; LINES.len()],
    pending: VecDeque<(String, BalloonStyle)>,
}

impl Speech {
    fn line(&mut self, kind: usize, agent: &str, detail: &str) -> String {
        let lines = LINES[kind];
        let mut index = rand::random::<u32>() as usize % lines.len();
        if self.last[kind] == Some(index) {
            index = (index + 1) % lines.len();
        }
        self.last[kind] = Some(index);
        let mut text = lines[index].replace("{agent}", agent);
        if !detail.is_empty() {
            text.push_str("\n");
            text.push_str(detail);
        }
        text
    }

    pub fn agent(&mut self, kind: Kind, source: &str, project: &str) -> Option<String> {
        let index = match kind {
            Kind::SessionStart => 0,
            Kind::PromptSubmitted => 1,
            Kind::TurnCompleted => 2,
            Kind::TaskSucceeded => 3,
            _ => return None,
        };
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

    pub fn working(&mut self) -> String {
        self.line(6, "", "")
    }

    pub fn idle(&mut self) -> String {
        self.line(8, "", "")
    }

    pub fn interaction(&mut self) -> String {
        self.line(7, "", "")
    }

    pub fn enqueue(&mut self, text: String) {
        self.enqueue_message(text, BalloonStyle::Standard);
    }

    pub fn enqueue_agent(&mut self, text: String, has_context: bool) {
        let style = if has_context {
            BalloonStyle::AgentContext
        } else {
            BalloonStyle::AgentReply
        };
        self.enqueue_message(text, style);
    }

    fn enqueue_message(&mut self, text: String, style: BalloonStyle) {
        if self.pending.len() == 8 {
            self.pending.pop_front();
        }
        self.pending.push_back((text, style));
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn pop_balloon(&mut self, now: Instant) -> Option<Balloon> {
        self.pending.pop_front().map(|(text, style)| {
            let mut balloon = Balloon::new(text, now);
            balloon.style = style;
            balloon
        })
    }
}

#[cfg(test)]
mod tests {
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
    fn queued_message_replaces_an_expired_balloon_while_hovered() {
        let now = Instant::now();
        let mut balloon = Balloon::new("Timer set for 10 seconds.".into(), now);
        let base = balloon.base_remaining;
        assert!(balloon.advance(now + base - Duration::from_millis(1), true, true));
        assert!(!balloon.advance(now + base, true, true));
    }

    #[test]
    fn hovering_does_not_hold_a_balloon_past_its_grace_period() {
        let now = Instant::now();
        let mut balloon = Balloon::new("Hi!".into(), now);
        let base = balloon.base_remaining;
        let almost = base + HOVER_GRACE - Duration::from_millis(1);
        assert!(balloon.advance(now + almost, true, false));
        assert!(!balloon.advance(now + base + HOVER_GRACE, true, false));
    }

    #[test]
    fn wording_varies_without_losing_the_agent_or_reminder() {
        let mut speech = Speech::default();
        let first = speech
            .agent(Kind::TurnCompleted, "Codex", "Tanuki")
            .unwrap();
        let second = speech
            .agent(Kind::TurnCompleted, "Codex", "Tanuki")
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
