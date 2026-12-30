//! Saved logins on Linux: the Secret Service of the desktop, such as GNOME Keyring or KWallet,
//! through the system's libsecret. The library is opened when it is needed, so the client also
//! starts where it is missing. There is no other place: without a keyring nothing is saved.
use super::*;
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};

/// Without a question to the player.
const QUICK: Duration = Duration::from_secs(5);
/// The keyring may ask the player for its password.
const ASKING: Duration = Duration::from_secs(90);

const NO_LIBRARY: &str = "This computer has no libsecret, which reaches the system keyring.";
const NO_KEYRING: &str = "No system keyring is running, such as GNOME Keyring or KWallet.";
const LOCKED: &str = "The system keyring is locked.";
const SILENT: &str = "The system keyring did not answer.";
const FAILED: &str = "The system keyring reported an error.";

type Pointer = *mut c_void;
type Text = *const c_char;

extern "C" {
    fn dlopen(file: Text, flags: c_int) -> Pointer;
    fn dlsym(library: Pointer, name: Text) -> Pointer;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Attribute {
    name: Text,
    kind: c_int,
}

/// SecretSchema of libsecret-1.
#[repr(C)]
struct Schema {
    name: Text,
    flags: c_int,
    attributes: [Attribute; 32],
    reserved: c_int,
    reserved_pointers: [Pointer; 7],
}

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: Text,
}

#[repr(C)]
struct GList {
    data: Pointer,
    next: *mut GList,
    previous: *mut GList,
}

macro_rules! library {
    ($($field:ident = $name:literal: $kind:ty,)*) => {
        #[derive(Clone, Copy)]
        struct Library { $($field: $kind,)* }

        impl Library {
            fn open() -> io::Result<Self> {
                const NOW: c_int = 2;
                let missing = || io::Error::new(io::ErrorKind::Unsupported, NO_LIBRARY);
                // SAFETY: the names are NUL-terminated. The types are those of libsecret-1 and of the
                // GLib that it loads. The library is never closed.
                unsafe {
                    let library = dlopen(c"libsecret-1.so.0".as_ptr(), NOW);
                    if library.is_null() {
                        return Err(missing());
                    }
                    $(
                        let $field = dlsym(library, $name.as_ptr());
                        if $field.is_null() {
                            return Err(missing());
                        }
                    )*
                    Ok(Self { $($field: std::mem::transmute::<Pointer, $kind>($field),)* })
                }
            }
        }
    };
}

library! {
    store = c"secret_password_store_sync":
        unsafe extern "C" fn(*const Schema, Text, Text, Text, Pointer, *mut *mut GError, ...) -> c_int,
    lookup = c"secret_password_lookup_sync":
        unsafe extern "C" fn(*const Schema, Pointer, *mut *mut GError, ...) -> *mut c_char,
    clear = c"secret_password_clear_sync":
        unsafe extern "C" fn(*const Schema, Pointer, *mut *mut GError, ...) -> c_int,
    search = c"secret_password_search_sync":
        unsafe extern "C" fn(*const Schema, c_int, Pointer, *mut *mut GError, ...) -> *mut GList,
    free_password = c"secret_password_free": unsafe extern "C" fn(*mut c_char),
    attributes = c"secret_retrievable_get_attributes": unsafe extern "C" fn(Pointer) -> Pointer,
    modified = c"secret_retrievable_get_modified": unsafe extern "C" fn(Pointer) -> u64,
    find = c"g_hash_table_lookup": unsafe extern "C" fn(Pointer, Text) -> Text,
    free_table = c"g_hash_table_unref": unsafe extern "C" fn(Pointer),
    free_object = c"g_object_unref": unsafe extern "C" fn(Pointer),
    free_list = c"g_list_free": unsafe extern "C" fn(*mut GList),
    free_error = c"g_error_free": unsafe extern "C" fn(*mut GError),
    cancellable = c"g_cancellable_new": unsafe extern "C" fn() -> Pointer,
    cancel = c"g_cancellable_cancel": unsafe extern "C" fn(Pointer),
    domain = c"g_quark_to_string": unsafe extern "C" fn(u32) -> Text,
}

const TARGET: Text = c"target".as_ptr();
const NAME: Text = c"name".as_ptr();
const END: Text = null();

/// One open library with the means to give up.
struct Keyring {
    library: Library,
    schema: Box<Schema>,
    cancellable: Pointer,
}

impl Keyring {
    fn new(library: Library, cancellable: Pointer) -> Self {
        const STRING: c_int = 0;
        let mut attributes = [Attribute {
            name: null(),
            kind: STRING,
        }; 32];
        attributes[0].name = TARGET;
        attributes[1].name = NAME;
        let schema = Box::new(Schema {
            name: c"me.qeepto.mist.Login".as_ptr(),
            flags: 0,
            attributes,
            reserved: 0,
            reserved_pointers: [null_mut(); 7],
        });
        Self {
            library,
            schema,
            cancellable,
        }
    }

