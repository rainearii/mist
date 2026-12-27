# Local sound, music and video

Put media files under the profile's `media` directory. The desktop and
browser consoles use the browser's built-in decoder. Click in the console
before trying playback, since a browser can block sound on a new page.

```lua
assert(loadSoundFile("bell.wav"))
tempAlias("^bell$", function()
  playSoundFile{name="bell.wav", key="notice", tag="alerts", volume=45}
end)
tempAlias("^quiet$", function()
  stopSounds{tag="alerts"}
  stopMusic()
end)
```

- `loadSoundFile` and `loadMusicFile` cache local bytes. Relative paths start
  at the media directory. Absolute paths must resolve inside the profile.
  WAV, MP3, Ogg and FLAC are recognized. Codec support varies by browser.
- `playSoundFile` and `playMusicFile` accept an options table or ordered
  arguments for name, volume, fade in, fade out, start, loops, key, tag,
  priority (music uses continue), URL and finish. Omit the URL or leave it
  empty. Table fields are case-insensitive, including `fadein` and `fadeout`.
  Times are milliseconds. Volume ranges from 0 to 100, default 50.
  A loop count of -1 repeats indefinitely. One or zero plays once.
- A true result from `playSoundFile` acknowledges a request. A missing
  local audio basename or a host without playback can leave the track list
  empty. Use `loadSoundFile` to check the file and `getPlayingSounds` to
  check playback state.
- Only one music track plays at a time. Repeating the same name resumes
  music unless `["continue"]=false`. A new sound replaces a sound with
  the same nonempty key. Higher priority playing sounds can suppress a
  lower positive priority. Trigger argument 11 in `tempComplexRegexTrigger`
  also accepts a sound filename.
- XML sound triggers request a local clip at volume 100. Missing files and
  absolute paths outside the profile leave the trigger's script active
  without playing a sound.
- `pauseSounds`, `pauseMusic`, `stopSounds` and `stopMusic` affect all matching
  tracks. Resume a paused track by playing its name again. Filter by
  name, key and tag in that order or use a table. The same filters apply to
  `getPausedMusic`, `getPausedSounds`, `getPlayingMusic` and `getPlayingSounds`.
  These report requested state, including pending starts.
- `updateMusic` and `updateSounds` take a table with a name, key or tag and
  a new volume. Sounds can also change direction or pan. `purgeMediaCache()` frees idle
  clips from memory. Mist keeps local media files on disk because these
  may be the only copies the user has. There are limits of 16 MiB per clip, 64 MiB cached, 128 files and
  32 simultaneous tracks.

The renderer reports `sysMediaStarted`, `sysMediaFinished` on natural
completion, and `sysMediaError` on playback failure. Event arguments are
filename, full path, type, key and tag. Manual stops and replacement
discard the old track. Each attached view can play the same media, so use
one view. A reload can restart a track. Fades and end positions use browser
time updates and can be imprecise. Remote playback and terminal playback
are unavailable. A script requesting a simple filename from an unsupported
URL scheme, such as FTP, can receive a synchronous `sysDownloadError`.
No transfer starts. For URLs with credentials or a query string, Mist
refuses the call without broadcasting the URL to event handlers.

## Stereo sound and listener facing

```lua
assert(setMediaListener{facing="NE"})
assert(getMediaListener().facing == "northeast")
assert(playSoundFile{name="wind.wav", key="wind", direction="east", loops=-1})
assert(updateSounds{key="wind", direction=270, volume=60, duration=500})
```

The listener starts facing north. Specify one of the eight compass points
or degrees clockwise from north. Numeric strings work too. Degrees are
rounded and wrapped to 0–359. A GMCP `Client.Media.Listener` message with a
valid `facing` turns the listener until another change or disconnect.
Disconnect restores the last facing set by Lua.

A sound's `direction` can be a compass heading or a listener-relative word
such as `left`, `right`, `ahead` or `behind`. Turning changes the stereo
balance of compass sounds, including paused sounds. Ahead and behind
are centered. Up and down leave the original balance intact.

