//! TLuaInterpreter.cpp spell checking. Personal and main dictionaries are
//! queried separately. Load neither until a script actually requests it.
use crate::storage::Storage;
use mlua::Lua;
use mud_lua::{ret, warn, Args, Registrar, Ret};
use spellbook::Dictionary;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

const MAX_WORDS: usize = 16384;
const PERSONAL_AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwzjxq'–-\n";

fn valid(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 128
        && word.trim() == word
        // spellbook treats a space followed by two lowercase letters
        // and a colon as metadata and would index only the prefix.
        && !word.split(' ').skip(1).any(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(char::is_lowercase)
                && chars.next().is_some_and(char::is_lowercase)
                && chars.next() == Some(':')
        })
        && !word
            .chars()
            .any(|c| c.is_control() || (c.is_whitespace() && c != ' ') || matches!(c, '/' | '\\'))
}

struct Personal {
    file: Storage,
    words: BTreeSet<String>,
    index: Option<Dictionary>,
}

impl Personal {
    fn open(home: &Path) -> io::Result<Self> {
        let file = Storage::open(&home.join("dictionary.json"))?;
        let words: BTreeSet<String> = serde_json::from_slice(file.contents().unwrap_or(b"[]"))?;
        if words.len() > MAX_WORDS || !words.iter().all(|s| valid(s)) {
            return Err(io::Error::other("invalid or oversized personal dictionary"));
        }
        Ok(Self {
            file,
            words,
            index: None,
        })
    }

    fn edit(&mut self, word: String, add: bool) -> io::Result<()> {
        let mut next = self.words.clone();
        if add {
            if !next.insert(word) {
                return Err(io::Error::other("word already seems to be in the user dictionary"));
            }
            if next.len() > MAX_WORDS {
                return Err(io::Error::other("dictionary is full"));
            }
        } else if !next.remove(&word) {
            return Err(io::Error::other("word does not seem to be in the user dictionary"));
        }
        // Commit to memory only after the atomic save succeeds.
        self.file.save(&serde_json::to_vec(&next)?)?;
        self.words = next;
        self.index = None;
        Ok(())
    }

    fn dictionary(&mut self) -> io::Result<&Dictionary> {
        if self.index.is_none() {
            let mut index = Dictionary::new(PERSONAL_AFF, "0\n").map_err(|e| io::Error::other(e.to_string()))?;
            for word in &self.words {
                index.add(word).map_err(|_| io::Error::other("invalid personal word"))?;
            }
            self.index = Some(index);
        }
        Ok(self.index.as_ref().unwrap())
    }
}

fn load_main(home: &Path) -> io::Result<Dictionary> {
    let local = home.join("spelling");
    let base = if local.with_extension("aff").try_exists()? || local.with_extension("dic").try_exists()? {
        local
    } else {
        PathBuf::from("/usr/share/hunspell/en_US")
    };
    let aff = Storage::open(&base.with_extension("aff"))?;
    let dic = Storage::open(&base.with_extension("dic"))?;
    let (Some(aff), Some(dic)) = (aff.contents(), dic.contents()) else {
        return Err(io::Error::other(
            "no main dictionary available, supply spelling.aff and spelling.dic in the profile",
        ));
    };
    let aff = std::str::from_utf8(aff).map_err(io::Error::other)?;
    let dic = std::str::from_utf8(dic).map_err(io::Error::other)?;
    Dictionary::new(aff, dic).map_err(|e| io::Error::other(e.to_string()))
}

struct Dictionaries {
    home: PathBuf,
    main: Option<Dictionary>,
    personal: Option<Personal>,
}

impl Dictionaries {
    fn personal(&mut self) -> io::Result<&mut Personal> {
        if self.personal.is_none() {
            self.personal = Some(Personal::open(&self.home)?);
        }
        Ok(self.personal.as_mut().unwrap())
    }

    fn dictionary(&mut self, personal: bool) -> io::Result<&Dictionary> {
        if personal {
            return self.personal()?.dictionary();
        }
        if self.main.is_none() {
            self.main = Some(load_main(&self.home)?);
        }
        Ok(self.main.as_ref().unwrap())
    }
}

