//! The page in the window. Its files from `ui/` are built into the program.

use std::borrow::Cow;
use wry::http::{Request, Response};

/// Where Windows serves the built-in page from. No server is involved.
pub const HOME: &str = "http://stowaway.localhost/";
pub const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn serve(request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (kind, body): (&str, &'static [u8]) = match request.uri().path() {
        "/" => ("text/html; charset=utf-8", include_bytes!("../ui/index.html")),
        "/style.css" => ("text/css; charset=utf-8", include_bytes!("../ui/style.css")),
        "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/app.js")),
        "/search.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/search.js")),
        "/delete.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/delete.js")),
        "/update.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/update.js")),
        "/tags.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/tags.js")),
        "/inside.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/inside.js")),
        "/start.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/start.js")),
        "/map.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/map.js")),
        "/stack.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/stack.js")),
        "/pieces.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/pieces.js")),
        "/motion.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/motion.js")),
        "/icons.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/icons.js")),
        _ => {
            return Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap();
        }
    };
    Response::builder()
        .header("Content-Type", kind)
        .header("Content-Security-Policy", POLICY)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(Cow::Borrowed(body))
        .unwrap()
}