Set `pan` directly from -100 (left) to 100 (right) to override direction.
Sending a new direction without a pan clears that override.
`getPlayingSounds` and `getPausedSounds` report the requested direction
and explicit pan. Set `duration` in milliseconds on `updateSounds` or
`updateMusic` to glide to the new volume or pan. The default is immediate.
Music only supports volume changes. The browser uses Web Audio for stereo
placement and glides. Without a stereo panner, playback keeps its native
balance and volume changes are immediate.

## Video on labels and miniconsoles

Use the name of a visible label or miniconsole as the video key. For example,
put `intro.webm` under `media` and type `intro` after loading this script.

```lua
local screen = Geyser.Label:new{name="scene",x=20,y=20,width=320,height=180}
assert(loadVideoFile{name="intro.webm"})
tempAlias("^intro$",function()
  assert(playVideoFile{name="intro.webm",key="scene",tag="story",volume=30})
end)
tempAlias("^freeze$",function() pauseVideos{tag="story"} end)
tempAlias("^skip$",function() stopVideos{key="scene"} end)
```

Video calls use tables. `playVideoFile` requires a key and accepts
`start`, `finish`, `loops`, `volume`, `tag` and `["continue"]`. Play the
same file on the same key to resume it or pass `["continue"]=false` to
restart. A new video on that key replaces its predecessor. The audio
channels are independent. `getPlayingVideos`, `getPausedVideos`, `pauseVideos`
and `stopVideos` accept an optional table filtering by name, key and tag.

WebM and common MP4 containers share the cache and limits above. Playback
requires a supported browser codec. Video fits the widget while preserving
aspect ratio. Stopping or finishing removes the video and leaves the widget
visible. The `close` option is ignored. An unavailable target or decoder
reports `sysMediaError` with type `video`. Streaming is unavailable.

## Mud Sound Protocol (MSP)

The client accepts Telnet option 90 when `enableMSP` is on (the default).
After negotiation, a complete line like `!!SOUND(bell.wav V=65 L=2)` or
`!!MUSIC(storm.ogg L=-1 C=0)` controls local audio. The console consumes
recognized lines before logging and triggering. Embedded commands and
downloads are unsupported. Place audio files under `media` in the profile. Mist never fetches a server's `U=` URL. For a missing audio basename and a simple FTP URL, Mist can report a local `sysDownloadError`. It suppresses URLs with credentials, queries, fragments or escaped characters. The terminal consumes negotiated directives without playing them.

- `V` defaults to 100. Zero preloads the file. `L` sets the play count
  and -1 repeats indefinitely. `P` sets priority, `T` a lowercase tag
  and `C=0` restarts music.
- `!!SOUND(Off)` and `!!MUSIC(Off)` stop game tracks of that type.
  Disconnecting, disabling the protocol or setting
  `setConfig("muteMediaGame", true)` stops game audio.
- `setConfig("muteMediaAPI", true)` silences both active and new Lua audio,
  including video soundtracks. Playback, video frames and completion events
  continue. Use `false` to restore sound. The independent master mute also
  applies to both sources. An MSP directive received through `receiveMSP`
  counts as game audio, while a Lua GMCP handler calling `playSoundFile`
  produces script audio.
- Lua `receiveMSP("!!SOUND(bell.wav)")` returns true when MSP is active.
  This acknowledges receipt even for an unsupported command or missing
  file. Without negotiation it returns nil and a diagnostic.

### Varying local sounds

`!!SOUND(weather/rain*.wav L=3)` randomly selects one matching file from
`media/weather` and plays that recording three times. Each new directive
selects again. Music and zero-volume preloads also select a single file.
Playback events and Lua queries use its actual name, such as
`weather/rain2.wav`.

- Patterns are case sensitive. In the last path component, `*` matches
  zero or more characters and `?` matches one Unicode character.
- Only regular, non-hidden WAV, MP3, Ogg and FLAC filenames qualify.
  The loader still checks the selected file's contents. Patterns never
  recurse into subfolders or select symlink entries.
- Keep each folder at or below 1,024 entries. Oversized folders,
  patterns over 255 bytes and searches exceeding one million matching
  steps are silently skipped. Exact filenames bypass the search.
