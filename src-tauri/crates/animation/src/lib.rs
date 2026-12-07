use std::time::Duration;
use tanuki_pet::{Pet, State};

#[derive(Clone, Copy, Default)]
pub struct Signals {
    pub attention: bool,
    pub working: bool,
    pub asleep: bool,
    pub tired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambient {
    Awake,
    Tired,
    Asleep,
}

impl Ambient {
    pub fn after(idle: Duration, tired_at: Duration, sleep_delay: Duration) -> Self {
        if idle >= tired_at.saturating_add(sleep_delay) {
            Self::Asleep
        } else if idle >= tired_at {
            Self::Tired
        } else {
            Self::Awake
        }
    }
}

pub struct Player {
    state: State,
    elapsed: f64,
    reaction: Option<(State, f64)>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            state: State::Idle,
            elapsed: 0.0,
            reaction: None,
        }
    }
}

impl Player {
    pub fn react(&mut self, state: State) {
        self.reaction = Some((state, 0.0));
        if self.state == state {
            self.elapsed = 0.0;
        }
    }

    pub fn advance(
        &mut self,
        pet: &Pet,
        signals: Signals,
        visible: bool,
        speed: f64,
        delta: Duration,
    ) -> (State, u32) {
        let step = if visible {
            delta.as_secs_f64() * 1000.0 * speed
        } else {
            0.0
        };
        if let Some((state, elapsed)) = &mut self.reaction {
            if !signals.attention {
                let (animation, _) = pet.animation(*state);
                if self.state == *state {
                    *elapsed += step;
                }
                if *elapsed >= f64::from(animation.frames * animation.frame_ms) {
                    self.reaction = None;
                }
            }
        }
        let next = if signals.attention {
            State::Attention
        } else if let Some((state, _)) = self.reaction {
            state
        } else if signals.working {
            State::Working
        } else if signals.asleep {
            State::Sleep
        } else if signals.tired {
            State::Tired
        } else {
            State::Idle
        };
        let (animation, actual) = pet.animation(next);
        let duration = f64::from(animation.frames * animation.frame_ms);
        if let Some((_, elapsed)) = self.reaction.filter(|(state, _)| *state == next) {
            self.elapsed = elapsed;
        } else if self.state == next {
            self.elapsed = if next == State::Tired && actual == State::Tired {
                (self.elapsed + step).min(duration - f64::from(animation.frame_ms))
            } else {
                (self.elapsed + step) % duration
            };
        } else {
            self.elapsed = 0.0;
        }
        self.state = next;
        (
            actual,
            (self.elapsed / f64::from(animation.frame_ms)) as u32 % animation.frames,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tired_animation_holds_the_final_pose() {
        let pet = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let mut player = Player::default();
        let tired = Signals {
            tired: true,
            ..Signals::default()
        };
        let elapsed = Duration::from_secs(20);
        assert_eq!(
            player.advance(&pet, tired, true, 1.0, elapsed),
            (State::Tired, 0)
        );
        let last = pet.animation(State::Tired).0.frames - 1;
        for _ in 0..3 {
            assert_eq!(
                player.advance(&pet, tired, true, 1.0, elapsed),
                (State::Tired, last)
            );
        }
        player.advance(&pet, Signals::default(), true, 1.0, elapsed);
        assert_eq!(
            player.advance(&pet, tired, true, 1.0, elapsed),
            (State::Tired, 0)
        );
    }

    #[test]
    fn inactivity_transitions_from_awake_to_tired_to_asleep() {
        let status = |seconds| {
            Ambient::after(
                Duration::from_secs(seconds),
                Duration::from_secs(17),
                Duration::from_secs(9),
            )
        };
        assert_eq!(status(16), Ambient::Awake);
        assert_eq!(status(17), Ambient::Tired);
        assert_eq!(status(25), Ambient::Tired);
        assert_eq!(status(26), Ambient::Asleep);
        assert_eq!(status(0), Ambient::Awake);
    }

    #[test]
    fn attention_interrupts_sleep_and_pauses_reaction() {
        let pet = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let mut player = Player::default();
        let mut signals = Signals {
            asleep: true,
            ..Signals::default()
        };
        let tick = Duration::from_millis(120);
        assert_eq!(
            player.advance(&pet, signals, true, 1.0, tick).0,
            State::Sleep
        );
        player.react(State::Happy);
        assert_eq!(
            player.advance(&pet, signals, true, 1.0, tick),
            (State::Happy, 0)
        );
        signals.attention = true;
        assert_eq!(
            player
                .advance(&pet, signals, true, 1.0, Duration::from_secs(10))
                .0,
            State::Attention
        );
        signals.attention = false;
        assert_eq!(
            player.advance(&pet, signals, false, 1.0, Duration::from_secs(10)),
            (State::Happy, 0)
        );
        assert_eq!(
            player
                .advance(&pet, signals, true, 1.0, Duration::from_secs(10))
                .0,
            State::Sleep
        );
    }
}
