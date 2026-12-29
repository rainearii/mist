//! Lrexlib needs match flags, DFA searches, and pattern/config queries that
//! the high-level pcre2 crate doesn't expose. Keep native ownership here.
use mlua::{Error, Lua, Result, Table};
use pcre2_sys::*;
use std::cell::OnceCell;
use std::ptr::{null_mut, NonNull};
use std::rc::Rc;

struct Code {
    ptr: NonNull<pcre2_code_8>,
    utf: bool,
    // PCRE2 borrows these bytes until the compiled expression is freed.
    tables: Option<Rc<Tables>>,
}
struct Tables(NonNull<u8>);
struct Chartables(Rc<Tables>);
impl mlua::UserData for Chartables {}

impl Drop for Tables {
    fn drop(&mut self) {
        // SAFETY: last owner of tables made with PCRE2's default allocator.
        unsafe { pcre2_maketables_free_8(null_mut(), self.0.as_ptr()) }
    }
}

struct Context(NonNull<pcre2_compile_context_8>);
impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: exclusive ownership of this compile context.
        unsafe { pcre2_compile_context_free_8(self.0.as_ptr()) }
    }
}
struct Data(NonNull<pcre2_match_data_8>);

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: exclusively owned result of pcre2_compile_8.
        unsafe { pcre2_code_free_8(self.ptr.as_ptr()) }
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        // SAFETY: exclusively owned match data, freed before its code.
        unsafe { pcre2_match_data_free_8(self.0.as_ptr()) }
    }
}

const ANCHORS: u32 = PCRE2_ANCHORED | PCRE2_ENDANCHORED;
const COMPILE: u32 = ANCHORS
    | PCRE2_ALLOW_EMPTY_CLASS
    | PCRE2_ALT_BSUX
    | PCRE2_CASELESS
    | PCRE2_DOLLAR_ENDONLY
    | PCRE2_DOTALL
    | PCRE2_DUPNAMES
    | PCRE2_EXTENDED
    | PCRE2_FIRSTLINE
    | PCRE2_MATCH_UNSET_BACKREF
    | PCRE2_MULTILINE
    | PCRE2_NO_AUTO_CAPTURE
    | PCRE2_NO_AUTO_POSSESS
    | PCRE2_NO_DOTSTAR_ANCHOR
    | PCRE2_NO_START_OPTIMIZE
    | PCRE2_UCP
    | PCRE2_UNGREEDY
    | PCRE2_UTF
    | PCRE2_NEVER_UTF
    | PCRE2_NEVER_BACKSLASH_C
    | PCRE2_ALT_CIRCUMFLEX
    | PCRE2_ALT_VERBNAMES
    | PCRE2_EXTENDED_MORE
    | PCRE2_LITERAL;
const EXEC: u32 = ANCHORS
    | PCRE2_NOTBOL
    | PCRE2_NOTEOL
    | PCRE2_NOTEMPTY
    | PCRE2_NOTEMPTY_ATSTART
    | PCRE2_PARTIAL_SOFT
    | PCRE2_PARTIAL_HARD
    | PCRE2_NO_JIT;

fn error(rc: i32) -> Error {
    let mut msg = [0; 256];
    // SAFETY: writable buffer of the stated length.
    let n = unsafe { pcre2_get_error_message_8(rc, msg.as_mut_ptr(), msg.len()) };
    Error::runtime(format!(
        "PCRE2 ({rc}) {}",
        String::from_utf8_lossy(&msg[..n.max(0) as usize])
    ))
}

/// Bytes that a pattern takes once compiled, without the machine code made from it. Zero if it is not valid.
pub fn compiled_size(pattern: &str) -> usize {
    let mut size = 0usize;
    if let Ok(code) = Code::new(pattern.as_bytes(), 0, true, None) {
        // SAFETY: live code, and this query writes size_t.
        unsafe { pcre2_pattern_info_8(code.ptr.as_ptr(), PCRE2_INFO_SIZE, (&raw mut size).cast()) };
    }
    size
}

