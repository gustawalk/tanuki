use std::time::Duration;
use tanuki_pet::{Animation, Pet, State};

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

fn duration_ms(animation: &Animation) -> f64 {
    f64::from(animation.frames * animation.frame_ms)
}

pub struct Player {
    state: State,
    elapsed: f64,
    reaction: Option<(State, f64)>,
    yawn_elapsed: f64,
    sleep_state: Option<State>,
    sleep_cycle: usize,
    play_cycle: usize,
    idle_play_wait: f64,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            state: State::Idle,
            elapsed: 0.0,
            reaction: None,
            yawn_elapsed: 0.0,
            sleep_state: None,
            sleep_cycle: 0,
            play_cycle: 0,
            idle_play_wait: 0.0,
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
        if let Some((state, elapsed)) = &mut self.reaction
            && !signals.attention
        {
            let (animation, _) = pet.animation(*state);
            if self.state == *state {
                *elapsed += step;
            }
            if *elapsed >= duration_ms(animation) {
                self.reaction = None;
            }
        }
        if !signals.asleep {
            self.sleep_state = None;
        }
        if !signals.tired && !signals.asleep {
            self.yawn_elapsed = 0.0;
        }
        let play_allowed =
            visible && !signals.attention && !signals.working && !signals.asleep && !signals.tired;
        if !play_allowed {
            self.idle_play_wait = 0.0;
            if self
                .reaction
                .is_some_and(|(state, _)| matches!(state, State::PlayOne | State::PlayTwo))
            {
                self.reaction = None;
            }
        } else if self.reaction.is_none() {
            // Measure the wait in wall time so changing sprite speed only changes motion.
            self.idle_play_wait += delta.as_secs_f64();
            let delays = [45.0, 70.0, 55.0];
            let idle_cycle = duration_ms(pet.animation(State::Idle).0);
            let idle_loop_ended = self.state == State::Idle && self.elapsed + step >= idle_cycle;
            if idle_loop_ended && self.idle_play_wait >= delays[self.play_cycle % delays.len()] {
                self.idle_play_wait = 0.0;
                let (preferred, alternate) = if self.play_cycle % 2 == 0 {
                    (State::PlayOne, State::PlayTwo)
                } else {
                    (State::PlayTwo, State::PlayOne)
                };
                self.play_cycle = self.play_cycle.wrapping_add(1);
                if let Some(state) = [preferred, alternate]
                    .into_iter()
                    .find(|state| pet.has_animation(*state))
                {
                    self.react(state);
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
            *self.sleep_state.get_or_insert_with(|| {
                let variants: Vec<_> = [State::Sleep, State::SleepOne]
                    .into_iter()
                    .filter(|state| pet.has_animation(*state))
                    .collect();
                if variants.is_empty() {
                    State::Sleep
                } else {
                    let chosen = variants[self.sleep_cycle % variants.len()];
                    self.sleep_cycle = self.sleep_cycle.wrapping_add(1);
                    chosen
                }
            })
        } else if signals.tired {
            if self.state == State::Tired {
                self.yawn_elapsed += step;
            }
            if self.yawn_elapsed >= duration_ms(pet.animation(State::Tired).0) {
                State::IdleTired
            } else {
                State::Tired
            }
        } else {
            State::Idle
        };
        let (animation, actual) = pet.animation(next);
        if let Some((_, elapsed)) = self.reaction.filter(|(state, _)| *state == next) {
            self.elapsed = elapsed;
        } else if next == State::Tired {
            self.elapsed = self.yawn_elapsed;
        } else if self.state == next {
            self.elapsed = (self.elapsed + step) % duration_ms(animation);
        } else {
            self.elapsed = 0.0;
        }
        self.state = next;
        if next == State::IdleTired && actual == State::Idle && pet.has_animation(State::Tired) {
            return (State::Tired, pet.animation(State::Tired).0.frames - 1);
        }
        let frame = ((self.elapsed / f64::from(animation.frame_ms)) as u32) % animation.frames;
        (actual, frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waking_during_a_rest_stops_the_tired_cycle() {
        let pet = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let mut player = Player::default();
        let tired = Signals {
            tired: true,
            ..Signals::default()
        };
        let tired_ms =
            pet.animation(State::Tired).0.frames * pet.animation(State::Tired).0.frame_ms;
        player.advance(
            &pet,
            tired,
            true,
            1.0,
            Duration::from_millis(u64::from(tired_ms + 1)),
        );
        assert_eq!(
            player
                .advance(
                    &pet,
                    Signals::default(),
                    true,
                    1.0,
                    Duration::from_millis(50)
                )
                .0,
            State::Idle
        );
        // A later tired period starts with a fresh yawn.
        assert_eq!(
            player
                .advance(&pet, tired, true, 1.0, Duration::from_millis(50))
                .0,
            State::Tired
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
