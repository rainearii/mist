//! The index has to give the same calls, in the same order, as visiting every
//! trigger. Random profiles run both ways and their logs are compared.
use super::*;
use crate::profile::Profile;
use std::fmt::Write;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick(&mut self, from: &[&'static str]) -> &'static str {
        from[self.roll(from.len())]
    }
}

const WORDS: &[&str] = &[
    "goblin",
    "dragon",
    "orc",
    "arrives",
    "leaves",
    "é",
    "goblin arrives",
    "dragon leaves",
];
const REGEXES: &[&str] = &[
    "goblin (\\\\w+)",
    "^dragon",
    "(goblin|dragon) arrives",
    "goblin|dragon",
    "(?i)GOBLIN",
    "leaves$",
    "orc.*goblin",
    "(dragon)? leaves",
    "(goblin.*)",
    "^(\\\\w+) (\\\\w+)",
];

/// What a trigger does besides writing down that it ran.
fn action(dice: &mut Dice, names: usize) -> String {
    let name = dice.roll(names);
    match dice.roll(22) {
        0 => format!("disableTrigger('n{name}')"),
        1 | 2 => format!("enableTrigger('n{name}')"),
        3 => format!("setTriggerStayOpen('n{name}', {})", dice.roll(3)),
        4 => format!("setTriggerStayOpen('n{name}', 2)"),
        5 => format!("feed('{}')", dice.pick(WORDS)),
        6 => format!("killTrigger('n{name}')"),
        7 => format!(
            "tempTrigger('{0}', function() note('late {0}') end, 1)",
            dice.pick(WORDS)
        ),
        8 => format!(
            "permSubstringTrigger('late', 'n{name}', {{'{}'}}, 'note(\"late child\")')",
            dice.pick(WORDS)
        ),
        9 => "tempLineTrigger(1, 1, function() note('counted') end)".into(),
        _ => String::new(),
    }
}

fn profile(dice: &mut Dice) -> String {
    let count = 6 + dice.roll(20);
    let mut lua = String::new();
    for n in 0..count {
        let act = action(dice, count);
        // Actions stop after a while, so that nested lines come to an end.
        let body = format!("note('{n}:' .. tostring(matches and matches[1])); act(function() {act} end)");
        let parent = if n > 0 && dice.roll(3) > 0 {
            format!("n{}", dice.roll(n))
        } else {
            String::new()
        };
        let (word, regex) = (dice.pick(WORDS), dice.pick(REGEXES));
        let made = match dice.roll(9) {
            0 => format!("permGroup('n{n}', 'trigger', '{parent}')"),
            1 | 2 => format!("permSubstringTrigger('n{n}', '{parent}', {{'{word}'}}, [[{body}]])"),
            3 => format!(
                "permSubstringTrigger('n{n}', '{parent}', {{'{word}', '{}'}}, [[{body}]])",
                dice.pick(WORDS)
            ),
            4 => format!("permBeginOfLineStringTrigger('n{n}', '{parent}', {{'{word}'}}, [[{body}]])"),
            5 | 6 => format!("permRegexTrigger('n{n}', '{parent}', {{'{regex}'}}, [[{body}]])"),
            // Name, pattern, code, multiline, colours, filter, match all, colours, sound, stay open, line delta.
            _ => {
                let (multi, filter, stay, delta) = (dice.roll(2), dice.roll(2), dice.roll(3), dice.roll(2));
                let mut both = String::new();
                for pattern in [regex, dice.pick(REGEXES)] {
                    write!(both, "tempComplexRegexTrigger('n{n}', '{pattern}', [[{body}]], {multi}, 0, 0, {filter}, 0, 0, 0, '', {stay}, {delta}) ").unwrap();
                }
                both
            }
        };
        writeln!(lua, "{made}").unwrap();
    }
    lua
}

fn log(script: &str, lines: &[String], visit_all: bool) -> String {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    let shared = profile.automation.clone();
    shared.borrow_mut().pass.visit_all = visit_all;
    let feed = {
        let shared = shared.clone();
        lua.create_function(move |lua, text: String| process_line(lua, &shared, &text, false))
            .unwrap()
    };
    lua.globals().set("feed", feed).unwrap();
    lua.load("log, budget = {}, 40 function note(s) log[#log + 1] = s end function act(f) if budget > 0 then budget = budget - 1 f() end end")
        .exec()
        .unwrap();
    lua.load(script).exec().unwrap_or_else(|e| panic!("{e}\n{script}"));
    for line in lines {
        lua.load("note('-- line')").exec().unwrap();
        process_line(&lua, &shared, line, false).unwrap();
    }
    let mut out: String = lua.load("return table.concat(log, '\\n')").eval().unwrap();
    let state = shared.borrow();
    let mut left: Vec<_> = state.triggers.ids().collect();
    left.sort_unstable();
    let mut open: Vec<_> = state.remaining_open.iter().collect();
    open.sort_unstable();
    write!(out, "\n{left:?} {open:?} {:?}", state.errors).unwrap();
    out
}

#[test]
fn index_changes_no_call_and_no_order() {
    let compare = |seed: u64| {
        let mut dice = Dice(0x11E5 + seed);
        let mut calls = 0;
        for round in 0..60 {
            let script = profile(&mut dice);
            let lines: Vec<String> = (0..10)
                .map(|_| {
                    (0..dice.roll(4))
                        .map(|_| dice.pick(WORDS))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect();
            let all = log(&script, &lines, true);
            calls += all.lines().filter(|line| line.contains(':')).count();
            let picked = log(&script, &lines, false);
            assert_eq!(picked, all, "seed {seed} round {round}\n{script}\n{lines:?}");
        }
        calls
    };
    let calls: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8).map(|seed| scope.spawn(move || compare(seed))).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).sum()
    });
    assert!(calls > 6_000, "{calls}");
}

