# Text to speech

A trusted Lua script can speak with local voices in the browser or desktop console, but
not in the plain terminal. Which voices work depends on the browser, WebView and installed
local voices. Voices that the browser identifies as remote are ignored. Some browsers need
a click or keypress before playback.

Try this alias after opening the graphical console.

```lua
tempAlias("^readtest$", function()
  if #ttsGetVoices() == 0 then
    echo("No local voice is available.\n")
    return
  end
  ttsSetVoiceByIndex(1)
  ttsSetRate(0.25)
  ttsSetVolume(0.75)
  ttsSpeak("Welcome back")
  ttsQueue("Ready for your next move")
end)
```

## Speech captions

Under **Options → Preferences → Accessibility**, choose **Show captions for speech from
scripts** to see the spoken text below the console. Captions are off by default. They
follow the speech queue, cover script speech but no game audio, and add no lines to
scrollback and no extra announcement.

The caption clears when speech ends, the session disconnects or a password prompt appears.
If speech is active during a password prompt, its caption stays hidden until the next
utterance.

## Playback

- `ttsSpeak(text)` interrupts the current line and keeps the waiting queue.
  `ttsQueue(text, position)` inserts at a one-based position or appends
  when the position is omitted. An idle player takes the first queued line.
  Each line can contain up to 8,192 UTF-8 bytes. Up to 128 lines can wait.
- `ttsPause()`, `ttsResume()` and `ttsSkip()` control the current line.
  `ttsClearQueue()` clears waiting lines. Pass an index to remove just one.
- `ttsGetCurrentLine()` returns the active text, including a pending start.
  `ttsGetQueue()` lists waiting lines. Pass a one-based index for a single
  line or false if the index is out of range.
- `ttsGetState()` returns `ttsSpeechReady`, `ttsSpeechStarted`,
  `ttsSpeechPaused` or `ttsSpeechError`. A pending start remains ready
  until confirmed by the browser. The same names are events. The start
  event carries the spoken line. `ttsSpeechQueued` carries text and index.
  Missing voices and playback failures produce an error event. Terminal
  calls to speak or queue return nil and a diagnostic.

## Voices and settings

The browser reports up to 128 local voices asynchronously. The list is
empty before a console connects. Use `ttsGetVoices()`, `ttsGetCurrentVoice()`,
`ttsSetVoiceByName(name)` or `ttsSetVoiceByIndex(index)` with one-based
indices. Voice selection returns false for unknown voices.

Use `ttsGetPitch()`, `ttsGetRate()`, `ttsGetVolume()` and the corresponding
`ttsSetPitch(value)`, `ttsSetRate(value)`, `ttsSetVolume(value)`. Pitch and
rate range from -1 to 1. Rate maps to half through double speed. Volume
ranges from 0 to 1. New settings affect subsequent lines. Changes raise
`ttsPitchChanged`, `ttsRateChanged`, `ttsVolumeChanged` and `ttsVoiceChanged`.

The queue and settings belong to this running profile. Each connected
graphical view receives the current text and can speak it. Use one view
to avoid duplicate audio. The first completion advances the shared queue.
A view that reloads may repeat the active line. Playback does not use
Mudlet's native Qt speech engine or global cross-profile queue.

## Screen reader announcements

This section is about what scripts can do. Players start with
[Playing with a screen reader](screen-reader.md).

The graphical console sends newly committed lines and main-console echoes
to a polite ARIA live region, one element per message. A line that the game
has not ended, such as `Name?`, follows once it stands still for 0.3 seconds. The visible log remains available for manual
review, including links. These announcements are independent of `ttsSpeak`.
They depend on the browser and screen reader. They have no terminal effect.

```lua
tempTrigger("[channel]", function()
  silenceText("[channel]")
end)
tempExactMatchTrigger("Your health is low!", function()
  silenceLine()
  announce("Heal now", "importantall")
end)
```

- `silenceLine()` skips the current trigger line. `silenceText(text)` skips
  all case-sensitive occurrences within each displayed row, including overlaps.
  Outside triggers, these mark the main cursor's row. They cannot retract
  announcements already sent. Neither changes visible text or logging.
- `silenceLine("on")` skips this line and subsequent incoming lines until
  `silenceLine("off")`, disconnect or clearing the main console.
  `getLineSilencing()` reports this mode. The mode leaves explicit
  announcements and echoes enabled.
- `announce(text, style)` accepts `importantall` and `importantmostrecent`
  for assertive announcements. Omit the style or use `all`, `mostrecent`
  or `currentthenmostrecent` for polite announcements. The browser batches
  each priority per update. It does not emulate Windows queue policies.
  Views receive the latest 32 messages up to 2,048 characters each, or the
  latest 256 in screen reader mode, and say how many were skipped.
  Reloading can repeat messages and busy channels can skip older ones.
- Trigger effects follow wrapped rows present at dispatch. Rewrapping a
  row during a trigger can invalidate its identity and skip its announcement.

## Reviewing output by paragraph

Open [**Log → Review output**](scroll.md) to navigate the lines currently loaded in the console.
Use **Ctrl+Up** to return to the start of the current paragraph, or to the
previous paragraph when already at its start. **Ctrl+Down** jumps to the
start of the next paragraph. The panel also has **Previous paragraph** and
**Next paragraph** buttons. Empty rows, whitespace and rows containing only
a timestamp separate paragraphs.

**Page Up** and **Page Down** move ten lines at a time, stopping at the first
or last loaded line. These shortcuts leave search and line-number fields
alone. They do not request older output or send commands to the game.