fn api(lua: &Lua, state: &mut Dictionaries, a: &Args) -> Ret {
    if a.func() == "getDictionaryWordList" {
        let personal = match state.personal() {
            Ok(p) => p,
            Err(e) => return warn(lua, e.to_string()),
        };
        let mut words: Vec<_> = personal.words.iter().map(String::as_str).collect();
        words.sort_by_cached_key(|s| s.to_lowercase());
        return ret(lua, lua.create_sequence_from(words)?);
    }
    let word = a.string(1, "word")?;
    if !valid(&word) {
        return warn(
            lua,
            "word cannot be stored in the user dictionary (check length, padding, slashes and controls)",
        );
    }
    if matches!(a.func(), "addWordToDictionary" | "removeWordFromDictionary") {
        return match state
            .personal()
            .and_then(|p| p.edit(word, a.func() == "addWordToDictionary"))
        {
            Ok(()) => ret(lua, true),
            Err(e) => warn(lua, e.to_string()),
        };
    }
    let personal = a.len() > 1 && a.boolean_optional(2, "check profile dictionary")?;
    let dict = match state.dictionary(personal) {
        Ok(dict) => dict,
        Err(e) => return warn(lua, e.to_string()),
    };
    if a.func() == "spellCheckWord" {
        ret(lua, dict.check(&word))
    } else {
        let mut suggestions = Vec::new();
        dict.suggest(&word, &mut suggestions);
        ret(lua, lua.create_sequence_from(suggestions)?)
    }
}

pub(super) fn register(lua: &Lua, home: PathBuf) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    let state = Rc::new(RefCell::new(Dictionaries {
        home,
        main: None,
        personal: None,
    }));
    for name in [
        "getDictionaryWordList",
        "spellCheckWord",
        "spellSuggestWord",
        "addWordToDictionary",
        "removeWordFromDictionary",
    ] {
        r.add(name, &state, api)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn lua(home: &Path) -> Lua {
        let lua = Lua::new();
        register(&lua, home.to_owned()).unwrap();
        lua
    }

    #[test]
    fn dictionaries_are_independent_and_support_affixes_and_suggestions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        fs::write(
            path.join("spelling.aff"),
            "SET UTF-8\nTRY abcdefghijklmnopqrstuvwxyz\nSFX S Y 1\nSFX S 0 s .\n",
        )
        .unwrap();
        fs::write(path.join("spelling.dic"), "2\nsailor/S\nship/S\n").unwrap();
        lua(path)
            .load(
                r#"
            assert(spellCheckWord("sailors"))
            assert(spellCheckWord("ships",false))
            assert(spellCheckWord("ships",true)==false)
            assert(spellSuggestWord("shpi")[1]=="ship")
            assert(#getDictionaryWordList()==0)
            assert(addWordToDictionary("Zug"))
            assert(addWordToDictionary("café"))
            assert(addWordToDictionary("skiff"))
            assert(not addWordToDictionary("skiff"))
            assert(spellCheckWord("skiff",true))
            assert(spellCheckWord("skiff")==false)
            assert(spellSuggestWord("skif",true)[1]=="skiff")
            assert(not pcall(spellCheckWord, "ship",1))
            assert(not addWordToDictionary("foo/bar"))
            assert(not addWordToDictionary("foo\nbar"))
        "#,
            )
            .exec()
            .unwrap();
        lua(path)
            .load(
                r#"
            assert(table.concat(getDictionaryWordList(),",")=="café,skiff,Zug")
            assert(spellCheckWord("café",true))
            assert(removeWordFromDictionary("café"))
            assert(not removeWordFromDictionary("café"))
            assert(spellCheckWord("café",true)==false)
        "#,
            )
            .exec()
            .unwrap();
        lua(path).load(r#"assert(#getDictionaryWordList()==2)"#).exec().unwrap();
    }

    #[test]
    fn failed_updates_preserve_words_and_malformed_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let first = lua(path);
        first.load("assert(addWordToDictionary('kelp'))").exec().unwrap();
        let file = path.join("dictionary.json");
        fs::write(&file, b"damaged").unwrap();
        first
            .load("assert(not removeWordFromDictionary('kelp')); assert(spellCheckWord('kelp',true))")
            .exec()
            .unwrap();
        fs::write(path.join("spelling.dic"), "1\nkelp\n").unwrap();
        lua(path).load("assert(not addWordToDictionary('tide')); assert(not getDictionaryWordList()); assert(spellCheckWord('kelp')==nil)").exec().unwrap();
        assert_eq!(fs::read(file).unwrap(), b"damaged");
    }
}