/// Without this the comparison above could pass with an index that picks all.
#[test]
fn only_possible_matches_get_a_turn() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load("for n = 1, 500 do tempTrigger('goblin number ' .. n .. '!', function() end) end")
        .exec()
        .unwrap();
    let shared = &profile.automation;
    let picks = Picks::new(&mut shared.borrow_mut(), "a goblin number 77!");
    let mut walk = Walk::new(&shared.borrow(), None, Some(&picks));
    let turns: Vec<_> = std::iter::from_fn(|| walk.next(shared, Some(&picks))).collect();
    assert!(turns.contains(&77) && turns.len() < 20, "{turns:?}");
}

#[test]
fn regexes_see_their_own_text_of_a_broken_row() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load("hits = 0 tempRegexTrigger('goblin', function() hits = hits + 1 end)")
        .exec()
        .unwrap();
    let line = LineInput {
        regex_text: Some("a goblin"),
        text: "a gob\u{fffd}lin",
        is_prompt: false,
        style: None,
    };
    run(&lua, &profile.automation, line, None).unwrap();
    assert_eq!(lua.globals().get::<i32>("hits").unwrap(), 1);
}

fn with_feed() -> (Lua, Profile) {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    let shared = profile.automation.clone();
    let feed = lua
        .create_function(move |lua, text: String| process_line(lua, &shared, &text, false))
        .unwrap();
    lua.globals().set("feed", feed).unwrap();
    (lua, profile)
}

/// The limit on endless chains counts generations across nested lines.
#[test]
fn a_nested_line_keeps_the_generation_of_what_it_runs() {
    let (lua, profile) = with_feed();
    let shared = profile.automation.clone();
    let newest = lua
        .create_function(move |_, ()| Ok(shared.borrow().pass.added.last().map(|added| added.generation)))
        .unwrap();
    lua.globals().set("newest", newest).unwrap();
    lua.load(
        "tempTrigger('outer', function()
            tempTrigger('inner', function() tempTrigger('x', function() end) generation = newest() end)
            feed('inner')
        end)
        feed('outer') assert(generation == 2, generation)",
    )
    .exec()
    .unwrap();
}

#[test]
fn a_nested_line_leaves_triggers_over_the_limit_for_the_next_line() {
    let (lua, _profile) = with_feed();
    lua.load(format!(
        "hits = 0
        tempTrigger('outer', function()
            for _ = 1, {MAX_ADDITIONS} do tempTrigger('x', function() end) end
            tempTrigger('late', function() hits = hits + 1 end)
            feed('late') assert(hits == 0)
        end, 1)
        feed('outer') feed('late') assert(hits == 1)"
    ))
    .exec()
    .unwrap();
}

/// A nested line stops an endless chain as soon as it gets to it, even when
/// the line does not match.
#[test]
fn a_nested_line_stops_a_chain_that_is_too_long() {
    let (lua, profile) = with_feed();
    lua.load(format!(
        "count = 0
        function again()
            count = count + 1
            local id = tempTrigger('chain', again, 1)
            if count == {MAX_GENERATIONS} + 1 then feed('other') left = exists(id, 'trigger') end
        end
        tempTrigger('chain', again, 1)
        feed('chain') assert(count == {MAX_GENERATIONS} + 1 and left == 0, count .. ' ' .. tostring(left))"
    ))
    .exec()
    .unwrap();
    assert_eq!(profile.automation.borrow().errors.len(), 1);
}
