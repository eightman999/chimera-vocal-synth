//! The plugin's page over HTTP, for a web browser: the editor on Linux (`browser.rs`) and
//! `examples/ui_harness.rs`. The page talks to the plugin as it does in a webview, through
//! `window.ipc.postMessage`, which a script put in the page turns into a POST to `/ipc`.

use std::borrow::Cow;
use std::io::{self, Cursor, Write};

use tiny_http::{HTTPVersion, Header, Method, Request, Response, StatusCode};

use crate::bridge::Bridge;

/// Makes the page think it's in the plugin: `window.ipc` is what wry defines in a webview. It sends the
/// token the page was opened with (`?k=`), as `src/ui/pluginState.ts` does for its own requests.
pub const IPC_SHIM: &str = "<script>window.ipc={postMessage:(m)=>fetch('/ipc',{method:'POST',body:m,keepalive:true,headers:{'X-Chimera-Token':new URLSearchParams(location.search).get('k')||''}})}</script>";

pub fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("an ASCII header")
}

// Chromium opens several sockets at once for the module graph. In tiny_http
// 0.12 a worker waiting for another request on an idle persistent connection
// can leave a newly accepted socket queued indefinitely. Use a length-delimited
// HTTP/1.0 response for each bundled file (no keep-alive). tiny_http strips
// Connection headers from ordinary responses. Keep polling and IPC persistent.
fn write_asset(mut out: impl Write, mime: &str, bytes: &[u8], head: bool, extra: Option<Header>) -> io::Result<()> {
    let mut response = Response::new(StatusCode(200), Vec::new(), Cursor::new(bytes), Some(bytes.len()), None)
        .with_header(header("Content-Type", mime))
        .with_header(header("Cache-Control", "no-store"));
    if let Some(h) = extra {
        response = response.with_header(h);
    }
    response.raw_print(&mut out, HTTPVersion(1, 0), &[], head, None)?;
    out.flush()
}

/// Answers one request: `/ipc` takes a command, and anything else is what the bridge serves, with
/// `shim` put at the top of the page.
pub fn answer(bridge: &Bridge, mut req: Request, shim: &str, extra: Option<Header>) {
    let path = req.url().split('?').next().unwrap_or("/");
    if path == "/ipc" {
        let mut body = String::new();
        let _ = req.as_reader().read_to_string(&mut body);
        bridge.command(&body);
        let _ = req.respond(Response::empty(204));
        return;
    }
    let reply = bridge.request(path);
    // Polling and other generated replies own their payload. Skip the
    // asset-table scan on that frequent path, and borrow the bundled WASM.
    let asset = matches!(reply.body, Cow::Borrowed(_)) && reply.status == 200 && Bridge::is_asset(path);
    let mut body = reply.body;
    if path == "/" {
        body = Cow::Owned(String::from_utf8_lossy(&body).replacen("<head>", &format!("<head>{shim}"), 1).into_bytes());
    }
    if asset && matches!(req.method(), Method::Get | Method::Head) {
        let head = *req.method() == Method::Head;
        let _ = write_asset(req.into_writer(), reply.mime, &body, head, extra);
        return;
    }
    let mut response = Response::from_data(body.into_owned()).with_status_code(reply.status).with_header(header("Content-Type", reply.mime)).with_header(header("Cache-Control", "no-store"));
    if let Some(extra) = extra {
        response = response.with_header(extra);
    }
    let _ = req.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_can_release_each_module_connection_after_the_last_byte() {
        // Large enough to trigger chunking on HTTP/1.1. HEAD identifies
        // exactly the same resource and contains no response body.
        let module = [0xa5; 64 * 1024];
        for head in [false, true] {
            let mut wire = Vec::new();
            write_asset(&mut wire, "application/wasm", &module, head, Some(header("Referrer-Policy", "no-referrer"))).unwrap();
            let n = wire.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let headers = std::str::from_utf8(&wire[..n]).unwrap().to_ascii_lowercase();
            assert!(headers.starts_with("http/1.0 200 "));
            assert!(!headers.contains("keep-alive") && !headers.contains("transfer-encoding"));
            for line in ["content-length: 65536", "content-type: application/wasm", "cache-control: no-store", "referrer-policy: no-referrer"] {
                assert!(headers.lines().any(|h| h == line), "{headers}");
            }
            assert_eq!(&wire[n..], if head { &[][..] } else { &module[..] });
        }
    }
}
