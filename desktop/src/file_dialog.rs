//! A short-lived GTK process. No command is registered on either webview.
#[path = "../../crates/mud-client/src/file_dialog/protocol.rs"]
mod protocol;
use gtk::{prelude::*, FileChooserAction, FileChooserDialog, ResponseType};
use protocol::Request;
use rustix::process::{getppid, set_parent_process_death_signal, Signal};
use std::io::{self, Read};

/// Shows one file or folder dialog for the request on stdin. Refuses to run unless the process that
/// started it is still its parent.
pub fn run() -> io::Result<i32> {
    // Also cover a host closing while this executable was starting. The
    // request must still match the live parent after installing the signal.
    set_parent_process_death_signal(Some(Signal::KILL))?;
    let mut bytes = Vec::new();
    io::stdin().take(32769).read_to_end(&mut bytes)?;
    if bytes.len() > 32768 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let request: Request = serde_json::from_slice(&bytes)?;
    if !request.valid() || getppid().map(|pid| pid.as_raw_pid() as u32) != Some(request.parent) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    gtk::init().map_err(|_| io::Error::other("GTK display unavailable"))?;
    let action = if request.file {
        FileChooserAction::Open
    } else {
        FileChooserAction::SelectFolder
    };
    let dialog = FileChooserDialog::with_buttons(
        Some(&format!("M*st — {}", request.title)),
        None::<&gtk::Window>,
        action,
        &[("_Cancel", ResponseType::Cancel), ("_Open", ResponseType::Accept)],
    );
    dialog.set_local_only(true);
    dialog.set_select_multiple(false);
    dialog.set_create_folders(false);
    dialog.set_default_response(ResponseType::Accept);
    if let Some(directory) = request.directory {
        dialog.set_current_folder(directory);
    }
    let choice = if dialog.run() == ResponseType::Accept {
        Some(
            dialog
                .filename()
                .ok_or_else(|| io::Error::other("no local filename selected"))?,
        )
    } else {
        None
    };
    serde_json::to_writer(io::stdout(), &choice)?;
    Ok(0)
}
