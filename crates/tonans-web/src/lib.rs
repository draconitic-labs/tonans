//! Tonans in a web page.
//!
//! The page's own requests go to the same router the desktop program and the `tonans`
//! command use. Only the transport differs: a request arrives in this module's memory
//! instead of on a socket, and the workspace is a folder the page keeps.
//!
//! A message, either way, is a four-byte little-endian length, that much JSON, then the body.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use tonans_app::http::{Handler, Request};
use tonans_app::server::Router;
use tonans_app::state::AppState;
use tonans_app::{demo, token};
use tonans_core::store::Workspace;

thread_local! {
    static ROUTER: RefCell<Option<Router>> = const { RefCell::new(None) };
    static MESSAGE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Open the workspace and install the demonstration project. Returns 0, or 1 on failure.
#[no_mangle]
pub extern "C" fn start() -> u32 {
    let opened = Workspace::open("/Tonans").and_then(|workspace| {
        demo::ensure_installed(&workspace)?;
        Ok(AppState::new(
            workspace,
            token::mint()?,
            SocketAddr::from((Ipv4Addr::LOCALHOST, 80)),
        ))
    });
    match opened {
        Ok(state) => {
            ROUTER.set(Some(Router {
                state: Arc::new(state),
            }));
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

/// Room for a message of `length` bytes. The page writes the request there.
#[no_mangle]
pub extern "C" fn room(length: usize) -> *mut u8 {
    MESSAGE.with_borrow_mut(|message| {
        *message = vec![0; length];
        message.as_mut_ptr()
    })
}

/// Answer the request that was written, leaving the answer in its place. Returns its length.
#[no_mangle]
pub extern "C" fn answer() -> usize {
    let message = MESSAGE.take();
    let reply = ROUTER.with_borrow(|router| {
        let router = router.as_ref()?;
        let head = u32::from_le_bytes(message.get(..4)?.try_into().ok()?) as usize;
        let (head, body) = message.get(4..)?.split_at_checked(head)?;
        let (method, path, mut headers): (String, String, BTreeMap<String, String>) =
            serde_json::from_slice(head).ok()?;
        // The gates against other programs on the same computer have nothing to guard here:
        // only this page can reach this module. So the page need not know the token.
        headers.insert("host".into(), router.state.bind.to_string());
        headers.insert(
            "authorization".into(),
            format!("Bearer {}", router.state.token),
        );
        let request = Request {
            method,
            path,
            headers,
            body: body.to_vec(),
        };
        if body.len() > router.body_limit(&request.method, &request.path) {
            return None;
        }
        let response = router
            .preflight(&request)
            .unwrap_or_else(|| router.handle(&request));
        let head = serde_json::to_vec(&(response.status, &response.headers)).ok()?;
        let mut reply = u32::try_from(head.len()).ok()?.to_le_bytes().to_vec();
        reply.extend(head);
        reply.extend(response.body);
        Some(reply)
    });
    MESSAGE.with_borrow_mut(|message| {
        *message = reply.unwrap_or_default();
        message.len()
    })
}

/// Where the answer is.
#[no_mangle]
pub extern "C" fn message() -> *const u8 {
    MESSAGE.with_borrow(Vec::as_ptr)
}
