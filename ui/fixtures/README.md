# Native profile samples

These are synthetic worlds saved by the original applications. Each gzip
file expands to an unedited application save. No player export is included.
The files are test inputs only. They contain Lua or commands. Run them
against a disposable local connection.

* **Large.xml.gz** — Mudlet 5.1.2 saved 1,501 triggers and 1,501 aliases
  with 20 folders of each kind, plus one script, one timer and one key.
* **Edge.xml.gz** — Mudlet 5.1.2 saved Unicode names, XML metacharacters,
  nested folders, repeated names, a disabled alias, a prompt trigger and
  a trigger with two patterns. Four of five aliases are active.
* **QATest.mcl.gz** — MUSHclient 5.06 saved a version 15 world with
  1,002 triggers, 501 aliases, 30 timers, a variable and default keys.
  The document declares ISO-8859-1 but the bytes are ASCII. This sample
  does not establish support for legacy non-ASCII text.

Mudlet ran offline under Xvfb. The seed used permanent automation APIs.
After removing the generator and enabling the test scripts and timer in
the seed, we reopened each profile and saved it again in Mudlet.
MUSHclient ran under Wine with a generated XML seed pointing at loopback.
We opened the world and used Ctrl+S to produce the final file.

Run from the project root with a newly built client.

    cargo build --locked -p mud-client --bin mist-client
    CHROMIUM=/path/to/chromium node ui/profile-export-test.mjs

Set MUD_CLIENT to use another executable. The test checks import counts,
the 30 disabled timer intervals, alias and trigger responses,
and a second launch with the same data. It exercises representative rules.
It does not test every match, wait for the one-hour timer, or transfer
world credentials and settings. Run `node ui/mcl-test.mjs` under the same
environment to exercise real Windows-1252 bytes, rejected timer modes and
a short repeating timer activated after restart.