impl Code {
    fn new(pattern: &[u8], flags: u32, utf: bool, tables: Option<Rc<Tables>>) -> Result<Self> {
        if flags & !COMPILE != 0 || (!utf && flags & PCRE2_UTF != 0) {
            return Err(Error::runtime("unsupported PCRE2 compile flags"));
        }
        let mut rc = 0;
        let mut at = 0;
        // UTF is the default for text. In byte mode disallow an inline (*UTF)
        // override. Literal patterns cannot contain directives and PCRE2
        // rejects NEVER_UTF in that mode.
        let mode = match (utf, flags & PCRE2_LITERAL != 0) {
            (true, false) => PCRE2_UTF | PCRE2_UCP,
            (true, true) => PCRE2_UTF,
            (false, false) => PCRE2_NEVER_UTF,
            (false, true) => 0,
        };
        let context = if let Some(t) = &tables {
            // SAFETY: default allocator. Both context and table outlive compilation.
            let ptr = unsafe { pcre2_compile_context_create_8(null_mut()) };
            let ctx = Context(NonNull::new(ptr).ok_or_else(|| Error::runtime("PCRE2 context allocation failed"))?);
            // SAFETY: t is an unmodified PCRE2 character table retained by Code.
            let rc = unsafe { pcre2_set_character_tables_8(ctx.0.as_ptr(), t.0.as_ptr()) };
            if rc != 0 {
                return Err(error(rc));
            }
            Some(ctx)
        } else {
            None
        };
        // SAFETY: explicit lengths, live outputs and optional owned context.
        // Caller cannot disable UTF validation.
        let ptr = unsafe {
            pcre2_compile_8(
                pattern.as_ptr(),
                pattern.len(),
                (flags & !PCRE2_NEVER_UTF) | mode,
                &mut rc,
                &mut at,
                context.as_ref().map_or(null_mut(), |ctx| ctx.0.as_ptr()),
            )
        };
        let ptr = NonNull::new(ptr).ok_or_else(|| Error::runtime(format!("{} at byte {}", error(rc), at + 1)))?;
        Ok(Self { ptr, utf, tables })
    }

    fn metadata(&self, lua: &Lua) -> Result<(Table, Table)> {
        let info = lua.create_table()?;
        let names = lua.create_table()?;
        let code = self.ptr.as_ptr();
        for (key, id) in [
            ("CAPTURECOUNT", PCRE2_INFO_CAPTURECOUNT),
            ("NAMECOUNT", PCRE2_INFO_NAMECOUNT),
            ("NAMEENTRYSIZE", PCRE2_INFO_NAMEENTRYSIZE),
            ("ALLOPTIONS", PCRE2_INFO_ALLOPTIONS),
            ("ARGOPTIONS", PCRE2_INFO_ARGOPTIONS),
            ("BACKREFMAX", PCRE2_INFO_BACKREFMAX),
            ("BSR", PCRE2_INFO_BSR),
            ("FIRSTCODEUNIT", PCRE2_INFO_FIRSTCODEUNIT),
            ("FIRSTCODETYPE", PCRE2_INFO_FIRSTCODETYPE),
            ("HASCRORLF", PCRE2_INFO_HASCRORLF),
            ("JCHANGED", PCRE2_INFO_JCHANGED),
            ("LASTCODEUNIT", PCRE2_INFO_LASTCODEUNIT),
            ("LASTCODETYPE", PCRE2_INFO_LASTCODETYPE),
            ("MATCHEMPTY", PCRE2_INFO_MATCHEMPTY),
            ("MAXLOOKBEHIND", PCRE2_INFO_MAXLOOKBEHIND),
            ("MINLENGTH", PCRE2_INFO_MINLENGTH),
            ("NEWLINE", PCRE2_INFO_NEWLINE),
            ("HASBACKSLASHC", PCRE2_INFO_HASBACKSLASHC),
            ("MATCHLIMIT", PCRE2_INFO_MATCHLIMIT),
            ("RECURSIONLIMIT", PCRE2_INFO_DEPTHLIMIT),
        ] {
            let mut v = 0u32;
            // SAFETY: only uint32_t queries above. Unset limits return an error.
            if unsafe { pcre2_pattern_info_8(code, id, (&raw mut v).cast()) } == 0 {
                info.raw_set(key, v as i32)?;
            }
        }
        for (key, id) in [("SIZE", PCRE2_INFO_SIZE), ("JITSIZE", PCRE2_INFO_JITSIZE)] {
            let mut v = 0usize;
            // SAFETY: both queries write size_t.
            if unsafe { pcre2_pattern_info_8(code, id, (&raw mut v).cast()) } == 0 {
                info.raw_set(key, v)?;
            }
        }
        let count: usize = info.raw_get("NAMECOUNT")?;
        let width: usize = info.raw_get("NAMEENTRYSIZE")?;
        if count > 0 {
            let mut table = std::ptr::null::<u8>();
            // SAFETY: NAMETABLE returns a pointer into the live compiled code.
            let rc = unsafe { pcre2_pattern_info_8(code, PCRE2_INFO_NAMETABLE, (&raw mut table).cast()) };
            if rc != 0 {
                return Err(error(rc));
            }
            for i in 0..count {
                // SAFETY: NAMECOUNT entries, each NAMEENTRYSIZE bytes wide.
                // Read the big-endian group number and NUL-terminated name,
                // leaving any unused padding at the end untouched.
                let (index, name) = unsafe {
                    let entry = table.add(i * width);
                    let index = u16::from_be_bytes([*entry, *entry.add(1)]);
                    (index, std::ffi::CStr::from_ptr(entry.add(2).cast()).to_bytes())
                };
                names.raw_set(lua.create_string(name)?, index)?;
            }
        }
        Ok((names, info))
    }

