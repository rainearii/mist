//! One route at a time, reviewed first or started by a map click. The mapper
//! confirms each move by updating player_room. A failed step is never retried,
//! even after reconnecting.
use crate::route::{self, Step};
use mud_client::Session;
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);
// A browser can still have a Start request in flight from a previous connection.
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Idle,
    Preview,
    Ready,
    Waiting(Instant),
    Stopped(&'static str),
    Arrived,
}

/// The one route being shown or walked.
#[derive(Default)]
pub struct Walk {
    id: u32,
    state: State,
    steps: Vec<Step>,
    destination: String,
    completed: usize,
}

impl Walk {
    /// Does nothing while a walk is under way.
    pub fn preview(&mut self, session: &Session, from: i32, to: i32) {
        if matches!(self.state, State::Ready | State::Waiting(_)) {
            return;
        }
        self.cancel();
        self.id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        if !self.available(session) {
            return;
        }
        if session.profile.map.borrow().player_room != Some(from) {
            self.state = State::Stopped("Your position changed. Select a destination again.");
            return;
        }
        self.state = match route::plan(session, from, to) {
            Ok(steps) if steps.is_empty() => State::Arrived,
            Ok(steps) => {
                self.destination = session
                    .profile
                    .map
                    .borrow()
                    .rooms
                    .room(to)
                    .map(|room| room.name.chars().take(100).collect())
                    .unwrap_or_default();
                self.steps = steps;
                State::Preview
            }
            Err(message) => State::Stopped(message),
        };
    }

    fn available(&mut self, session: &Session) -> bool {
        if !session.profile.automation.borrow().connected {
            self.state = State::Stopped("Disconnected.");
        } else if session.remote_echo {
            self.state = State::Stopped("Movement disabled during hidden input.");
        } else {
            return true;
        }
        false
    }

    /// Only the route that was previewed can start.
    pub fn start(&mut self, session: &Session, id: u32) {
        if self.id == id && matches!(self.state, State::Preview) && self.available(session) {
            self.state = State::Ready;
        }
    }

