# Playing with a screen reader

M\*st, pronounced Mist, works with the screen reader you already use, such as NVDA, JAWS,
Narrator, VoiceOver, Orca or TalkBack. New text from the game is read as it arrives. The game is not
told that you use a screen reader unless you
[choose that yourself](preferences.md#telnet-protocols).

## Start

1. Open M\*st and turn on **Screen reader mode**. In the app for Android it is under **My games**. In the
   browser version, press Alt+Shift+R when a game has connected.
2. The start window has tabs. **Find games** lists games, and **Connect to** takes an address and a port.
3. Type a command and press Enter. When the game asks for a password, the field is called
   "Password" and you hear "Typing is hidden".

There is one choice for all your games. Alt+Shift+R and the **Options** menu change it too, and each game
follows it the next time you open it. In the browser version each game keeps its own choice. Until you
choose, M\*st says "Press Alt+Shift+R for screen reader mode" in each game.

The command line is empty after each command you send. Press Up to get the last one back.

## Keys

These work in screen reader mode, wherever you are in the window.

| Key | What it does |
|---|---|
| Alt+1 to Alt+0 | Reads the last line, the one before it, and so on for ten lines |
| Alt+W | Reads the room, the area and the exits |
| Alt+S | Reads health and other gauges |
| Alt+Q | Pauses automatic reading. Press it again to go on |
| F7 | Opens the last 1,000 lines as a text field |
| Alt+Shift+R | Turns the mode on or off |
| F10 | Opens the menus. Escape leaves them |

In the text field of F7, move by letter, word and line as in any text. Enter on a line goes to the
first link in it, F7 loads new text and Escape returns to the command line.

Your screen reader's own key stops speech, usually Ctrl. You can change all but the Alt+number keys
under **Preferences → Shortcuts**. Keys that you or a script set for the game come first. If a key
does something else in your screen reader, choose another one there.

Alt+W uses your map, or what the game sends about the room. Alt+S uses gauges and the values the
game sends. Some games send neither, and then M\*st says so.

## Choose what is read

**Options → Preferences → Accessibility → Screen reader** has these choices:

- **Read on its own**: all game text, only chat and script messages, or only script messages.
  Chat means the lines of the [chat panel](chat-panel.md), so the game has to send chat separately.
- **Read prompts**: when they change, always, or only questions. A prompt such as "HP 50" is not
  repeated while it stays the same.
- **Read lines and frames made of signs**: off, so a row of dashes or a picture made of signs is
  left out. F7 always has the full text.
- **Repeat commands I send**.
- **Read only while this window has the focus**. When you come back you hear how many lines are new.

## Tips

- If a lot of text comes at once, M\*st keeps the last 256 lines for reading and says how many it
  skipped. All of it is in the text field of F7.
- Look for a setting in the game that turns off color, maps or pictures made of signs.
- Triggers can leave out lines you don't want to hear and say others at once. See
  [silence and announce](speech.md#screen-reader-announcements).
- **Find an action** (Ctrl+K) finds any menu item or setting by its name.

## Known limits

- While a dialog such as Preferences is open, most screen readers don't read the game.
- VoiceOver on a Mac: Option with a letter or a number types a special character, so these keys
  may not work. Use the **Options** menu, or give the actions F keys.
- The map is a picture. Alt+W reads the current room, but nothing else on the map can be read.
- On a phone or tablet the keys need a keyboard. Without one, use the **Options** menu and swipe
  through the lines of the game.
- Some texts of the program still have the name M\*st, which readers say as "M star st". In NVDA you can
  add M\*st with the replacement Mist under **Preferences → Speech dictionaries → Default dictionary**.

Tell us what is hard to use. The [checklist](screen-reader-checklist.md) shows what we test.
