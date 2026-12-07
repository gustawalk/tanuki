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

/// The most idle loops the pet rests between tired yawns.
const MAX_REST_LOOPS: u32 = 5;

#[derive(Clone, Copy, Debug)]
enum TiredPhase {
    /// The pet is not in a tired period.
    Inactive,
    /// The tired animation is playing once.
    Yawning,
    /// The tired animation finished and the pet is back on idle for this many ms.
    Resting(f64),
}

fn duration_ms(animation: &Animation) -> f64 {
    f64::from(animation.frames * animation.frame_ms)
}

pub struct Player {
    state: State,
    elapsed: f64,
    reaction: Option<(State, f64)>,
    tired_phase: TiredPhase,
    tired_cycles: u32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            state: State::Idle,
            elapsed: 0.0,
            reaction: None,
            tired_phase: TiredPhase::Inactive,
            tired_cycles: 0,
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
        let shown = if next == State::Tired {
            self.advance_tired(pet, step)
        } else {
            self.tired_phase = TiredPhase::Inactive;
            let (animation, _) = pet.animation(next);
            if let Some((_, elapsed)) = self.reaction.filter(|(state, _)| *state == next) {
                self.elapsed = elapsed;
            } else if self.state == next {
                self.elapsed = (self.elapsed + step) % duration_ms(animation);
            } else {
                self.elapsed = 0.0;
            }
            self.state = next;
            next
        };
        let (animation, actual) = pet.animation(shown);
        let frame = ((self.elapsed / f64::from(animation.frame_ms)) as u32) % animation.frames;
        (actual, frame)
    }

    /// Runs the tired-period cycle: play the tired animation once, then rest on the
    /// idle animation for one to five loops before yawning again. This repeats until
    /// the caller stops signalling tired (the pet falls asleep or wakes up).
    fn advance_tired(&mut self, pet: &Pet, step: f64) -> State {
        if matches!(self.tired_phase, TiredPhase::Inactive) {
            self.tired_phase = TiredPhase::Yawning;
            self.state = State::Tired;
            self.elapsed = 0.0;
        }
        let mut remaining = step;
        // A tick is normally tiny. The bound only guards against pathological deltas.
        for _ in 0..10_000 {
            match self.tired_phase {
                TiredPhase::Inactive => unreachable!(),
                TiredPhase::Yawning => {
                    if self.state != State::Tired {
                        self.state = State::Tired;
                        self.elapsed = 0.0;
                    }
                    let yawning = duration_ms(pet.animation(State::Tired).0);
                    self.elapsed += remaining;
                    if self.elapsed < yawning {
                        return State::Tired;
                    }
                    remaining = self.elapsed - yawning;
                    self.elapsed = 0.0;
                    let idle = duration_ms(pet.animation(State::Idle).0);
                    let loops = 1 + self.tired_cycles % MAX_REST_LOOPS;
                    self.tired_cycles = self.tired_cycles.wrapping_add(1);
                    self.tired_phase = TiredPhase::Resting(idle * f64::from(loops));
                    self.state = State::Idle;
                }
                TiredPhase::Resting(rest) => {
                    if self.state != State::Idle {
                        self.state = State::Idle;
                        self.elapsed = 0.0;
                    }
                    let idle = duration_ms(pet.animation(State::Idle).0);
                    self.elapsed = (self.elapsed + remaining) % idle;
                    let left = rest - remaining;
                    if left > 0.0 {
                        self.tired_phase = TiredPhase::Resting(left);
                        return State::Idle;
                    }
                    remaining = -left;
                    self.tired_phase = TiredPhase::Yawning;
                    self.state = State::Tired;
                    self.elapsed = 0.0;
                }
            }
        }
        // Only reachable with an absurd delta; restart the cycle instead of hanging.
        self.tired_phase = TiredPhase::Yawning;
        self.state = State::Tired;
        self.elapsed = 0.0;
        State::Tired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tired_yawn_returns_to_idle_then_yawns_again() {
        let pet = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let mut player = Player::default();
        let tired = Signals {
            tired: true,
            ..Signals::default()
        };
        let tired_ms =
            pet.animation(State::Tired).0.frames * pet.animation(State::Tired).0.frame_ms;
        let idle_ms = pet.animation(State::Idle).0.frames * pet.animation(State::Idle).0.frame_ms;
        // Play the tired animation first.
        assert_eq!(
            player.advance(
                &pet,
                tired,
                true,
                1.0,
                Duration::from_millis(u64::from(tired_ms / 2))
            ),
            (State::Tired, 3)
        );
        // Finishing the yawn drops back to idle for a rest.
        assert_eq!(
            player
                .advance(
                    &pet,
                    tired,
                    true,
                    1.0,
                    Duration::from_millis(u64::from(tired_ms / 2 + 1))
                )
                .0,
            State::Idle
        );
        // Idle keeps playing while the rest lasts.
        assert_eq!(
            player
                .advance(
                    &pet,
                    tired,
                    true,
                    1.0,
                    Duration::from_millis(u64::from(idle_ms / 2))
                )
                .0,
            State::Idle
        );
        // One full idle loop later the pet yawns again.
        assert_eq!(
            player
                .advance(
                    &pet,
                    tired,
                    true,
                    1.0,
                    Duration::from_millis(u64::from(idle_ms))
                )
                .0,
            State::Tired
        );
    }

    #[test]
    fn tired_cycle_repeats_until_the_pet_sleeps() {
        let pet = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let mut player = Player::default();
        let tired = Signals {
            tired: true,
            ..Signals::default()
        };
        let asleep = Signals {
            asleep: true,
            ..Signals::default()
        };
        let tick = Duration::from_millis(100);
        let mut saw_idle = false;
        let mut yawns = 0;
        let mut last = State::Idle;
        for _ in 0..200 {
            let (state, _) = player.advance(&pet, tired, true, 1.0, tick);
            saw_idle |= state == State::Idle;
            if state == State::Tired && last != State::Tired {
                yawns += 1;
            }
            last = state;
        }
        assert!(
            saw_idle,
            "the tired period should return to idle between yawns"
        );
        assert!(
            yawns >= 2,
            "the pet should yawn more than once before sleeping"
        );
        assert_eq!(
            player.advance(&pet, asleep, true, 1.0, tick).0,
            State::Sleep
        );
    }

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
