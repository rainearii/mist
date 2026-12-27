# Lua spelling checks

Use the profile dictionary for player names, spells and other game terms.
It starts empty. The main dictionary supplies ordinary vocabulary.

```lua
if not spellCheckWord("Starhaven", true) then
  assert(addWordToDictionary("Starhaven"))
end
for _, word in ipairs(getDictionaryWordList()) do
  echo(word .. "\n")
end
local suggestions, err = spellSuggestWord("Starhavne", true)
if suggestions then echo(table.concat(suggestions, ", ")) end
assert(removeWordFromDictionary("Starhaven"))
```

- `spellCheckWord(word)` returns a boolean. `spellSuggestWord(word)` returns
  a list starting at index 1. Both use the main dictionary by default.
  Pass `true` as the second argument to query only the personal dictionary.
- `getDictionaryWordList()` lists personal words sorted by lowercase spelling.
  Additions and removals use exact spelling. Success returns true.
  Duplicate additions, missing removals and file errors return nil and a message.
- Use one word up to 128 UTF-8 bytes, without whitespace, control characters,
  slashes or backslashes. Each profile allows 16,384 personal words.
  Changes save immediately to `dictionary.json` in the profile directory.
  If another session changes the file, reopen the profile before editing.

## Main dictionary

Place a trusted UTF-8 Hunspell pair in the profile directory as
`spelling.aff` and `spelling.dic` (regular files up to 8 MiB each).
If neither exists, the client looks for `/usr/share/hunspell/en_US.aff`
and `/usr/share/hunspell/en_US.dic`. No dictionary is bundled or downloaded.
The first query loads the dictionary. Restart the profile to switch languages.

The client uses the Rust Spellbook library. Suggestions and supported affix
rules can differ from Mudlet's native Hunspell engine. These APIs are for
scripts. Profiles have separate personal dictionaries and the browser
continues to manage any editor spell checking independently.