    /// Takes the error of a call. Its own words may name bus addresses, so only its kind is used.
    fn check(&self, error: *mut GError) -> io::Result<()> {
        if error.is_null() {
            return Ok(());
        }
        // SAFETY: GLib returned this error, and it is freed once, here.
        let (domain, code) = unsafe {
            let domain = (self.library.domain)((*error).domain);
            let domain = if domain.is_null() {
                String::new()
            } else {
                CStr::from_ptr(domain).to_string_lossy().into_owned()
            };
            let code = (*error).code;
            (self.library.free_error)(error);
            (domain, code)
        };
        const IS_LOCKED: c_int = 2;
        const CANCELLED: c_int = 19;
        /// An error the service itself sent, with a name GLib knows or does not know.
        const SENT: (c_int, c_int) = (0, 36);
        Err(match (domain.as_str(), code) {
            ("secret-error", IS_LOCKED) => locked(),
            ("g-io-error-quark", CANCELLED) => silent(),
            ("g-dbus-error-quark", code) if code == SENT.0 => io::Error::other(FAILED),
            ("g-io-error-quark", code) if code == SENT.1 => io::Error::other(FAILED),
            // Everything else means that the bus or the service on it is not there.
            _ => io::Error::new(io::ErrorKind::Unsupported, NO_KEYRING),
        })
    }

    /// The login names saved for the target, the latest first. This never makes the keyring ask for its password.
    fn names(&self, target: &CStr) -> io::Result<Vec<CString>> {
        const ALL: c_int = 1 << 1;
        let mut error = null_mut();
        let mut names = Vec::new();
        // SAFETY: the attribute list ends with a null name. Each returned object, table and list is
        // released once, and names are copied before that.
        unsafe {
            let list = (self.library.search)(
                &*self.schema,
                ALL,
                self.cancellable,
                &mut error,
                TARGET,
                target.as_ptr(),
                END,
            );
            let mut item = list;
            while !item.is_null() {
                let table = (self.library.attributes)((*item).data);
                if !table.is_null() {
                    let name = (self.library.find)(table, NAME);
                    if !name.is_null() {
                        let modified = (self.library.modified)((*item).data);
                        names.push((modified, CStr::from_ptr(name).to_owned()));
                    }
                    (self.library.free_table)(table);
                }
                (self.library.free_object)((*item).data);
                item = (*item).next;
            }
            (self.library.free_list)(list);
        }
        self.check(error)?;
        names.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        Ok(names.into_iter().map(|(_, name)| name).collect())
    }

    fn read(&self, target: &CStr) -> io::Result<Option<Login>> {
        let Some(name) = self.names(target)?.into_iter().next() else {
            return Ok(None);
        };
        let mut error = null_mut();
        // SAFETY: as in names. The password is copied, then cleared and freed by libsecret.
        let password = unsafe {
            let found = (self.library.lookup)(
                &*self.schema,
                self.cancellable,
                &mut error,
                TARGET,
                target.as_ptr(),
                NAME,
                name.as_ptr(),
                END,
            );
            (!found.is_null()).then(|| {
                let text = CStr::from_ptr(found)
                    .to_str()
                    .map(|text| Zeroizing::new(text.to_owned()));
                (self.library.free_password)(found);
                text
            })
        };
        self.check(error)?;
        // A refused unlock is not an error to libsecret. It only finds nothing.
        let password = password.ok_or_else(locked)?.map_err(|_| io::ErrorKind::InvalidData)?;
        let name = name.into_string().map_err(|_| io::ErrorKind::InvalidData)?;
        Ok(Some(Login { name, password }))
    }

    fn save(&self, target: &CStr, name: &CStr, password: &CStr) -> io::Result<()> {
        let mut error = null_mut();
        // SAFETY: every text is NUL-terminated and outlives the call.
        let saved = unsafe {
            (self.library.store)(
                &*self.schema,
                null(),
                target.as_ptr(),
                password.as_ptr(),
                self.cancellable,
                &mut error,
                TARGET,
                target.as_ptr(),
                NAME,
                name.as_ptr(),
                END,
            )
        };
        self.check(error)?;
        if saved == 0 {
            return Err(locked());
        }
        // The name is part of the entry, so another name made a second one. The new login is saved, and
        // as the latest it is the one in use, even if the keyring keeps the old one.
        for old in self.names(target)? {
            if *old != *name {
                if let Err(error) = self.remove(target, &old) {
                    eprintln!("The login saved before could not be removed. {error}");
                }
            }
        }
        Ok(())
    }

    fn remove(&self, target: &CStr, name: &CStr) -> io::Result<()> {
        let mut error = null_mut();
        // SAFETY: as in save.
        unsafe {
            (self.library.clear)(
                &*self.schema,
                self.cancellable,
                &mut error,
                TARGET,
                target.as_ptr(),
                NAME,
                name.as_ptr(),
                END,
            )
        };
        self.check(error)?;
        if self.names(target)?.iter().any(|left| **left == *name) {
            return Err(locked());
        }
        Ok(())
    }
}

