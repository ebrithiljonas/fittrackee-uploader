use reqwest::StatusCode;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("could not reach the server: {0}")]
    Network(#[from] reqwest::Error),
    /// The access token is not accepted and could not be renewed.
    #[error("the connection to FitTrackee has expired, please connect again")]
    Unauthorized,
    #[error("FitTrackee refused the request: {message}")]
    Rejected { status: StatusCode, message: String },
    #[error("the file is larger than the server accepts")]
    TooLarge,
    #[error("too many requests, please wait a moment and try again")]
    RateLimited,
    #[error("the server redirects to {0}, please use that address instead")]
    Redirected(String),
    #[error("unexpected answer from the server ({0}); is this a FitTrackee instance?")]
    UnexpectedResponse(String),
    #[error("could not renew the access token: {0}")]
    Refresh(String),
}

impl ApiError {
    /// Whether a request that changes something may have been carried out despite this error.
    pub fn outcome_unknown(&self) -> bool {
        match self {
            Self::Network(e) => !e.is_connect(),
            Self::Rejected { status, .. } => matches!(status.as_u16(), 502 | 504),
            Self::UnexpectedResponse(_) => true,
            _ => false,
        }
    }

    /// Whether the same request may succeed later without any change by the user.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network(_) | Self::RateLimited => true,
            Self::Rejected { status, .. } => matches!(status.as_u16(), 502..=504),
            _ => false,
        }
    }
}
