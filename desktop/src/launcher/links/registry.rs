//! Windows: an entry under the current user that offers M*st for `telnet`.
//! The player picks it in Windows itself; no other program's entry is changed.
use super::Result;

const ID: &str = r"Software\Classes\Mist.telnet";
const APPLICATIONS: &str = r"Software\RegisteredApplications";
const NAME: &str = "Mist.telnet";
const CAPABILITIES: &str = r"Software\Classes\Mist.telnet\Capabilities";

/// Text values below HKEY_CURRENT_USER. An empty name is the default value of a key.
pub trait Registry {
    fn get(&self, key: &str, name: &str) -> Option<String>;
    fn set(&self, key: &str, name: &str, text: &str) -> Result<()>;
    fn delete_tree(&self, key: &str) -> Result<()>;
    fn delete_value(&self, key: &str, name: &str) -> Result<()>;
}

fn below(key: &str) -> String {
    format!(r"{ID}\{key}")
}

pub fn switch(registry: &impl Registry, program: &str, change: Option<bool>) -> Result<Option<bool>> {
    // Windows would replace %…% and the quote would end the program name.
    if program.contains(['%', '"']) {
        return Ok(None);
    }
    let command = format!(r#""{program}" "%1""#);
    let ours = || registry.get(&below(r"shell\open\command"), "").as_deref() == Some(&command);
    match change {
        Some(true) => {
            if let Err(error) = register(registry, program, &command) {
                let _ = unregister(registry);
                return Err(error);
            }
        }
        // The entry of another copy of M*st stays.
        Some(false) if ours() => unregister(registry)?,
        _ => {}
    }
    Ok(Some(
        ours() && registry.get(APPLICATIONS, NAME).as_deref() == Some(CAPABILITIES),
    ))
}

fn register(registry: &impl Registry, program: &str, command: &str) -> Result<()> {
    for (key, name, text) in [
        (ID, "", "Telnet link"),
        (ID, "URL Protocol", ""),
        (&below("DefaultIcon"), "", &format!("\"{program}\",0")),
        (&below(r"shell\open\command"), "", command),
        (CAPABILITIES, "ApplicationName", "M*st"),
        (
            CAPABILITIES,
            "ApplicationDescription",
            "Opens telnet:// links to games.",
        ),
        (&below(r"Capabilities\UrlAssociations"), "telnet", NAME),
        (APPLICATIONS, NAME, CAPABILITIES),
    ] {
        registry.set(key, name, text)?;
    }
    Ok(())
}

fn unregister(registry: &impl Registry) -> Result<()> {
    if registry.get(APPLICATIONS, NAME).is_some() {
        registry.delete_value(APPLICATIONS, NAME)?;
    }
    registry.delete_tree(ID)
}

#[cfg(windows)]
pub struct System;

#[cfg(windows)]
impl System {
    pub fn new(_portable: bool) -> Option<Self> {
        Some(Self)
    }

    pub fn switch(&self, program: &str, change: Option<bool>) -> Result<Option<bool>> {
        use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        let on = switch(self, program, change);
        if change.is_some() {
            // SAFETY: this event takes no items.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
        on
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(windows)]
fn done(code: u32) -> Result<()> {
    match code {
        0 => Ok(()),
        code => Err(format!(
            "Could not change the Windows link settings. {}",
            std::io::Error::from_raw_os_error(code as i32)
        )),
    }
}

// SAFETY, for all calls below: every string is NUL-terminated and lives through its call.
#[cfg(windows)]
impl Registry for System {
    fn get(&self, key: &str, name: &str) -> Option<String> {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
        let mut text = vec![0u16; 2048];
        let mut bytes = (text.len() * 2) as u32;
        // SAFETY: `bytes` is the size of `text`. A longer value fails.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        let end = text.iter().position(|c| *c == 0)?;
        (code == 0).then(|| String::from_utf16_lossy(&text[..end]))
    }

    fn set(&self, key: &str, name: &str, text: &str) -> Result<()> {
        use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
        let data = wide(text);
        // SAFETY: the size covers `data` with its NUL. The call creates a missing key.
        done(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        })
    }

    fn delete_tree(&self, key: &str) -> Result<()> {
        use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        // SAFETY: see above. `key` is never empty, which would mean the whole hive.
        done(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) })
    }

    fn delete_value(&self, key: &str, name: &str) -> Result<()> {
        use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
        // SAFETY: see above.
        done(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::BTreeMap};

    #[derive(Default)]
    struct Fake {
        values: RefCell<BTreeMap<(String, String), String>>,
        refuse: Option<&'static str>,
    }

    impl Registry for Fake {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            self.values.borrow().get(&(key.into(), name.into())).cloned()
        }
        fn set(&self, key: &str, name: &str, text: &str) -> Result<()> {
            if self.refuse == Some(key) {
                return Err("refused".into());
            }
            self.values.borrow_mut().insert((key.into(), name.into()), text.into());
            Ok(())
        }
        fn delete_tree(&self, key: &str) -> Result<()> {
            let inside = format!("{key}\\");
            self.values
                .borrow_mut()
                .retain(|(k, _), _| k != key && !k.starts_with(&inside));
            Ok(())
        }
        fn delete_value(&self, key: &str, name: &str) -> Result<()> {
            let old = self.values.borrow_mut().remove(&(key.into(), name.into()));
            old.map(drop).ok_or("missing".into())
        }
    }

    const PROGRAM: &str = r"C:\My games\M\mist.exe";

    /// What other programs have already registered.
    fn others() -> Fake {
        let fake = Fake::default();
        for (key, name, text) in [
            (r"Software\Classes\telnet", "URL Protocol", ""),
            (r"Software\Classes\telnet\shell\open\command", "", "other.exe %1"),
            (r"Software\Classes\Mist.telnet2", "", "Not ours"),
            (APPLICATIONS, "Other", r"Software\Other\Capabilities"),
        ] {
            fake.set(key, name, text).unwrap();
        }
        fake
    }

    #[test]
    fn switching_on_and_off_leaves_other_programs_alone() {
        let fake = others();
        let before = fake.values.borrow().clone();
        assert_eq!(switch(&fake, PROGRAM, None).unwrap(), Some(false));
        assert_eq!(switch(&fake, PROGRAM, Some(false)).unwrap(), Some(false));
        assert_eq!(*fake.values.borrow(), before);

        assert_eq!(switch(&fake, PROGRAM, Some(true)).unwrap(), Some(true));
        assert_eq!(switch(&fake, PROGRAM, None).unwrap(), Some(true));
        let after = fake.values.borrow().clone();
        assert!(before.iter().all(|(k, v)| after.get(k) == Some(v)));
        for ((key, name), _) in after.iter().filter(|(k, _)| !before.contains_key(*k)) {
            assert!(key == ID || key.starts_with(&below("")) || (key == APPLICATIONS && name == NAME));
        }
        // One argument, whatever the link contains.
        assert_eq!(
            fake.get(r"Software\Classes\Mist.telnet\shell\open\command", "")
                .unwrap(),
            r#""C:\My games\M\mist.exe" "%1""#
        );
        assert_eq!(
            fake.get(&below(r"Capabilities\UrlAssociations"), "telnet").unwrap(),
            NAME
        );

        assert_eq!(switch(&fake, PROGRAM, Some(false)).unwrap(), Some(false));
        assert_eq!(*fake.values.borrow(), before);
    }

    #[test]
    fn another_copy_keeps_its_entry() {
        let fake = others();
        switch(&fake, PROGRAM, Some(true)).unwrap();
        let before = fake.values.borrow().clone();
        let other = r"D:\mist.exe";
        assert_eq!(switch(&fake, other, None).unwrap(), Some(false));
        assert_eq!(switch(&fake, other, Some(false)).unwrap(), Some(false));
        assert_eq!(*fake.values.borrow(), before);
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let fake = Fake {
            refuse: Some(CAPABILITIES),
            ..others()
        };
        let before = fake.values.borrow().clone();
        assert!(switch(&fake, PROGRAM, Some(true)).is_err());
        assert_eq!(*fake.values.borrow(), before);
        assert_eq!(switch(&fake, r"C:\%TEMP%\mist.exe", Some(true)).unwrap(), None);
        assert_eq!(*fake.values.borrow(), before);
    }
}
