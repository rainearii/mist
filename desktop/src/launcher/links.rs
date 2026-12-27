//! The switch that lets `telnet://` links on web sites open this copy of M*st.
//! It adds and removes only entries of our own.
use super::*;

#[cfg(any(windows, test))]
mod registry;
#[cfg(target_os = "linux")]
#[path = "links/linux.rs"]
mod system;
#[cfg(windows)]
use registry as system;

/// The program that a link starts. In a portable folder that is the outer
/// `mist`, which stays when an update replaces the release under `versions`.
#[cfg(any(windows, target_os = "linux"))]
fn program(launcher: &Launcher) -> Option<String> {
    let path = if launcher.portable {
        let name = format!("mist{}", env::consts::EXE_SUFFIX);
        launcher.directory.parent()?.join(name)
    } else {
        env::current_exe().ok()?
    };
    let text = path.to_str()?;
    (path.is_file() && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

/// Changes the switch if asked. None where links are not supported.
#[tauri::command(async)]
pub fn telnet_links(state: State<Launcher>, change: Option<bool>) -> Result<Option<bool>> {
    #[cfg(any(windows, target_os = "linux"))]
    if let Some((system, program)) = system::System::new(state.portable).zip(program(&state)) {
        return system.switch(&program, change);
    }
    let _ = (state, change);
    Ok(None)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_portable_folder_registers_its_outer_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().join("data"))).unwrap();
        assert_eq!(program(&launcher), None);
        fs::create_dir_all(tmp.path().join("versions/3")).unwrap();
        fs::write(tmp.path().join("versions/3/mist-desktop"), "").unwrap();
        fs::write(tmp.path().join("mist"), "").unwrap();
        assert_eq!(program(&launcher).unwrap(), tmp.path().join("mist").to_str().unwrap());
    }
}
