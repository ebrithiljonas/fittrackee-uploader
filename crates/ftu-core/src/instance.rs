//! The address of a FitTrackee instance.

use std::{fmt, str::FromStr};

use url::{Host, Url};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstanceUrlError {
    #[error("enter the address of your FitTrackee instance")]
    Empty,
    #[error("this is not a valid web address: {0}")]
    Invalid(String),
    #[error("only http and https addresses are supported")]
    Scheme,
    #[error("the address must not contain a user name or password")]
    Credentials,
}

/// Normalised base URL of an instance. The path always ends in `/`, so instances served from a
/// sub-directory work too.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceUrl(Url);

impl InstanceUrl {
    /// Accepts what people actually type: `fit.example.org`, `https://example.org/fit`,
    /// with or without a trailing slash. HTTPS is assumed when no scheme is given.
    pub fn parse(input: &str) -> Result<Self, InstanceUrlError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(InstanceUrlError::Empty);
        }
        let with_scheme = if input.contains("://") {
            input.to_owned()
        } else {
            format!("https://{input}")
        };
        let mut url =
            Url::parse(&with_scheme).map_err(|e| InstanceUrlError::Invalid(e.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(InstanceUrlError::Scheme);
        }
        if url.host().is_none() {
            return Err(InstanceUrlError::Invalid("missing host name".into()));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(InstanceUrlError::Credentials);
        }
        url.set_query(None);
        url.set_fragment(None);
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        Ok(Self(url))
    }

    /// Resolves a path relative to the instance, e.g. `api/sports`.
    pub fn join(&self, path: &str) -> Url {
        let mut url = self.0.clone();
        url.set_path(&format!(
            "{}{}",
            self.0.path(),
            path.trim_start_matches('/')
        ));
        url
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Short form for display, without scheme and trailing slash.
    pub fn display_name(&self) -> String {
        let without_scheme = self
            .0
            .as_str()
            .split_once("://")
            .map_or(self.0.as_str(), |(_, rest)| rest);
        without_scheme.trim_end_matches('/').to_owned()
    }

    /// True when credentials would cross a network unencrypted.
    pub fn is_insecure(&self) -> bool {
        if self.0.scheme() == "https" {
            return false;
        }
        match self.0.host() {
            Some(Host::Domain(name)) => name != "localhost",
            Some(Host::Ipv4(ip)) => !ip.is_loopback(),
            Some(Host::Ipv6(ip)) => !ip.is_loopback(),
            None => true,
        }
    }
}

impl fmt::Display for InstanceUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for InstanceUrl {
    type Err = InstanceUrlError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assumes_https_and_adds_trailing_slash() {
        let url = InstanceUrl::parse(" fit.example.org ").unwrap();
        assert_eq!(url.as_str(), "https://fit.example.org/");
        assert_eq!(url.display_name(), "fit.example.org");
    }

    #[test]
    fn keeps_sub_directories() {
        let url = InstanceUrl::parse("https://example.org/fit?x=1#y").unwrap();
        assert_eq!(
            url.join("/api/sports").as_str(),
            "https://example.org/fit/api/sports"
        );
    }

    #[test]
    fn flags_plain_http_except_on_loopback() {
        assert!(InstanceUrl::parse("http://fit.lan").unwrap().is_insecure());
        assert!(
            !InstanceUrl::parse("http://127.0.0.1:5055")
                .unwrap()
                .is_insecure()
        );
        assert!(
            !InstanceUrl::parse("http://localhost")
                .unwrap()
                .is_insecure()
        );
        assert!(!InstanceUrl::parse("fit.lan").unwrap().is_insecure());
    }

    #[test]
    fn rejects_nonsense() {
        assert_eq!(InstanceUrl::parse(""), Err(InstanceUrlError::Empty));
        assert_eq!(InstanceUrl::parse("ftp://x"), Err(InstanceUrlError::Scheme));
        assert_eq!(
            InstanceUrl::parse("https://me:pw@example.org"),
            Err(InstanceUrlError::Credentials)
        );
    }
}
