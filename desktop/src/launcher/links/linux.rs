//! Linux: a desktop entry of the current user, chosen with `xdg-mime`.
use super::Result;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const ENTRY: &str = "mist-telnet.desktop";
const SCHEME: &str = "x-scheme-handler/telnet";
const PREVIOUS: &str = "X-Mist-Previous=";

pub struct System {
    tool: PathBuf,
    home: PathBuf,
    data: PathBuf,
    config: PathBuf,
}

impl System {
    /// None without `xdg-mime` or the player's own folders. A portable start
    /// replaces those, so the outer launcher hands them over by other names.
    pub fn new(portable: bool) -> Option<Self> {
        let names = if portable {
            ["MIST_USER_HOME", "MIST_USER_DATA", "MIST_USER_CONFIG"]
        } else {
            ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME"]
        };
        let [home, data, config] = names.map(|name| env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()));
        let home = home?;
        Some(Self {
            tool: env::split_paths(&env::var_os("PATH")?)
                .map(|p| p.join("xdg-mime"))
                .find(|p| p.is_absolute() && p.is_file())?,
            data: data.unwrap_or_else(|| home.join(".local/share")),
            config: config.unwrap_or_else(|| home.join(".config")),
            home,
        })
    }

    pub fn switch(&self, program: &str, change: Option<bool>) -> Result<Option<bool>> {
        let Some(exec) = exec(program) else {
            return Ok(None);
        };
        let entry = self.data.join("applications").join(ENTRY);
        let text = fs::read_to_string(&entry).unwrap_or_default();
        let ours = text.lines().any(|line| line == exec);
        let previous = text.lines().find_map(|line| line.strip_prefix(PREVIOUS));
        match change {
            Some(true) => {
                let current = self.current()?;
                let previous = if current == ENTRY {
                    previous.unwrap_or_default().to_owned()
                } else {
                    current
                };
                if let Err(error) = self.register(&entry, &exec, &previous) {
                    let _ = self.unregister(&entry, &previous);
                    return Err(error);
                }
                Ok(Some(true))
            }
            // The entry of another copy of M*st stays.
            Some(false) if ours => {
                self.unregister(&entry, previous.unwrap_or_default())?;
                Ok(Some(false))
            }
            _ => Ok(Some(ours && self.current()? == ENTRY)),
        }
    }

    fn register(&self, entry: &Path, exec: &str, previous: &str) -> Result<()> {
        let failed = |e| format!("Could not write {}: {e}", entry.display());
        fs::create_dir_all(entry.parent().unwrap()).map_err(failed)?;
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=M*st\nComment=Opens telnet:// links to games\n{exec}\n\
             NoDisplay=true\nTerminal=false\nMimeType={SCHEME};\n{PREVIOUS}{previous}\n"
        );
        fs::write(entry, text).map_err(failed)?;
        self.tool(&["default", ENTRY, SCHEME])?;
        if self.current()? != ENTRY {
            return Err("Your desktop did not accept M*st for telnet:// links.".into());
        }
        Ok(())
    }

    fn unregister(&self, entry: &Path, previous: &str) -> Result<()> {
        // Only while links still open M*st: the player may have chosen another program since.
        let restore = self.current()? == ENTRY && !previous.is_empty();
        let list = self.config.join("mimeapps.list");
        if let Ok(text) = fs::read_to_string(&list) {
            let kept = without_entry(&text);
            if kept != text {
                fs::write(&list, kept).map_err(|e| format!("Could not write {}: {e}", list.display()))?;
            }
        }
        if entry.exists() {
            fs::remove_file(entry).map_err(|e| format!("Could not remove {}: {e}", entry.display()))?;
        }
        if restore && self.current()? != previous {
            self.tool(&["default", previous, SCHEME])?;
        }
        Ok(())
    }

    /// The desktop entry that opens telnet links now, or nothing.
    fn current(&self) -> Result<String> {
        let name = self.tool(&["query", "default", SCHEME])?;
        let name = name.trim();
        let plain = name.ends_with(".desktop") && !name.starts_with('-') && !name.contains(char::is_control);
        Ok(if plain { name.to_owned() } else { String::new() })
    }

    fn tool(&self, args: &[&str]) -> Result<String> {
        let out = Command::new(&self.tool)
            .args(args)
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", &self.data)
            .env("XDG_CONFIG_HOME", &self.config)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Could not start xdg-mime: {e}"))?;
        // A query without an answer may also end with an error.
        if args[0] != "query" && !out.status.success() {
            return Err("xdg-mime could not change the program for telnet:// links.".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// The Exec line. None for a path that such a line cannot hold.
fn exec(program: &str) -> Option<String> {
    if program.contains('=') || program.contains(char::is_control) {
        return None;
    }
    // Some versions of xdg-open do not understand quotes, so use them only when needed.
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._+-".contains(c);
    if program.chars().all(plain) {
        return Some(format!("Exec={program} %u"));
    }
    let mut quoted = String::new();
    for c in program.chars() {
        match c {
            // Escaped for the quotes, and the backslashes once more for the file.
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", c.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    Some(format!("Exec=\"{quoted}\" %u"))
}

/// `mimeapps.list` without our entry. Every other line stays as it is.
fn without_entry(text: &str) -> String {
    let mut kept = String::new();
    for line in text.split_inclusive('\n') {
        let Some((key, value)) = line.split_once('=') else {
            kept.push_str(line);
            continue;
        };
        if key.trim() != SCHEME || !value.trim().split(';').any(|name| name == ENTRY) {
            kept.push_str(line);
            continue;
        }
        let names: Vec<_> = value
            .trim()
            .split(';')
            .filter(|name| !name.is_empty() && *name != ENTRY)
            .collect();
        if !names.is_empty() {
            kept.push_str(&format!("{SCHEME}={};\n", names.join(";")));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for xdg-mime: one line in mimeapps.list, a system default below it.
    const TOOL: &str = r#"#!/bin/sh
list="$XDG_CONFIG_HOME/mimeapps.list"
case "$1" in
query)
  name=$(sed -n 's|^x-scheme-handler/telnet=\([^;]*\).*|\1|p' "$list" 2>/dev/null | head -n 1)
  [ -n "$name" ] || name=$(cat "$HOME/system" 2>/dev/null)
  echo "$name" ;;
default)
  [ -e "$HOME/refuse" ] && exit 4
  echo "$2" >>"$HOME/calls"
  mkdir -p "$XDG_CONFIG_HOME"; touch "$list"
  sed -i '/^x-scheme-handler\/telnet=/d' "$list"
  echo "x-scheme-handler/telnet=$2" >>"$list" ;;
esac
"#;

    /// Another process writes the script. If this one did, a program started by another test
    /// could inherit the open file, and Linux refuses to run a file that is open for writing.
    fn write_program(path: &Path, text: &str) {
        let done = Command::new("sh")
            .args(["-c", r#"printf %s "$2" >"$1" && chmod 755 "$1""#, "sh"])
            .arg(path)
            .arg(text)
            .status()
            .unwrap();
        assert!(done.success());
    }

    fn system(home: &Path) -> System {
        let tool = home.join("xdg-mime");
        write_program(&tool, TOOL);
        System {
            tool,
            home: home.into(),
            data: home.join("share"),
            config: home.join("config"),
        }
    }

    fn list(home: &Path) -> String {
        fs::read_to_string(home.join("config/mimeapps.list")).unwrap_or_default()
    }

    const PROGRAM: &str = "/opt/mist/mist";
    const OTHERS: &str = "[Default Applications]\ntext/html=web.desktop;\n";

    #[test]
    fn switching_off_brings_back_the_program_from_before() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, system) = (tmp.path(), system(tmp.path()));
        fs::create_dir_all(home.join("config")).unwrap();
        let before = format!("{OTHERS}{SCHEME}=other.desktop\n");
        fs::write(home.join("config/mimeapps.list"), &before).unwrap();
        assert_eq!(system.switch(PROGRAM, None).unwrap(), Some(false));
        assert_eq!(system.switch(PROGRAM, Some(false)).unwrap(), Some(false));
        assert_eq!(list(home), before);

        // Twice, as the second time must not remember M*st itself.
        for _ in 0..2 {
            assert_eq!(system.switch(PROGRAM, Some(true)).unwrap(), Some(true));
        }
        assert_eq!(system.switch(PROGRAM, None).unwrap(), Some(true));
        let entry = home.join("share/applications").join(ENTRY);
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains("\nExec=/opt/mist/mist %u\n") && text.contains("\nMimeType=x-scheme-handler/telnet;\n"));

        // Another copy of M*st does not switch this one off.
        assert_eq!(system.switch("/other/mist", None).unwrap(), Some(false));
        assert_eq!(system.switch("/other/mist", Some(false)).unwrap(), Some(false));
        assert_eq!(system.switch(PROGRAM, None).unwrap(), Some(true));

        assert_eq!(system.switch(PROGRAM, Some(false)).unwrap(), Some(false));
        assert!(!entry.exists());
        assert_eq!(list(home), before);
    }

    #[test]
    fn switching_off_keeps_a_later_choice_and_the_system_default() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, system) = (tmp.path(), system(tmp.path()));
        // The system's own default comes back by itself, without a new line for it.
        fs::write(home.join("system"), "system.desktop").unwrap();
        system.switch(PROGRAM, Some(true)).unwrap();
        system.switch(PROGRAM, Some(false)).unwrap();
        assert_eq!(list(home), "");
        assert_eq!(fs::read_to_string(home.join("calls")).unwrap(), format!("{ENTRY}\n"));

        // The player chose another program in the meantime.
        system.switch(PROGRAM, Some(true)).unwrap();
        let later = format!("{OTHERS}{SCHEME}=later.desktop\n");
        fs::write(home.join("config/mimeapps.list"), &later).unwrap();
        assert_eq!(system.switch(PROGRAM, None).unwrap(), Some(false));
        system.switch(PROGRAM, Some(false)).unwrap();
        assert_eq!(list(home), later);
    }

    #[test]
    #[ignore = "needs xdg-utils; writes only to a temporary folder"]
    fn the_real_tools_agree() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let system = System {
            tool: "/usr/bin/xdg-mime".into(),
            ..system(home)
        };
        let program = home.join("mist");
        write_program(&program, "#!/bin/sh\necho \"$#:$1\" >\"$HOME/opened\"\n");
        let program = program.to_str().unwrap();
        assert_eq!(system.switch(program, Some(true)).unwrap(), Some(true));
        let link = "telnet://game.example:4000";
        Command::new("/usr/bin/xdg-open")
            .arg(link)
            .env("HOME", home)
            .env("XDG_DATA_HOME", &system.data)
            .env("XDG_CONFIG_HOME", &system.config)
            .env("XDG_CURRENT_DESKTOP", "X-Generic")
            .env("DISPLAY", ":none")
            .env("BROWSER", "/bin/false")
            .status()
            .unwrap();
        assert_eq!(fs::read_to_string(home.join("opened")).unwrap(), format!("1:{link}\n"));
        assert_eq!(system.switch(program, Some(false)).unwrap(), Some(false));
        assert!(!list(home).contains(ENTRY));
        assert!(!system.data.join("applications").join(ENTRY).exists());
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, system) = (tmp.path(), system(tmp.path()));
        fs::write(home.join("refuse"), "").unwrap();
        assert!(system.switch(PROGRAM, Some(true)).is_err());
        assert!(!home.join("share/applications").join(ENTRY).exists());
        assert_eq!(list(home), "");
    }

    #[test]
    fn only_our_name_leaves_the_list() {
        let text =
            format!("{OTHERS}{SCHEME}={ENTRY};other.desktop;\n[Added Associations]\n{SCHEME}={ENTRY};\nx={ENTRY}\n");
        assert_eq!(
            without_entry(&text),
            format!("{OTHERS}{SCHEME}=other.desktop;\n[Added Associations]\nx={ENTRY}\n")
        );
    }

    #[test]
    fn the_program_stays_one_word() {
        assert_eq!(exec("/opt/mist").unwrap(), "Exec=/opt/mist %u");
        assert_eq!(exec("/my games/mist").unwrap(), "Exec=\"/my games/mist\" %u");
        assert_eq!(
            exec(r#"/a$b"c`d\e%u/mist"#).unwrap(),
            r#"Exec="/a\\$b\\"c\\`d\\\\e%%u/mist" %u"#
        );
        assert_eq!(exec("/a\nExec=x/mist"), None);
        assert_eq!(exec("/a=b/mist"), None);
    }
}
