# Console highlights

Select text in the main console or a mini console, right-click it and choose **Add
highlight…**. The editor starts with your selection. In a browser, hold Shift while
right-clicking for its normal context menu.

To manage all rules for this profile, use **Toolbox → Highlights**. It opens the same
window as **Add highlight…**, with **+ Group**, **+ Rule** and **Save highlights**.

For more tools, press **Alt+E** and select **Highlights** below **Keys**. This tab of the
script editor adds search, undo, sharing, import and statistics. **New group** and **New
rule** are on the toolbar. Expand a group to see its rules. Numbers show match priority
across all groups. Ctrl+Shift+F searches names and phrases. Ctrl+Z and Ctrl+Y undo and
redo highlight edits.

**Save and apply** or Ctrl+S saves only the highlights, not your automation draft. Escape
returns to your previous editor category, and asks before discarding unsaved highlight
changes.

## Move highlights between profiles

1. In **Script editor → Highlights**, select **Share…** beside the search box.
2. **Download JSON** saves the whole draft, including unsaved changes and filtered items.
   If your webview doesn't support downloads, choose **Show draft JSON** and press Ctrl+C.
   Check names and match phrases for private information before sharing.
3. On the other profile, open the same dialog, choose a file or paste the export, then
   select **Add to draft**.
4. Check the enabled settings before **Save and apply**. One **Undo** removes the imported
   batch.

New groups and rules get separate IDs even when names match. Existing rules keep priority.

Only M*st highlights exports up to 512 KiB are accepted. Invalid styles, patterns,
duplicate IDs, missing groups or a combined draft over the profile limits stop the entire
import. Use **Import XML** for MUSHclient and Mudlet files.

## Review a draft

**Statistics** in the Highlights tab counts all groups and rules, including unsaved edits
and items hidden by search.

- **Ready**: enabled rules with phrases, in active groups or no group.
- **Off**: disabled rules.
- **Blocked**: enabled rules under disabled groups.
- **Empty**: rules without phrases, even when off or blocked.

Select a warning to edit the missing phrase or open the disabled group. Repeated identical
phrases count once per ready rule. Whole-line and matched-text totals include inherited
group settings. Press Escape to return without changing the draft.

## Set up a group

These are the buttons in **Toolbox → Highlights**. In the script editor they are called
**New group**, **New rule** and **Save and apply**.

1. Choose **+ Group** and name it, for example **Party members**.
2. Set **Match type** to **Whole word**, choose a custom text color and set **Background**
   to **Original** to keep the game's background.
3. With the group selected choose **+ Rule**. Enter one name per line. For an existing
   rule, choose the group from its **Group** list.
4. Use **Test text** to preview the style. Choose **Save highlights** to apply all changes
   to visible and incoming text.

Rules take their settings from their group, except the ones they override. A rule without
a group uses the defaults. **Reset overrides** goes back to the group's settings.
Disabling a group turns off its rules.

## Manage a large group

Where highlights overlap, the first matching rule wins. **Move up** and **Move down**
change the priority of a rule. **Move rules to top** and **Move rules to bottom** move all
rules of a group, in the same order. Moving a group in the tree only changes where it is
shown.

**Delete** on a group keeps its rules and copies their effective settings. To remove a
complete import, select the group, choose **Delete group and rules…** and check the count
before confirming. Group actions include rules hidden by search. In the Highlights tab,
one **Undo** reverses the action.

## What matches

Each nonempty line of **Match text** is a separate phrase, matched literally with its
spaces. (**Simple regex** and **Wildcard line** differ, see below.) Choose **Contains**,
**Whole word**, **Starts with**, **Ends with** or **Exact line**. Turn on **Match case**
if upper and lower case matter.

**Highlight entire line** colors the whole displayed row. A match can cross color changes
within a row, but never goes on to the next row. Bold, italic, underline and strikethrough
are added to the game's own formatting. **Off** cancels inherited emphasis. The game text
itself, links, logs, Lua triggers and sent commands don't change.

M\*st stores up to 32 groups and 1,024 rules in `highlights.json` inside the profile.
Match text is limited to 512 characters per rule, and everything you save must fit in 512
KiB. Each row shows at most 4,096 matches and 512 styled fragments.

You can edit while connected and outside hidden input. Replays use the saved rules. An
outdated edit can't replace newer settings saved by another session.

### MUSHclient colours

1. While connected, open **Toolbox → Script editor → Highlights → Import XML**.
2. Choose a world file or paste trigger XML. Review the skipped rules and command
   warnings.
3. Select **Add to Highlights**. By default the new rules go in **MUSHclient colours**.
   **Keep original groups** makes separate groups for named folders. Ungrouped entries
   still go in **MUSHclient colours**.
4. Choose **Save and apply** to use them.

Rules that are off in the file stay off. One **Undo** removes the whole batch before
saving. This creates no triggers and imports no commands. For rules that should send
commands, use the Triggers tab instead.

The preview shows bold, italic and underline, including style-only rules. If a rule
changes only foreground or background, **Original** keeps the game colour for the other,
even across multiple ANSI spans. See [MUSHclient trigger
options](https://www.gammon.com.au/mushclient/functions/GetTriggerOption.html) for the
`new_style` and `colour_change_type` fields.

**Wildcard line** matches a whole line. Each `*` matches zero or more characters. Use up
to nine stars. Other punctuation is literal.

### Mudlet highlights

**Import XML** in the same place also reads the XML of a Mudlet package or profile. It
takes the triggers that have a highlight colour and puts them in **Mudlet highlights**, or
in their own groups with **Keep original groups**. A trigger with several patterns becomes
one rule for each. Triggers without a highlight colour are left out and counted.
Multi-line triggers, triggers inside another trigger, and patterns outside the limits
below are skipped and shown.

### Simple regex

Use one pattern per rule. For example, `(?:HP|SP) [0-9]{3}` highlights `HP 125` and
`SP 042`. Use **Match case** to distinguish uppercase from lowercase. A leading `(?i)` or
`(?-i)` in imported regex sets that option off or on respectively.

- Use dots, escaped punctuation, line anchors, word boundaries, character sets such as
  `[abc]`, ranges such as `[A-Z]`, negation such as `[^0-9]`, and `\d`, `\s`, `\w` or
  their uppercase inverses.
- Use `|` for alternatives, including inside `(...)` and `(?:...)`. Groups do not capture
  values. A pattern can have up to 16 possible paths.
- An exact count from 1 to 16 can follow a single literal, dot or class. Counts are
  expanded when checking the limits of 512 consuming characters and 16 dots or classes
  across the whole pattern.

The preview skips unsupported patterns, including variable repeats, repeated groups,
lookarounds and backreferences. **First match only** limits a rule to its first occurrence
per line and follows the source rule’s repeat setting. Character classes and word
boundaries follow JavaScript semantics, which may differ from PCRE for Unicode text.