    /// Plan and start in one request. A walk already under way is left alone.
    pub fn go(&mut self, session: &Session, from: i32, to: i32) {
        self.preview(session, from, to);
        self.start(session, self.id);
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Sends the next step only after the mapper confirmed the last one. Returns how long to wait.
    pub fn tick(&mut self, session: &mut Session, now: Instant) -> Option<Duration> {
        if !matches!(self.state, State::Preview | State::Ready | State::Waiting(_)) || !self.available(session) {
            return None;
        }
        let position = session.profile.map.borrow().player_room;
        if let State::Waiting(deadline) = self.state {
            let pending = &self.steps[self.completed];
            if now >= deadline {
                self.state = State::Stopped("Timed out waiting for the mapper to confirm movement.");
                return None;
            }
            if position == Some(pending.from) {
                return Some(deadline - now);
            }
            if position != Some(pending.to) {
                self.state = State::Stopped("Unexpected room. Check your position.");
                return None;
            }
            self.completed += 1;
            if self.completed == self.steps.len() {
                self.state = State::Arrived;
                return None;
            }
            self.state = State::Ready;
        }
        let step = &self.steps[self.completed];
        if position != Some(step.from) || !route::valid(session, step) {
            self.state = State::Stopped("Position or exit changed. Select a new route.");
            return None;
        }
        if matches!(self.state, State::Preview) {
            return None;
        }
        // Drop map borrows before user aliases run. Never advance more than
        // one command per tick, even if an alias updates the mapper itself.
        if session.input(step.direction).is_err() {
            self.state = State::Stopped("Could not submit movement.");
            return None;
        }
        self.state = State::Waiting(now + TIMEOUT);
        // A Lua alias can update the current room synchronously. Schedule
        // a fresh turn instead of sleeping through the acknowledgement.
        if session.profile.map.borrow().player_room != position {
            Some(Duration::ZERO)
        } else {
            Some(TIMEOUT)
        }
    }

    pub fn snapshot(&self) -> Value {
        let (status, message) = match self.state {
            State::Idle => return Value::Null,
            State::Preview => ("preview", "Review the route before walking."),
            State::Ready | State::Waiting(_) => ("walking", "Walking"),
            State::Stopped(reason) => ("stopped", reason),
            State::Arrived => ("arrived", "Destination reached."),
        };
        let rooms: Vec<_> = self
            .steps
            .first()
            .map(|s| s.from)
            .into_iter()
            .chain(self.steps.iter().map(|s| s.to))
            .collect();
        let directions: Vec<_> = self.steps.iter().map(|s| s.direction).collect();
        json!({
            "id": self.id, "status": status, "message": message,
            "rooms": rooms, "directions": directions, "completed": self.completed, "destination": self.destination
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Session, Walk) {
        let mut session = Session::new("walk", ".".as_ref()).unwrap();
        session.connect("localhost", 23);
        session
            .lua
            .load(
                r#"
            local area = addAreaName("Trail")
            for n=1,4 do addRoom(n, area) end
            setExit(1,2,"e"); setExit(2,3,"n"); centerview(1)
        "#,
            )
            .exec()
            .unwrap();
        let mut walk = Walk::default();
        walk.preview(&session, 1, 3);
        assert_eq!(walk.snapshot()["rooms"], json!([1, 2, 3]));
        assert_eq!(walk.snapshot()["directions"], json!(["e", "n"]));
        (session, walk)
    }

    #[test]
    fn each_move_needs_confirmation_without_repeating_or_restarting() {
        let (mut session, mut walk) = setup();
        let now = Instant::now();
        let old = walk.id;
        walk.preview(&session, 1, 3);
        walk.start(&session, old);
        assert_eq!(walk.tick(&mut session, now), None);
        assert!(session.take_output().is_empty());
        walk.start(&session, walk.id);
        assert_eq!(walk.tick(&mut session, now), Some(TIMEOUT));
        assert_eq!(session.take_output(), b"e\r\n");
        walk.start(&session, walk.id);
        walk.preview(&session, 1, 2);
        assert_eq!(
            walk.tick(&mut session, now + Duration::from_secs(1)),
            Some(TIMEOUT - Duration::from_secs(1))
        );
        assert!(session.take_output().is_empty());
        session.lua.load("centerview(2)").exec().unwrap();
        walk.tick(&mut session, now + Duration::from_secs(2));
        assert_eq!(session.take_output(), b"n\r\n");
        assert_eq!(walk.snapshot()["completed"], 1);
        session.lua.load("centerview(3)").exec().unwrap();
        assert_eq!(walk.tick(&mut session, now + Duration::from_secs(3)), None);
        assert_eq!(walk.snapshot()["status"], "arrived");
        assert_eq!(walk.snapshot()["completed"], 2);
        assert!(session.take_output().is_empty());
    }

    #[test]
    fn a_direct_walk_starts_once_and_never_replaces_a_running_one() {
        let (mut session, mut walk) = setup();
        let now = Instant::now();
        walk.go(&session, 1, 3);
        assert_eq!(walk.tick(&mut session, now), Some(TIMEOUT));
        assert_eq!(session.take_output(), b"e\r\n");
        let running = walk.snapshot();
        walk.go(&session, 1, 2);
        assert_eq!(walk.snapshot(), running);
        walk.tick(&mut session, now + Duration::from_secs(1));
        assert!(session.take_output().is_empty());
        walk.cancel();
        // No route, and a click made before the position changed.
        for (from, to) in [(1, 4), (2, 3)] {
            walk.go(&session, from, to);
            assert_eq!(walk.snapshot()["status"], "stopped");
            assert_eq!(walk.tick(&mut session, now), None);
            assert!(session.take_output().is_empty());
        }
    }

    #[test]
    fn synchronous_mapper_confirmation_wakes_the_next_turn() {
        let (mut session, mut walk) = setup();
        session
            .lua
            .load(r#"tempAlias("^e$",function() send("east",false); centerview(2) end)"#)
            .exec()
            .unwrap();
        walk.start(&session, walk.id);
        let now = Instant::now();
        assert_eq!(walk.tick(&mut session, now), Some(Duration::ZERO));
        assert_eq!(session.take_output(), b"east\r\n");
        assert_eq!(walk.tick(&mut session, now), Some(TIMEOUT));
        assert_eq!(session.take_output(), b"n\r\n");
    }

    #[test]
    fn changed_conditions_never_send_the_next_step() {
        for change in ["lock", "secret", "disconnect", "timeout", "deviation", "cancel"] {
            let (mut session, mut walk) = setup();
            let now = Instant::now();
            walk.start(&session, walk.id);
            walk.tick(&mut session, now);
            assert_eq!(session.take_output(), b"e\r\n");
            session.lua.load("centerview(2)").exec().unwrap();
            let mut next = now;
            match change {
                "lock" => session.lua.load("lockExit(2,'n',true)").exec().unwrap(),
                "secret" => session.mark_remote_echo(true),
                "disconnect" => session.disconnect(),
                "timeout" => next += TIMEOUT,
                "deviation" => session.lua.load("centerview(4)").exec().unwrap(),
                "cancel" => walk.cancel(),
                _ => unreachable!(),
            }
            assert_eq!(walk.tick(&mut session, next), None, "{change}");
            if change == "cancel" {
                assert_eq!(walk.snapshot(), Value::Null);
            } else {
                assert_eq!(walk.snapshot()["status"], "stopped", "{change}");
            }
            assert!(session.take_output().is_empty(), "{change}");
        }
    }
}