    fn search(
        &self,
        lua: &Lua,
        s: &[u8],
        start: usize,
        flags: u32,
        dfa: Option<(u32, usize)>,
    ) -> Result<Option<Table>> {
        let pos = start.saturating_sub(1);
        // UTF-mode subjects were validated once when binding. Keep byte
        // offsets on code point boundaries even for explicit \C captures.
        let boundary = |i| i == s.len() || s.get(i).is_some_and(|b| !self.utf || b & 0xc0 != 0x80);
        if !boundary(pos) {
            return Err(Error::runtime("invalid UTF-8 start offset"));
        }
        let allowed = if dfa.is_some() { EXEC | PCRE2_DFA_SHORTEST } else { EXEC };
        if flags & !allowed != 0 {
            return Err(Error::runtime("unsupported PCRE2 execution flags"));
        }
        let code = self.ptr.as_ptr();
        // PCRE2 would read the whole subject again for each match, which makes
        // a loop over a long one take minutes.
        let flags = if self.utf { flags | PCRE2_NO_UTF_CHECK } else { flags };
        // SAFETY: code and subject live for the entire call, independent match
        // data per invocation. A UTF subject is valid UTF-8 (`bind` picks the
        // byte variant otherwise) and starts on a boundary. Scripts can pass
        // neither NO_UTF_CHECK nor DFA_RESTART.
        let (data, rc) = unsafe {
            let ptr = if let Some((pairs, _)) = dfa {
                pcre2_match_data_create_8(pairs, null_mut())
            } else {
                pcre2_match_data_create_from_pattern_8(code, null_mut())
            };
            let data = Data(NonNull::new(ptr).ok_or_else(|| Error::runtime("PCRE2 allocation failed"))?);
            let rc = if let Some((_, size)) = dfa {
                let mut work = vec![0; size];
                pcre2_dfa_match_8(
                    code,
                    s.as_ptr(),
                    s.len(),
                    pos,
                    flags,
                    ptr,
                    null_mut(),
                    work.as_mut_ptr(),
                    size,
                )
            } else {
                pcre2_match_8(code, s.as_ptr(), s.len(), pos, flags, ptr, null_mut())
            };
            (data, rc)
        };
        if rc == PCRE2_ERROR_NOMATCH {
            return Ok(None);
        }
        let ptr = data.0.as_ptr();
        // SAFETY: data is alive and uniquely owned.
        let capacity = unsafe { pcre2_get_ovector_count_8(ptr) } as usize;
        let used = match rc {
            PCRE2_ERROR_PARTIAL if dfa.is_some() => 1,
            n if n < 0 => return Err(error(n)),
            0 => capacity,
            n => n as usize,
        };
        // SAFETY: successful calls initialize the first used pairs, a
        // truncated DFA result fills capacity, partial initializes one pair.
        let vec = unsafe { std::slice::from_raw_parts(pcre2_get_ovector_pointer_8(ptr), 2 * used) };
        let out = lua.create_table()?;
        if !self.utf {
            out.raw_set("binary", true)?;
        }
        if dfa.is_some() {
            out.raw_set("rc", rc)?;
        }
        let count = if dfa.is_some() { used } else { capacity };
        for i in 0..count {
            if i >= used || vec[2 * i] == usize::MAX {
                out.raw_set(2 * i + 1, false)?;
                out.raw_set(2 * i + 2, false)?;
            } else {
                let (a, b) = (vec[2 * i], vec[2 * i + 1]);
                if a > b || !boundary(a) || !boundary(b) {
                    return Err(Error::runtime("invalid UTF-8 match boundaries"));
                }
                out.raw_set(2 * i + 1, a + 1)?;
                out.raw_set(2 * i + 2, b)?;
            }
        }
        Ok(Some(out))
    }
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let make_tables = lua.create_function(|_, ()| {
        // SAFETY: default allocator and current locale. Do not change the process locale.
        let table = unsafe { pcre2_maketables_8(null_mut()) };
        let ptr = NonNull::new(table.cast_mut()).ok_or_else(|| Error::runtime("PCRE2 tables allocation failed"))?;
        Ok(Chartables(Rc::new(Tables(ptr))))
    })?;
    let compile = lua.create_function(
        |lua, (pattern, flags, table): (mlua::LuaString, u32, Option<mlua::AnyUserData>)| {
            let tables = table
                .map(|t| t.borrow::<Chartables>().map(|t| t.0.clone()))
                .transpose()?;
            let pattern = pattern.as_bytes().to_vec();
            let utf = flags & PCRE2_NEVER_UTF == 0 && std::str::from_utf8(&pattern).is_ok();
            let regex = Rc::new(Code::new(&pattern, flags, utf, tables)?);
            let binary = OnceCell::<Rc<Code>>::new();
            let (names, info) = regex.metadata(lua)?;
            let primary = regex.clone();
            let jit = lua.create_function(move |lua, options: u32| {
                // SAFETY: Code is confined to a single Lua thread. Match calls do
                // not invoke Lua, so no active match can overlap compilation.
                let rc = if options & !(PCRE2_JIT_COMPLETE | PCRE2_JIT_PARTIAL_SOFT | PCRE2_JIT_PARTIAL_HARD) != 0 {
                    PCRE2_ERROR_JIT_BADOPTION
                } else {
                    unsafe { pcre2_jit_compile_8(primary.ptr.as_ptr(), options) }
                };
                if rc != 0 {
                    return Ok((false, Some(error(rc).to_string()), None));
                }
                let (_, info) = primary.metadata(lua)?;
                Ok((true, None, Some(info)))
            })?;
            let bind = lua.create_function(
                move |lua, (text, ef, slots, work): (mlua::LuaString, u32, Option<u32>, Option<usize>)| {
                    let dfa = match (slots, work) {
                        (None, None) => None,
                        (Some(n @ 2..=131072), Some(w @ 1..=65536)) => Some((n / 2, w)),
                        _ => return Err(Error::runtime("invalid PCRE2 DFA buffer sizes")),
                    };
                    let text = text.as_bytes().to_vec();
                    // A compiled expression can be reused across text and raw
                    // socket buffers. Keep its byte variant separate and lazy.
                    let regex = if !utf || std::str::from_utf8(&text).is_ok() {
                        regex.clone()
                    } else if flags & PCRE2_UTF != 0 {
                        return Err(Error::runtime("invalid UTF-8 subject"));
                    } else if let Some(code) = binary.get() {
                        code.clone()
                    } else {
                        let code = Rc::new(Code::new(&pattern, flags, false, regex.tables.clone())?);
                        binary.set(code.clone()).ok();
                        code
                    };
                    lua.create_function(move |lua, start: usize| regex.search(lua, &text, start, ef, dfa))
                },
            )?;
            Ok((bind, names, info, jit))
        },
    )?;
    let config = lua.create_table()?;
    for (key, id) in [
        ("BSR", PCRE2_CONFIG_BSR),
        ("JIT", PCRE2_CONFIG_JIT),
        ("LINKSIZE", PCRE2_CONFIG_LINKSIZE),
        ("MATCHLIMIT", PCRE2_CONFIG_MATCHLIMIT),
        ("NEWLINE", PCRE2_CONFIG_NEWLINE),
        ("PARENSLIMIT", PCRE2_CONFIG_PARENSLIMIT),
        ("RECURSIONLIMIT", PCRE2_CONFIG_DEPTHLIMIT),
        ("STACKRECURSE", PCRE2_CONFIG_STACKRECURSE),
        ("UNICODE", PCRE2_CONFIG_UNICODE),
    ] {
        let mut v = 0u32;
        // SAFETY: only numeric uint32_t queries.
        if unsafe { pcre2_config_8(id, (&raw mut v).cast()) } == 0 {
            config.raw_set(format!("PCRE2_CONFIG_{key}"), v)?;
        }
    }
    for (key, id) in [
        ("PCRE2_CONFIG_JITTARGET", PCRE2_CONFIG_JITTARGET),
        ("version", PCRE2_CONFIG_VERSION),
    ] {
        // SAFETY: query required length including NUL before allocation.
        let size = unsafe { pcre2_config_8(id, null_mut()) };
        if size > 0 {
            let mut bytes = vec![0u8; size as usize];
            // SAFETY: same library and query as above.
            if unsafe { pcre2_config_8(id, bytes.as_mut_ptr().cast()) } == size {
                config.raw_set(key, lua.create_string(&bytes[..bytes.len() - 1])?)?;
            }
        }
    }
    lua.load(include_str!("rex.lua"))
        .set_name("=rex")
        .call((compile, config, make_tables))
}
