# Windows terminal checks

Run these checks from a Windows 10 or 11 console. The graphical client and
browser are separate from the terminal editor. Use the console executable
in the active version directory for the automated check. The script needs
Python 3 and a trusted build. It starts a private console and a local
loopback server and uses a throwaway profile.

```powershell
python tools/check_windows_terminal.py .\versions\$((Get-Content .\active.json | ConvertFrom-Json).current)\mist-client.exe
```

Replace the example path with your executable. A short-lived test window
should open and close on its own. Leave that window alone until the test
reports its result. The script checks console flags, Delete and Backspace,
Unicode including a surrogate pair, draft recall, server-requested hidden
input, history exclusion, Ctrl+C and restoration of the original modes.

For a manual check against your own game, connect from PowerShell. Use the
host and TLS port supplied by the game.

```powershell
.\mist.exe --terminal game.example 443 --tls
```

1. Check the prompt and type a command without sending it. Use Home, End,
   Left, Right, Delete and Backspace. Incoming text should leave the draft
   editable.
2. Send the command, start a new draft and use Up then Down. The draft
   should reappear. Use Ctrl+U to clear it.
3. If the game requests hidden input, wait for `[Input hidden]`. Test
   with a dummy value. No characters should appear as you type. Avoid
   real credentials when testing. A game can echo text back independently.
4. Resize the console and check the dimensions on a server that requests
   Telnet NAWS. Close the session with Ctrl+C and verify PowerShell input
   behaves normally again.

A console using pipes, including some MSYS environments, can show the
unmanaged echo warning. In that case use a native console window instead.
