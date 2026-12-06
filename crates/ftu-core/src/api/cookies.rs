//! The two cookies that make up a FitTrackee session.

use std::fmt;

use reqwest::{
    Method, RequestBuilder,
    header::{COOKIE, HeaderMap, HeaderValue, SET_COOKIE},
};

const ACCESS: &str = "access_token_cookie";
const CSRF: &str = "csrf_access_token";

/// Handled by hand instead of by a cookie jar: FitTrackee marks them `Secure`, so a jar would
/// never send them to an instance served over plain HTTP.
#[derive(Clone, PartialEq, Eq)]
pub struct Cookies {
    access: String,
    csrf: String,
}

impl fmt::Debug for Cookies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cookies(..)")
    }
}

impl Cookies {
    pub fn new(access: impl Into<String>, csrf: impl Into<String>) -> Self {
        Self {
            access: access.into(),
            csrf: csrf.into(),
        }
    }

    /// The session a response sets, if it sets a complete one.
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let find = |name: &str| {
            headers
                .get_all(SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok()?.split(';').next()?.split_once('='))
                .find(|(key, value)| key.trim() == name && !value.is_empty())
                .map(|(_, value)| value.to_owned())
        };
        Some(Self {
            access: find(ACCESS)?,
            csrf: find(CSRF)?,
        })
    }

    /// Authenticates a request the way the web interface does. No `Authorization` header may be
    /// added, as FitTrackee would then ignore the cookies.
    pub(crate) fn apply(&self, request: RequestBuilder, method: &Method) -> RequestBuilder {
        let cookie = format!("{ACCESS}={}; {CSRF}={}", self.access, self.csrf);
        let request = match HeaderValue::from_str(&cookie) {
            Ok(mut value) => {
                value.set_sensitive(true);
                request.header(COOKIE, value)
            }
            // Cannot happen with values taken from a header; the server then answers 401.
            Err(_) => request,
        };
        if method.is_safe() {
            request
        } else {
            request.header("X-CSRF-TOKEN", &self.csrf)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_both_cookies_with_a_value() {
        let mut headers = HeaderMap::new();
        headers.append(
            SET_COOKIE,
            HeaderValue::from_static("access_token_cookie=a.b.c; Secure; HttpOnly; Path=/"),
        );
        assert_eq!(Cookies::from_headers(&headers), None);
        headers.append(
            SET_COOKIE,
            HeaderValue::from_static("csrf_access_token=xyz; Secure; Path=/"),
        );
        assert_eq!(
            Cookies::from_headers(&headers),
            Some(Cookies::new("a.b.c", "xyz"))
        );

        // Logging out clears them.
        let mut cleared = HeaderMap::new();
        cleared.append(
            SET_COOKIE,
            HeaderValue::from_static("access_token_cookie=; Path=/"),
        );
        cleared.append(
            SET_COOKIE,
            HeaderValue::from_static("csrf_access_token=; Path=/"),
        );
        assert_eq!(Cookies::from_headers(&cleared), None);
    }
}
