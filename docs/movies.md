# GIF movies on labels

In a trusted script, supply a regular local GIF file and an existing label.
Playback begins automatically in the browser or desktop console.

```lua
local lamp = Geyser.Label:new{name="lamp", x=20, y=20, width=64, height=64}
assert(lamp:setMovie(getMudletHomeDir() .. "/lamp.gif"))
lamp:scaleMovie()
lamp:setMovieSpeed(125)
tempAlias("^freeze$", function()
  lamp:pauseMovie()
  assert(lamp:setMovieFrame(0))
end)
tempAlias("^resume$", function() lamp:startMovie() end)
```

The global forms accept the label name first. Frame numbers start at zero.
An invalid frame returns false. Seeking preserves the pause state.
Speed ranges from 0 to 10,000 percent. Zero holds the current frame.
Pass false to `scaleMovie` to restore the natural size. A failed load
keeps the previous movie. Calling `echo` with new text releases the frames
and disables playback controls. The GIF remains in `getProfileStats().gifs.total`
as inactive until the label is deleted or reuses that registration with
`setMovie`. Echoing an unchanged empty string stops playback and leaves
the movie available to `startMovie`.

The Rust host composites GIF frames, including transparency and partial
updates. Each view fetches the selected pixels through the authenticated
console and runs its own clock. Hiding and reopening a label or refreshing
the page restarts from the last requested frame. GIF delays below 20 ms
use 100 ms and the playback timer has a 10 ms minimum. The terminal has
no movie renderer.

Limits are 8 MiB per input file, 2048 pixels per axis, 512 frames, 16 MiB
of decoded RGBA per movie and 64 MiB across labels. Files inside mounted
archives are unavailable. For WebM and MP4 see [local media](media.md).
