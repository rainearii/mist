# Color vision

If you mix up some colors, M\*st can shift them so they are easier to tell apart. It is off
until you turn it on under **Preferences → Appearance → Color vision**.

| Choice | For |
| --- | --- |
| Red and green, red looks dark (protan) | Red, green and brown look alike, and red is close to black |
| Red and green (deutan) | The most common kind. Red, green and brown look alike, as bright as for others |
| Blue and yellow (tritan) | Blue and green look alike, and yellow and pink. This is rare |

If you do not know which of the first two fits, try both. **Before** and **After** show sample game
text with your console colors. Lower **Strength** if the change is more than you need. Both settings
belong to the profile, and are saved with it.

## What changes

- Text and background colors in the main console and in M\*st's own [chat panel](chat-panel.md), also those
  the game or a script chose.
- What M\*st draws on the maps: you, exits, doors, routes and markers of its own.
- The bars under **Vitals**, and M\*st's own colors that mean something, such as warnings.

Only the picture on your screen changes. Triggers, scripts, logs, exports and copied text keep the colors of
the game.

These stay as they are:

- ANSI colors you chose yourself, and the default text and background color of the console.
- Shades of grey.
- Windows, labels, gauges and themes of packages. A package can [follow your choice](#for-packages).
- Pictures, and the colors of rooms, which come from the map.
- The list of games, and the terminal version of M\*st.

Text stays about as readable on its background as it was. Text that a game hides by giving it the color of its
background stays hidden.

## What it cannot do

- It does not show you the colors other people see. It moves colors you mix up to ones you can tell apart.
- The sixteen standard colors all end up apart from each other, except for one close pair at most. A game with
  hundreds of colors has more of them than you can see. There about half of the pairs you mix up become clear,
  and a few pairs that were clear get closer.
- Colors no longer match their names. A game that says "the green text" may show it as blue-green.
- It is worked out for eyes that lack one kind of cone completely. If yours only have a weaker kind, colors
  shift further than needed, so try a lower strength.
- It is not a medical test, and does nothing for eyes that see no color at all.

## For packages

Your windows and gauges stay as you made them. `getConfig("colorVision")` tells you what the player chose:
`off`, `protan`, `deutan` or `tritan`. Only the player can change it. When they do,
`sysSettingChanged` comes with `"colorVision"` and the new choice.

`mistVisionColors()` returns five colors that suit the choice, as `#rrggbb`: `good`, `warning`, `bad`, `info`
and `neutral`. They stay apart for that player and read well on a black background.

Mudlet has neither, so check for the function first. This gauge works in both:

```lua
local function visionColors()
  if mistVisionColors then return mistVisionColors() end
  return {good = "#4cd07d", warning = "#f0c040", bad = "#f05050"}
end

local hp, maxhp = 21, 100

local function showHealth()
  local part = hp / maxhp
  local state = part < 0.25 and "bad" or part < 0.5 and "warning" or "good"
  local word = {bad = " LOW!", warning = " hurt", good = ""}
  local r, g, b = visionColors()[state]:match("#(%x%x)(%x%x)(%x%x)")
  r, g, b = tonumber(r, 16), tonumber(g, 16), tonumber(b, 16)
  setBackgroundColor("health_front", r, g, b, 255)
  setBackgroundColor("health_back", r, g, b, 100)
  setGauge("health", hp, maxhp, "HP " .. hp .. "/" .. maxhp .. word[state])
end

createGauge("health", 200, 20, 10, 10, "", "grey")
showHealth()

registerAnonymousEventHandler("sysSettingChanged", function(_, key)
  if key == "colorVision" then showHealth() end
end)
```

The gauge also says `LOW!`. Do that everywhere: add a word, a symbol or a pattern to whatever a color
says. It helps players who see no color, and those who use a screen reader.

## Where the numbers come from

- What red-green color blindness looks like: F. Viénot, H. Brettel and J. D. Mollon, "Digital video colourmaps for
  checking the legibility of displays by dichromats", 1999. Blue-yellow: the same authors, "Computerized simulation of
  color appearance for dichromats", 1997. The numbers for screens are those of
  [libDaltonLens](https://github.com/DaltonLens/libDaltonLens).
- A second opinion on red-green in the tests: G. M. Machado, M. M. Oliveira and L. A. F. Fernandes,
  ["A physiologically-based model for simulation of color vision deficiency"](https://www.inf.ufrgs.br/~oliveira/pubs_files/CVD_Simulation/CVD_Simulation.html),
  2009.
- How far apart two colors look: CIEDE2000, checked with the data of G. Sharma, W. Wu and E. N. Dalal, 2005.
- Colors move in [OKLab](https://bottosson.github.io/posts/oklab/), by Björn Ottosson.

The standard sixteen colors have a set for each choice, one for dark and one for light. A search picked them, so that
the pairs stay apart as that eye sees them. Every other color moves by how much red or green it has (blue or yellow
for tritan): to the side you do see, and lighter or darker. This is M\*st's own mix, not a published filter.
