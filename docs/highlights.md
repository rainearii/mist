# Console highlights

Select text in the main console or a mini console, right-click the selection
and choose **Add highlight…**. The editor starts with your selection. Use
**Toolbox → Highlights** to manage all rules for this profile. In a
browser, hold Shift while right-clicking for its normal context menu.

You can also press **Alt+E** and select **Highlights** below **Keys**.
Use **New group** or **New rule** on the toolbar. Expand a group to see
its rules. Numbers show match priority across all groups. Ctrl+Shift+F
searches names and phrases. Ctrl+Z and Ctrl+Y undo and redo highlight
edits. **Save and apply** or Ctrl+S saves just the highlights, leaving
your automation draft untouched.
Escape returns to your previous editor category. If you have unsaved
highlight changes, the editor asks before discarding them.

## Move highlights between profiles

In **Script editor → Highlights**, select **Share…** beside the
search box. **Download JSON** saves the whole draft, including unsaved
changes and filtered items. If your webview does not support downloads,
choose **Show draft JSON** and press Ctrl+C. Check names and match phrases
for private information before sharing.

On the other profile, open the same dialog, choose a file or paste the
export, then select **Add to draft**. New groups and rules get separate IDs
even when names match. Existing rules keep priority. Check the enabled
settings before **Save and apply**. One **Undo** removes the imported batch.

Only M*st highlights exports up to 512 KiB are accepted. Invalid styles,
patterns, duplicate IDs, missing groups or a combined draft over the profile
limits stop the entire import. Use **Import XML** for MUSHclient and Mudlet files.

## Review a draft

Choose **Statistics** in the Highlights tab to review all groups and rules,
including unsaved edits and items hidden by search. **Off** counts disabled
rules. **Blocked** counts enabled rules under disabled groups. **Empty**
also flags rules without phrases, even when off or blocked. Select a warning
to edit the missing phrase or open the disabled group.

**Ready** counts enabled rules with phrases in active groups or no group.
The report counts repeated identical phrases once per ready rule. Whole-line
and matched-text totals include inherited group settings. Press Escape to
return without changing the draft.

## Set up a group

1. Choose **+ Group** and name it, for example **Party members**.
2. Set **Match type** to **Whole word**, choose a custom text color and
   set **Background** to **Original** to keep the game's background.
3. With the group selected choose **+ Rule**. Enter one name per line.
   For an existing rule, choose the group from its **Group** list.
4. Use **Test text** to preview the style. Choose **Save highlights** to
   apply all changes to visible and incoming text.

Each setting can inherit independently. An ungrouped rule inherits the
defaults. Changing a group updates its members except where they override
that setting. **Reset overrides** restores inheritance. Disabling a group
mutes its members.

## Manage a large group

Use **Move up** and **Move down** on individual rules to adjust match
priority. The first matching rule wins where highlights overlap. Moving a
group in the tree only changes its display order. Select **Move rules to
top** or **Move rules to bottom** to change the priority of all its rules
at once. Both actions keep the relative order within the group.

**Delete** on a group keeps its rules and copies their effective settings.
To remove a complete import, select the group and choose **Delete group and
rules…**. Check the count before confirming. Group actions include rules
hidden by search. In the Highlights tab, one **Undo** reverses the action.

## What matches

Except in **Simple regex** and **Wildcard line** modes, each nonempty line of **Match text** is a literal alternative, including
spaces. Choose **Contains**, **Whole word**, **Starts with**, **Ends with**
or **Exact line**. Turn on **Match case** for case-sensitive matches.
**Highlight entire line** applies the style to the whole displayed row.
Matching crosses color boundaries within a row. It never joins rows.
Bold, italic, underline and strikethrough add emphasis to the game's own
formatting. **Off** cancels inherited emphasis. The underlying game text,
links, logs, Lua triggers and sent commands are unchanged.

The client stores up to 32 groups and 1,024 rules in `highlights.json`
inside the profile. Match text is limited to 512 characters per rule. The complete save request must fit in 512 KiB.
The renderer limits work to 4,096 matches and 512 styled fragments per row.
Edit while connected and outside hidden input. Replays use the saved
rules. A stale edit cannot replace newer settings saved by another session.

### MUSHclient colours

While connected, open **Toolbox → Script editor → Highlights → Import XML**.
Choose a world file or paste trigger XML. Review the skipped rules and
command warnings, then select **Add to Highlights**. By default the new
rules go in **MUSHclient colours**. Choose **Keep original groups** to
create separate groups for named folders. Ungrouped entries still go in
**MUSHclient colours**. Choose **Save and apply** to use them. Rules that
are off in the file stay off. One **Undo** removes the
whole batch before saving. This creates no triggers and imports no commands.
For rules that should send commands, use the Triggers tab instead.

The preview shows bold, italic and underline, including style-only rules.
For a foreground-only or background-only change, **Original** preserves the
game colour on the other channel, even across multiple ANSI spans.
See [MUSHclient trigger options](https://www.gammon.com.au/mushclient/functions/GetTriggerOption.html)
for the `new_style` and `colour_change_type` fields.

**Wildcard line** matches a whole line. Each `*` matches zero or more
characters. Use up to nine stars. Other punctuation is literal.

### Mudlet highlights

**Import XML** in the same place also reads the XML of a Mudlet package or
profile. It takes the triggers that have a highlight colour and puts them in
**Mudlet highlights**, or in their own groups with **Keep original groups**. A
trigger with several patterns becomes one rule for each. Triggers without a
highlight colour are left out and counted. Multi-line triggers, triggers inside
another trigger, and patterns outside the limits below are skipped and shown.

### Simple regex

Use one pattern per rule. For example, `(?:HP|SP) [0-9]{3}` highlights
`HP 125` and `SP 042`. Use **Match case** to distinguish uppercase from
lowercase. A leading `(?i)` or `(?-i)` in imported regex sets that option
off or on respectively.

- Use dots, escaped punctuation, line anchors, word boundaries, character
  sets such as `[abc]`, ranges such as `[A-Z]`, negation such as `[^0-9]`,
  and `\d`, `\s`, `\w` or their uppercase inverses.
- Use `|` for alternatives, including inside `(...)` and `(?:...)`. Groups
  do not capture values. A pattern can have up to 16 possible paths.
- An exact count from 1 to 16 can follow a single literal, dot or class.
  Counts are expanded when checking the limits of 512 consuming characters
  and 16 dots or classes across the whole pattern.

The preview skips unsupported patterns, including variable repeats,
repeated groups, lookarounds and backreferences. **First match only**
limits a rule to its first occurrence per line and follows the source
rule’s repeat setting. Character classes and word boundaries follow
JavaScript semantics, which may differ from PCRE for Unicode text.
