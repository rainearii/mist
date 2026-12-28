//! Mist inside a web page. The page's worker owns the event loop: it calls
//! `pump` after every event and on a timer, answers the UI's requests from the
//! same router the desktop serves, and carries the game's bytes.
pub(crate) mod reqwest;
mod socket;
pub(crate) use socket::{encrypted, open, Socket};

use axum::{body::Body, extract::Request, Router};
use std::cell::RefCell;
use std::future::Future;
use tokio::runtime::Runtime;
use tokio::task::{yield_now, JoinHandle, LocalSet};
use tower::ServiceExt;

extern "C" {
    fn mist_init(
        pump: extern "C" fn(),
        alloc: extern "C" fn(usize) -> *mut u8,
        request: unsafe extern "C" fn(u32, *mut u8, usize, *mut u8, usize),
        socket: unsafe extern "C" fn(u32, u32, *mut u8, usize),
    );
    fn mist_ready(url: *const u8, len: usize);
    fn mist_respond(id: u32, status: u32, headers: *const u8, headers_len: usize, body: *const u8, body_len: usize);
    fn mist_login(state: *const u8, len: usize);
    fn mist_exit(message: *const u8, len: usize);
}

thread_local! {
    static LOOP: RefCell<Option<(Runtime, LocalSet)>> = const { RefCell::new(None) };
    static ROUTER: RefCell<Option<Router>> = const { RefCell::new(None) };
}

/// There is no second thread, so the work runs in its turn on this one.
pub(crate) fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    tokio::spawn(async move { work() })
}

/// Starts the client and returns to the page, which keeps it running with `pump`.
pub(crate) fn start(client: impl Future<Output = crate::Result<()>> + 'static) -> crate::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build()?;
    let local = LocalSet::new();
    local.spawn_local(async move {
        let message = client.await.err().map(|error| error.to_string()).unwrap_or_default();
        // SAFETY: the page copies the message before it returns.
        unsafe { mist_exit(message.as_ptr(), message.len()) };
    });
    LOOP.set(Some((runtime, local)));
    // SAFETY: the page only calls these functions with the types given here.
    unsafe { mist_init(pump, alloc, request, socket::event) };
    Ok(())
}

/// Runs what is ready. Every yield also lets due timers fire, and none of
/// them waits, so the page gets control back.
extern "C" fn pump() {
    LOOP.with(|state| {
        // A page event cannot arrive during a pump, but a nested call must not panic.
        let Ok(state) = state.try_borrow() else { return };
        let Some((runtime, local)) = state.as_ref() else { return };
        runtime.block_on(local.run_until(async {
            for _ in 0..16 {
                yield_now().await;
            }
        }));
    });
}

extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Takes back a buffer that the page filled.
///
/// # Safety
/// `ptr` must come from `alloc(len)` and must not be used again.
unsafe fn take(ptr: *mut u8, len: usize) -> Vec<u8> {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)).into_vec()
}

/// Lets the page send requests to the console. `url` carries its key.
pub(crate) fn serve(app: Router, url: &str) {
    ROUTER.set(Some(app));
    // SAFETY: the page copies the address before it returns.
    unsafe { mist_ready(url.as_ptr(), url.len()) };
}

/// Tells the page whether its login form is needed.
pub(crate) fn login(state: &str) {
    // SAFETY: the page copies the text before it returns.
    unsafe { mist_login(state.as_ptr(), state.len()) };
}

#[derive(serde::Deserialize)]
struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

/// # Safety
/// Both buffers must come from `alloc` with these lengths.
unsafe extern "C" fn request(id: u32, head: *mut u8, head_len: usize, body: *mut u8, body_len: usize) {
    let (head, body) = (take(head, head_len), take(body, body_len));
    LOOP.with_borrow(|state| {
        let Some((_, local)) = state.as_ref() else { return };
        local.spawn_local(async move {
            let (status, headers, body) = answer(&head, body).await.unwrap_or((400, "[]".into(), Vec::new()));
            // SAFETY: the page copies both buffers before it returns.
            unsafe {
                mist_respond(id, status, headers.as_ptr(), headers.len(), body.as_ptr(), body.len());
            }
        });
    });
}

async fn answer(head: &[u8], body: Vec<u8>) -> Option<(u32, String, Vec<u8>)> {
    let head: Head = serde_json::from_slice(head).ok()?;
    let app = ROUTER.with_borrow(Clone::clone)?;
    let mut request = Request::builder().method(head.method.as_str()).uri(head.path);
    for (name, value) in head.headers {
        request = request.header(name, value);
    }
    let response = app.oneshot(request.body(Body::from(body)).ok()?).await.ok()?;
    let status = response.status().as_u16().into();
    let headers: Vec<_> = response
        .headers()
        .iter()
        .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        .collect();
    let headers = serde_json::to_string(&headers).ok()?;
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.ok()?;
    Some((status, headers, body.into()))
}