fn locked() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, LOCKED)
}

fn silent() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, SILENT)
}

/// Runs the work on its own thread, because a keyring can stay silent for ever.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce(&Keyring) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    /// A cancellable may be used and cancelled from any thread.
    struct Shared(Pointer);
    unsafe impl Send for Shared {}

    let library = Library::open()?;
    // SAFETY: this never fails. It is left allocated, because a silent call may still use it.
    let cancellable = unsafe { (library.cancellable)() };
    let shared = Shared(cancellable);
    let (done, result) = mpsc::channel();
    std::thread::Builder::new().name("keyring".into()).spawn(move || {
        let shared = shared;
        let _ = done.send(work(&Keyring::new(library, shared.0)));
    })?;
    result.recv_timeout(limit).unwrap_or_else(|_| {
        // SAFETY: the cancellable is never freed. This also takes the question off the screen, so a
        // late answer does not save anything.
        unsafe { (library.cancel)(cancellable) };
        // A call that finished in the meantime counts.
        result
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_else(|_| Err(silent()))
    })
}

fn text(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| io::ErrorKind::InvalidInput.into())
}

pub fn name(target: &str) -> io::Result<Option<String>> {
    let target = text(target)?;
    let names = within(QUICK, move |keyring| keyring.names(&target))?;
    Ok(names.into_iter().next().map(|name| name.to_string_lossy().into_owned()))
}

pub fn read(target: &str) -> io::Result<Option<Login>> {
    let target = text(target)?;
    within(ASKING, move |keyring| keyring.read(&target))
}

pub fn save(target: &str, login: &Login) -> io::Result<()> {
    let (target, name) = (text(target)?, text(&login.name)?);
    // The copy of the password is cleared when the work ends.
    let mut password = Zeroizing::new(Vec::with_capacity(login.password.len() + 1));
    password.extend_from_slice(login.password.as_bytes());
    password.push(0);
    if password.iter().filter(|&&byte| byte == 0).count() != 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    within(ASKING, move |keyring| {
        let password = CStr::from_bytes_with_nul(&password).map_err(|_| io::ErrorKind::InvalidInput)?;
        keyring.save(&target, &name, password)
    })
}

pub fn forget(target: &str) -> io::Result<()> {
    let target = text(target)?;
    let known = target.clone();
    // Most profiles have no login. They must not wait for a question.
    let names = within(QUICK, move |keyring| keyring.names(&known))?;
    if names.is_empty() {
        return Ok(());
    }
    within(ASKING, move |keyring| {
        names.iter().try_for_each(|name| keyring.remove(&target, name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "mist test";

    #[ignore = "tools/test_keyring.py runs it with a keyring"]
    #[test]
    fn a_login_the_keyring_keeps_is_not_used() {
        let login = Login {
            name: "newer".into(),
            password: Zeroizing::new("new".into()),
        };
        save(SAVED, &login).unwrap();
        assert_eq!(name(SAVED).unwrap().as_deref(), Some("newer"));
        let found = read(SAVED).unwrap().unwrap();
        assert_eq!((found.name.as_str(), found.password.as_str()), ("newer", "new"));
        assert_eq!(forget(SAVED).unwrap_err().to_string(), FAILED);
    }

    #[ignore = "tools/test_keyring.py runs it with a keyring"]
    #[test]
    fn a_refused_question_means_locked() {
        // The name is known without a question.
        assert_eq!(name(SAVED).unwrap().as_deref(), Some("hero"));
        let login = Login {
            name: "hero".into(),
            password: Zeroizing::new("new".into()),
        };
        for error in [
            read(SAVED).err().unwrap(),
            save(SAVED, &login).unwrap_err(),
            forget(SAVED).unwrap_err(),
        ] {
            assert_eq!(error.to_string(), LOCKED);
        }
        assert!(read("another").unwrap().is_none());
    }

    #[ignore = "tools/test_keyring.py runs it with a keyring"]
    #[test]
    fn a_silent_keyring_is_given_up() {
        let error = within(Duration::from_secs(1), |keyring| keyring.read(c"mist test")).err();
        assert_eq!(error.unwrap().to_string(), SILENT);
    }

    #[ignore = "tools/test_keyring.py runs it without a keyring"]
    #[test]
    fn no_keyring_is_said() {
        let login = Login {
            name: "hero".into(),
            password: Zeroizing::new("new".into()),
        };
        for error in [
            name(SAVED).unwrap_err(),
            read(SAVED).err().unwrap(),
            save(SAVED, &login).unwrap_err(),
            forget(SAVED).unwrap_err(),
        ] {
            assert_eq!(
                (error.kind(), error.to_string().as_str()),
                (io::ErrorKind::Unsupported, NO_KEYRING)
            );
        }
    }
}
